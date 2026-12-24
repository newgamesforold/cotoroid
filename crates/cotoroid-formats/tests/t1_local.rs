// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1 (licensed data, local only): parse every loose 2DA and GFF in the
//! K1CP-patched reference install's `override/` folder and check that each
//! re-writes and re-reads to an equal model.
//!
//! The directory comes from `KOTOR_K1CP_ROOT` (the install root) or from the
//! checkout's own `config/local.paths.toml`, which names the `k1-patched`
//! install. When neither exists, the test passes without doing anything:
//! missing content must never break `cargo test`. Nothing from the files is
//! printed except counts.

use std::path::{Path, PathBuf};

use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;

fn child_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

fn override_dir() -> Option<PathBuf> {
    let root = std::env::var_os("KOTOR_K1CP_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            cotoroid_resources::developer_install(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                cotoroid_resources::ProfileId::K1Patched,
            )
        })?;
    let dir = child_ci(&root, "override")?;
    dir.is_dir().then_some(dir)
}

const GFF_EXTENSIONS: &[&str] = &[
    "are", "bic", "dlg", "fac", "gff", "git", "gui", "ifo", "itp", "jrl", "pth", "ptm", "ptt",
    "utc", "utd", "ute", "uti", "utm", "utp", "uts", "utt", "utw",
];

#[test]
fn override_files_parse_and_round_trip() {
    let Some(dir) = override_dir() else {
        eprintln!("SKIPPED: a config/local.paths.toml naming the k1-patched install is needed");
        return;
    };
    let (mut total, mut exact) = (0usize, 0usize);
    let mut failures = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let is_2da = ext == "2da";
        if !is_2da && !GFF_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        total += 1;
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let rewritten = if is_2da {
            TwoDa::parse(&bytes)
                .map(|m| {
                    let w = m.to_binary().unwrap();
                    assert_eq!(TwoDa::parse(&w).unwrap(), m, "{name}");
                    w
                })
                .map_err(|e| e.to_string())
        } else {
            Gff::parse(&bytes)
                .map(|m| {
                    let w = m.to_bytes().unwrap();
                    assert_eq!(Gff::parse(&w).unwrap(), m, "{name}");
                    w
                })
                .map_err(|e| e.to_string())
        };
        match rewritten {
            Ok(w) => exact += usize::from(w == bytes),
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    eprintln!(
        "T1: {total} files, {exact} byte-exact, {} failed",
        failures.len()
    );
    assert!(failures.is_empty(), "{failures:?}");
}
