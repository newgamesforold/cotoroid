// SPDX-License-Identifier: GPL-3.0-or-later
//! The community patches, as the player brings them (ADR-0064 amendment 9):
//! which page each is released on (opened in the player's browser, never read
//! by Cotoroid), which file names are a patch's own release, what a mod list
//! has of it, and putting the archives the player downloaded into the list.
//!
//! Nothing here goes online. The player downloads a patch from its page
//! themselves; this module only recognises the files they point Cotoroid at.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use cotoroid_mods::list::ModEntry;
use cotoroid_resources::GameId;
use serde::{Deserialize, Serialize};

use crate::error::SetupError;

/// A community patch Cotoroid recommends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CommunityPatch {
    /// The KotOR I Community Patch.
    K1cp,
    /// The Sith Lords Restored Content Mod (KotOR II).
    Tslrcm,
    /// The KotOR II Community Patch.
    K2cp,
}

impl CommunityPatch {
    /// The patches of `game`, in the order they go on.
    #[must_use]
    pub const fn of(game: GameId) -> &'static [Self] {
        match game {
            GameId::K1 => &[Self::K1cp],
            GameId::K2 => &[Self::Tslrcm, Self::K2cp],
        }
    }

    /// The patch called `id` (`k1cp`, `tslrcm`, `k2cp`).
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        [Self::K1cp, Self::Tslrcm, Self::K2cp]
            .into_iter()
            .find(|p| p.id() == id)
    }

    /// Its id, as in the identity manifest.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::K1cp => "k1cp",
            Self::Tslrcm => "tslrcm",
            Self::K2cp => "k2cp",
        }
    }

    /// Its short name.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::K1cp => "K1CP",
            Self::Tslrcm => "TSLRCM",
            Self::K2cp => "K2CP",
        }
    }

    /// The game it patches.
    #[must_use]
    pub const fn game(self) -> GameId {
        match self {
            Self::K1cp => GameId::K1,
            Self::Tslrcm | Self::K2cp => GameId::K2,
        }
    }

    /// The official release page.
    #[must_use]
    pub const fn page_url(self) -> &'static str {
        match self {
            Self::K1cp => "https://deadlystream.com/files/file/1258-kotor-1-community-patch/",
            Self::Tslrcm => "https://deadlystream.com/files/file/578-tsl-restored-content-mod/",
            Self::K2cp => "https://deadlystream.com/files/file/1280-kotor-2-community-patch/",
        }
    }

    /// A program the player runs on their game folder (TSLRCM); the others are
    /// archives the mod manager applies.
    #[must_use]
    pub const fn is_installer(self) -> bool {
        matches!(self, Self::Tslrcm)
    }

    /// Whether `name` is a file name of this patch's own release, as published
    /// or with a number in front (`004 K1_Community_Patch_v1.10.0.zip`). The
    /// version must follow the name, so a mod *for* K1CP is not taken for it;
    /// an unpacked folder may also carry the bare name (`K1CP`).
    #[must_use]
    pub fn names_release(self, name: &str) -> bool {
        let stems: &[&str] = match self {
            Self::K1cp => &["k1cp", "k1communitypatch"],
            Self::Tslrcm => &["tslrcm"],
            Self::K2cp => &["k2cp", "k2communitypatch", "tslcommunitypatch"],
        };
        let plain: String = name
            .trim_start_matches(|c: char| c.is_ascii_digit() || " ._-".contains(c))
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        stems.iter().any(|s| {
            plain.strip_prefix(s).is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix('v')
                        .unwrap_or(rest)
                        .starts_with(|c: char| c.is_ascii_digit())
            })
        })
    }
}

/// Whether a file of a release is a hotfix over the main one.
#[must_use]
pub fn is_hotfix(name: &str) -> bool {
    name.to_ascii_lowercase().contains("hotfix")
}

/// `1.10.1` as `[1, 10, 1]`, without trailing zeros; `None` when a part is not
/// a number.
fn version_key(v: &str) -> Option<Vec<u32>> {
    let mut key = v
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    while key.last() == Some(&0) {
        key.pop();
    }
    Some(key)
}

/// Whether version `a` is newer than `b`. Versions that are not numbers are
/// never called newer.
#[must_use]
pub fn is_newer(a: &str, b: &str) -> bool {
    matches!((version_key(a), version_key(b)), (Some(a), Some(b)) if a > b)
}

/// The version in a file name (`K2CP_v1.6.3.zip` is `1.6.3`): the first run of
/// digits and dots with a dot in it.
#[must_use]
pub fn version_in_name(name: &str) -> Option<String> {
    name.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|p| p.trim_matches('.'))
        .find(|p| p.contains('.') && version_key(p).is_some())
        .map(str::to_owned)
}

/// The patch as a mod list has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct InModList {
    /// One of its archives is enabled.
    pub enabled: bool,
    /// The newest version among the enabled ones.
    pub version: Option<String>,
}

/// Looks for `patch` among the mods of a list, by file name.
#[must_use]
pub fn in_mod_list(patch: CommunityPatch, mods: &[ModEntry]) -> InModList {
    let mut out = InModList::default();
    for m in mods
        .iter()
        .filter(|m| m.enabled && !m.missing && patch.names_release(&m.name))
    {
        // A hotfix alone is not the patch.
        out.enabled |= !is_hotfix(&m.name);
        if let Some(v) = version_in_name(&m.name)
            && out.version.as_deref().is_none_or(|old| is_newer(&v, old))
        {
            out.version = Some(v);
        }
    }
    if !out.enabled {
        out.version = None;
    }
    out
}

/// What Cotoroid remembers about the patches between runs: the notices the
/// player turned off. (Older files also hold the versions last seen on the
/// release pages and the time of the look; they are ignored.)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchMemo {
    /// Notices turned off, by key.
    #[serde(default)]
    pub dismissed: BTreeSet<String>,
}

impl PatchMemo {
    /// Reads it. Missing or damaged: nothing is remembered, which costs at most
    /// one more look and a notice shown again.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes it by temp file and rename.
    ///
    /// # Errors
    ///
    /// [`SetupError::Release`] when it cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), SetupError> {
        let tmp = path.with_extension("tmp");
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&tmp, serde_json::to_string_pretty(self)?))
            .and_then(|()| fs::rename(&tmp, path))
            .map_err(|e| SetupError::Release(format!("{}: {e}", path.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const K1: CommunityPatch = CommunityPatch::K1cp;
    const K2: CommunityPatch = CommunityPatch::K2cp;

    #[test]
    fn names_and_versions() {
        for (patch, name, yes) in [
            (K1, "K1_Community_Patch_v1.10.0.zip", true),
            (K1, "004 K1_Community_Patch_v1.10.0.zip", true),
            (K1, "005 K1CP_v1.10.1_Starmap_Hotfix.zip", true),
            (
                K1,
                "133 KOTOR 1 Community Patch - Compatibility Patch-1282-4-1.rar",
                false,
            ),
            (K1, "K1CP Compatible Robes 1.2.zip", false),
            (K1, "001 K1CP", true),
            (K1, "K1CP Starmap Hotfix", false),
            (K2, "K2CP_v1.6.3.zip", true),
            (K2, "K2CP_v1.6.3 (1).zip", true),
            (K1, "K2CP_v1.6.3.zip", false),
            (CommunityPatch::Tslrcm, "tslrcm2022.exe", true),
        ] {
            assert_eq!(patch.names_release(name), yes, "{name}");
        }
        assert_eq!(
            version_in_name("004 K1_v1.10.0.zip").as_deref(),
            Some("1.10.0")
        );
        assert_eq!(version_in_name("tslrcm2022.exe"), None);
        assert!(is_newer("1.10.1", "1.9.9") && is_newer("1.10.1", "1.10"));
        assert!(!is_newer("1.10", "1.10.0") && !is_newer("new", "1.0"));
    }

    #[test]
    fn the_memo_survives_its_file_and_a_damaged_one_is_empty() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("sub/patches.json");
        assert_eq!(PatchMemo::load(&path), PatchMemo::default());
        let mut memo = PatchMemo::default();
        memo.dismissed.insert("get:k2cp".into());
        memo.save(&path).unwrap();
        assert_eq!(PatchMemo::load(&path), memo);
        // A file written when Cotoroid still looked at the release pages.
        fs::write(
            &path,
            r#"{"checked": 7, "latest": {"k2cp": "1.7.0"}, "dismissed": ["get:k2cp"]}"#,
        )
        .unwrap();
        assert_eq!(PatchMemo::load(&path), memo);
        fs::write(&path, "{").unwrap();
        assert_eq!(PatchMemo::load(&path), PatchMemo::default());
    }

    proptest! {
        #[test]
        fn names_never_panic(text in ".{0,400}") {
            for patch in [K1, K2, CommunityPatch::Tslrcm] {
                let _ = patch.names_release(&text);
            }
            let _ = version_in_name(&text);
            let _ = is_newer(&text, "1.0");
        }
    }
}
