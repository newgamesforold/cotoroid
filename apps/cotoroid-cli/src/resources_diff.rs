// SPDX-License-Identifier: GPL-3.0-or-later

//! `resources diff`: what the K1CP profile changes against the vanilla profile.
//!
//! Both profiles are opened from the configuration (`vanilla_reference`,
//! `k1cp_reference`). Two universes are compared by the **effective** winner of
//! each `(resref, type)` key, as the engine would read it:
//!
//! * **global**: every key held by any layer with no module loaded. A key whose
//!   winner is the same provider in the same non-Override layer on both sides is
//!   counted as unchanged without reading it (the same archive file);
//! * **module**: for each module of either install, every key of the module's
//!   live capsule (`.mod`, or `_s.rim` + `.rim`) and of its `lips/X_loc.mod`, with
//!   that module current. Winners are always read and hashed.
//!
//! Output is counts and (with `--list-types`) the resrefs of the added, changed
//! and removed keys of the chosen types. No content and no hashes are printed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::Context;
use cotoroid_resources::{
    ContentProfile, ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType, StackOptions,
};

use crate::resources_cmd::sha256_hex;

/// How a key differs between the two profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Same winner bytes.
    Same,
    /// Both hold it; the bytes differ.
    Changed,
    /// Only the second profile holds it.
    Added,
    /// Only the first profile holds it.
    Removed,
}

/// Counts per class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Same bytes.
    pub same: usize,
    /// Different bytes.
    pub changed: usize,
    /// Only in the second profile.
    pub added: usize,
    /// Only in the first profile.
    pub removed: usize,
}

impl Counts {
    fn bump(&mut self, class: Class) {
        match class {
            Class::Same => self.same += 1,
            Class::Changed => self.changed += 1,
            Class::Added => self.added += 1,
            Class::Removed => self.removed += 1,
        }
    }

    fn add(&mut self, other: Self) {
        self.same += other.same;
        self.changed += other.changed;
        self.added += other.added;
        self.removed += other.removed;
    }
}

/// The comparison of one universe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Counts by resource type.
    pub by_type: BTreeMap<ResourceType, Counts>,
    /// Keys that are not `Same`, with their class.
    pub differing: BTreeMap<ResourceKey, Class>,
}

impl Tally {
    /// Totals over all types.
    #[must_use]
    pub fn total(&self) -> Counts {
        let mut t = Counts::default();
        for c in self.by_type.values() {
            t.add(*c);
        }
        t
    }

    fn record(&mut self, key: ResourceKey, class: Class) {
        self.by_type.entry(key.restype).or_default().bump(class);
        if class != Class::Same {
            self.differing.insert(key, class);
        }
    }
}

/// One module's comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDiff {
    /// Live capsule of the first profile (`.mod` or `.rim`), if the module exists there.
    pub first_capsule: Option<String>,
    /// Live capsule of the second profile.
    pub second_capsule: Option<String>,
    /// The comparison.
    pub tally: Tally,
}

/// The whole comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    /// Keys in the global universe of each profile.
    pub global_keys: (usize, usize),
    /// Global comparison.
    pub global: Tally,
    /// Per-module comparisons, by module name.
    pub modules: BTreeMap<String, ModuleDiff>,
}

fn classify(
    first: &ResourceManager,
    second: &ResourceManager,
    key: &ResourceKey,
    trust_same_provider: bool,
) -> anyhow::Result<Option<Class>> {
    let a = first.lookup(key)?;
    let b = second.lookup(key)?;
    Ok(match (a, b) {
        (None, None) => None,
        (Some(_), None) => Some(Class::Removed),
        (None, Some(_)) => Some(Class::Added),
        (Some(a), Some(b)) => {
            if trust_same_provider
                && a.provider == b.provider
                && a.kind == b.kind
                && a.kind != ProviderKind::Override
            {
                Some(Class::Same)
            } else {
                let ha = first
                    .read_from(&a.provider, &a.key)?
                    .map(|v| sha256_hex(&v));
                let hb = second
                    .read_from(&b.provider, &b.key)?
                    .map(|v| sha256_hex(&v));
                // An entry neither side can read is reported as changed: it is not known to be equal.
                Some(if ha.is_some() && ha == hb {
                    Class::Same
                } else {
                    Class::Changed
                })
            }
        }
    })
}

fn module_keys(manager: &ResourceManager) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for kind in [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips] {
        for p in manager.layer(kind) {
            keys.extend(p.keys()?);
        }
    }
    Ok(keys)
}

fn capsule_name(manager: &ResourceManager) -> Option<String> {
    manager
        .layer(ProviderKind::ModuleCapsule)
        .first()
        .map(|p| p.id().as_str().to_owned())
}

fn capsule_ext(capsule: Option<&str>) -> String {
    capsule
        .and_then(|s| s.rsplit('.').next())
        .unwrap_or("-")
        .to_owned()
}

/// Compares two profiles.
///
/// # Errors
///
/// Opening errors; an unreadable module capsule.
pub fn compare(
    first: &ContentProfile,
    second: &ContentProfile,
    options: StackOptions,
    only_module: Option<&str>,
) -> anyhow::Result<Diff> {
    let (mut a, _) = ResourceManager::open_profile(first, options)
        .with_context(|| format!("cannot open the {} profile", first.id))?;
    let (mut b, _) = ResourceManager::open_profile(second, options)
        .with_context(|| format!("cannot open the {} profile", second.id))?;

    let mut ka: BTreeSet<ResourceKey> = BTreeSet::new();
    for p in a.providers() {
        ka.extend(p.keys()?);
    }
    let mut kb: BTreeSet<ResourceKey> = BTreeSet::new();
    for p in b.providers() {
        kb.extend(p.keys()?);
    }
    let mut global = Tally::default();
    if only_module.is_none() {
        for key in ka.union(&kb) {
            if let Some(class) = classify(&a, &b, key, true)? {
                global.record(*key, class);
            }
        }
    }

    let names_a = a.module_names()?;
    let names_b = b.module_names()?;
    let mut names: BTreeSet<ResRef> = BTreeSet::new();
    names.extend(names_a.iter().copied());
    names.extend(names_b.iter().copied());
    if let Some(m) = only_module {
        let wanted = ResRef::new(m).with_context(|| format!("`{m}` is not a module name"))?;
        names.retain(|n| *n == wanted);
    }
    let mut modules = BTreeMap::new();
    for name in &names {
        let mut keys: BTreeSet<ResourceKey> = BTreeSet::new();
        let (mut cap_a, mut cap_b) = (None, None);
        if names_a.contains(name) {
            a.set_module_by_name(Some(name))
                .with_context(|| format!("cannot load module `{name}` in {}", first.id))?;
            keys.extend(module_keys(&a)?);
            cap_a = capsule_name(&a);
        }
        if names_b.contains(name) {
            b.set_module_by_name(Some(name))
                .with_context(|| format!("cannot load module `{name}` in {}", second.id))?;
            keys.extend(module_keys(&b)?);
            cap_b = capsule_name(&b);
        }
        let mut tally = Tally::default();
        for key in &keys {
            if let Some(class) = classify(&a, &b, key, false)? {
                tally.record(*key, class);
            }
        }
        a.set_module_by_name(None)?;
        b.set_module_by_name(None)?;
        modules.insert(
            name.to_string_lossy().into_owned(),
            ModuleDiff {
                first_capsule: cap_a,
                second_capsule: cap_b,
                tally,
            },
        );
    }
    Ok(Diff {
        global_keys: (ka.len(), kb.len()),
        global,
        modules,
    })
}

fn type_rows(out: &mut String, by_type: &BTreeMap<ResourceType, Counts>) {
    let _ = writeln!(
        out,
        "  {:<6} {:>8} {:>8} {:>8} {:>8}",
        "type", "same", "changed", "added", "removed"
    );
    for (t, c) in by_type {
        if c.changed + c.added + c.removed > 0 {
            let _ = writeln!(
                out,
                "  {:<6} {:>8} {:>8} {:>8} {:>8}",
                t.to_string(),
                c.same,
                c.changed,
                c.added,
                c.removed
            );
        }
    }
}

impl Diff {
    /// Text report. `list_types` names the types whose differing resrefs are listed.
    #[must_use]
    pub fn render(&self, first: &str, second: &str, list_types: &[ResourceType]) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "compare: {first} (first) against {second} (second)");
        let g = self.global.total();
        let _ = writeln!(
            out,
            "global universe: {first} {} keys, {second} {} keys; same {}, changed {}, added {}, removed {}",
            self.global_keys.0, self.global_keys.1, g.same, g.changed, g.added, g.removed
        );
        type_rows(&mut out, &self.global.by_type);

        let both = self
            .modules
            .values()
            .filter(|m| m.first_capsule.is_some() && m.second_capsule.is_some())
            .count();
        let only_first = self
            .modules
            .values()
            .filter(|m| m.second_capsule.is_none())
            .count();
        let only_second = self
            .modules
            .values()
            .filter(|m| m.first_capsule.is_none())
            .count();
        let _ = writeln!(
            out,
            "\nmodules: {} (in both {both}, only {first} {only_first}, only {second} {only_second})",
            self.modules.len()
        );
        let mut all = Tally::default();
        let mut cap_pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
        for m in self.modules.values() {
            for (t, c) in &m.tally.by_type {
                all.by_type.entry(*t).or_default().add(*c);
            }
            *cap_pairs
                .entry((
                    capsule_ext(m.first_capsule.as_deref()),
                    capsule_ext(m.second_capsule.as_deref()),
                ))
                .or_insert(0) += 1;
        }
        for ((x, y), n) in &cap_pairs {
            let _ = writeln!(out, "capsules {first} .{x} -> {second} .{y}: {n} modules");
        }
        let t = all.total();
        let _ = writeln!(
            out,
            "module keys summed: same {}, changed {}, added {}, removed {}",
            t.same, t.changed, t.added, t.removed
        );
        type_rows(&mut out, &all.by_type);
        let _ = writeln!(
            out,
            "\n{:<12} {:>5} {:>5} {:>8} {:>8} {:>8} {:>8}",
            "module", first, second, "same", "changed", "added", "removed"
        );
        for (name, m) in &self.modules {
            let c = m.tally.total();
            let _ = writeln!(
                out,
                "{name:<12} {:>5} {:>5} {:>8} {:>8} {:>8} {:>8}",
                capsule_ext(m.first_capsule.as_deref()),
                capsule_ext(m.second_capsule.as_deref()),
                c.same,
                c.changed,
                c.added,
                c.removed
            );
        }
        if !list_types.is_empty() {
            let _ = writeln!(out, "\nlisted keys (scope class type resref):");
            let mut emit = |scope: &str, tally: &Tally| {
                for (key, class) in &tally.differing {
                    if list_types.contains(&key.restype) {
                        let _ = writeln!(
                            out,
                            "{scope} {} {} {}",
                            format!("{class:?}").to_lowercase(),
                            key.restype,
                            key.resref
                        );
                    }
                }
            };
            emit("global", &self.global);
            for (name, m) in &self.modules {
                emit(name, &m.tally);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::key::KeyFile;
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::rim::Rim;
    use cotoroid_resources::ProfileId;

    fn install(root: &std::path::Path, id: ProfileId) -> ContentProfile {
        std::fs::create_dir_all(root.join("Override")).unwrap();
        std::fs::create_dir_all(root.join("modules")).unwrap();
        std::fs::write(
            root.join("chitin.key"),
            KeyFile::default().to_bytes().unwrap(),
        )
        .unwrap();
        ContentProfile {
            id,
            install_root: root.to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        }
    }

    #[test]
    fn compares_override_and_module_capsules() {
        let dir = tempfile::tempdir().unwrap();
        let (va, ka) = (dir.path().join("v"), dir.path().join("k"));
        let vanilla = install(&va, ProfileId::K1Vanilla);
        let k1cp = install(&ka, ProfileId::K1Patched);
        // Override: same.2da equal, chg.2da differs, new.2da only in k1cp.
        std::fs::write(va.join("Override/same.2da"), b"S").unwrap();
        std::fs::write(ka.join("Override/same.2da"), b"S").unwrap();
        std::fs::write(va.join("Override/chg.2da"), b"V").unwrap();
        std::fs::write(ka.join("Override/chg.2da"), b"K").unwrap();
        std::fs::write(ka.join("Override/new.2da"), b"K").unwrap();
        // Module m01: the vanilla rim holds a and b; the k1cp mod holds a (same)
        // and c, so a is the same, b removed and c added.
        let mut rim = Rim::default();
        rim.push(ResRef16::new("a").unwrap(), 2027, b"A".to_vec());
        rim.push(ResRef16::new("b").unwrap(), 2027, b"B".to_vec());
        std::fs::write(va.join("modules/m01.rim"), rim.to_bytes().unwrap()).unwrap();
        let mut md = Erf::new(ErfKind::Mod);
        md.push(ResRef16::new("a").unwrap(), 2027, b"A".to_vec());
        md.push(ResRef16::new("c").unwrap(), 2027, b"C".to_vec());
        std::fs::write(ka.join("modules/m01.mod"), md.to_bytes().unwrap()).unwrap();

        let d = compare(&vanilla, &k1cp, StackOptions::default(), None).unwrap();
        let g = d.global.total();
        assert_eq!((g.same, g.changed, g.added, g.removed), (1, 1, 1, 0));
        let m = &d.modules["m01"];
        let c = m.tally.total();
        assert_eq!((c.same, c.changed, c.added, c.removed), (1, 0, 1, 1));
        assert_eq!(capsule_ext(m.first_capsule.as_deref()), "rim");
        assert_eq!(capsule_ext(m.second_capsule.as_deref()), "mod");
        let text = d.render(
            "k1-vanilla",
            "k1-patched",
            &[ResourceType::from_extension("2da").unwrap()],
        );
        assert!(text.contains("global changed 2da chg"));
        assert!(text.contains("global added 2da new"));
        assert!(!text.contains("same 2da"));
    }
}
