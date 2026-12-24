// SPDX-License-Identifier: GPL-3.0-or-later
//! Synthetic install fixtures for tests. Nothing here is game content: the BIFs
//! are empty files and the KEY is written by the formats crate.

use std::fs;
use std::path::Path;

use cotoroid_formats::key::{KeyBifEntry, KeyFile};

/// What to build.
#[derive(Debug, Clone, Default)]
pub(crate) struct Spec {
    /// `dialog.tlk` language id at offset 8.
    pub(crate) language_id: u32,
    /// Spell the files in upper case on disk.
    pub(crate) upper_case: bool,
}

/// Builds a minimal install under `root`: `chitin.key` naming two BIFs, the
/// BIFs, `dialog.tlk`, `modules/a.rim` and an empty `swkotor.exe`.
pub(crate) fn make_install(root: &Path, spec: &Spec) {
    let name = |s: &str| {
        if spec.upper_case {
            s.to_uppercase()
        } else {
            s.to_string()
        }
    };
    fs::create_dir_all(root.join(name("data"))).unwrap();
    fs::create_dir_all(root.join(name("modules"))).unwrap();
    let key = KeyFile {
        build_year: 103,
        build_day: 1,
        bifs: ["data\\templates.bif", "data\\models.bif"]
            .iter()
            .map(|n| KeyBifEntry {
                file_size: 0,
                name: (*n).to_string(),
                drives: 1,
            })
            .collect(),
        resources: Vec::new(),
    };
    fs::write(root.join(name("chitin.key")), key.to_bytes().unwrap()).unwrap();
    fs::write(
        root.join(name("data")).join(name("templates.bif")),
        b"bif-a",
    )
    .unwrap();
    fs::write(root.join(name("data")).join(name("models.bif")), b"bif-b").unwrap();
    let mut tlk = b"TLK V3.0".to_vec();
    tlk.extend_from_slice(&spec.language_id.to_le_bytes());
    tlk.extend_from_slice(&[0; 8]);
    fs::write(root.join(name("dialog.tlk")), tlk).unwrap();
    fs::write(root.join(name("modules")).join(name("a.rim")), b"rim").unwrap();
    fs::write(root.join(name("swkotor.exe")), b"exe").unwrap();
}

/// Builds a minimal KotOR II install: [`make_install`] with `swkotor2.exe` in
/// place of `swkotor.exe`.
pub(crate) fn make_k2_install(root: &Path, spec: &Spec) {
    make_install(root, spec);
    let _ = fs::remove_file(root.join("swkotor.exe"));
    let _ = fs::remove_file(root.join("SWKOTOR.EXE"));
    fs::write(root.join("swkotor2.exe"), b"exe").unwrap();
}
