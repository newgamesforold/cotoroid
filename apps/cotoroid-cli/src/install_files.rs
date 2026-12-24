// SPDX-License-Identifier: GPL-3.0-or-later

//! File-level views of an install used by the `resources` and `formats scan`
//! commands: which module capsule files exist, found case-insensitively.
//!
//! Nothing here opens a file; it only lists directories.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_resources::{find_entry_ci, list_dir};

/// The capsule files of one module that exist on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleFiles {
    /// Lowercase module name (the file stem).
    pub name: String,
    /// `modules/<name>.mod`.
    pub mod_path: Option<PathBuf>,
    /// `modules/<name>.rim`.
    pub rim_path: Option<PathBuf>,
    /// `modules/<name>_s.rim`.
    pub s_rim_path: Option<PathBuf>,
    /// `lips/<name>_loc.mod`.
    pub loc_path: Option<PathBuf>,
}

/// Lists the module files of the install at `root`, keyed by lowercase module
/// name. A module appears if it has a `.mod`, a `.rim`, an `_s.rim` or a
/// `_loc.mod`. `_dlg.erf` is not a module capsule for
/// KotOR I and is ignored (as the resolver does).
///
/// # Errors
///
/// I/O errors reading `root`, `modules/` or `lips/`. A missing `modules/` or
/// `lips/` directory is not an error.
pub fn module_files(root: &Path) -> anyhow::Result<BTreeMap<String, ModuleFiles>> {
    let mut out: BTreeMap<String, ModuleFiles> = BTreeMap::new();
    let entries = list_dir(root)?;
    if let Some(dir) = find_entry_ci(&entries, "modules", true) {
        let dir_path = root.join(&dir.name);
        for e in list_dir(&dir_path)?.into_iter().filter(|e| !e.is_dir) {
            let lower = e.name.to_ascii_lowercase();
            let path = dir_path.join(&e.name);
            if let Some(stem) = lower.strip_suffix(".mod") {
                slot(&mut out, stem).mod_path = Some(path);
            } else if let Some(stem) = lower.strip_suffix("_s.rim") {
                slot(&mut out, stem).s_rim_path = Some(path);
            } else if let Some(stem) = lower.strip_suffix(".rim") {
                slot(&mut out, stem).rim_path = Some(path);
            }
        }
    }
    if let Some(dir) = find_entry_ci(&entries, "lips", true) {
        let dir_path = root.join(&dir.name);
        for e in list_dir(&dir_path)?.into_iter().filter(|e| !e.is_dir) {
            let lower = e.name.to_ascii_lowercase();
            if let Some(stem) = lower.strip_suffix("_loc.mod") {
                slot(&mut out, stem).loc_path = Some(dir_path.join(&e.name));
            }
        }
    }
    Ok(out)
}

fn slot<'a>(map: &'a mut BTreeMap<String, ModuleFiles>, stem: &str) -> &'a mut ModuleFiles {
    map.entry(stem.to_owned()).or_insert_with(|| ModuleFiles {
        name: stem.to_owned(),
        ..ModuleFiles::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_capsules_case_insensitively_and_ignores_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Modules")).unwrap();
        std::fs::create_dir_all(root.join("lips")).unwrap();
        for f in [
            "Modules/M01.RIM",
            "Modules/m01_s.rim",
            "Modules/m01.MOD",
            "Modules/m02.rim",
            "Modules/m02_dlg.erf",
            "lips/M01_loc.mod",
            "lips/global.mod",
        ] {
            std::fs::write(root.join(f), b"").unwrap();
        }
        let m = module_files(root).unwrap();
        assert_eq!(
            m.keys().map(String::as_str).collect::<Vec<_>>(),
            ["m01", "m02"]
        );
        let m01 = &m["m01"];
        assert!(m01.mod_path.is_some() && m01.rim_path.is_some());
        assert!(m01.s_rim_path.is_some() && m01.loc_path.is_some());
        let m02 = &m["m02"];
        assert!(m02.rim_path.is_some() && m02.mod_path.is_none() && m02.s_rim_path.is_none());
    }

    #[test]
    fn missing_directories_are_not_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(module_files(dir.path()).unwrap().is_empty());
    }
}
