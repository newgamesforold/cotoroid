// SPDX-License-Identifier: GPL-3.0-or-later

//! The content probes of `specs/resources.md` section 7.2 (`resources probe`).
//!
//! Each probe is a read-only set analysis over the two reference installs
//! (`vanilla-reference`, `k1cp-reference`): counts, type histograms, key
//! overlaps and size or hash equalities. Output never contains resource
//! names or content; container file names (a module name, `global.rim`) are
//! the only names printed. The report is meant to be redirected to
//! `<lab>/private/logs/`.
//!
//! Probes: P-TYPES, P-KEYDUP, P-CAPDUP, P-PATCHKEYS, P-PACKTYPES and
//! P-TEXOVERLAP, P-RIMS, P-LIPKEYS, P-WAVDUP, P-RIMDISJOINT, P-MODSUPER and
//! P-OVRMOD.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use cotoroid_formats::erf::ErfIndex;
use cotoroid_formats::key::KeyFile;
use cotoroid_formats::rim::RimIndex;
use cotoroid_resources::{
    ArchiveOpener, ArchiveProvider, DirectoryProvider, FileSource, FormatsArchiveOpener, ProfileId,
    ProviderKind, RawEntry, ResolvedConfig, ResourceKey, ResourceProvider, ResourceType,
    SharedProvider, find_entry_ci, find_path_ci, list_dir,
};

use crate::install_files::module_files;
use crate::resources_cmd::sha256_hex;

type KeySizes = BTreeMap<ResourceKey, u64>;

/// One ERF/MOD or RIM container with its key set.
struct Capsule {
    provider: Arc<ArchiveProvider>,
    keys: KeySizes,
    entries: usize,
    /// Distinct keys listed more than once.
    dup_keys: usize,
    /// Entries that were replaced by a later entry of the same key.
    dup_extra: usize,
}

impl Capsule {
    fn open(path: &Path, rim: bool, id: &str) -> anyhow::Result<Self> {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut reader = BufReader::new(file);
        let raw: Vec<RawEntry> = if rim {
            RimIndex::parse_from(&mut reader)
                .with_context(|| format!("cannot parse {}", path.display()))?
                .entries
                .iter()
                .map(|e| {
                    RawEntry::new(
                        e.resref.to_text(),
                        e.res_type,
                        u64::from(e.offset),
                        u64::from(e.size),
                    )
                })
                .collect()
        } else {
            ErfIndex::parse_from(&mut reader)
                .with_context(|| format!("cannot parse {}", path.display()))?
                .entries
                .iter()
                .map(|e| {
                    RawEntry::new(
                        e.resref.to_text(),
                        e.res_type,
                        u64::from(e.offset),
                        u64::from(e.size),
                    )
                })
                .collect()
        };
        let entries = raw.len();
        let provider = Arc::new(ArchiveProvider::new(
            id,
            ProviderKind::PatchErf,
            Arc::new(FileSource::new(path)),
            raw,
        ));
        let mut keys = KeySizes::new();
        for k in provider.keys()? {
            keys.insert(k, provider.size(&k)?.unwrap_or(0));
        }
        let dup_keys = provider.duplicates().len();
        let dup_extra = provider.duplicates().values().sum();
        Ok(Self {
            provider,
            keys,
            entries,
            dup_keys,
            dup_extra,
        })
    }
}

#[derive(Default)]
struct ModuleCaps {
    mod_: Option<Capsule>,
    rim: Option<Capsule>,
    s_rim: Option<Capsule>,
}

/// Everything the probes need from one install.
struct Inventory {
    label: &'static str,
    chitin: KeySizes,
    /// One provider per BIF, ascending BIF index (the last holder of a key wins).
    chitin_providers: Vec<SharedProvider>,
    key_entries: usize,
    key_dup_keys: usize,
    key_dup_extra: usize,
    bif_count: usize,
    patch: Option<Capsule>,
    /// `gui`, `tpa`, `tpb`, `tpc`.
    packs: BTreeMap<String, Capsule>,
    /// `rims/*.rim` by stem.
    rims: BTreeMap<String, Capsule>,
    /// `lips/*.mod` by stem (module `_loc` files included).
    lips: BTreeMap<String, Capsule>,
    modules: BTreeMap<String, ModuleCaps>,
    override_dir: Option<DirectoryProvider>,
    override_keys: KeySizes,
    /// `streamwaves`, `streamsounds`, `streammusic` -> loose keys.
    streams: BTreeMap<String, KeySizes>,
}

fn dir_files(root: &Path, name: &str) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let entries = list_dir(root)?;
    let Some(dir) = find_entry_ci(&entries, name, true) else {
        return Ok(Vec::new());
    };
    let dir_path = root.join(&dir.name);
    Ok(list_dir(&dir_path)?
        .into_iter()
        .filter(|e| !e.is_dir)
        .map(|e| (e.name.to_ascii_lowercase(), dir_path.join(&e.name)))
        .collect())
}

impl Inventory {
    fn load(label: &'static str, root: &Path) -> anyhow::Result<Self> {
        // Chitin.
        let key_path = find_path_ci(root, "chitin.key")
            .with_context(|| format!("no chitin.key under {}", root.display()))?;
        let key_bytes = std::fs::read(&key_path)?;
        let key_file = KeyFile::parse(&key_bytes).context("cannot parse chitin.key")?;
        let mut multiplicity: BTreeMap<([u8; 16], u16), usize> = BTreeMap::new();
        for e in &key_file.resources {
            *multiplicity
                .entry((e.resref.to_raw(), e.res_type))
                .or_insert(0) += 1;
        }
        let key_dup_keys = multiplicity.values().filter(|n| **n > 1).count();
        let key_dup_extra = multiplicity
            .values()
            .filter(|n| **n > 1)
            .map(|n| n - 1)
            .sum();
        let mut chitin = KeySizes::new();
        let chitin_providers = FormatsArchiveOpener::new().open_chitin(&key_path, root)?;
        for p in &chitin_providers {
            for k in p.keys()? {
                chitin.insert(k, p.size(&k)?.unwrap_or(0));
            }
        }

        let mut inv = Self {
            label,
            chitin,
            chitin_providers,
            key_entries: key_file.resources.len(),
            key_dup_keys,
            key_dup_extra,
            bif_count: key_file.bifs.len(),
            patch: None,
            packs: BTreeMap::new(),
            rims: BTreeMap::new(),
            lips: BTreeMap::new(),
            modules: BTreeMap::new(),
            override_dir: None,
            override_keys: KeySizes::new(),
            streams: BTreeMap::new(),
        };

        if let Some(p) = find_path_ci(root, "patch.erf") {
            inv.patch = Some(Capsule::open(&p, false, "patch.erf")?);
        }
        for (file, path) in dir_files(root, "texturepacks")? {
            if let Some(stem) = file
                .strip_prefix("swpc_tex_")
                .and_then(|s| s.strip_suffix(".erf"))
            {
                inv.packs
                    .insert(stem.to_owned(), Capsule::open(&path, false, &file)?);
            }
        }
        for (file, path) in dir_files(root, "rims")? {
            if let Some(stem) = file.strip_suffix(".rim") {
                inv.rims
                    .insert(stem.to_owned(), Capsule::open(&path, true, &file)?);
            }
        }
        for (file, path) in dir_files(root, "lips")? {
            if let Some(stem) = file.strip_suffix(".mod") {
                inv.lips
                    .insert(stem.to_owned(), Capsule::open(&path, false, &file)?);
            }
        }
        for (name, files) in module_files(root)? {
            let mut caps = ModuleCaps::default();
            if let Some(p) = &files.mod_path {
                caps.mod_ = Some(Capsule::open(p, false, &format!("{name}.mod"))?);
            }
            if let Some(p) = &files.rim_path {
                caps.rim = Some(Capsule::open(p, true, &format!("{name}.rim"))?);
            }
            if let Some(p) = &files.s_rim_path {
                caps.s_rim = Some(Capsule::open(p, true, &format!("{name}_s.rim"))?);
            }
            inv.modules.insert(name, caps);
        }

        let entries = list_dir(root)?;
        if let Some(dir) = find_entry_ci(&entries, "override", true) {
            let provider = DirectoryProvider::scan(
                "override",
                ProviderKind::Override,
                &root.join(&dir.name),
                true,
            )?;
            for k in provider.keys()? {
                inv.override_keys.insert(k, provider.size(&k)?.unwrap_or(0));
            }
            inv.override_dir = Some(provider);
        }
        for name in ["streamwaves", "streamsounds", "streammusic"] {
            if let Some(dir) = find_entry_ci(&entries, name, true) {
                let provider = DirectoryProvider::scan(
                    name,
                    ProviderKind::Stream,
                    &root.join(&dir.name),
                    true,
                )?;
                let mut keys = KeySizes::new();
                for k in provider.keys()? {
                    keys.insert(k, provider.size(&k)?.unwrap_or(0));
                }
                inv.streams.insert(name.to_owned(), keys);
            }
        }
        Ok(inv)
    }

    /// The bytes of `key` from chitin (the last BIF that holds it wins).
    fn chitin_read(&self, key: &ResourceKey) -> Option<Vec<u8>> {
        self.chitin_providers
            .iter()
            .rev()
            .find_map(|p| p.read(key).ok().flatten())
    }

    /// Every key of the vanilla-style module pair (`.rim` union `_s.rim`).
    fn pair_keys(caps: &ModuleCaps) -> KeySizes {
        let mut out = KeySizes::new();
        for c in [&caps.rim, &caps.s_rim].into_iter().flatten() {
            for (k, s) in &c.keys {
                out.entry(*k).or_insert(*s);
            }
        }
        out
    }
}

// ----------------------------------------------------------------- helpers --

#[derive(Default)]
struct Overlap {
    common: usize,
    same_size: usize,
    by_type: BTreeMap<ResourceType, usize>,
}

fn overlap(a: &KeySizes, b: &KeySizes) -> Overlap {
    let mut o = Overlap::default();
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    for (k, s) in small {
        if let Some(t) = large.get(k) {
            o.common += 1;
            if s == t {
                o.same_size += 1;
            }
            *o.by_type.entry(k.restype).or_insert(0) += 1;
        }
    }
    o
}

fn hist<'a>(keys: impl Iterator<Item = &'a ResourceKey>) -> BTreeMap<ResourceType, usize> {
    let mut h = BTreeMap::new();
    for k in keys {
        *h.entry(k.restype).or_insert(0) += 1;
    }
    h
}

fn fmt_hist(h: &BTreeMap<ResourceType, usize>) -> String {
    if h.is_empty() {
        return "-".to_owned();
    }
    h.iter()
        .map(|(t, n)| format!("{t}:{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn merge_all<'a>(sets: impl Iterator<Item = &'a KeySizes>) -> KeySizes {
    let mut out = KeySizes::new();
    for s in sets {
        for (k, v) in s {
            out.entry(*k).or_insert(*v);
        }
    }
    out
}

fn all_capsules(inv: &Inventory) -> Vec<(String, &Capsule)> {
    let mut out: Vec<(String, &Capsule)> = Vec::new();
    for (name, m) in &inv.modules {
        for (suffix, c) in [(".mod", &m.mod_), (".rim", &m.rim), ("_s.rim", &m.s_rim)] {
            if let Some(c) = c {
                out.push((format!("module:{name}{suffix}"), c));
            }
        }
    }
    for (n, c) in &inv.lips {
        out.push((format!("lips:{n}.mod"), c));
    }
    for (n, c) in &inv.rims {
        out.push((format!("rims:{n}.rim"), c));
    }
    for (n, c) in &inv.packs {
        out.push((format!("pack:{n}"), c));
    }
    if let Some(c) = &inv.patch {
        out.push(("patch.erf".to_owned(), c));
    }
    out
}

// ------------------------------------------------------------------ probes --

fn p_types(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "== P-TYPES: type ids across chitin and every capsule (T1) =="
    );
    for inv in invs {
        let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
        for k in inv.chitin.keys() {
            *counts.entry(k.restype.id()).or_insert(0) += 1;
        }
        let chitin_ids: BTreeSet<u16> = counts.keys().copied().collect();
        let mut capsule_entries = 0;
        for (_, c) in all_capsules(inv) {
            capsule_entries += c.entries;
            for k in c.keys.keys() {
                *counts.entry(k.restype.id()).or_insert(0) += 1;
            }
        }
        let unknown: Vec<String> = counts
            .iter()
            .filter(|(id, _)| !ResourceType::from_id(**id).is_known())
            .map(|(id, n)| format!("#{id}:{n}"))
            .collect();
        let _ = writeln!(
            out,
            "[{}] distinct type ids: {} (chitin alone: {}); capsule entries: {}; ids not in the registry: {}",
            inv.label,
            counts.len(),
            chitin_ids.len(),
            capsule_entries,
            if unknown.is_empty() {
                "none".to_owned()
            } else {
                unknown.join(" ")
            }
        );
        let all: Vec<String> = counts
            .iter()
            .map(|(id, n)| format!("{}:{n}", ResourceType::from_id(*id)))
            .collect();
        let _ = writeln!(
            out,
            "[{}] histogram (distinct keys per container, summed): {}",
            inv.label,
            all.join(" ")
        );
    }
}

fn p_keydup(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-KEYDUP: duplicate (resref, type) keys in chitin.key (O5) =="
    );
    for inv in invs {
        let _ = writeln!(
            out,
            "[{}] BIFs: {}  KEY entries: {}  distinct keys: {}  duplicated keys: {}  extra entries: {}",
            inv.label,
            inv.bif_count,
            inv.key_entries,
            inv.chitin.len(),
            inv.key_dup_keys,
            inv.key_dup_extra
        );
    }
}

fn p_capdup(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-CAPDUP: duplicate keys inside one ERF/RIM (O15) =="
    );
    for inv in invs {
        let mut classes: BTreeMap<&str, (usize, usize, usize, usize)> = BTreeMap::new();
        for (name, c) in all_capsules(inv) {
            let class = if name.starts_with("module:") && name.ends_with(".mod") {
                "module .mod"
            } else if name.starts_with("module:") && name.ends_with("_s.rim") {
                "module _s.rim"
            } else if name.starts_with("module:") {
                "module .rim"
            } else if name.starts_with("lips:") {
                "lips"
            } else if name.starts_with("rims:") {
                "rims"
            } else if name.starts_with("pack:") {
                "texture packs"
            } else {
                "patch.erf"
            };
            let e = classes.entry(class).or_insert((0, 0, 0, 0));
            e.0 += 1;
            e.1 += c.entries;
            e.2 += usize::from(c.dup_keys > 0);
            e.3 += c.dup_extra;
        }
        for (class, (containers, entries, with_dups, extra)) in classes {
            let _ = writeln!(
                out,
                "[{}] {class:<14} containers: {containers:>4}  entries: {entries:>7}  containers with duplicates: {with_dups}  extra entries: {extra}",
                inv.label
            );
        }
    }
}

fn p_patchkeys(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-PATCHKEYS: patch.erf against chitin (O4, O13) =="
    );
    for inv in invs {
        let Some(patch) = &inv.patch else {
            let _ = writeln!(out, "[{}] no patch.erf", inv.label);
            continue;
        };
        let o = overlap(&patch.keys, &inv.chitin);
        let _ = writeln!(
            out,
            "[{}] patch.erf entries: {}  keys in chitin: {} (same size: {})  types: {}",
            inv.label,
            patch.entries,
            o.common,
            o.same_size,
            fmt_hist(&hist(patch.keys.keys()))
        );
        let _ = writeln!(
            out,
            "[{}] overlap by type: {}",
            inv.label,
            fmt_hist(&o.by_type)
        );
    }
}

fn p_packs(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-PACKTYPES / P-TEXOVERLAP: texture packs (O6, O13) =="
    );
    for inv in invs {
        for (name, c) in &inv.packs {
            let o = overlap(&c.keys, &inv.chitin);
            let _ = writeln!(
                out,
                "[{}] pack {name:<4} entries: {:>6}  types: {}  keys also in chitin: {} (same size {})",
                inv.label,
                c.entries,
                fmt_hist(&hist(c.keys.keys())),
                o.common,
                o.same_size
            );
        }
        let names: Vec<&String> = inv.packs.keys().collect();
        for (i, a) in names.iter().enumerate() {
            for b in &names[i + 1..] {
                let o = overlap(&inv.packs[*a].keys, &inv.packs[*b].keys);
                let _ = writeln!(
                    out,
                    "[{}] overlap {a} x {b}: {} keys (same size {})",
                    inv.label, o.common, o.same_size
                );
            }
        }
    }
}

fn p_rims(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(out, "\n== P-RIMS: rims/*.rim (O8) ==");
    for inv in invs {
        let elsewhere_base = merge_all(
            inv.patch
                .iter()
                .map(|p| &p.keys)
                .chain(inv.packs.values().map(|c| &c.keys))
                .chain(std::iter::once(&inv.chitin)),
        );
        for (name, c) in &inv.rims {
            let o = overlap(&c.keys, &inv.chitin);
            let others = merge_all(
                inv.rims
                    .iter()
                    .filter(|(n, _)| *n != name)
                    .map(|(_, c)| &c.keys),
            );
            let o_other = overlap(&c.keys, &others);
            let o_else = overlap(&c.keys, &elsewhere_base);
            let mut same_sha = 0;
            let mut differs: BTreeMap<ResourceType, usize> = BTreeMap::new();
            for k in c.keys.keys().filter(|k| inv.chitin.contains_key(*k)) {
                let a = c.provider.read(k).ok().flatten();
                let b = inv.chitin_read(k);
                if a.is_some() && a == b {
                    same_sha += 1;
                } else {
                    *differs.entry(k.restype).or_insert(0) += 1;
                }
            }
            let _ = writeln!(
                out,
                "[{}] rims/{name:<14} entries: {:>5}  types: {}  in chitin: {} (same size {}, byte-identical {same_sha}, bytes differ by type: {})  in other rims: {}  absent from chitin/patch/packs: {}",
                inv.label,
                c.entries,
                fmt_hist(&hist(c.keys.keys())),
                o.common,
                o.same_size,
                fmt_hist(&differs),
                o_other.common,
                c.keys.len() - o_else.common
            );
        }
        // Keys that exist only in rims/miniglobal or rims/subglobal.
        let ten: Vec<&str> = [
            "mainmenu",
            "mainmenudx",
            "legal",
            "legaldx",
            "global",
            "subglobaldx",
            "miniglobaldx",
            "globaldx",
            "chargen",
            "chargendx",
        ]
        .to_vec();
        let ten_keys = merge_all(
            inv.rims
                .iter()
                .filter(|(n, _)| ten.contains(&n.as_str()))
                .map(|(_, c)| &c.keys),
        );
        for extra in ["miniglobal", "subglobal"] {
            if let Some(c) = inv.rims.get(extra) {
                let in_ten = overlap(&c.keys, &ten_keys).common;
                let in_chitin = overlap(&c.keys, &inv.chitin).common;
                let unique = c
                    .keys
                    .keys()
                    .filter(|k| !ten_keys.contains_key(*k) && !inv.chitin.contains_key(*k))
                    .count();
                let _ = writeln!(
                    out,
                    "[{}] rims/{extra}: keys in the ten X files: {in_ten}; in chitin: {in_chitin}; in neither: {unique}",
                    inv.label
                );
            }
        }
    }
}

fn p_lips(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(out, "\n== P-LIPKEYS: lips/*.mod (O9) ==");
    for inv in invs {
        let mut seen: BTreeMap<ResourceKey, usize> = BTreeMap::new();
        let mut loc_entries = 0;
        let mut loc_count = 0;
        let mut loc_types: BTreeMap<ResourceType, usize> = BTreeMap::new();
        for (name, c) in &inv.lips {
            for k in c.keys.keys() {
                *seen.entry(*k).or_insert(0) += 1;
            }
            if name.ends_with("_loc") {
                loc_count += 1;
                loc_entries += c.entries;
                for (t, n) in hist(c.keys.keys()) {
                    *loc_types.entry(t).or_insert(0) += n;
                }
            } else {
                let _ = writeln!(
                    out,
                    "[{}] lips/{name:<14} entries: {:>5}  types: {}",
                    inv.label,
                    c.entries,
                    fmt_hist(&hist(c.keys.keys()))
                );
            }
        }
        let cross = seen.values().filter(|n| **n > 1).count();
        let all_lips = merge_all(inv.lips.values().map(|c| &c.keys));
        let o_chitin = overlap(&all_lips, &inv.chitin);
        let mut module_union = KeySizes::new();
        for m in inv.modules.values() {
            for c in [&m.mod_, &m.rim, &m.s_rim].into_iter().flatten() {
                for (k, s) in &c.keys {
                    module_union.entry(*k).or_insert(*s);
                }
            }
        }
        let o_mod = overlap(&all_lips, &module_union);
        let o_ovr = overlap(&all_lips, &inv.override_keys);
        let _ = writeln!(
            out,
            "[{}] module _loc archives: {loc_count}, entries {loc_entries}, types {}",
            inv.label,
            fmt_hist(&loc_types)
        );
        let _ = writeln!(
            out,
            "[{}] distinct lip-archive keys: {}  keys in 2+ lip archives: {cross}  also in chitin: {}  also in a module capsule: {}  also in Override: {}",
            inv.label,
            seen.len(),
            o_chitin.common,
            o_mod.common,
            o_ovr.common
        );

        // Do the copies of a key agree byte for byte? (decides whether the
        // order of lip archives, or of lips against module capsules, shows.)
        let mut copies: BTreeMap<ResourceKey, Vec<String>> = BTreeMap::new();
        for c in inv.lips.values() {
            for k in c.keys.keys() {
                if let Ok(Some(bytes)) = c.provider.read(k) {
                    copies.entry(*k).or_default().push(sha256_hex(&bytes));
                }
            }
        }
        let dup: Vec<&Vec<String>> = copies.values().filter(|v| v.len() > 1).collect();
        let dup_identical = dup.iter().filter(|v| v.iter().all(|h| *h == v[0])).count();
        let _ = writeln!(
            out,
            "[{}] lip keys in 2+ lip archives: {}, of which every copy is byte-identical: {dup_identical}, copies differ: {}",
            inv.label,
            dup.len(),
            dup.len() - dup_identical
        );
        let (mut pairs, mut same, mut differ) = (0, 0, 0);
        for m in inv.modules.values() {
            for cap in [&m.mod_, &m.rim, &m.s_rim].into_iter().flatten() {
                for k in cap.keys.keys() {
                    if let Some(lip_hashes) = copies.get(k) {
                        pairs += 1;
                        let bytes = cap.provider.read(k).ok().flatten().map(|b| sha256_hex(&b));
                        if bytes.as_ref().is_some_and(|h| lip_hashes.contains(h)) {
                            same += 1;
                        } else {
                            differ += 1;
                        }
                    }
                }
            }
        }
        let _ = writeln!(
            out,
            "[{}] (module capsule entry, lip key) pairs: {pairs}; the capsule's bytes equal a lip archive copy: {same}; differ from every copy: {differ}",
            inv.label
        );
    }
}

fn p_wavdup(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-WAVDUP: loose stream wav against chitin (O10) =="
    );
    for inv in invs {
        let mut all_loose: BTreeMap<ResourceKey, u64> = BTreeMap::new();
        for (dir, keys) in &inv.streams {
            let o = overlap(keys, &inv.chitin);
            let _ = writeln!(
                out,
                "[{}] {dir:<12} loose keys: {:>6}  also in chitin: {} (same size {})",
                inv.label,
                keys.len(),
                o.common,
                o.same_size
            );
            for (k, s) in keys {
                all_loose.entry(*k).or_insert(*s);
            }
        }
        let o = overlap(&all_loose, &inv.chitin);
        let _ = writeln!(
            out,
            "[{}] all stream dirs: {} loose keys, {} also in chitin",
            inv.label,
            all_loose.len(),
            o.common
        );
        // Size difference (chitin minus loose) of the keys held both ways.
        let mut deltas: BTreeMap<i64, usize> = BTreeMap::new();
        for (k, loose) in &all_loose {
            if let Some(c) = inv.chitin.get(k) {
                let delta = i64::try_from(*c).unwrap_or(i64::MAX)
                    - i64::try_from(*loose).unwrap_or(i64::MAX);
                *deltas.entry(delta).or_insert(0) += 1;
            }
        }
        let mut by_count: Vec<(i64, usize)> = deltas.into_iter().collect();
        by_count.sort_by_key(|(d, n)| (std::cmp::Reverse(*n), *d));
        let _ = writeln!(
            out,
            "[{}] size delta (chitin - loose) of the {} keys held both ways, most common first: {}",
            inv.label,
            o.common,
            by_count
                .iter()
                .take(6)
                .map(|(d, n)| format!("{d:+}:{n}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

fn p_rimdisjoint(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-RIMDISJOINT: module X.rim against X_s.rim (O11) =="
    );
    for inv in invs {
        let mut both = 0;
        let mut overlapping_modules = 0;
        let mut overlap_keys = 0;
        let mut same_size = 0;
        let mut by_type: BTreeMap<ResourceType, usize> = BTreeMap::new();
        let mut names = Vec::new();
        for (name, m) in &inv.modules {
            if let (Some(rim), Some(s)) = (&m.rim, &m.s_rim) {
                both += 1;
                let o = overlap(&rim.keys, &s.keys);
                if o.common > 0 {
                    overlapping_modules += 1;
                    overlap_keys += o.common;
                    same_size += o.same_size;
                    for (t, n) in o.by_type {
                        *by_type.entry(t).or_insert(0) += n;
                    }
                    names.push(format!("{name}:{}", o.common));
                }
            }
        }
        let _ = writeln!(
            out,
            "[{}] modules with both: {both}  with overlapping keys: {overlapping_modules}  overlapping keys: {overlap_keys} (same size {same_size})  by type: {}",
            inv.label,
            fmt_hist(&by_type)
        );
        if !names.is_empty() {
            let _ = writeln!(
                out,
                "[{}] overlap per module: {}",
                inv.label,
                names.join(" ")
            );
        }
    }
}

fn p_modsuper(out: &mut String, invs: &[&Inventory]) {
    let _ = writeln!(
        out,
        "\n== P-MODSUPER: each .mod against its X.rim union X_s.rim (O3) =="
    );
    for inv in invs {
        let mut mods = 0;
        let mut without_pair = 0;
        let mut with_missing = 0;
        let mut missing_total = 0;
        let mut missing_types: BTreeMap<ResourceType, usize> = BTreeMap::new();
        let mut extra_total = 0;
        let mut extra_types: BTreeMap<ResourceType, usize> = BTreeMap::new();
        let mut common_total = 0;
        let mut size_differs = 0;
        let mut size_differs_types: BTreeMap<ResourceType, usize> = BTreeMap::new();
        let mut identical_modules = 0;
        let mut missing_names = Vec::new();
        let mut missing_elsewhere = 0;
        for (name, m) in &inv.modules {
            let Some(md) = &m.mod_ else { continue };
            mods += 1;
            if m.rim.is_none() && m.s_rim.is_none() {
                without_pair += 1;
                continue;
            }
            let pair = Inventory::pair_keys(m);
            let mut missing = 0;
            let mut differs = 0;
            for (k, s) in &pair {
                match md.keys.get(k) {
                    None => {
                        missing += 1;
                        *missing_types.entry(k.restype).or_insert(0) += 1;
                        // Would another layer still serve it?
                        let served_elsewhere = inv.override_keys.contains_key(k)
                            || inv.patch.as_ref().is_some_and(|p| p.keys.contains_key(k))
                            || inv.packs.values().any(|c| c.keys.contains_key(k))
                            || inv.rims.values().any(|c| c.keys.contains_key(k))
                            || inv.chitin.contains_key(k);
                        missing_elsewhere += usize::from(served_elsewhere);
                    }
                    Some(ms) => {
                        common_total += 1;
                        if ms != s {
                            differs += 1;
                            *size_differs_types.entry(k.restype).or_insert(0) += 1;
                        }
                    }
                }
            }
            let extra = md.keys.keys().filter(|k| !pair.contains_key(*k)).count();
            for k in md.keys.keys().filter(|k| !pair.contains_key(*k)) {
                *extra_types.entry(k.restype).or_insert(0) += 1;
            }
            missing_total += missing;
            extra_total += extra;
            size_differs += differs;
            if missing > 0 {
                with_missing += 1;
                missing_names.push(format!("{name}:{missing}"));
            }
            if missing == 0 && extra == 0 && differs == 0 {
                identical_modules += 1;
            }
        }
        if mods == 0 {
            let _ = writeln!(out, "[{}] no .mod files", inv.label);
            continue;
        }
        let _ = writeln!(
            out,
            "[{}] .mod files: {mods} (without a rim pair: {without_pair})  mods missing some pair key: {with_missing}  pair keys missing from the .mod: {missing_total} by type {} (of those still served by Override, patch, a pack, a global rim or chitin: {missing_elsewhere})",
            inv.label,
            fmt_hist(&missing_types)
        );
        let _ = writeln!(
            out,
            "[{}] keys only in the .mod: {extra_total} by type {}  common keys: {common_total}, of which size differs: {size_differs} by type {}  mods with identical key set and sizes: {identical_modules}",
            inv.label,
            fmt_hist(&extra_types),
            fmt_hist(&size_differs_types)
        );
        if !missing_names.is_empty() {
            let _ = writeln!(
                out,
                "[{}] modules missing keys: {}",
                inv.label,
                missing_names.join(" ")
            );
        }
    }
}

fn p_ovrmod(out: &mut String, vanilla: &Inventory, k1cp: &Inventory) {
    let _ = writeln!(
        out,
        "\n== P-OVRMOD: K1CP Override keys against module capsules (O1) =="
    );
    let ovr = &k1cp.override_keys;
    let _ = writeln!(
        out,
        "K1CP Override keys: {}  by type: {}",
        ovr.len(),
        fmt_hist(&hist(ovr.keys()))
    );
    let override_dir = k1cp.override_dir.as_ref();

    // Against the vanilla module pairs (X.rim union X_s.rim).
    let mut key_modules: BTreeMap<ResourceKey, usize> = BTreeMap::new();
    let mut per_module: Vec<(String, usize)> = Vec::new();
    let mut pairs = 0;
    let mut same_size_pairs = 0;
    let mut same_hash_pairs = 0;
    for (name, m) in &vanilla.modules {
        let pair = Inventory::pair_keys(m);
        let mut count = 0;
        for (k, osize) in ovr {
            if let Some(msize) = pair.get(k) {
                count += 1;
                pairs += 1;
                *key_modules.entry(*k).or_insert(0) += 1;
                if msize == osize {
                    same_size_pairs += 1;
                    if let (Some(od), Some(provider)) = (override_dir, module_provider_for(m, k))
                        && let (Ok(Some(a)), Ok(Some(b))) = (od.read(k), provider.read(k))
                        && sha256_hex(&a) == sha256_hex(&b)
                    {
                        same_hash_pairs += 1;
                    }
                }
            }
        }
        if count > 0 {
            per_module.push((name.clone(), count));
        }
    }
    let _ = writeln!(
        out,
        "vs vanilla module pairs: Override keys present in at least one module: {}  (module, key) pairs: {pairs}  modules involved: {}  same size: {same_size_pairs}  same sha256: {same_hash_pairs}",
        key_modules.len(),
        per_module.len()
    );
    let _ = writeln!(out, "  by type: {}", fmt_hist(&hist(key_modules.keys())));
    let mut per_module_hist: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, n) in &per_module {
        *per_module_hist.entry(*n).or_insert(0) += 1;
    }
    let _ = writeln!(
        out,
        "  modules by number of intersecting Override keys: {}",
        per_module_hist
            .iter()
            .map(|(n, m)| format!("{n}:{m}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let _ = writeln!(
        out,
        "  per module: {}",
        per_module
            .iter()
            .map(|(n, c)| format!("{n}:{c}"))
            .collect::<Vec<_>>()
            .join(" ")
    );

    // Against the K1CP .mod capsules.
    let mut mod_pairs = 0;
    let mut mod_same_size = 0;
    let mut mod_same_hash = 0;
    let mut mod_keys: BTreeSet<ResourceKey> = BTreeSet::new();
    let mut mod_modules = 0;
    for m in k1cp.modules.values() {
        let Some(md) = &m.mod_ else { continue };
        let mut hit = false;
        for (k, osize) in ovr {
            if let Some(msize) = md.keys.get(k) {
                hit = true;
                mod_pairs += 1;
                mod_keys.insert(*k);
                if msize == osize {
                    mod_same_size += 1;
                    if let Some(od) = override_dir
                        && let (Ok(Some(a)), Ok(Some(b))) = (od.read(k), md.provider.read(k))
                        && sha256_hex(&a) == sha256_hex(&b)
                    {
                        mod_same_hash += 1;
                    }
                }
            }
        }
        mod_modules += usize::from(hit);
    }
    let _ = writeln!(
        out,
        "vs K1CP .mod capsules: Override keys also in a .mod: {}  (module, key) pairs: {mod_pairs}  mods involved: {mod_modules}  same size: {mod_same_size}  same sha256: {mod_same_hash}  by type: {}",
        mod_keys.len(),
        fmt_hist(&hist(mod_keys.iter()))
    );

    // Against everything else (informational).
    let o_chitin = overlap(ovr, &k1cp.chitin);
    let patch = k1cp.patch.as_ref().map(|p| overlap(ovr, &p.keys).common);
    let packs = merge_all(k1cp.packs.values().map(|c| &c.keys));
    let o_packs = overlap(ovr, &packs);
    let _ = writeln!(
        out,
        "vs other layers: in chitin {} (same size {}) by type {}; in patch.erf {}; in any texture pack {}",
        o_chitin.common,
        o_chitin.same_size,
        fmt_hist(&o_chitin.by_type),
        patch.map_or_else(|| "n/a".to_owned(), |n| n.to_string()),
        o_packs.common
    );
    let _ = writeln!(
        out,
        "Override keys found nowhere else (chitin, any module capsule, patch, packs): {}",
        ovr.keys()
            .filter(|k| {
                !k1cp.chitin.contains_key(*k)
                    && !k1cp.modules.values().any(|m| {
                        [&m.mod_, &m.rim, &m.s_rim]
                            .into_iter()
                            .flatten()
                            .any(|c| c.keys.contains_key(*k))
                    })
                    && !k1cp.patch.as_ref().is_some_and(|p| p.keys.contains_key(*k))
                    && !packs.contains_key(*k)
            })
            .count()
    );
}

/// The vanilla-style provider (`_s.rim` first, then `.rim`) that holds `key`.
fn module_provider_for<'a>(
    m: &'a ModuleCaps,
    key: &ResourceKey,
) -> Option<&'a Arc<ArchiveProvider>> {
    [&m.s_rim, &m.rim]
        .into_iter()
        .flatten()
        .find(|c| c.keys.contains_key(key))
        .map(|c| &c.provider)
}

/// Runs every probe over the vanilla and K1CP reference installs of `config`.
///
/// # Errors
///
/// A missing install, or a container that cannot be read.
pub fn run_all(config: &ResolvedConfig) -> anyhow::Result<String> {
    let vanilla_root = config.install_root(ProfileId::K1Vanilla);
    let k1cp_root = config.install_root(ProfileId::K1Patched);
    let vanilla = Inventory::load("k1-vanilla", vanilla_root)
        .with_context(|| format!("cannot inventory {}", vanilla_root.display()))?;
    let k1cp = Inventory::load("k1-patched", k1cp_root)
        .with_context(|| format!("cannot inventory {}", k1cp_root.display()))?;
    Ok(render(&vanilla, &k1cp))
}

fn render(vanilla: &Inventory, k1cp: &Inventory) -> String {
    let both = [vanilla, k1cp];
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Content probes (specs/resources.md section 7.2). Counts only; no names, no content.\n"
    );
    p_types(&mut out, &both);
    p_keydup(&mut out, &both);
    p_capdup(&mut out, &both);
    p_patchkeys(&mut out, &both);
    p_packs(&mut out, &both);
    p_rims(&mut out, &both);
    p_lips(&mut out, &both);
    p_wavdup(&mut out, &both);
    p_rimdisjoint(&mut out, &both);
    p_modsuper(&mut out, &both);
    p_ovrmod(&mut out, vanilla, k1cp);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::rim::Rim;

    fn write_install(root: &Path, override_files: &[(&str, &[u8])], mod_has_b: bool) {
        std::fs::create_dir_all(root.join("modules")).unwrap();
        std::fs::create_dir_all(root.join("Override")).unwrap();
        std::fs::write(
            root.join("chitin.key"),
            KeyFile::default().to_bytes().unwrap(),
        )
        .unwrap();
        let mut rim = Rim::default();
        rim.push(ResRef16::new("a").unwrap(), 2027, b"AAA".to_vec());
        rim.push(ResRef16::new("b").unwrap(), 2027, b"BBB".to_vec());
        std::fs::write(root.join("modules/m01.rim"), rim.to_bytes().unwrap()).unwrap();
        let mut s = Rim::default();
        s.push(ResRef16::new("c").unwrap(), 2010, b"CCC".to_vec());
        s.push(ResRef16::new("a").unwrap(), 2027, b"AAA".to_vec());
        std::fs::write(root.join("modules/m01_s.rim"), s.to_bytes().unwrap()).unwrap();
        let mut md = Erf::new(ErfKind::Mod);
        md.push(ResRef16::new("a").unwrap(), 2027, b"AAA".to_vec());
        md.push(ResRef16::new("c").unwrap(), 2010, b"CCCC".to_vec());
        if mod_has_b {
            md.push(ResRef16::new("b").unwrap(), 2027, b"BBB".to_vec());
        }
        std::fs::write(root.join("modules/m01.mod"), md.to_bytes().unwrap()).unwrap();
        for (name, bytes) in override_files {
            std::fs::write(root.join("Override").join(name), bytes).unwrap();
        }
    }

    #[test]
    fn probes_count_overlaps_supersets_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let v = dir.path().join("k1-vanilla");
        let k = dir.path().join("k1-patched");
        write_install(&v, &[], false);
        write_install(&k, &[("a.utc", b"AAA"), ("zzz.2da", b"Z")], false);
        let vi = Inventory::load("k1-vanilla", &v).unwrap();
        let ki = Inventory::load("k1-patched", &k).unwrap();
        let text = render(&vi, &ki);
        // The .mod lacks `b` (one missing key) and has `c` with another size.
        assert!(
            text.contains("pair keys missing from the .mod: 1"),
            "{text}"
        );
        assert!(text.contains("size differs: 1"), "{text}");
        // a.utc is in the module pair with the same size and the same bytes.
        assert!(
            text.contains("present in at least one module: 1  (module, key) pairs: 1"),
            "{text}"
        );
        assert!(text.contains("same sha256: 1"), "{text}");
        // rim and _s.rim overlap on `a`.
        assert!(text.contains("overlapping keys: 1"), "{text}");
        assert!(text.contains("duplicated keys: 0"), "{text}");
        // A superset mod is detected as such.
        let k2 = dir.path().join("k2");
        write_install(&k2, &[], true);
        let k2i = Inventory::load("k1-patched", &k2).unwrap();
        assert!(render(&vi, &k2i).contains("pair keys missing from the .mod: 0"));
    }
}
