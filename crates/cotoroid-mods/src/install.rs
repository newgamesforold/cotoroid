// SPDX-License-Identifier: GPL-3.0-or-later

//! Copying a mod (an archive or a folder) into the mods folder.
//!
//! Used by [`crate::ModManager::add_archive`]. The source is never modified;
//! the destination is the mods folder, named like the source.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::Error;
use crate::archive::sha256_file_with;

fn io(context: String) -> impl FnOnce(std::io::Error) -> Error {
    move |source| Error::Io { context, source }
}

fn hash(path: &Path) -> Result<String, Error> {
    sha256_file_with(path, &mut |_| true).map_err(io(format!("cannot hash {}", path.display())))
}

/// Every file under `root`: relative path (with `/`) to its path. Links are
/// skipped, as the scanner skips them.
fn files_of(root: &Path) -> Result<BTreeMap<String, PathBuf>, Error> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let rd = fs::read_dir(&dir).map_err(io(format!("cannot read {}", dir.display())))?;
        for entry in rd {
            let entry = entry.map_err(io(format!("cannot read {}", dir.display())))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(io(format!("cannot stat {}", path.display())))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if meta.is_dir() {
                stack.push((path, format!("{rel}/")));
            } else {
                out.insert(rel, path);
            }
        }
    }
    Ok(out)
}

fn same_folder(a: &Path, b: &Path) -> Result<bool, Error> {
    let (fa, fb) = (files_of(a)?, files_of(b)?);
    if fa.keys().ne(fb.keys()) {
        return Ok(false);
    }
    for (rel, pa) in &fa {
        if hash(pa)? != hash(&fb[rel])? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn copy_folder(src: &Path, dest: &Path) -> Result<(), Error> {
    fs::create_dir_all(dest).map_err(io(format!("cannot create {}", dest.display())))?;
    for (rel, path) in files_of(src)? {
        let to = dest.join(&rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(io(format!("cannot create {}", parent.display())))?;
        }
        fs::copy(&path, &to).map_err(io(format!("cannot copy {}", path.display())))?;
    }
    Ok(())
}

fn find_existing_ci(folder: &Path, name: &str) -> Result<Option<PathBuf>, Error> {
    // Scan rather than `folder.join(name).exists()`: on a case-insensitive
    // filesystem (Windows) that matches any case and hides the name on disk.
    let rd = fs::read_dir(folder).map_err(io(format!("cannot read {}", folder.display())))?;
    let mut folded = None;
    for entry in rd {
        let entry = entry.map_err(io(format!("cannot read {}", folder.display())))?;
        let entry_name = entry.file_name();
        let entry_name = entry_name.to_string_lossy();
        if entry_name == name {
            return Ok(Some(entry.path()));
        }
        if folded.is_none() && entry_name.eq_ignore_ascii_case(name) {
            folded = Some(entry.path());
        }
    }
    Ok(folded)
}

/// Copies `src` into `folder` (created if needed) under its own file name and
/// returns that name. An identical copy already there (ignoring ASCII case) is
/// reused; a different one of the same name is [`Error::NameTaken`].
pub(crate) fn copy_into(src: &Path, folder: &Path) -> Result<String, Error> {
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| Error::NotAMod(src.to_path_buf()))?;
    let meta = fs::metadata(src).map_err(io(format!("cannot read {}", src.display())))?;
    let is_dir = meta.is_dir();
    if !is_dir && !crate::scan::is_archive_name(&name) {
        return Err(Error::NotAMod(src.to_path_buf()));
    }
    fs::create_dir_all(folder).map_err(io(format!("cannot create {}", folder.display())))?;
    let dest = folder.join(&name);
    if let Some(existing) = find_existing_ci(folder, &name)? {
        let same = if is_dir {
            existing.is_dir() && same_folder(src, &existing)?
        } else {
            existing.is_file() && hash(src)? == hash(&existing)?
        };
        let existing_name = existing
            .file_name()
            .and_then(|n| n.to_str())
            .map_or(name.clone(), str::to_owned);
        return if same {
            Ok(existing_name)
        } else {
            Err(Error::NameTaken { name })
        };
    }
    if is_dir {
        copy_folder(src, &dest)?;
    } else {
        fs::copy(src, &dest).map_err(io(format!("cannot copy {}", src.display())))?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_only_collision_reuses_identical_and_rejects_different() {
        let t = tempfile::tempdir().unwrap();
        let mods = t.path().join("mods");
        let src_dir = t.path().join("src");
        fs::create_dir_all(&src_dir).unwrap();

        let first = src_dir.join("mod.zip");
        fs::write(&first, b"same").unwrap();
        assert_eq!(copy_into(&first, &mods).unwrap(), "mod.zip");

        let upper_same = src_dir.join("Mod.zip");
        fs::write(&upper_same, b"same").unwrap();
        assert_eq!(copy_into(&upper_same, &mods).unwrap(), "mod.zip");

        let upper_diff = t.path().join("Mod.zip");
        fs::write(&upper_diff, b"different").unwrap();
        assert!(matches!(
            copy_into(&upper_diff, &mods),
            Err(Error::NameTaken { .. })
        ));
    }
}
