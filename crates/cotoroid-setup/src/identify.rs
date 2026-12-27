// SPDX-License-Identifier: GPL-3.0-or-later
//! Edition, language and K1CP identification (`specs/installer.md` section 3.3).
//!
//! A shipped manifest (`config/install-identities.toml`) lists marker files and
//! their SHA-256. Files are hashed, never parsed, except the 12-byte header of
//! `dialog.tlk`. `swkotor.exe` may be listed; it is only hashed (AGENTS.md
//! rule 4). The manifest holds no game content.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use cotoroid_resources::GameId;

use crate::fsutil::{path_ci, sha256_file};

fn default_game() -> GameId {
    GameId::K1
}

fn is_k1(game: &GameId) -> bool {
    *game == GameId::K1
}

/// One marker file: path relative to the game root (lowercase, `/`) and hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHash {
    /// Relative path, lowercase, `/` separators.
    pub path: String,
    /// SHA-256, lowercase hex.
    pub sha256: String,
}

/// A known edition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditionEntry {
    /// The game this entry identifies; absent means KotOR I.
    #[serde(default = "default_game", skip_serializing_if = "is_k1")]
    pub game: GameId,
    /// Edition name, e.g. `steam`.
    pub name: String,
    /// Language code, e.g. `en`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Marker files; all must match.
    #[serde(default)]
    pub files: Vec<FileHash>,
    /// Files of the unpatched game that its community patch replaces. One that
    /// is back while the patch's own files are there means the store repaired
    /// or updated the game over the patch (ADR-0064 amendment 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stock: Vec<FileHash>,
}

/// A known K1CP release as installed in a game folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct K1cpEntry {
    /// The game this entry identifies; absent means KotOR I.
    #[serde(default = "default_game", skip_serializing_if = "is_k1")]
    pub game: GameId,
    /// Release version.
    pub version: String,
    /// Hotfix on top of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotfix: Option<String>,
    /// Marker files; all must match.
    #[serde(default)]
    pub files: Vec<FileHash>,
}

/// A known community patch as installed in a game folder (ADR-0064): KotOR II's
/// TSLRCM and K2CP, by name and version. Every marker file must match for the
/// version to be found; a patch may list several versions (one entry each).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchEntry {
    /// The game this entry identifies; absent means KotOR I.
    #[serde(default = "default_game", skip_serializing_if = "is_k1")]
    pub game: GameId,
    /// Patch name, lowercase: `tslrcm` or `k2cp`.
    pub name: String,
    /// Release version.
    pub version: String,
    /// Marker files; all must match.
    #[serde(default)]
    pub files: Vec<FileHash>,
}

/// A known K1CP download, by the hash of its `tslpatchdata/changes.ini`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct K1cpArchive {
    /// Release version.
    pub version: String,
    /// Hotfix, when the download is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotfix: Option<String>,
    /// SHA-256 of `tslpatchdata/changes.ini`, lowercase hex.
    pub changes_ini_sha256: String,
}

/// The manifest file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityManifest {
    /// Known editions, in match order.
    #[serde(default, rename = "edition")]
    pub editions: Vec<EditionEntry>,
    /// Known K1CP releases.
    #[serde(default, rename = "k1cp")]
    pub k1cp: Vec<K1cpEntry>,
    /// Known K1CP downloads.
    #[serde(default, rename = "k1cp_archive")]
    pub k1cp_archives: Vec<K1cpArchive>,
    /// Known community patches of the games that have more than one
    /// (`[[patch]]`; KotOR II's TSLRCM and K2CP).
    #[serde(default, rename = "patch")]
    pub patches: Vec<PatchEntry>,
}

/// A manifest that could not be read.
#[derive(Debug, Error)]
pub enum ManifestError {
    /// Malformed TOML or unknown shape.
    #[error("identity manifest: {0}")]
    Parse(#[from] toml::de::Error),
    /// The file could not be read.
    #[error("identity manifest: {0}")]
    Io(#[from] std::io::Error),
}

impl IdentityManifest {
    /// Parses manifest text.
    ///
    /// # Errors
    ///
    /// [`ManifestError::Parse`] for malformed text.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        Ok(toml::from_str(text)?)
    }

    /// Reads a manifest file.
    ///
    /// # Errors
    ///
    /// [`ManifestError`] if the file cannot be read or parsed.
    pub fn load(path: &Path) -> Result<Self, ManifestError> {
        Self::parse(&fs::read_to_string(path)?)
    }

    /// Whether it names nothing that a game folder can be recognised by. What
    /// is identified against it says nothing about the folder.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.editions.is_empty() && self.k1cp.is_empty() && self.patches.is_empty()
    }

    /// The K1CP download whose `changes.ini` hashes to `sha256` (any case).
    #[must_use]
    pub fn identify_archive(&self, sha256: &str) -> Option<&K1cpArchive> {
        let wanted = sha256.trim().to_lowercase();
        self.k1cp_archives
            .iter()
            .find(|a| a.changes_ini_sha256.to_lowercase() == wanted)
    }
}

/// K1CP in the game folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum K1cpState {
    /// A known release.
    Found {
        /// Release version.
        version: String,
        /// Hotfix, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hotfix: Option<String>,
    },
    /// Most of a release's files are there but their hashes differ.
    FoundUnknownVersion,
    /// No sign of K1CP.
    NotFound,
}

impl K1cpState {
    /// Whether any K1CP files are in the game folder.
    #[must_use]
    pub fn is_present(&self) -> bool {
        !matches!(self, Self::NotFound)
    }
}

/// The patch name of TSLRCM (the Sith Lords Restored Content Mod).
pub const TSLRCM: &str = "tslrcm";
/// The patch name of K2CP (the KotOR II Community Patch).
pub const K2CP: &str = "k2cp";

/// One community patch in the game folder (KotOR II's TSLRCM and K2CP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PatchState {
    /// A known release.
    Found {
        /// Release version.
        version: String,
    },
    /// Most of a release's markers are there but their hashes differ.
    FoundUnknownVersion,
    /// No sign of the patch.
    NotFound,
}

impl PatchState {
    /// Whether any of the patch's files are in the game folder.
    #[must_use]
    pub fn is_present(&self) -> bool {
        !matches!(self, Self::NotFound)
    }

    /// The version, when it is a known release.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Found { version } => Some(version),
            _ => None,
        }
    }
}

/// A named patch and what was found of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchStatus {
    /// Patch name (`tslrcm`, `k2cp`).
    pub name: String,
    /// Its state.
    #[serde(flatten)]
    pub state: PatchState,
}

/// What the install is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Identity {
    /// Edition name, if a manifest entry matched.
    pub edition: Option<String>,
    /// That entry's language code.
    pub edition_language: Option<String>,
    /// The language id in `dialog.tlk`'s header.
    pub language_id: Option<u32>,
    /// K1CP state.
    pub k1cp: K1cpState,
    /// Community patches of the game that the manifest lists (KotOR II: TSLRCM
    /// and K2CP), in manifest order; empty when it lists none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<PatchStatus>,
    /// A file TSLRCM replaces is the unpatched game's again: a store repair or
    /// update undid part of the patch.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub patch_undone: bool,
}

impl Identity {
    /// The state of the patch called `name`, if the manifest lists it.
    #[must_use]
    pub fn patch(&self, name: &str) -> Option<&PatchState> {
        self.patches
            .iter()
            .find(|p| p.name == name)
            .map(|p| &p.state)
    }

    /// TSLRCM is in the folder, in any version: the install is `k2-patched`
    /// content, with or without K2CP (ADR-0064 amendment 8; K2CP fixes TSLRCM's
    /// game and may come through the mod manager instead).
    #[must_use]
    pub fn is_k2_patched(&self) -> bool {
        self.patch(TSLRCM).is_some_and(PatchState::is_present) && !self.patch_undone
    }

    /// Why the KotOR II install is neither `k2-vanilla` nor `k2-patched`
    /// content: K2CP without TSLRCM, which it needs, or a TSLRCM that a store
    /// repair partly undid. `None` for an unpatched install, for TSLRCM with or
    /// without K2CP in any version, and when the manifest lists no patches.
    #[must_use]
    pub fn k2_patch_problem(&self) -> Option<String> {
        let tslrcm = self.patch(TSLRCM)?;
        if self.patch_undone {
            return Some(
                "TSLRCM is in this KotOR II folder, but the game's own files are back over part of it. Steam or GOG does that when it repairs or updates the game. Run the TSLRCM installer again"
                    .to_owned(),
            );
        }
        let k2cp = self.patch(K2CP)?;
        (k2cp.is_present() && !tslrcm.is_present()).then(|| {
            "this KotOR II folder has K2CP but not TSLRCM, which K2CP needs. Install TSLRCM on a clean copy of the game, then K2CP".to_owned()
        })
    }
}

/// Identifies the KotOR I install at `root` against `manifest`.
#[must_use]
pub fn identify(root: &Path, manifest: &IdentityManifest) -> Identity {
    identify_game(GameId::K1, root, manifest)
}

/// Identifies the install of `game` at `root`: only the manifest entries of
/// that game are matched. K1CP is KotOR I's; a KotOR II install has no K1CP
/// state unless the manifest lists a KotOR II entry.
#[must_use]
pub fn identify_game(game: GameId, root: &Path, manifest: &IdentityManifest) -> Identity {
    let mut hashes = Hashes::new(root);
    let edition = manifest
        .editions
        .iter()
        .filter(|e| e.game == game)
        .find(|e| !e.files.is_empty() && hashes.all_match(&e.files));
    let k1cp_entries: Vec<K1cpEntry> = manifest
        .k1cp
        .iter()
        .filter(|e| e.game == game)
        .cloned()
        .collect();
    let k1cp = identify_k1cp(&mut hashes, &k1cp_entries);
    let patches = identify_patches(&mut hashes, game, &manifest.patches);
    let patch_undone = patches
        .iter()
        .any(|p| p.name == TSLRCM && p.state.is_present())
        && manifest
            .editions
            .iter()
            .filter(|e| e.game == game)
            .flat_map(|e| &e.stock)
            .any(|f| hashes.all_match(std::slice::from_ref(f)));
    Identity {
        edition: edition.map(|e| e.name.clone()),
        edition_language: edition.and_then(|e| e.language.clone()),
        language_id: language_id(root),
        k1cp,
        patches,
        patch_undone,
    }
}

enum Matched {
    /// The index of the best set that matched completely.
    Entry(usize),
    /// At least half of some set's files are there.
    Partial,
    None,
}

/// Of the sets that match completely, the one with the most files wins (a
/// hotfix entry extends its release); a tie goes to the later set.
fn match_sets(hashes: &mut Hashes<'_>, sets: &[&[FileHash]]) -> Matched {
    let mut best: Option<usize> = None;
    for (i, files) in sets.iter().enumerate().filter(|(_, f)| !f.is_empty()) {
        if hashes.all_match(files) && best.is_none_or(|b| files.len() >= sets[b].len()) {
            best = Some(i);
        }
    }
    if let Some(i) = best {
        return Matched::Entry(i);
    }
    let partial = sets.iter().filter(|f| !f.is_empty()).any(|files| {
        let present = files.iter().filter(|f| hashes.exists(&f.path)).count();
        present * 2 >= files.len()
    });
    if partial {
        Matched::Partial
    } else {
        Matched::None
    }
}

fn identify_k1cp(hashes: &mut Hashes<'_>, entries: &[K1cpEntry]) -> K1cpState {
    let sets: Vec<&[FileHash]> = entries.iter().map(|e| e.files.as_slice()).collect();
    match match_sets(hashes, &sets) {
        Matched::Entry(i) => K1cpState::Found {
            version: entries[i].version.clone(),
            hotfix: entries[i].hotfix.clone(),
        },
        Matched::Partial => K1cpState::FoundUnknownVersion,
        Matched::None => K1cpState::NotFound,
    }
}

/// The state of every patch the manifest lists for `game`, in the order the
/// names first appear.
fn identify_patches(
    hashes: &mut Hashes<'_>,
    game: GameId,
    entries: &[PatchEntry],
) -> Vec<PatchStatus> {
    let mut names: Vec<&str> = Vec::new();
    for e in entries.iter().filter(|e| e.game == game) {
        if !names.contains(&e.name.as_str()) {
            names.push(&e.name);
        }
    }
    names
        .into_iter()
        .map(|name| {
            let mine: Vec<&PatchEntry> = entries
                .iter()
                .filter(|e| e.game == game && e.name == name)
                .collect();
            let sets: Vec<&[FileHash]> = mine.iter().map(|e| e.files.as_slice()).collect();
            let state = match match_sets(hashes, &sets) {
                Matched::Entry(i) => PatchState::Found {
                    version: mine[i].version.clone(),
                },
                Matched::Partial => PatchState::FoundUnknownVersion,
                Matched::None => PatchState::NotFound,
            };
            PatchStatus {
                name: name.to_owned(),
                state,
            }
        })
        .collect()
}

/// The language id from `dialog.tlk` (u32 LE at offset 8), after checking the
/// `TLK V3.0` magic.
#[must_use]
pub fn language_id(root: &Path) -> Option<u32> {
    let path = path_ci(root, "dialog.tlk")?;
    let mut head = [0u8; 12];
    fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    if &head[..8] != b"TLK V3.0" {
        return None;
    }
    Some(u32::from_le_bytes([head[8], head[9], head[10], head[11]]))
}

/// Hashes files once each.
struct Hashes<'a> {
    root: &'a Path,
    cache: BTreeMap<String, Option<String>>,
}

impl<'a> Hashes<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            cache: BTreeMap::new(),
        }
    }

    fn get(&mut self, rel: &str) -> Option<&String> {
        let root = self.root;
        self.cache
            .entry(rel.to_lowercase())
            .or_insert_with(|| {
                path_ci(root, rel)
                    .filter(|p| p.is_file())
                    .and_then(|p| sha256_file(&p))
            })
            .as_ref()
    }

    fn exists(&mut self, rel: &str) -> bool {
        self.get(rel).is_some()
    }

    fn all_match(&mut self, files: &[FileHash]) -> bool {
        files.iter().all(|f| {
            self.get(&f.path)
                .is_some_and(|h| h.eq_ignore_ascii_case(&f.sha256))
        })
    }
}

/// Hashes the listed files under `root` for the manifest generator command.
/// Paths are lowercased and use `/`; missing or unreadable files are skipped.
#[must_use]
pub fn make_identity_entry(root: &Path, files: &[&str]) -> Vec<FileHash> {
    files
        .iter()
        .filter_map(|rel| {
            let path = path_ci(root, rel).filter(|p| p.is_file())?;
            Some(FileHash {
                path: rel.replace('\\', "/").to_lowercase(),
                sha256: sha256_file(&path)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Spec, make_install};

    fn manifest_for(root: &Path) -> IdentityManifest {
        let edition = make_identity_entry(root, &["chitin.key", "swkotor.exe"]);
        let a = make_identity_entry(root, &["override/a.2da", "override/b.2da"]);
        let mut hot = a.clone();
        hot.extend(make_identity_entry(root, &["override/c.2da"]));
        IdentityManifest {
            editions: vec![EditionEntry {
                game: GameId::K1,
                name: "steam".into(),
                language: Some("en".into()),
                files: edition,
                stock: Vec::new(),
            }],
            k1cp: vec![
                K1cpEntry {
                    game: GameId::K1,
                    version: "1.10.0".into(),
                    hotfix: None,
                    files: a,
                },
                K1cpEntry {
                    game: GameId::K1,
                    version: "1.10.0".into(),
                    hotfix: Some("1.10.1".into()),
                    files: hot,
                },
            ],
            k1cp_archives: Vec::new(),
            patches: Vec::new(),
        }
    }

    fn add_k1cp_files(root: &Path, body: &str) {
        fs::create_dir_all(root.join("Override")).unwrap();
        for n in ["a.2da", "b.2da", "c.2da"] {
            fs::write(root.join("Override").join(n), format!("{n}{body}")).unwrap();
        }
    }

    #[test]
    fn a_patched_executable_only_leaves_the_edition_unknown() {
        // the identity never rejects an install; a changed
        // `swkotor.exe` (widescreen, 4 GB patch) just stops matching the
        // edition entry, while the language and K1CP checks are unaffected.
        let dir = tempfile::tempdir().unwrap();
        make_install(
            dir.path(),
            &Spec {
                language_id: 3,
                ..Spec::default()
            },
        );
        add_k1cp_files(dir.path(), "");
        let m = manifest_for(dir.path());
        fs::write(dir.path().join("swkotor.exe"), b"patched").unwrap();
        let id = identify(dir.path(), &m);
        assert_eq!(id.edition, None);
        assert_eq!(id.language_id, Some(3));
        assert!(id.k1cp.is_present());
        assert!(crate::check::check_install(dir.path()).is_ok());
    }

    #[test]
    fn edition_language_and_k1cp_found_with_hotfix() {
        let dir = tempfile::tempdir().unwrap();
        make_install(
            dir.path(),
            &Spec {
                language_id: 3,
                ..Spec::default()
            },
        );
        add_k1cp_files(dir.path(), "");
        let m = manifest_for(dir.path());
        let id = identify(dir.path(), &m);
        assert_eq!(id.edition.as_deref(), Some("steam"));
        assert_eq!(id.edition_language.as_deref(), Some("en"));
        assert_eq!(id.language_id, Some(3));
        assert_eq!(
            id.k1cp,
            K1cpState::Found {
                version: "1.10.0".into(),
                hotfix: Some("1.10.1".into())
            }
        );
    }

    #[test]
    fn release_without_the_hotfix_file_is_the_plain_release() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        add_k1cp_files(dir.path(), "");
        let m = manifest_for(dir.path());
        fs::remove_file(dir.path().join("Override").join("c.2da")).unwrap();
        assert_eq!(
            identify(dir.path(), &m).k1cp,
            K1cpState::Found {
                version: "1.10.0".into(),
                hotfix: None
            }
        );
    }

    #[test]
    fn changed_hashes_are_an_unknown_version_and_absence_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        add_k1cp_files(dir.path(), "");
        let m = manifest_for(dir.path());
        add_k1cp_files(dir.path(), "-changed");
        assert_eq!(
            identify(dir.path(), &m).k1cp,
            K1cpState::FoundUnknownVersion
        );
        fs::remove_dir_all(dir.path().join("Override")).unwrap();
        assert_eq!(identify(dir.path(), &m).k1cp, K1cpState::NotFound);
    }

    #[test]
    fn unknown_edition_and_bad_tlk_magic() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        let id = identify(dir.path(), &IdentityManifest::default());
        assert_eq!(id.edition, None);
        assert_eq!(id.k1cp, K1cpState::NotFound);
        assert_eq!(id.language_id, Some(0));
        fs::write(dir.path().join("dialog.tlk"), b"TLK V4.0\0\0\0\0\0\0\0\0").unwrap();
        assert_eq!(language_id(dir.path()), None);
        fs::write(dir.path().join("dialog.tlk"), b"TLK").unwrap();
        assert_eq!(language_id(dir.path()), None);
    }

    #[test]
    fn manifest_round_trips_and_identifies_archives() {
        let text = r#"
[[edition]]
name = "gog"
language = "en"
files = [{ path = "chitin.key", sha256 = "AB" }]

[[k1cp]]
version = "1.10.0"
files = [{ path = "override/a.2da", sha256 = "cd" }]

[[k1cp_archive]]
version = "1.10.0"
hotfix = "1.10.1"
changes_ini_sha256 = "EF01"
"#;
        let m = IdentityManifest::parse(text).unwrap();
        assert_eq!(m.editions[0].name, "gog");
        assert_eq!(
            m.identify_archive("ef01").unwrap().hotfix.as_deref(),
            Some("1.10.1")
        );
        assert!(m.identify_archive("nope").is_none());
        let again = IdentityManifest::parse(&toml::to_string(&m).unwrap()).unwrap();
        assert_eq!(again, m);
        assert!(IdentityManifest::parse("[[edition]]\nname = 3").is_err());
    }

    #[test]
    fn make_identity_entry_lowercases_and_skips_missing() {
        let dir = tempfile::tempdir().unwrap();
        make_install(dir.path(), &Spec::default());
        let v = make_identity_entry(dir.path(), &["Chitin.KEY", "Data\\Nope.bif"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].path, "chitin.key");
        assert_eq!(v[0].sha256.len(), 64);
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;
    use crate::testutil::{Spec, make_install, make_k2_install};

    #[test]
    fn a_manifest_without_game_keys_parses_as_k1() {
        let m = IdentityManifest::parse(
            "[[edition]]\nname = \"steam\"\n[[edition.files]]\npath = \"chitin.key\"\nsha256 = \"00\"\n[[k1cp]]\nversion = \"1.0\"\n",
        )
        .unwrap();
        assert_eq!(m.editions[0].game, GameId::K1);
        assert_eq!(m.k1cp[0].game, GameId::K1);
        // K1 entries are written without a game key, so the file is unchanged.
        let text = toml::to_string(&m).unwrap();
        assert!(!text.contains("game"));
    }

    #[test]
    fn the_shipped_manifest_parses_with_one_steam_edition_per_game() {
        let m = IdentityManifest::parse(include_str!("../../../config/install-identities.toml"))
            .unwrap();
        for game in [GameId::K1, GameId::K2] {
            assert!(
                m.editions
                    .iter()
                    .any(|e| e.game == game && e.name == "steam"),
                "no Steam edition for {game:?}"
            );
        }
        // KotOR II's Steam markers (ADR-0064 am. 1): no `<appid>_install.vdf`.
        let k2 = m.editions.iter().find(|e| e.game == GameId::K2).unwrap();
        let paths: Vec<&str> = k2.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&"swkotor2.exe") && paths.contains(&"steam_api.dll"));
        assert!(m.k1cp.iter().all(|e| e.game == GameId::K1));
    }

    #[test]
    fn identification_matches_only_entries_of_the_requested_game() {
        let k1 = tempfile::tempdir().unwrap();
        make_install(k1.path(), &Spec::default());
        let k2 = tempfile::tempdir().unwrap();
        make_k2_install(k2.path(), &Spec::default());
        let mut m = IdentityManifest {
            editions: vec![EditionEntry {
                game: GameId::K1,
                name: "steam".into(),
                language: Some("en".into()),
                files: make_identity_entry(k1.path(), &["chitin.key", "swkotor.exe"]),
                stock: Vec::new(),
            }],
            ..IdentityManifest::default()
        };
        // The same files under a KotOR II entry (the name differs).
        m.editions.push(EditionEntry {
            game: GameId::K2,
            name: "k2-test".into(),
            language: None,
            files: make_identity_entry(k2.path(), &["chitin.key", "swkotor2.exe"]),
            stock: Vec::new(),
        });
        assert_eq!(identify(k1.path(), &m).edition.as_deref(), Some("steam"));
        assert_eq!(
            identify_game(GameId::K2, k2.path(), &m).edition.as_deref(),
            Some("k2-test")
        );
        // A KotOR II entry never identifies a game asked about as KotOR I.
        assert_eq!(identify(k2.path(), &m).edition, None);
        assert_eq!(identify_game(GameId::K2, k1.path(), &m).edition, None);
        let text = toml::to_string(&m).unwrap();
        assert!(text.contains("game = \"k2\""));
        assert_eq!(IdentityManifest::parse(&text).unwrap(), m);
        // No K1CP state for KotOR II.
        assert_eq!(
            identify_game(GameId::K2, k2.path(), &m).k1cp,
            K1cpState::NotFound
        );
    }
}

#[cfg(test)]
mod patch_tests {
    use super::*;
    use crate::testutil::{Spec, make_k2_install};

    fn write(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    /// Synthetic markers: two "TSLRCM" modules and two "K2CP" models, in two
    /// versions of K2CP (the second changes one file).
    fn add_patch_files(root: &Path, tslrcm: bool, k2cp: &str) {
        if tslrcm {
            write(root, "modules/a.mod", "tslrcm-a");
            write(root, "modules/b.mod", "tslrcm-b");
        }
        if !k2cp.is_empty() {
            write(root, "Override/m1.mdl", &format!("k2cp-m1{k2cp}"));
            write(root, "Override/m2.mdl", "k2cp-m2");
        }
    }

    fn manifest(root: &Path) -> IdentityManifest {
        let entry = |name: &str, version: &str, files: Vec<FileHash>| PatchEntry {
            game: GameId::K2,
            name: name.into(),
            version: version.into(),
            files,
        };
        let scratch = tempfile::tempdir().unwrap();
        add_patch_files(scratch.path(), true, "");
        add_patch_files(scratch.path(), false, "-v2");
        let _ = root;
        IdentityManifest {
            patches: vec![
                entry(
                    TSLRCM,
                    "1.8.6",
                    make_identity_entry(scratch.path(), &["modules/a.mod", "modules/b.mod"]),
                ),
                entry(
                    K2CP,
                    "1.6.3",
                    make_identity_entry(scratch.path(), &["override/m1.mdl", "override/m2.mdl"]),
                ),
                // A K1 entry of the same name is never matched for KotOR II.
                PatchEntry {
                    game: GameId::K1,
                    ..entry(K2CP, "9.9", Vec::new())
                },
            ],
            ..IdentityManifest::default()
        }
    }

    fn state(id: &Identity, name: &str) -> PatchState {
        id.patch(name).cloned().unwrap()
    }

    #[test]
    fn both_patches_found_by_version_make_a_patched_install() {
        let dir = tempfile::tempdir().unwrap();
        make_k2_install(dir.path(), &Spec::default());
        let m = manifest(dir.path());
        add_patch_files(dir.path(), true, "-v2");
        let id = identify_game(GameId::K2, dir.path(), &m);
        assert_eq!(
            state(&id, TSLRCM),
            PatchState::Found {
                version: "1.8.6".into()
            }
        );
        assert_eq!(
            state(&id, K2CP),
            PatchState::Found {
                version: "1.6.3".into()
            }
        );
        assert!(id.is_k2_patched());
        assert_eq!(id.k2_patch_problem(), None);
        // Names come in manifest order, and KotOR I's entry is not listed.
        let names: Vec<&str> = id.patches.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, [TSLRCM, K2CP]);
        // The same folder asked about as KotOR I has no patches at all.
        assert!(identify(dir.path(), &m).patches.len() == 1);
    }

    #[test]
    fn tslrcm_alone_is_patched_and_k2cp_alone_is_a_problem() {
        let mut m = manifest(Path::new("."));
        // TSLRCM alone.
        let a = tempfile::tempdir().unwrap();
        make_k2_install(a.path(), &Spec::default());
        add_patch_files(a.path(), true, "");
        let id = identify_game(GameId::K2, a.path(), &m);
        assert_eq!(state(&id, K2CP), PatchState::NotFound);
        assert!(id.is_k2_patched());
        assert_eq!(id.k2_patch_problem(), None);
        // K2CP alone.
        let b = tempfile::tempdir().unwrap();
        make_k2_install(b.path(), &Spec::default());
        add_patch_files(b.path(), false, "-v2");
        let id = identify_game(GameId::K2, b.path(), &m);
        assert_eq!(state(&id, TSLRCM), PatchState::NotFound);
        assert!(!id.is_k2_patched());
        assert!(id.k2_patch_problem().unwrap().contains("not TSLRCM"));
        // A changed marker is an unknown version, of either patch, and plays.
        let c = tempfile::tempdir().unwrap();
        make_k2_install(c.path(), &Spec::default());
        add_patch_files(c.path(), true, "-v2");
        write(c.path(), "Override/m1.mdl", "other mod");
        write(c.path(), "modules/a.mod", "a newer release");
        let id = identify_game(GameId::K2, c.path(), &m);
        assert_eq!(state(&id, K2CP), PatchState::FoundUnknownVersion);
        assert_eq!(state(&id, TSLRCM), PatchState::FoundUnknownVersion);
        assert!(id.is_k2_patched());
        // The game's own talk table back under TSLRCM: the store undid it.
        let stock = make_identity_entry(a.path(), &["dialog.tlk"]);
        assert_eq!(stock.len(), 1);
        m.editions.push(EditionEntry {
            game: GameId::K2,
            name: "steam".into(),
            language: None,
            files: Vec::new(),
            stock,
        });
        let id = identify_game(GameId::K2, a.path(), &m);
        assert!(id.patch_undone && !id.is_k2_patched());
        assert!(id.k2_patch_problem().unwrap().contains("installer again"));
        write(a.path(), "dialog.tlk", "TLK V3.0 patched");
        let id = identify_game(GameId::K2, a.path(), &m);
        assert!(!id.patch_undone && id.is_k2_patched());
    }

    #[test]
    fn an_unpatched_install_and_a_manifest_without_patches_have_no_problem() {
        let dir = tempfile::tempdir().unwrap();
        make_k2_install(dir.path(), &Spec::default());
        let m = manifest(dir.path());
        let id = identify_game(GameId::K2, dir.path(), &m);
        assert_eq!(state(&id, TSLRCM), PatchState::NotFound);
        assert_eq!(state(&id, K2CP), PatchState::NotFound);
        assert_eq!(id.k2_patch_problem(), None);
        assert!(!id.is_k2_patched());
        add_patch_files(dir.path(), true, "-v2");
        let none = identify_game(GameId::K2, dir.path(), &IdentityManifest::default());
        assert!(none.patches.is_empty());
        assert_eq!(none.k2_patch_problem(), None);
    }

    #[test]
    fn patch_entries_parse_default_to_k1_and_round_trip() {
        let text = "[[patch]]\ngame = \"k2\"\nname = \"tslrcm\"\nversion = \"1.8.6\"\n[[patch.files]]\npath = \"modules/a.mod\"\nsha256 = \"00\"\n[[patch]]\nname = \"x\"\nversion = \"1\"\n";
        let m = IdentityManifest::parse(text).unwrap();
        assert_eq!(m.patches[0].game, GameId::K2);
        assert_eq!(m.patches[0].files.len(), 1);
        assert_eq!(m.patches[1].game, GameId::K1);
        assert_eq!(
            IdentityManifest::parse(&toml::to_string(&m).unwrap()).unwrap(),
            m
        );
        // Old files without `[[patch]]` still parse.
        assert!(
            IdentityManifest::parse("[[k1cp]]\nversion = \"1\"\n")
                .unwrap()
                .patches
                .is_empty()
        );
    }

    #[test]
    fn the_shipped_manifest_lists_tslrcm_and_k2cp_for_kotor_ii() {
        let m = IdentityManifest::parse(include_str!("../../../config/install-identities.toml"))
            .unwrap();
        for (name, version) in [(TSLRCM, "1.8.6"), (K2CP, "1.6.3")] {
            let e = m
                .patches
                .iter()
                .find(|e| e.name == name && e.version == version)
                .unwrap_or_else(|| panic!("no {name} {version}"));
            assert_eq!(e.game, GameId::K2);
            assert!(e.files.len() >= 4, "{name} has too few markers");
            for f in &e.files {
                assert_eq!(f.sha256.len(), 64);
                assert_eq!(f.path, f.path.to_lowercase());
            }
        }
        // A patch's markers are its own: no file is listed under both.
        let tsl: Vec<&str> = m
            .patches
            .iter()
            .filter(|e| e.name == TSLRCM)
            .flat_map(|e| e.files.iter().map(|f| f.path.as_str()))
            .collect();
        assert!(
            m.patches
                .iter()
                .filter(|e| e.name == K2CP)
                .flat_map(|e| e.files.iter())
                .all(|f| !tsl.contains(&f.path.as_str()))
        );
    }
}
