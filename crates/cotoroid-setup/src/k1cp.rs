// SPDX-License-Identifier: GPL-3.0-or-later
//! Recognising a K1CP release tree by its `tslpatchdata/changes.ini`, and
//! taking a K1CP or K2CP download into the mod list.
//!
//! Both are TSLPatcher mods; the hash of K1CP's `changes.ini` names its release
//! (`setup make-identities` records it). On Windows the player installs them
//! into the game folder with their own installers (ADR-0061 amendment 8). Those
//! are Windows programs, so on Linux Cotoroid applies the downloads itself
//! (ADR-0061 amendments 11 and 12).

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_mods::ModManager;
use cotoroid_mods::ops::Placement;

use crate::error::SetupError;
use crate::fsutil::{child_ci, sha256_file};
use crate::identify::{IdentityManifest, K1cpArchive};
use crate::releases::{CommunityPatch, is_hotfix, version_in_name};

/// How many folder levels below the tree top `tslpatchdata` may sit.
const MAX_SEARCH_DEPTH: usize = 3;

/// Finds `tslpatchdata/changes.ini` (any case) in `tree` or up to three levels
/// below it. The shallowest hit wins; ties go to the first by sorted name.
#[must_use]
pub fn find_changes_ini(tree: &Path) -> Option<PathBuf> {
    let mut level = vec![tree.to_path_buf()];
    for _ in 0..=MAX_SEARCH_DEPTH {
        let mut next = Vec::new();
        for dir in &level {
            if let Some(ini) = child_ci(dir, "tslpatchdata")
                .filter(|p| p.is_dir())
                .and_then(|p| child_ci(&p, "changes.ini"))
                .filter(|p| p.is_file())
            {
                return Some(ini);
            }
            let Ok(read) = fs::read_dir(dir) else {
                continue;
            };
            let mut subs: Vec<PathBuf> = read
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect();
            subs.sort();
            next.extend(subs);
        }
        level = next;
    }
    None
}

/// The known release whose `changes.ini` hash matches the one in `tree`.
#[must_use]
pub fn identify_k1cp_tree(tree: &Path, manifest: &IdentityManifest) -> Option<K1cpArchive> {
    let sha = sha256_file(&find_changes_ini(tree)?)?;
    manifest.identify_archive(&sha).cloned()
}

/// What [`add_patch_download`] put into the mod list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchAdded {
    /// The added files' names in the mod list, the release before its hotfix.
    pub names: Vec<String>,
    /// The release's version, from its `changes.ini` or its file name.
    pub version: Option<String>,
    /// The version of the hotfix over it.
    pub hotfix: Option<String>,
}

/// Copies the downloads `files` of `patch` (the release, its hotfix, or both, in
/// any order) into the mods folder, puts them first in the mod list, the hotfix
/// after the release, and enables them. An enabled release they replace is
/// turned off and kept. Applies nothing.
///
/// Files are told by the names the patch is published under, before anything is
/// copied; a release must also hold `tslpatchdata/changes.ini`.
///
/// # Errors
///
/// [`SetupError::NotThePatch`] for no file, a file that is not the patch's, or a
/// hotfix with no release under it; [`SetupError::Mods`] from the mod manager.
pub fn add_patch_download(
    mods: &ModManager,
    patch: CommunityPatch,
    files: &[PathBuf],
    manifest: &IdentityManifest,
) -> Result<PatchAdded, SetupError> {
    let title = patch.title();
    let refuse = |text: String| Err(SetupError::NotThePatch(text));
    let file_name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if files.is_empty() {
        return refuse("no file was chosen".to_owned());
    }
    for file in files {
        let name = file_name(file);
        if !patch.names_release(&name) {
            return refuse(format!(
                "{name} does not look like {title}. Choose the archive from {title}'s page, under the name it was downloaded with."
            ));
        }
    }
    let before: Vec<_> = mods.status()?.mods.into_iter().map(|m| m.entry).collect();
    let old: Vec<String> = before
        .iter()
        .filter(|m| m.enabled && !m.missing && patch.names_release(&m.name))
        .map(|m| m.name.clone())
        .collect();
    let (hotfixes, mains): (Vec<&PathBuf>, Vec<&PathBuf>) =
        files.iter().partition(|f| is_hotfix(&file_name(f)));
    let old_main = old.iter().find(|n| !is_hotfix(n)).cloned();
    if mains.len() > 1 {
        return refuse(format!(
            "choose one {title} release, and its hotfix if it has one"
        ));
    }
    if mains.is_empty() && old_main.is_none() {
        return refuse(format!(
            "that is only {title}'s hotfix. Choose the {title} release as well."
        ));
    }
    let mut names = Vec::new();
    for file in mains.iter().chain(&hotfixes) {
        let sha = sha256_file(file);
        let have = before
            .iter()
            .find(|m| !m.missing && sha.as_deref() == Some(m.sha256.as_str()));
        names.push(match have {
            Some(m) => m.name.clone(),
            None => mods.add_archive(file)?,
        });
    }
    let main = if mains.is_empty() {
        old_main.unwrap_or_default()
    } else {
        names[0].clone()
    };
    let tree = mods.mod_tree(&main)?;
    if find_changes_ini(&tree).is_none() {
        return refuse(format!(
            "{main} holds no tslpatchdata/changes.ini, so it is not a {title} release."
        ));
    }
    if !mains.is_empty() {
        mods.move_mod(&main, Placement::First)?;
        mods.enable(&main)?;
    }
    let mut last = main.clone();
    for name in names.iter().filter(|n| **n != main) {
        mods.move_mod(name, Placement::After(&last))?;
        mods.enable(name)?;
        last.clone_from(name);
    }
    for name in old.iter().filter(|n| **n != main && !names.contains(n)) {
        mods.disable(name)?;
    }
    let release = (patch == CommunityPatch::K1cp)
        .then(|| identify_k1cp_tree(&tree, manifest))
        .flatten();
    let hotfix = names
        .iter()
        .filter(|n| is_hotfix(n))
        .find_map(|n| version_in_name(n))
        .or_else(|| release.as_ref().and_then(|r| r.hotfix.clone()));
    Ok(PatchAdded {
        version: release
            .map(|r| r.version)
            .or_else(|| version_in_name(&main)),
        hotfix,
        names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsutil::hex;
    use sha2::{Digest, Sha256};
    use std::io::Write as _;

    const INI: &str = "[settings]\nfake = 1\n";

    fn sha(text: &str) -> String {
        hex(&Sha256::digest(text.as_bytes()))
    }

    fn manifest() -> IdentityManifest {
        IdentityManifest {
            k1cp_archives: vec![K1cpArchive {
                version: "1.10.0".into(),
                hotfix: Some("1.10.1".into()),
                changes_ini_sha256: sha(INI),
            }],
            ..IdentityManifest::default()
        }
    }

    #[test]
    fn finds_changes_ini_at_depth_and_ignores_case() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(find_changes_ini(t.path()), None);
        let deep = t.path().join("a").join("B").join("TSLPatchData");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("Changes.INI"), INI).unwrap();
        assert!(find_changes_ini(t.path()).is_some());
        // Four levels down is too deep.
        let t2 = tempfile::tempdir().unwrap();
        let too_deep = t2.path().join("a/b/c/d/tslpatchdata");
        fs::create_dir_all(&too_deep).unwrap();
        fs::write(too_deep.join("changes.ini"), INI).unwrap();
        assert_eq!(find_changes_ini(t2.path()), None);
    }

    #[test]
    fn identifies_a_tree_by_hash() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("tslpatchdata");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("changes.ini"), INI).unwrap();
        assert_eq!(
            identify_k1cp_tree(t.path(), &manifest()).unwrap().version,
            "1.10.0"
        );
        fs::write(d.join("changes.ini"), "other").unwrap();
        assert_eq!(identify_k1cp_tree(t.path(), &manifest()), None);
    }

    fn zip_with(path: &Path, files: &[(&str, &str)]) -> PathBuf {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        path.to_path_buf()
    }

    fn manager(root: &Path) -> ModManager {
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::create_dir_all(root.join("dl")).unwrap();
        ModManager::new(
            Some(&root.join("mods")),
            &root.join("cache"),
            &root.join("mods.toml"),
        )
    }

    /// The mod list as (name, enabled).
    fn list(mods: &ModManager) -> Vec<(String, bool)> {
        mods.status()
            .unwrap()
            .mods
            .into_iter()
            .map(|m| (m.entry.name, m.entry.enabled))
            .collect()
    }

    fn add_k1cp(
        mods: &ModManager,
        files: &[PathBuf],
        manifest: &IdentityManifest,
    ) -> Result<PatchAdded, SetupError> {
        add_patch_download(mods, CommunityPatch::K1cp, files, manifest)
    }

    #[test]
    fn k2cp_is_taken_by_its_own_name_and_version_and_k1cp_is_not_taken_for_it() {
        let t = tempfile::tempdir().unwrap();
        let mods = manager(t.path());
        let ini = &[("K2CP/tslpatchdata/changes.ini", INI)];
        let k2cp = zip_with(&t.path().join("dl/K2CP_v1.6.3.zip"), ini);
        let k1cp = zip_with(&t.path().join("dl").join(MAIN), ini);
        let e = add_patch_download(&mods, CommunityPatch::K2cp, &[k1cp], &manifest())
            .unwrap_err()
            .to_string();
        assert!(e.contains("does not look like K2CP"), "{e}");
        let added = add_patch_download(&mods, CommunityPatch::K2cp, &[k2cp], &manifest()).unwrap();
        assert_eq!(added.names, ["K2CP_v1.6.3.zip"]);
        // The manifest's K1CP release has the same made-up steps file: not looked at.
        assert_eq!(added.version.as_deref(), Some("1.6.3"));
        assert_eq!(added.hotfix, None);
    }

    const MAIN: &str = "K1_Community_Patch_v1.10.0.zip";
    const HOTFIX: &str = "K1CP_v1.10.1_Starmap_Hotfix.zip";

    #[test]
    fn a_release_and_its_hotfix_go_first_in_order_whichever_way_they_are_picked() {
        let t = tempfile::tempdir().unwrap();
        let mods = manager(t.path());
        zip_with(&t.path().join("mods/Another.zip"), &[("a.2da", "x")]);
        let main = zip_with(
            &t.path().join("dl").join(MAIN),
            &[("K1CP/tslpatchdata/changes.ini", "[settings]\n")],
        );
        let hotfix = zip_with(&t.path().join("dl").join(HOTFIX), &[("b.2da", "y")]);
        let added = add_k1cp(&mods, &[hotfix, main.clone()], &manifest()).unwrap();
        assert_eq!(added.names, [MAIN, HOTFIX]);
        assert_eq!(added.version.as_deref(), Some("1.10.0"));
        assert_eq!(added.hotfix.as_deref(), Some("1.10.1"));
        let now = list(&mods);
        assert_eq!(now[0], (MAIN.to_owned(), true));
        assert_eq!(now[1], (HOTFIX.to_owned(), true));
        assert_eq!(now[2].0, "Another.zip");
        assert!(main.exists(), "the player's download stays where it is");
        // The same files again change nothing.
        add_k1cp(&mods, &[main], &manifest()).unwrap();
        assert_eq!(list(&mods)[0], (MAIN.to_owned(), true));
    }

    #[test]
    fn a_newer_release_turns_the_older_one_and_its_hotfix_off() {
        let t = tempfile::tempdir().unwrap();
        let mods = manager(t.path());
        let ini = &[("tslpatchdata/changes.ini", "[settings]\nold = 1\n")];
        let old = zip_with(&t.path().join("dl").join(MAIN), ini);
        let hotfix = zip_with(&t.path().join("dl").join(HOTFIX), &[("b.2da", "y")]);
        add_k1cp(&mods, &[old, hotfix], &manifest()).unwrap();
        let newer = "K1_Community_Patch_v1.11.0.zip";
        let new = zip_with(
            &t.path().join("dl").join(newer),
            &[("tslpatchdata/changes.ini", "[settings]\nnew = 1\n")],
        );
        let added = add_k1cp(&mods, &[new], &manifest()).unwrap();
        assert_eq!(
            (added.version.as_deref(), added.hotfix),
            (Some("1.11.0"), None)
        );
        let on: Vec<String> = list(&mods)
            .into_iter()
            .filter_map(|(n, on)| on.then_some(n))
            .collect();
        assert_eq!(on, [newer]);
    }

    #[test]
    fn what_is_not_k1cp_is_refused_and_enables_nothing() {
        let t = tempfile::tempdir().unwrap();
        let mods = manager(t.path());
        let dl = t.path().join("dl");
        let other = zip_with(&dl.join("Another mod.zip"), &[("a.2da", "x")]);
        let hotfix = zip_with(&dl.join(HOTFIX), &[("b.2da", "y")]);
        let hollow = zip_with(&dl.join(MAIN), &[("readme.txt", "x")]);
        for (files, says) in [
            (vec![], "no file"),
            (vec![other], "does not look like K1CP"),
            (vec![hotfix], "only K1CP's hotfix"),
        ] {
            let e = add_k1cp(&mods, &files, &manifest())
                .unwrap_err()
                .to_string();
            assert!(e.contains(says), "{e}");
            assert!(list(&mods).is_empty(), "nothing is copied");
        }
        let e = add_k1cp(&mods, &[hollow], &manifest())
            .unwrap_err()
            .to_string();
        assert!(e.contains("changes.ini"), "{e}");
        assert!(list(&mods).iter().all(|(_, on)| !on));
    }
}
