// SPDX-License-Identifier: GPL-3.0-or-later
//! What the setup answers, with types. It answers in the words that `frontends/godot` reads; whatever is missing there is
//! nothing here.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Read an answer. One that cannot be read is an error in this program, and as good as none.
pub fn read<T: DeserializeOwned + Default>(answer: Value) -> T {
    serde_json::from_value(answer).unwrap_or_else(|error| {
        log::error!("an answer of the setup cannot be read: {error}");
        T::default()
    })
}

/// What Cotoroid needs, and where its files go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Requirements {
    pub os: String,
    pub supported_os: bool,
    pub bits64: bool,
    pub data_root: Option<String>,
    pub saves_dir: Option<String>,
    pub identities_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Check {
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Patched {
    pub state: String,
    pub version: Option<String>,
    pub hotfix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Identity {
    pub edition: Option<String>,
    pub language: Option<String>,
    pub k1cp: Patched,
}

/// A folder with a game in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub path: String,
    pub found_by_text: String,
    pub check: Check,
    pub identity: Option<Identity>,
    /// Of the second game: its patches in words, and why it cannot be used with them.
    pub patches: Option<String>,
    pub patch_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Scan {
    pub candidates: Vec<Candidate>,
    /// The best of them, or less than 0.
    pub suggested: i64,
}

impl Scan {
    #[must_use]
    pub fn suggested(&self) -> Option<usize> {
        let at = usize::try_from(self.suggested).ok()?;
        (at < self.candidates.len()).then_some(at)
    }

    /// Add a folder that was picked by hand, and suggest it.
    pub fn add(&mut self, candidate: Candidate) {
        let same = |path: &str| {
            if cfg!(windows) {
                path.to_lowercase()
            } else {
                path.to_owned()
            }
        };
        let known = |known: &Candidate| same(&known.path) == same(&candidate.path);
        let at = self.candidates.iter().position(known).unwrap_or_else(|| {
            self.candidates.push(candidate);
            self.candidates.len() - 1
        });
        self.suggested = i64::try_from(at).unwrap_or(-1);
    }
}

/// The game that was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Installed {
    pub chosen: bool,
    pub root: String,
    pub found_by_text: String,
    pub edition: Option<String>,
    pub profile: String,
}

/// A patch of the community, as the first setup lists it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Patch {
    pub patch: String,
    pub title: String,
    pub url: String,
    pub state: String,
    pub version: Option<String>,
    pub by_cotoroid: bool,
    /// Cotoroid applies it from its download here, and can do so now.
    pub by_download: bool,
    pub add: bool,
    pub why: String,
}

impl Patch {
    /// Whether it is there, in whichever version.
    #[must_use]
    pub fn is_in(&self) -> bool {
        ["installed", "unknown_version"].contains(&self.state.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct PatchedGame {
    pub game: String,
    pub title: String,
    pub root: String,
    /// The folder as an installer of a patch wants it.
    pub installer_root: String,
    pub wine: bool,
    pub problem: Option<String>,
    pub patches: Vec<Patch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Patches {
    pub games: Vec<PatchedGame>,
    pub missing: usize,
    pub blocked: bool,
}

impl Patches {
    pub fn all(&self) -> impl Iterator<Item = &Patch> {
        self.games.iter().flat_map(|game| &game.patches)
    }
}

/// What the folder for changed files holds.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Override {
    pub present: bool,
    pub used: u64,
    pub ignored_by_game: u64,
    pub unsupported: u64,
    pub in_subfolders: u64,
    pub long_names: u64,
    pub case_duplicates: u64,
    pub total: u64,
}

impl Override {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.present || self.total == 0
    }

    #[must_use]
    pub fn skipped(&self) -> u64 {
        self.unsupported + self.in_subfolders
    }
}

/// A save of the original game.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct OriginalSave {
    pub path: String,
    pub folder_name: String,
    pub name: Option<String>,
    pub area: Option<String>,
    pub module: Option<String>,
    pub time_played_seconds: Option<u64>,
    pub readable: bool,
    pub reason: Option<String>,
    pub import_name: Option<String>,
    pub imported: bool,
}

impl OriginalSave {
    #[must_use]
    pub fn can_be_imported(&self) -> bool {
        self.readable && !self.imported
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct OriginalSaves {
    pub saves: Vec<OriginalSave>,
    pub notes: Vec<String>,
}

/// A save that was not brought over, and why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct NotImported {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct ImportReport {
    pub imported: Vec<Value>,
    pub failed: Vec<NotImported>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Space {
    pub cache_root: String,
    pub free_bytes: Option<u64>,
    pub estimate_bytes: u64,
    pub enough: bool,
    pub known: bool,
}

/// Whether the second game is turned on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct SecondGame {
    pub on: bool,
    pub can_change: bool,
    pub why: Option<String>,
    /// It can be played.
    pub ready: bool,
    pub problem: String,
    /// Where it was, if it is no longer there.
    pub lost: String,
}

/// How far a job is.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub state: String,
    pub step: String,
    pub detail: String,
    /// From 0 to 1, or less than 0 if that cannot be said.
    pub fraction: f64,
    pub message: String,
    pub result: Value,
}

/// What the title should say about the patches of the game.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct PatchStatus {
    pub game: String,
    pub root: String,
    pub installer_root: String,
    pub wine: bool,
    pub patches: Vec<FoundPatch>,
    pub notice: Option<Notice>,
    /// The converted files are no longer those of the game's folder.
    pub rebuild: bool,
    /// There are none at all.
    pub unbuilt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct FoundPatch {
    pub title: String,
    pub version: Option<String>,
    pub in_folder: bool,
    pub in_mod_list: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub key: String,
    pub kind: String,
    pub patch: String,
    pub title: String,
    pub url: String,
    pub add: bool,
    pub label: String,
    pub heading: String,
    pub short: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct FoundGame {
    pub offer: bool,
    pub reason: Option<String>,
}

/// Everything that is known of the installed game.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct GameFiles {
    pub root: String,
    pub found_by_text: String,
    pub edition: Option<String>,
    pub language: Option<String>,
    pub k1cp: InstalledPatch,
    pub profile: String,
    pub cache_root: String,
    pub still_valid: bool,
    #[serde(rename = "override")]
    pub files: Override,
    pub unused: Unused,
    /// The same as a text, to be passed on.
    pub report: String,
}

/// A patch, and where it is from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct InstalledPatch {
    pub state: String,
    pub version: Option<String>,
    pub hotfix: Option<String>,
    pub via: Option<String>,
    pub latest: Option<String>,
}

/// Files that are not used as they are.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Unused {
    pub unsupported: Vec<File>,
    pub in_subfolders: Vec<File>,
    pub long_names: Vec<File>,
    pub case_duplicates: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct File {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct CacheSize {
    pub exists: bool,
    pub bytes: u64,
}
