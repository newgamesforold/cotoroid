// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk space and the cache-size estimate.

use std::path::Path;

use crate::check::InstallCheck;
use crate::fsutil::dir_size;

/// Free bytes available to the user on the volume holding `path` (the nearest
/// existing ancestor is used). `None` on unsupported platforms or failure.
#[must_use]
pub fn free_space(path: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        let existing = path.ancestors().find(|p| p.exists())?;
        crate::sys::free_space(existing)
    }
    #[cfg(unix)]
    {
        let existing = path.ancestors().find(|p| p.exists())?;
        crate::sys_unix::free_space(existing)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        None
    }
}

/// Provisional estimate of the converted cache: 1.5 times the total bytes of
/// the game folder's BIFs, `texturepacks`, `modules` and `override`
/// (recursive). The factor is a placeholder until a real build has been
/// measured. Everything is read from `check`, which already holds the paths as
/// found on disk.
#[must_use]
pub fn estimate_cache_bytes(check: &InstallCheck) -> u64 {
    let mut total: u64 = check
        .bifs
        .iter()
        .map(|p| std::fs::metadata(p).map_or(0, |m| m.len()))
        .fold(0, u64::saturating_add);
    total = total.saturating_add(dir_size(&check.modules_dir, 0));
    for name in ["texturepacks", "override"] {
        if let Some(p) = check.optional_folders.get(name) {
            total = total.saturating_add(dir_size(p, 8));
        }
    }
    total.saturating_add(total / 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::check_install;
    use crate::testutil::{Spec, make_install};
    use std::fs;

    #[test]
    fn estimate_is_one_and_a_half_times_the_content() {
        let t = tempfile::tempdir().unwrap();
        make_install(t.path(), &Spec::default());
        // BIFs 5 + 5 bytes, modules/a.rim 3 bytes.
        let c = check_install(t.path()).unwrap();
        assert_eq!(estimate_cache_bytes(&c), 13 + 6);
        fs::create_dir_all(t.path().join("override").join("sub")).unwrap();
        fs::write(
            t.path().join("override").join("sub").join("x.tpc"),
            [0u8; 7],
        )
        .unwrap();
        fs::create_dir_all(t.path().join("texturepacks")).unwrap();
        fs::write(t.path().join("texturepacks").join("p.erf"), [0u8; 7]).unwrap();
        let c = check_install(t.path()).unwrap();
        assert_eq!(estimate_cache_bytes(&c), 27 + 13);
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn free_space_of_a_missing_path_uses_its_nearest_ancestor() {
        let t = tempfile::tempdir().unwrap();
        let space = free_space(&t.path().join("not").join("there"));
        assert!(space.is_some_and(|b| b > 0));
    }
}
