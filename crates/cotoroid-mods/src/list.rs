// SPDX-License-Identifier: GPL-3.0-or-later

//! The mod list (`mods.toml`): the owner's order, enable flags and options.
//!
//! ```toml
//! version = 1
//!
//! [[mod]]
//! name = "001 Dialogue Fixes.zip"
//! sha256 = "…"
//! size = 123
//! mtime = 1700000000000
//! enabled = true
//! options = ["Corrections only"]
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The only schema version.
pub const LIST_VERSION: u32 = 1;

fn is_false(b: &bool) -> bool {
    !*b
}

/// One mod in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModEntry {
    /// File or folder name in the mods folder.
    pub name: String,
    /// SHA-256 from the last scan.
    pub sha256: String,
    /// Bytes from the last scan.
    pub size: u64,
    /// Modified time (ms since the Unix epoch) from the last scan.
    pub mtime: u64,
    /// Whether the mod contributes.
    pub enabled: bool,
    /// Chosen option ids, in the order the mod offers them.
    #[serde(default)]
    pub options: Vec<String>,
    /// The file or folder is gone from the mods folder.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
    /// Keep the game's strict `.tpc`-before-`.tga` shadowing rule for this mod.
    #[serde(default, skip_serializing_if = "is_false")]
    pub strict_shadowing: bool,
}

/// The mod list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModList {
    /// Schema version (always 1).
    pub version: u32,
    /// The mods folder chosen in Cotoroid (absolute). It wins over the
    /// configuration key `mods_root`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mods_root: Option<PathBuf>,
    /// The mods in application order.
    #[serde(default, rename = "mod")]
    pub mods: Vec<ModEntry>,
}

impl Default for ModList {
    fn default() -> Self {
        Self {
            version: LIST_VERSION,
            mods_root: None,
            mods: Vec::new(),
        }
    }
}

/// Errors of the mod list file.
#[derive(Debug, thiserror::Error)]
pub enum ListError {
    /// I/O.
    #[error("{context}: {source}")]
    Io {
        /// What was being done.
        context: String,
        /// The error.
        #[source]
        source: std::io::Error,
    },
    /// The file is not a valid mod list.
    #[error("{path}: {message}")]
    Parse {
        /// The file.
        path: String,
        /// The parser message.
        message: String,
    },
    /// A newer or unknown schema version.
    #[error("{path}: unsupported mod list version {found} (expected {LIST_VERSION})")]
    Version {
        /// The file.
        path: String,
        /// The version read.
        found: u32,
    },
    /// The list could not be serialised.
    #[error("cannot serialise the mod list: {0}")]
    Serialise(String),
}

/// Puts `tmp` in the place of `path`. Windows can refuse that while someone
/// else has the file open for a moment, such as a virus scanner or the page
/// reading the list: tries again for about a third of a second.
pub(crate) fn replace_file(tmp: &Path, path: &Path) -> std::io::Result<()> {
    for attempt in 1..8_u64 {
        if fs::rename(tmp, path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(10 * attempt));
    }
    fs::rename(tmp, path)
}

impl ModList {
    /// Parses list text.
    ///
    /// # Errors
    ///
    /// Malformed TOML, unknown keys, wrong version.
    pub fn parse(text: &str, path: &str) -> Result<Self, ListError> {
        let list: Self = toml::from_str(text).map_err(|e| ListError::Parse {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        if list.version != LIST_VERSION {
            return Err(ListError::Version {
                path: path.to_owned(),
                found: list.version,
            });
        }
        Ok(list)
    }

    /// Serialises to TOML text.
    ///
    /// # Errors
    ///
    /// Serialisation failure (not expected).
    pub fn to_text(&self) -> Result<String, ListError> {
        toml::to_string_pretty(self).map_err(|e| ListError::Serialise(e.to_string()))
    }

    /// Loads the list; a missing file is an empty list.
    ///
    /// # Errors
    ///
    /// Unreadable or invalid file.
    pub fn load(path: &Path) -> Result<Self, ListError> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text, &path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ListError::Io {
                context: format!("cannot read {}", path.display()),
                source,
            }),
        }
    }

    /// Saves atomically (temp file in the same folder, then rename).
    ///
    /// # Errors
    ///
    /// I/O or serialisation errors.
    pub fn save(&self, path: &Path) -> Result<(), ListError> {
        let io = |context: String| move |source| ListError::Io { context, source };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(io(format!("cannot create {}", parent.display())))?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        fs::write(&tmp, self.to_text()?).map_err(io(format!("cannot write {}", tmp.display())))?;
        replace_file(&tmp, path).map_err(io(format!("cannot replace {}", path.display())))
    }

    /// The entry named exactly `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ModEntry> {
        self.mods.iter().find(|m| m.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> ModEntry {
        ModEntry {
            name: name.to_owned(),
            sha256: "ab".repeat(32),
            size: 5,
            mtime: 1_700_000_000_000,
            enabled: true,
            options: vec!["a b".into(), "c".into()],
            missing: false,
            strict_shadowing: false,
        }
    }

    #[test]
    fn round_trip_through_a_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config/mods.toml");
        let mut list = ModList {
            mods_root: Some(dir.path().join("my mods")),
            ..ModList::default()
        };
        list.mods.push(entry("001 a.zip"));
        let mut second = entry("002 \"quoted\".7z");
        second.enabled = false;
        second.missing = true;
        second.strict_shadowing = true;
        second.options.clear();
        list.mods.push(second);
        list.save(&path).expect("save");
        assert!(!dir.path().join("config/mods.toml.tmp").exists());
        assert_eq!(ModList::load(&path).expect("load"), list);
    }

    #[cfg(windows)]
    #[test]
    fn a_list_that_someone_else_has_open_for_a_moment_is_still_saved() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("mods.toml");
        ModList::default().save(&path).expect("first save");
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .expect("open");
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(held);
        });
        ModList::default().save(&path).expect("second save");
        holder.join().expect("holder");
    }

    #[test]
    fn a_missing_file_is_an_empty_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        let list = ModList::load(&dir.path().join("none.toml")).expect("load");
        assert_eq!(list, ModList::default());
    }

    #[test]
    fn unknown_keys_and_versions_are_rejected() {
        assert!(ModList::parse("version = 1\nextra = 2\n", "x").is_err());
        assert!(matches!(
            ModList::parse("version = 2\n", "x"),
            Err(ListError::Version { found: 2, .. })
        ));
        let bad_entry = "version = 1\n[[mod]]\nname=\"a\"\nsha256=\"\"\nsize=1\nmtime=1\nenabled=true\nbogus=1\n";
        assert!(ModList::parse(bad_entry, "x").is_err());
        assert!(ModList::parse("not toml [", "x").is_err());
    }

    #[test]
    fn defaults_for_optional_fields() {
        let text =
            "version = 1\n[[mod]]\nname=\"a\"\nsha256=\"s\"\nsize=1\nmtime=2\nenabled=false\n";
        let list = ModList::parse(text, "x").expect("parse");
        let m = &list.mods[0];
        assert!(m.options.is_empty() && !m.missing && !m.strict_shadowing && !m.enabled);
    }
}
