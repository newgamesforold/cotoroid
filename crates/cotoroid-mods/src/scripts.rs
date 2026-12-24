// SPDX-License-Identifier: GPL-3.0-or-later
//
// `PreparedScripts::prepare` and `substitute_tokens` are ported from PyKotor
// (https://github.com/OpenKotOR/PyKotor), commit a1710587029c94d63d99897280b25eef4edee42f,
// LGPL-3.0-or-later, Copyright (c) Nick Hugi and th3w1zard1:
//   - Libraries/PyKotor/src/pykotor/tslpatcher/patcher.py `ModInstaller._prepare_compilelist`
//   - Libraries/PyKotor/src/pykotor/tslpatcher/mods/nss.py `ModificationsNSS.apply`
// The include order is documented against `pykotor/resource/formats/ncs/compiler/classes.py`
// (`_get_script`) and `mods/nss.py` (`library_lookup=[temp_script_folder]`).

//! Script support for `[CompileList]` (ADR-0054, phase M5): the include resolver, the
//! `#2DAMEMORY#`/`#StrRef#` token pass, and the `nwscript.nss` choice.
//!
//! Everything works on bytes (Latin-1 / Windows-1252 scripts), never on UTF-8 strings.
//!
//! # Include order
//!
//! PyKotor's built-in compiler looks an include up only in the temporary folder holding the
//! token-substituted copies of the mod's own scripts (`nss.py` line 135, `classes.py`
//! lines 883-892; a miss is a `MissingIncludeError`). The original `nwnnsscomp.exe` also reads
//! the game's `Override` and the BIFs. This resolver is the superset, first hit wins:
//! (1) the mod's prepared scripts, (2) the virtual install overlay (`override/<name>.nss`,
//! written by this or earlier mods, or a loose file of the base game's Override),
//! (3) the base game's KEY/BIF.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use cotoroid_formats::bif::BifIndex;
use cotoroid_formats::key::KeyFile;
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::text;
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::nss::{self, NssError, NssFile};
use cotoroid_nsc::IncludeResolver;
use sha2::{Digest, Sha256};

use crate::patcher::memory::{Memory2daValue, PatcherMemory};
use crate::vfs::VirtualInstall;

/// Resource type id of `.nss` (source script).
pub const RES_TYPE_NSS: u16 = 2009;
/// Resource type id of `.ncs` (compiled script).
pub const RES_TYPE_NCS: u16 = 2010;

/// More substitutions than this in one script is a runaway (a value that contains its own
/// token). PyKotor would loop forever.
const MAX_SUBSTITUTIONS: usize = 100_000;

/// Errors of the script helpers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ScriptError {
    /// A folder or file could not be read.
    #[error("{what}: {source}")]
    Io {
        /// What was being read.
        what: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// A token was used before it was set (PyKotor raises `KeyError`).
    #[error("{token} was not defined before use in '{script}'")]
    UndefinedToken {
        /// The token, e.g. `2DAMEMORY5`.
        token: String,
        /// The script's file name.
        script: String,
    },
    /// A `2DAMEMORY` token holds a `!FieldPath` (PyKotor logs an error, then loops).
    #[error("{token} cannot be !FieldPath for [CompileList] patches, in '{script}'")]
    FieldPathToken {
        /// The token.
        token: String,
        /// The script's file name.
        script: String,
    },
    /// Substitution did not settle.
    #[error("too many token substitutions in '{script}'")]
    RunawaySubstitution {
        /// The script's file name.
        script: String,
    },
    /// No `nwscript.nss` could be found through the resolver.
    #[error("nwscript.nss not found in the mod, the install or the base game")]
    NwscriptMissing,
    /// `nwscript.nss` did not parse.
    #[error("nwscript.nss: {0}")]
    Nwscript(#[from] NssError),
}

fn io_err(what: impl Into<String>) -> impl FnOnce(io::Error) -> ScriptError {
    let what = what.into();
    move |source| ScriptError::Io { what, source }
}

// ---------------------------------------------------------------------------------------------
// Base game KEY/BIF
// ---------------------------------------------------------------------------------------------

/// A lazy reader over `<base_root>/chitin.key` and the BIFs it lists.
///
/// The KEY and each BIF index are read on first use. A missing or unreadable `chitin.key`
/// (a machine without the game, a test) makes every lookup `None`.
#[derive(Debug)]
pub struct BaseGame {
    root: PathBuf,
    key: OnceLock<Option<KeyFile>>,
    bifs: Mutex<BTreeMap<u32, Option<Arc<BifIndex>>>>,
}

/// Finds `name` in `dir`, exactly or ignoring ASCII case. Rejects nothing else.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let lower = name.to_ascii_lowercase();
    fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().to_ascii_lowercase() == lower)
        .map(|e| e.path())
        .filter(|p| p.is_file())
}

impl BaseGame {
    /// A reader for the install at `root`. Nothing is read yet.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            key: OnceLock::new(),
            bifs: Mutex::new(BTreeMap::new()),
        }
    }

    /// The install folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn key(&self) -> Option<&KeyFile> {
        self.key
            .get_or_init(|| {
                let path = find_file(&self.root, "chitin.key")?;
                KeyFile::parse(&fs::read(path).ok()?).ok()
            })
            .as_ref()
    }

    /// True when a readable `chitin.key` was found.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.key().is_some()
    }

    fn bif_path(&self, key: &KeyFile, bif: u32) -> Option<PathBuf> {
        let entry = key.bifs.get(usize::try_from(bif).ok()?)?;
        let rel = entry.normalized_name();
        let rel = Path::new(&rel);
        // A BIF name that climbs out of the install is not ours to open.
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        let mut dir = self.root.clone();
        let mut comps = rel.components().peekable();
        while let Some(c) = comps.next() {
            let name = c.as_os_str().to_string_lossy().into_owned();
            if comps.peek().is_some() {
                let next = dir.join(&name);
                dir = if next.is_dir() {
                    next
                } else {
                    fs::read_dir(&dir)
                        .ok()?
                        .filter_map(Result::ok)
                        .find(|e| {
                            e.path().is_dir()
                                && e.file_name().to_string_lossy().eq_ignore_ascii_case(&name)
                        })?
                        .path()
                };
            } else {
                return find_file(&dir, &name);
            }
        }
        None
    }

    fn bif_index(&self, bif: u32, file: &mut File) -> Option<Arc<BifIndex>> {
        let mut cache = self.bifs.lock().ok()?;
        if let Some(hit) = cache.get(&bif) {
            return hit.clone();
        }
        let parsed = BifIndex::parse_from(file).ok().map(Arc::new);
        cache.insert(bif, parsed.clone());
        parsed
    }

    /// The bytes of `name` (any case) of resource type `res_type`, or `None`.
    #[must_use]
    pub fn read(&self, name: &str, res_type: u16) -> Option<Vec<u8>> {
        let key = self.key()?;
        let resref = ResRef16::new(name).ok()?;
        let at = key.find_all(resref, res_type).next()?;
        let entry = key.resources.get(at)?;
        let bif = entry.bif_index();
        let path = self.bif_path(key, bif)?;
        let mut file = File::open(path).ok()?;
        let index = self.bif_index(bif, &mut file)?;
        let row = usize::try_from(entry.resource_index()).ok()?;
        if index.get(row)?.type_id() != Some(res_type) {
            return None;
        }
        index.read_resource(&mut file, row).ok()
    }

    /// The source of script `name` (`name.nss`).
    #[must_use]
    pub fn read_nss(&self, name: &str) -> Option<Vec<u8>> {
        self.read(name, RES_TYPE_NSS)
    }
}

// ---------------------------------------------------------------------------------------------
// Token pass
// ---------------------------------------------------------------------------------------------

/// One top-level script of the mod's source folder after the token pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedScript {
    /// The file name as it is on disk (`kas22_attack.nss`).
    pub file_name: String,
    /// The script with its `#2DAMEMORY#` and `#StrRef#` tokens replaced.
    pub bytes: Vec<u8>,
}

/// Every top-level `*.nss` of a mod's source folder, token-substituted, held in memory.
///
/// HoloPatcher copies them to `temp_nss_working_dir` so that `tslpatchdata` stays read-only
/// (`_prepare_compilelist`); this keeps them in memory instead and writes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreparedScripts {
    /// Lowercase stem (`kas22_attack`) → script.
    scripts: BTreeMap<String, PreparedScript>,
}

impl PreparedScripts {
    /// Reads and substitutes the scripts of `source_dir` (not recursive; `patcher.py` 584-589
    /// copies `mod_path.iterdir()` files whose extension is `.nss`, case-insensitively).
    ///
    /// # Errors
    ///
    /// An unreadable folder or file, or a token error (see [`substitute_tokens`]).
    pub fn prepare(source_dir: &Path, memory: &PatcherMemory) -> Result<Self, ScriptError> {
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        let dir = fs::read_dir(source_dir).map_err(io_err(format!(
            "cannot read the mod folder {}",
            source_dir.display()
        )))?;
        for item in dir {
            let item = item.map_err(io_err("cannot list the mod folder"))?;
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            let is_nss = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("nss"));
            if is_nss && path.is_file() {
                files.push((name, path));
            }
        }
        files.sort();
        let mut scripts = BTreeMap::new();
        for (file_name, path) in files {
            let raw = fs::read(&path).map_err(io_err(format!("cannot read {file_name}")))?;
            let bytes = substitute_tokens(&raw, memory, &file_name)?;
            let stem = file_name
                .rsplit_once('.')
                .map_or(file_name.as_str(), |(s, _)| s)
                .to_ascii_lowercase();
            scripts.insert(stem, PreparedScript { file_name, bytes });
        }
        Ok(Self { scripts })
    }

    /// A set built from `(file name, bytes)` pairs without a token pass (tests, tools).
    #[must_use]
    pub fn from_scripts<I: IntoIterator<Item = (String, Vec<u8>)>>(items: I) -> Self {
        let mut scripts = BTreeMap::new();
        for (file_name, bytes) in items {
            let stem = file_name
                .rsplit_once('.')
                .map_or(file_name.as_str(), |(s, _)| s)
                .to_ascii_lowercase();
            scripts.insert(stem, PreparedScript { file_name, bytes });
        }
        Self { scripts }
    }

    /// The prepared script `name` (lowercase, no extension).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&PreparedScript> {
        self.scripts.get(&name.to_ascii_lowercase())
    }

    /// All scripts, by lowercase stem.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &PreparedScript)> {
        self.scripts.iter()
    }

    /// Number of scripts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.scripts.len()
    }

    /// True when the folder had no scripts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty()
    }

    /// The mod's own `nwscript.nss`, if it ships one.
    ///
    /// `patcher.py` 571-574: when the mod has `[CompileList]` entries and ships `nwscript.nss`,
    /// HoloPatcher appends `InstallFile("nwscript.nss", replace_existing=True)` to the install
    /// list (unless already there), so the file lands in `Override`. The coordinator decides
    /// whether to do that; this only says what would be installed.
    #[must_use]
    pub fn nwscript_to_install(&self) -> Option<&PreparedScript> {
        self.get("nwscript")
    }
}

/// Finds `#<name><digits>#` at or after `from`. Case-sensitive, ASCII digits, as the regex
/// `#NAME\d+#` of `nss.py` line 169.
fn find_token(data: &[u8], from: usize, name: &[u8]) -> Option<(usize, usize, u64)> {
    let mut i = from;
    while i < data.len() {
        let rel = data[i..].iter().position(|&b| b == b'#')?;
        let start = i + rel;
        let after = start + 1;
        if data[after..].starts_with(name) {
            let d0 = after + name.len();
            let digits = data[d0..].iter().take_while(|b| b.is_ascii_digit()).count();
            let end = d0 + digits;
            if digits > 0 && data.get(end) == Some(&b'#') {
                let mut id: u64 = 0;
                for &d in &data[d0..end] {
                    id = id.saturating_mul(10).saturating_add(u64::from(d - b'0'));
                }
                return Some((start, end + 1, id));
            }
        }
        i = after;
    }
    None
}

/// Windows-1252 bytes of `text`, dropping what has no byte (`errors="ignore"`, `nss.py` line 93).
fn latin1_ignore(text: &str) -> Vec<u8> {
    text.chars().filter_map(text::encode_char).collect()
}

/// Replaces `#2DAMEMORY<n>#` and then `#StrRef<n>#` with their values from `memory`
/// (`ModificationsNSS.apply`, `nss.py` 165-196).
///
/// Matching is case-sensitive. The search restarts after each replacement, so a value that
/// itself holds a token is replaced again. An undefined token is an error (`KeyError`);
/// a `!FieldPath` value is an error too. Other bytes are untouched.
///
/// # Errors
///
/// [`ScriptError::UndefinedToken`], [`ScriptError::FieldPathToken`],
/// [`ScriptError::RunawaySubstitution`].
pub fn substitute_tokens(
    source: &[u8],
    memory: &PatcherMemory,
    script: &str,
) -> Result<Vec<u8>, ScriptError> {
    let mut data = source.to_vec();
    let mut count = 0usize;
    for (name, is_2da) in [(&b"2DAMEMORY"[..], true), (&b"StrRef"[..], false)] {
        let label = String::from_utf8_lossy(name).into_owned();
        let mut from = 0usize;
        while let Some((start, end, id)) = find_token(&data, from, name) {
            count += 1;
            if count > MAX_SUBSTITUTIONS {
                return Err(ScriptError::RunawaySubstitution {
                    script: script.to_owned(),
                });
            }
            let token = format!("{label}{id}");
            let undefined = || ScriptError::UndefinedToken {
                token: token.clone(),
                script: script.to_owned(),
            };
            let key = u32::try_from(id).map_err(|_| undefined())?;
            let value = if is_2da {
                match memory.memory_2da.get(&key).ok_or_else(undefined)? {
                    Memory2daValue::Text(t) => latin1_ignore(t),
                    Memory2daValue::FieldPath(_) => {
                        return Err(ScriptError::FieldPathToken {
                            token,
                            script: script.to_owned(),
                        });
                    }
                }
            } else {
                memory
                    .memory_str
                    .get(&key)
                    .ok_or_else(undefined)?
                    .to_string()
                    .into_bytes()
            };
            data.splice(start..end, value);
            from = start;
        }
    }
    Ok(data)
}

// ---------------------------------------------------------------------------------------------
// Include resolver
// ---------------------------------------------------------------------------------------------

/// Which layer an include came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncludeLayer {
    /// The mod's own prepared scripts.
    Mod,
    /// The virtual install overlay (`override/<name>.nss`).
    Overlay,
    /// The base game's KEY/BIF.
    BaseGame,
}

/// Resolves `#include` for a mod's `[CompileList]`: mod scripts, then the virtual install's
/// Override, then the base game's BIFs. First hit wins.
#[derive(Debug)]
pub struct ModIncludeResolver<'a> {
    mod_scripts: &'a PreparedScripts,
    vfs: Option<&'a VirtualInstall>,
    base: Option<&'a BaseGame>,
}

impl<'a> ModIncludeResolver<'a> {
    /// A resolver over the three layers (`None` skips a layer).
    #[must_use]
    pub fn new(
        mod_scripts: &'a PreparedScripts,
        vfs: Option<&'a VirtualInstall>,
        base: Option<&'a BaseGame>,
    ) -> Self {
        Self {
            mod_scripts,
            vfs,
            base,
        }
    }

    /// The include `name` and the layer that provided it.
    #[must_use]
    pub fn resolve_layer(&self, name: &str) -> Option<(IncludeLayer, Vec<u8>)> {
        let name = name.to_ascii_lowercase();
        if let Some(s) = self.mod_scripts.get(&name) {
            return Some((IncludeLayer::Mod, s.bytes.clone()));
        }
        if let Some(vfs) = self.vfs {
            let path = format!("override/{name}.nss");
            if let Ok(Some(bytes)) = vfs.read(&path) {
                return Some((IncludeLayer::Overlay, bytes));
            }
        }
        self.base
            .and_then(|b| b.read_nss(&name))
            .map(|bytes| (IncludeLayer::BaseGame, bytes))
    }
}

impl IncludeResolver for ModIncludeResolver<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        self.resolve_layer(name).map(|(_, bytes)| bytes)
    }
}

// ---------------------------------------------------------------------------------------------
// nwscript
// ---------------------------------------------------------------------------------------------

/// Resolves `nwscript` through `resolver` and parses it.
///
/// # Errors
///
/// [`ScriptError::NwscriptMissing`] or [`ScriptError::Nwscript`].
pub fn nwscript_for(resolver: &dyn IncludeResolver) -> Result<NssFile, ScriptError> {
    let bytes = resolver
        .resolve("nwscript")
        .ok_or(ScriptError::NwscriptMissing)?;
    Ok(nss::parse(&bytes)?)
}

/// How a mod-shipped `nwscript.nss` compares with the base game's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NwscriptComparison {
    /// The two files are byte-identical.
    pub bytes_identical: bool,
    /// SHA-256 (hex) of the mod's file.
    pub mod_sha256: String,
    /// SHA-256 (hex) of the base game's file.
    pub base_sha256: String,
    /// The routine tables are equal (names, signatures, order).
    pub routines_identical: bool,
    /// The constant tables are equal.
    pub constants_identical: bool,
    /// Routine count of the mod's file.
    pub mod_routines: usize,
    /// Routine count of the base game's file.
    pub base_routines: usize,
}

impl NwscriptComparison {
    /// True when the mod's file defines the same engine API as the base game's, whatever its
    /// comments or layout: the compiler's routine ids will agree.
    #[must_use]
    pub fn same_api(&self) -> bool {
        self.routines_identical && self.constants_identical
    }
}

/// Hex SHA-256.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Compares a mod's `nwscript.nss` with the base game's, so the caller can warn when they
/// differ.
///
/// Returns `Ok(None)` when the base game has no `nwscript.nss` to compare with.
///
/// # Errors
///
/// [`ScriptError::Nwscript`] when either file does not parse.
pub fn compare_nwscript(
    mod_nwscript: &[u8],
    base: &BaseGame,
) -> Result<Option<NwscriptComparison>, ScriptError> {
    let Some(base_bytes) = base.read_nss("nwscript") else {
        return Ok(None);
    };
    let a = ActionRegistry::from_nss_bytes(mod_nwscript)?;
    let b = ActionRegistry::from_nss_bytes(&base_bytes)?;
    Ok(Some(NwscriptComparison {
        bytes_identical: mod_nwscript == base_bytes.as_slice(),
        mod_sha256: sha256_hex(mod_nwscript),
        base_sha256: sha256_hex(&base_bytes),
        routines_identical: a.routines() == b.routines(),
        constants_identical: a.constants() == b.constants(),
        mod_routines: a.routines().len(),
        base_routines: b.routines().len(),
    }))
}
