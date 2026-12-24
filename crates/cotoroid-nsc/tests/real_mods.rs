// SPDX-License-Identifier: GPL-3.0-or-later
//! Parses every `.nss` of the owner's private mod extraction cache and reports counts.
//!
//! Run with `cargo test -p cotoroid-nsc --test real_mods -- --ignored --nocapture`.
//! The folder is `private/caches/mods/extract` under the lab root (`KOTOR_LAB_ROOT`, or
//! two levels above `CARGO_MANIFEST_DIR`'s repo). Nothing from the scripts is printed:
//! only counts and error kinds. A missing folder skips the test.

use cotoroid_nsc::{CompileError, IncludeResolver, lex, parse, pre};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Same-mod index, then every mod, then (test only) an empty file, so a missing base-game include
/// does not stop the parse of the script that needs it.
struct Lenient<'a> {
    own: &'a BTreeMap<String, Vec<u8>>,
    global: &'a BTreeMap<String, Vec<u8>>,
}

impl IncludeResolver for Lenient<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        Some(
            self.own
                .get(name)
                .or_else(|| self.global.get(name))
                .cloned()
                .unwrap_or_default(),
        )
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("nss")) {
            out.push(p);
        }
    }
}

fn lab_root() -> PathBuf {
    if let Ok(r) = std::env::var("KOTOR_LAB_ROOT") {
        return PathBuf::from(r);
    }
    // <lab>/cotoroid/crates/cotoroid-nsc, or <lab>/worktrees/<name>/crates/cotoroid-nsc.
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let up = |n: usize| {
        m.ancestors()
            .nth(n)
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    let cand = up(3);
    if cand.join("private").is_dir() {
        return cand;
    }
    up(4)
}

#[test]
#[ignore = "needs the private mod extraction cache"]
fn parse_all_real_mod_scripts() {
    let root = lab_root().join("private/caches/mods/extract");
    if !root.is_dir() {
        eprintln!("SKIP: {} not found", root.display());
        return;
    }
    let mut all = Vec::new();
    collect(&root, &mut all);
    all.sort();
    // One include index per mod (first path component under the extract root).
    let mut by_mod: BTreeMap<PathBuf, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    let mod_of = |p: &Path| -> PathBuf {
        let rel = p.strip_prefix(&root).unwrap_or(p);
        root.join(
            rel.components()
                .next()
                .map(|c| c.as_os_str().to_owned())
                .unwrap_or_default(),
        )
    };
    for p in &all {
        let Ok(bytes) = std::fs::read(p) else {
            continue;
        };
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        by_mod
            .entry(mod_of(p))
            .or_default()
            .entry(stem)
            .or_insert(bytes);
    }
    let (mut ok, mut missing_include, mut ok_lenient) = (0usize, 0usize, 0usize);
    let mut global: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for m in by_mod.values() {
        for (k, v) in m {
            global.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut failed_files: Vec<String> = Vec::new();
    for p in &all {
        let Ok(bytes) = std::fs::read(p) else {
            *kinds.entry("unreadable".into()).or_default() += 1;
            continue;
        };
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let empty = BTreeMap::new();
        let resolver = by_mod.get(&mod_of(p)).unwrap_or(&empty);
        let res = pre::preprocess(&bytes, &stem, resolver)
            .and_then(|u| lex::lex(&u))
            .and_then(|t| parse::parse(&t));
        match res {
            Ok(_) => ok += 1,
            Err(CompileError::IncludeNotFound { .. }) => {
                missing_include += 1;
                let lenient = Lenient {
                    own: resolver,
                    global: &global,
                };
                let again = pre::preprocess(&bytes, &stem, &lenient)
                    .and_then(|u| lex::lex(&u))
                    .and_then(|t| parse::parse(&t));
                match again {
                    Ok(_) => ok_lenient += 1,
                    Err(e) => {
                        *kinds.entry("lenient-fail".into()).or_default() += 1;
                        failed_files.push(format!(
                            "{} :: {e}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                }
            }
            Err(e) => {
                let kind = match &e {
                    CompileError::Preprocess { .. } => "preprocess",
                    CompileError::Lex { .. } => "lex",
                    CompileError::Parse { .. } => "parse",
                    CompileError::Limit(_) => "limit",
                    _ => "other",
                };
                *kinds.entry(kind.into()).or_default() += 1;
                // Reported by file name and message only; the message names tokens, not script text.
                failed_files.push(format!(
                    "{} :: {e}",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
    }
    println!(
        "real mod scripts: total {} parsed {} missing-include {} (of which parse with missing includes emptied: {}) other-failures {:?}",
        all.len(),
        ok,
        missing_include,
        ok_lenient,
        kinds
    );
    for f in failed_files.iter().take(40) {
        println!("FAIL {f}");
    }
}
