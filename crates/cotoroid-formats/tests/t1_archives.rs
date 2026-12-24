// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1 (licensed data, local only): parse every archive of the reference
//! installs and every 2DA/GFF-family resource stored in a BIF.
//!
//! Roots come from the checkout's own `config/local.paths.toml` (the
//! `k1-patched` and `k1-vanilla` installs) or, for one install,
//! `KOTOR_K1CP_ROOT`. When none exists the test passes without doing anything:
//! missing content must never break `cargo test`.
//!
//! Output is counts only, plus a `details` section listing failing items by
//! archive file name and resref; run with `--nocapture` and redirect to
//! a file under `target/`. Nothing from resource contents is
//! printed.
//!
//! Run: `cargo test --release -p cotoroid-formats --test t1_archives -- --nocapture`

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use cotoroid_formats::bif::BifIndex;
use cotoroid_formats::erf::ErfIndex;
use cotoroid_formats::gff::Gff;
use cotoroid_formats::key::KeyFile;
use cotoroid_formats::rim::RimIndex;
use cotoroid_formats::twoda::TwoDa;

/// Raw type ids parsed as GFF (from the type table in `specs/resources.md`).
const GFF_TYPES: &[u16] = &[
    0, 2012, 2014, 2015, 2023, 2024, 2025, 2026, 2027, 2029, 2030, 2032, 2035, 2037, 2038, 2040,
    2042, 2044, 2046, 2047, 2051, 2056, 2058, 2065, 2066, 3003,
];
const TWODA: u16 = 2017;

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

fn path_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|p| !p.is_empty()) {
        cur = child_ci(&cur, part)?;
    }
    Some(cur)
}

fn installs() -> Vec<(&'static str, PathBuf)> {
    use cotoroid_resources::ProfileId;
    let start = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for (name, id) in [
        ("k1-patched", ProfileId::K1Patched),
        ("k1-vanilla", ProfileId::K1Vanilla),
    ] {
        let found = cotoroid_resources::developer_install(start, id).or_else(|| {
            (id == ProfileId::K1Patched)
                .then(|| std::env::var_os("KOTOR_K1CP_ROOT").map(PathBuf::from))
                .flatten()
        });
        if let Some(root) = found
            && child_ci(&root, "chitin.key").is_some_and(|p| p.is_file())
        {
            out.push((name, root));
        }
    }
    out
}

fn files_with_ext(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| {
                    exts.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())
                })
        })
        .collect();
    v.sort();
    v
}

#[derive(Default)]
struct Tally {
    entries: usize,
    dup_keys: usize,
    total_bytes: u64,
}

fn name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

fn capsule_dups<'a>(keys: impl Iterator<Item = (&'a [u8], u16)>) -> usize {
    let mut seen = BTreeSet::new();
    keys.filter(|(r, t)| !seen.insert((r.to_vec(), *t))).count()
}

#[test]
fn archives_and_bif_resources_parse() {
    let installs = installs();
    if installs.is_empty() {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    }
    for (profile, root) in installs {
        run_profile(profile, &root);
    }
}

#[allow(clippy::too_many_lines)]
fn run_profile(profile: &str, root: &Path) {
    println!(
        "=== profile {profile} ({})",
        root.file_name().unwrap().to_string_lossy()
    );
    let mut details: Vec<String> = Vec::new();

    // ---- chitin.key ----------------------------------------------------
    let key_path = child_ci(root, "chitin.key").unwrap_or_else(|| root.join("chitin.key"));
    let key_bytes = std::fs::read(&key_path).unwrap();
    let key = match KeyFile::parse(&key_bytes) {
        Ok(k) => k,
        Err(e) => {
            println!("KEY: parse FAIL ({e})");
            return;
        }
    };
    let key_dups = capsule_dups(
        key.resources
            .iter()
            .map(|k| (k.resref.as_bytes(), k.res_type)),
    );
    println!(
        "KEY: parse ok; bifs={} entries={} duplicate_keys={} dangling_bif_indices={}",
        key.bifs.len(),
        key.resources.len(),
        key_dups,
        key.dangling_entries()
    );
    let mut key_type_hist: BTreeMap<u16, usize> = BTreeMap::new();
    for k in &key.resources {
        *key_type_hist.entry(k.res_type).or_default() += 1;
    }
    println!("KEY: distinct type ids = {}", key_type_hist.len());

    // ---- BIFs ----------------------------------------------------------
    let mut bif_tally = Tally::default();
    let mut bif_files_ok = 0usize;
    let mut bif_files_fail = 0usize;
    let mut bif_indexes: BTreeMap<usize, (PathBuf, BifIndex)> = BTreeMap::new();
    let mut size_mismatch = 0usize;
    let mut missing_file = 0usize;
    for (i, b) in key.bifs.iter().enumerate() {
        let Some(path) = path_ci(root, &b.normalized_name()).filter(|p| p.is_file()) else {
            missing_file += 1;
            details.push(format!("KEY lists a BIF that is not on disk: index {i}"));
            continue;
        };
        let actual = std::fs::metadata(&path).unwrap().len();
        if actual != u64::from(b.file_size) {
            size_mismatch += 1;
        }
        let mut r = BufReader::new(File::open(&path).unwrap());
        match BifIndex::parse_from(&mut r) {
            Ok(idx) => {
                bif_files_ok += 1;
                bif_tally.entries += idx.len();
                bif_tally.total_bytes += idx.entries.iter().map(|e| u64::from(e.size)).sum::<u64>();
                bif_indexes.insert(i, (path, idx));
            }
            Err(e) => {
                bif_files_fail += 1;
                details.push(format!("BIF {} FAIL: {e}", name(&path)));
            }
        }
    }
    // BIF files on disk that no KEY entry names.
    let listed: BTreeSet<String> = key
        .bifs
        .iter()
        .map(|b| b.normalized_name().to_ascii_lowercase())
        .collect();
    let data_dir = child_ci(root, "data").unwrap_or_else(|| root.join("data"));
    let unlisted = files_with_ext(&data_dir, &["bif"])
        .iter()
        .filter(|p| !listed.contains(&format!("data/{}", name(p).to_ascii_lowercase())))
        .count();
    println!(
        "BIF: parse ok={bif_files_ok} fail={bif_files_fail} (KEY-listed but missing={missing_file}, on disk but unlisted={unlisted}); entries={} data_bytes={}; file_size recorded in KEY != actual: {size_mismatch}",
        bif_tally.entries, bif_tally.total_bytes
    );

    // KEY <-> BIF consistency.
    let (mut no_row, mut type_mismatch, mut id_ne_key_id, mut id_eq_index) = (0usize, 0, 0, 0);
    let mut referenced: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
    for k in &key.resources {
        let b = usize::try_from(k.bif_index()).unwrap();
        let Some((_, idx)) = bif_indexes.get(&b) else {
            continue;
        };
        let row = usize::try_from(k.resource_index()).unwrap();
        referenced.entry(b).or_default().insert(k.resource_index());
        match idx.get(row) {
            None => no_row += 1,
            Some(e) => {
                if e.type_id() != Some(k.res_type) {
                    type_mismatch += 1;
                }
                if e.id != k.resource_id {
                    id_ne_key_id += 1;
                }
                if usize::try_from(e.id).ok() == Some(row) {
                    id_eq_index += 1;
                }
            }
        }
    }
    let unreferenced: usize = bif_indexes
        .iter()
        .map(|(b, (_, idx))| idx.len() - referenced.get(b).map_or(0, BTreeSet::len))
        .sum();
    println!(
        "KEY<->BIF: key entries with no BIF row={no_row}; type mismatch={type_mismatch}; BIF row id != KEY resource id={id_ne_key_id}; BIF row id == row index={id_eq_index}; BIF rows no key points at={unreferenced}"
    );

    // ---- capsules ------------------------------------------------------
    let dir_or = |name: &str| child_ci(root, name).unwrap_or_else(|| root.join(name));
    let groups: [(&str, Vec<PathBuf>, bool); 6] = [
        (
            "modules/*.rim",
            files_with_ext(&dir_or("modules"), &["rim"]),
            true,
        ),
        (
            "modules/*.mod",
            files_with_ext(&dir_or("modules"), &["mod"]),
            false,
        ),
        (
            "rims/*.rim",
            files_with_ext(&dir_or("rims"), &["rim"]),
            true,
        ),
        (
            "lips/*.mod",
            files_with_ext(&dir_or("lips"), &["mod"]),
            false,
        ),
        ("patch.erf", files_with_ext(root, &["erf"]), false),
        (
            "TexturePacks/*.erf",
            files_with_ext(&dir_or("TexturePacks"), &["erf"]),
            false,
        ),
    ];
    let mut rim_total = Tally::default();
    let mut erf_total = Tally::default();
    let mut rim_files = (0usize, 0usize);
    let mut erf_files = (0usize, 0usize);
    let mut max_dups_in_one = 0usize;
    let mut capsules_with_dups = 0usize;
    let mut key_id_not_index = 0usize;
    let mut type_high = 0usize;
    for (label, files, is_rim) in &groups {
        let mut t = Tally::default();
        let (mut ok, mut fail) = (0usize, 0usize);
        for path in files {
            let mut r = BufReader::new(File::open(path).unwrap());
            let (res, dups, bytes, entries): (Result<(), String>, usize, u64, usize) = if *is_rim {
                match RimIndex::parse_from(&mut r) {
                    Ok(idx) => {
                        type_high += idx.entries.iter().filter(|e| e.res_type_high != 0).count();
                        (
                            Ok(()),
                            capsule_dups(
                                idx.entries
                                    .iter()
                                    .map(|e| (e.resref.as_bytes(), e.res_type)),
                            ),
                            idx.entries.iter().map(|e| u64::from(e.size)).sum(),
                            idx.len(),
                        )
                    }
                    Err(e) => (Err(e.to_string()), 0, 0, 0),
                }
            } else {
                match ErfIndex::parse_from(&mut r) {
                    Ok(idx) => {
                        key_id_not_index += idx
                            .entries
                            .iter()
                            .enumerate()
                            .filter(|(i, e)| usize::try_from(e.key_id).ok() != Some(*i))
                            .count();
                        (
                            Ok(()),
                            capsule_dups(
                                idx.entries
                                    .iter()
                                    .map(|e| (e.resref.as_bytes(), e.res_type)),
                            ),
                            idx.entries.iter().map(|e| u64::from(e.size)).sum(),
                            idx.len(),
                        )
                    }
                    Err(e) => (Err(e.to_string()), 0, 0, 0),
                }
            };
            match res {
                Ok(()) => {
                    ok += 1;
                    t.entries += entries;
                    t.dup_keys += dups;
                    t.total_bytes += bytes;
                    if dups > 0 {
                        capsules_with_dups += 1;
                        max_dups_in_one = max_dups_in_one.max(dups);
                        details.push(format!(
                            "capsule with duplicate keys: {} ({dups})",
                            name(path)
                        ));
                    }
                }
                Err(e) => {
                    fail += 1;
                    details.push(format!("{label}: {} FAIL: {e}", name(path)));
                }
            }
        }
        println!(
            "{label}: files={} parse ok={ok} fail={fail} entries={} duplicate_keys={} data_bytes={}",
            files.len(),
            t.entries,
            t.dup_keys,
            t.total_bytes
        );
        let (tot, f) = if *is_rim {
            (&mut rim_total, &mut rim_files)
        } else {
            (&mut erf_total, &mut erf_files)
        };
        tot.entries += t.entries;
        tot.dup_keys += t.dup_keys;
        f.0 += ok;
        f.1 += fail;
    }
    println!(
        "RIM total: ok={} fail={} entries={} dup_keys={}",
        rim_files.0, rim_files.1, rim_total.entries, rim_total.dup_keys
    );
    println!(
        "ERF/MOD total: ok={} fail={} entries={} dup_keys={}",
        erf_files.0, erf_files.1, erf_total.entries, erf_total.dup_keys
    );
    println!(
        "capsules with duplicate (resref,type) keys: {capsules_with_dups} (max in one: {max_dups_in_one}); ERF key id != entry index: {key_id_not_index}; RIM type high bits nonzero: {type_high}"
    );

    // ---- byte-exactness of the writers against the originals ------------
    // Re-write every archive from its parsed owned model and compare bytes.
    // Files above the size cap are skipped (counted).
    const EXACT_CAP: u64 = 200 * 1024 * 1024;
    let first_diff = |a: &[u8], b: &[u8]| -> Option<usize> {
        if a == b {
            return None;
        }
        Some(
            a.iter()
                .zip(b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len())),
        )
    };
    {
        let report = |label: &str, exact: usize, other: &BTreeMap<usize, usize>, skipped: usize| {
            println!(
                "byte-exact rewrite {label}: exact={exact} different={} skipped_large={skipped} first-differing-offset histogram={other:?}",
                other.values().sum::<usize>()
            );
        };
        // KEY
        let rewritten = key.to_bytes().unwrap();
        let mut diff = BTreeMap::new();
        let exact = match first_diff(&key_bytes, &rewritten) {
            None => 1,
            Some(at) => {
                *diff.entry(at).or_default() += 1;
                0
            }
        };
        report("KEY", exact, &diff, 0);
        // BIF
        let (mut exact, mut skipped, mut diff) = (0usize, 0usize, BTreeMap::new());
        for (i, (path, _)) in &bif_indexes {
            if std::fs::metadata(path).unwrap().len() > EXACT_CAP {
                skipped += 1;
                continue;
            }
            let orig = std::fs::read(path).unwrap();
            let model = cotoroid_formats::bif::Bif::parse(&orig).unwrap();
            let out = model.to_bytes_as(u32::try_from(*i).unwrap()).unwrap();
            match first_diff(&orig, &out) {
                None => exact += 1,
                Some(at) => *diff.entry(at).or_default() += 1,
            }
        }
        report("BIF", exact, &diff, skipped);
        // ERF-family and RIM
        for (label, files, is_rim) in &groups {
            let (mut exact, mut skipped, mut diff) = (0usize, 0usize, BTreeMap::new());
            for path in files {
                if std::fs::metadata(path).unwrap().len() > EXACT_CAP {
                    skipped += 1;
                    continue;
                }
                let orig = std::fs::read(path).unwrap();
                let out = if *is_rim {
                    cotoroid_formats::rim::Rim::parse(&orig)
                        .unwrap()
                        .to_bytes()
                        .unwrap()
                } else {
                    cotoroid_formats::erf::Erf::parse(&orig)
                        .unwrap()
                        .to_bytes()
                        .unwrap()
                };
                match first_diff(&orig, &out) {
                    None => exact += 1,
                    Some(at) => *diff.entry(at).or_default() += 1,
                }
            }
            report(label, exact, &diff, skipped);
        }
    }

    // ---- 2DA / GFF inside BIFs -----------------------------------------
    let mut by_type: BTreeMap<u16, (usize, usize)> = BTreeMap::new();
    let mut fail_kinds: BTreeMap<(u16, String), usize> = BTreeMap::new();
    let mut bif_type_hist: BTreeMap<u32, usize> = BTreeMap::new();
    let mut by_bif: BTreeMap<usize, Vec<(u32, u16, [u8; 16])>> = BTreeMap::new();
    for k in &key.resources {
        by_bif
            .entry(usize::try_from(k.bif_index()).unwrap())
            .or_default()
            .push((k.resource_index(), k.res_type, k.resref.to_raw()));
    }
    for (b, (path, idx)) in &bif_indexes {
        for e in &idx.entries {
            *bif_type_hist.entry(e.res_type).or_default() += 1;
        }
        let Some(wanted) = by_bif.get(b) else {
            continue;
        };
        let mut r = BufReader::new(File::open(path).unwrap());
        for (row, ty, raw) in wanted {
            let is_2da = *ty == TWODA;
            if !is_2da && !GFF_TYPES.contains(ty) {
                continue;
            }
            let Ok(data) = idx.read_resource(&mut r, usize::try_from(*row).unwrap()) else {
                continue;
            };
            let result: Result<(), String> = if is_2da {
                TwoDa::parse(&data).map(|_| ()).map_err(|e| e.to_string())
            } else {
                Gff::parse(&data).map(|_| ()).map_err(|e| e.to_string())
            };
            let slot = by_type.entry(*ty).or_default();
            match result {
                Ok(()) => slot.0 += 1,
                Err(e) => {
                    slot.1 += 1;
                    let kind = e.split(['(', ':']).next().unwrap_or("").trim().to_string();
                    *fail_kinds.entry((*ty, kind)).or_default() += 1;
                    let resref = cotoroid_formats::resref::ResRef16::from_raw(raw);
                    details.push(format!(
                        "BIF resource FAIL: type {ty} {resref} in {}: {e}",
                        name(path)
                    ));
                }
            }
        }
    }
    println!("BIF type histogram (raw ids, rows): {bif_type_hist:?}");
    let (mut ok_all, mut fail_all) = (0usize, 0usize);
    for (ty, (ok, fail)) in &by_type {
        println!("BIF resources type {ty}: parse ok={ok} fail={fail}");
        ok_all += ok;
        fail_all += fail;
    }
    println!("BIF resources 2DA+GFF total: ok={ok_all} fail={fail_all}");
    for ((ty, kind), n) in &fail_kinds {
        println!("  failure kind: type {ty}: {kind}: {n}");
    }

    println!("--- details ({profile})");
    for d in &details {
        println!("{d}");
    }
    println!("--- end {profile}");
}
