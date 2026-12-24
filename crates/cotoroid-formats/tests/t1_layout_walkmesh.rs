// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1 (licensed data, local only): parse the talk table and every loose
//! layout, visibility list and walkmesh in the reference installs, and check
//! the guarantees that hold for them.
//!
//! The installs come from the checkout's own `config/local.paths.toml`, which
//! names the `k1-vanilla` and `k1-patched` installs. A missing install is skipped: missing content must never
//! break `cargo test`. Nothing from the files is printed except counts. The
//! whole-profile run (chitin and every capsule) is `cotoroid-cli formats
//! scan --profile <p> --all-modules`; this test covers what is on disk.

use std::path::PathBuf;

use cotoroid_formats::lyt::Lyt;
use cotoroid_formats::tlk::{Tlk, TlkIndex};
use cotoroid_formats::vis::Vis;
use cotoroid_formats::walkmesh::Walkmesh;

fn installs() -> Vec<PathBuf> {
    [
        cotoroid_resources::ProfileId::K1Vanilla,
        cotoroid_resources::ProfileId::K1Patched,
    ]
    .into_iter()
    .filter_map(|id| {
        cotoroid_resources::developer_install(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), id)
    })
    .collect()
}

fn find_ci(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
}

#[test]
fn dialog_tlk_parses_decodes_and_round_trips_byte_for_byte() {
    let roots = installs();
    if roots.is_empty() {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    }
    for root in roots {
        let Some(path) = find_ci(&root, "dialog.tlk") else {
            continue;
        };
        let bytes = std::fs::read(&path).unwrap();
        let index = TlkIndex::parse(&bytes).unwrap();
        assert!(index.len() > 40_000, "unexpectedly small talk table");
        assert!(index.report().canonical);
        let mut decoded = 0usize;
        for i in 0..index.len() {
            let strref = u32::try_from(i).unwrap();
            if index.text(&bytes, strref).unwrap().is_some() {
                decoded += 1;
            }
        }
        assert!(index.text(&bytes, u32::MAX).unwrap().is_none());
        let model = Tlk::parse(&bytes).unwrap();
        assert_eq!(model.to_bytes().unwrap(), bytes, "{}", root.display());
        eprintln!(
            "T1: {}: {} entries, {decoded} with text, byte-exact",
            root.file_name().unwrap().to_string_lossy(),
            index.len()
        );
    }
}

#[test]
fn override_layouts_visibility_lists_and_walkmeshes_parse() {
    let roots = installs();
    if roots.is_empty() {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    }
    for root in roots {
        let Some(dir) = find_ci(&root, "override") else {
            continue;
        };
        let (mut files, mut failures) = (0usize, Vec::new());
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let bytes = match ext.as_str() {
                "lyt" | "vis" | "wok" | "pwk" | "dwk" => std::fs::read(&path).unwrap(),
                _ => continue,
            };
            files += 1;
            let result = match ext.as_str() {
                "lyt" => Lyt::parse(&bytes).map(|_| ()).map_err(|e| e.to_string()),
                "vis" => Vis::parse(&bytes).map(|_| ()).map_err(|e| e.to_string()),
                _ => Walkmesh::parse(&bytes)
                    .map(|m| {
                        assert_eq!(m.to_bytes().unwrap(), bytes, "walkmesh is byte-exact");
                    })
                    .map_err(|e| e.to_string()),
            };
            if let Err(e) = result {
                failures.push(format!(
                    "{}: {e}",
                    path.file_name().unwrap().to_string_lossy()
                ));
            }
        }
        eprintln!(
            "T1: {}: {files} override layout/visibility/walkmesh files, {} failed",
            root.file_name().unwrap().to_string_lossy(),
            failures.len()
        );
        assert!(failures.is_empty(), "{failures:?}");
    }
}
