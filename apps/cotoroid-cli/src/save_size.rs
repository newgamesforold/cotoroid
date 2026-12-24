// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves cotoroid size PATH`: where a Cotoroid save's payload bytes go. It is
//! built on [`cotoroid_save::native::csb::size_profile`], which reads the
//! payload's own field names, so it needs no knowledge of the world's types.
//! It prints paths, byte counts and kept-module names only, never values.
//!
//! The kept modules of earlier transitions are whole worlds inside the world
//! (`world.transit.kept.{}`). The "all worlds" table folds them onto the
//! current world's paths, so `world.module` there is the module data of
//! every world in the save.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_save::native::csb::{PathSize, SizeProfile};

/// The segments that lead from a world to one of its kept worlds.
const KEPT: &str = ".transit.kept.{}";

/// What to print.
#[derive(Debug, Clone, Copy)]
pub struct SizeOptions {
    /// Deepest path printed, in segments below `world`.
    pub depth: usize,
    /// Smallest share of the payload printed, in percent.
    pub min_share: f64,
    /// How many repeated subtrees to print.
    pub repeats: usize,
    /// How many groups to print per grouped field.
    pub groups: usize,
}

impl Default for SizeOptions {
    fn default() -> Self {
        Self {
            depth: 6,
            min_share: 0.5,
            repeats: 20,
            groups: 40,
        }
    }
}

/// `path` with every kept-world step removed.
#[must_use]
pub fn fold(path: &str) -> String {
    let mut out = path.to_owned();
    while let Some(at) = out.find(KEPT) {
        out.replace_range(at..at + KEPT.len(), "");
    }
    out
}

/// The paths of every world, folded onto the current world's. The paths
/// that contain kept worlds (`world`, `world.transit`, `...kept`) are left
/// out, since their bytes would count the kept worlds twice.
#[must_use]
pub fn folded(profile: &SizeProfile) -> BTreeMap<String, PathSize> {
    let mut out: BTreeMap<String, PathSize> = BTreeMap::new();
    for (path, size) in &profile.paths {
        let f = fold(path);
        if !f.starts_with("world.") || f == "world.transit" || f.starts_with("world.transit.kept") {
            continue;
        }
        let e = out.entry(f).or_default();
        e.bytes += size.bytes;
        e.count += size.count;
    }
    out
}

fn mb(bytes: u64) -> String {
    format!("{:.2} MB", bytes as f64 / 1_000_000.0)
}

fn share(bytes: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        bytes as f64 * 100.0 / total as f64
    }
}

fn tree(
    out: &mut String,
    all: &BTreeMap<String, PathSize>,
    parent: &str,
    level: usize,
    total: u64,
    opts: &SizeOptions,
) {
    if level > opts.depth {
        return;
    }
    let prefix = format!("{parent}.");
    let mut children: Vec<(&String, &PathSize)> = all
        .range(prefix.clone()..)
        .take_while(|(p, _)| p.starts_with(&prefix))
        .filter(|(p, _)| !p[prefix.len()..].contains('.'))
        .collect();
    children.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes).then_with(|| a.0.cmp(b.0)));
    for (path, size) in children {
        let pct = share(size.bytes, total);
        if pct < opts.min_share {
            continue;
        }
        let _ = writeln!(
            out,
            "  {:>11} {:>6.2}% {:>10}  {}{}",
            mb(size.bytes),
            pct,
            size.count,
            "  ".repeat(level.saturating_sub(1)),
            &path[prefix.len()..]
        );
        tree(out, all, path, level + 1, total, opts);
    }
}

/// The report.
#[must_use]
pub fn render(profile: &SizeProfile, opts: &SizeOptions) -> String {
    let total = profile.total;
    let get = |p: &str| profile.paths.get(p).copied().unwrap_or_default();
    let mut out = String::new();
    let _ = writeln!(out, "payload {} ({total} bytes)", mb(total));
    let _ = writeln!(out, "  {:>11}  name table", mb(profile.names));
    for top in ["content", "animations", "world", "driver", "debug"] {
        let s = get(top);
        if s.count > 0 {
            let _ = writeln!(
                out,
                "  {:>11} {:>6.2}%  {top}",
                mb(s.bytes),
                share(s.bytes, total)
            );
        }
    }

    // Each world on its own: the current world without its kept worlds, and
    // every kept world (at any depth) without its own.
    let _ = writeln!(out, "\nworlds (each without the worlds kept inside it):");
    let own = |path: &str| {
        let whole = get(path).bytes;
        let kept = get(&format!("{path}.transit.kept")).bytes;
        whole.saturating_sub(kept)
    };
    let mut worlds: Vec<(String, u64)> = vec![("(current)".to_owned(), own("world"))];
    for (key, bytes) in &profile.keyed {
        let Some((map, name)) = key.rsplit_once("{=") else {
            continue;
        };
        if !map.ends_with(".transit.kept") {
            continue;
        }
        let nested = profile
            .keyed
            .iter()
            .filter(|(k, _)| k.starts_with(&format!("{map}.{{}}.transit.kept{{=")))
            .count();
        // The kept world's own bytes: its value less the worlds kept inside
        // it, which the encoding cannot tell apart by key below one level,
        // so they are only reported when there are none.
        let label = if nested == 0 {
            name.trim_end_matches('}').to_owned()
        } else {
            format!("{} (with kept worlds inside)", name.trim_end_matches('}'))
        };
        worlds.push((label, *bytes));
    }
    worlds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, bytes) in &worlds {
        let _ = writeln!(
            out,
            "  {:>11} {:>6.2}%  {name}",
            mb(*bytes),
            share(*bytes, total)
        );
    }

    let all = folded(profile);
    let _ = writeln!(
        out,
        "\nall worlds, by field (bytes, share of payload, values; >= {}%):",
        opts.min_share
    );
    tree(&mut out, &all, "world", 1, total, opts);

    let _ = writeln!(out, "\ncontent manifest, by field:");
    let content: BTreeMap<String, PathSize> = profile
        .paths
        .iter()
        .filter(|(p, _)| p.starts_with("content."))
        .map(|(p, s)| (p.clone(), *s))
        .collect();
    tree(&mut out, &content, "content", 1, total, opts);

    let _ = writeln!(
        out,
        "\nrepeated subtrees (identical bytes; groups can nest):"
    );
    let extra: u64 = profile.repeats.iter().map(|r| r.extra_bytes()).sum();
    let _ = writeln!(
        out,
        "  {} groups; {} in copies beyond the first, nested groups counted again",
        profile.repeats.len(),
        mb(extra)
    );
    for r in profile.repeats.iter().take(opts.repeats) {
        let _ = writeln!(
            out,
            "  {:>11} extra  {:>8} x {:>10} bytes  at {} path(s), first {}",
            mb(r.extra_bytes()),
            r.count,
            r.bytes,
            r.paths,
            fold(&r.first_path)
        );
    }
    render_groups(&mut out, profile, opts);
    out
}

fn render_groups(out: &mut String, profile: &SizeProfile, opts: &SizeOptions) {
    let mut by_field: BTreeMap<String, BTreeMap<String, PathSize>> = BTreeMap::new();
    for (key, size) in &profile.groups {
        let Some((field, text)) = key.split_once('=') else {
            continue;
        };
        let e = by_field
            .entry(fold(field))
            .or_default()
            .entry(text.to_owned())
            .or_default();
        e.count += size.count;
        e.bytes += size.bytes;
    }
    for (field, groups) in by_field {
        let total: u64 = groups.values().map(|g| g.bytes).sum();
        let count: u64 = groups.values().map(|g| g.count).sum();
        let _ = writeln!(
            out,
            "
grouped by {field}: {} groups, {count} structs, {}",
            groups.len(),
            mb(total)
        );
        let mut rows: Vec<(String, PathSize)> = groups.into_iter().collect();
        rows.sort_by(|a, b| b.1.bytes.cmp(&a.1.bytes).then_with(|| a.0.cmp(&b.0)));
        for (text, g) in rows.iter().take(opts.groups) {
            let _ = writeln!(
                out,
                "  {:>11} {:>6.2}% {:>10}  {text}",
                mb(g.bytes),
                share(g.bytes, profile.total),
                g.count
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_save::native::csb::{size_profile, to_vec};
    use serde::Serialize;

    #[derive(Serialize, Clone)]
    struct Transit {
        kept: BTreeMap<String, World>,
    }

    #[derive(Serialize, Clone)]
    struct World {
        module: Vec<u32>,
        tick: u64,
        transit: Transit,
    }

    #[derive(Serialize)]
    struct Body {
        content: Vec<String>,
        world: World,
    }

    fn world(n: u32, kept: BTreeMap<String, World>) -> World {
        World {
            module: (0..n).collect(),
            tick: 1,
            transit: Transit { kept },
        }
    }

    #[test]
    fn fold_removes_every_kept_step() {
        assert_eq!(
            fold("world.transit.kept.{}.transit.kept.{}.module.[]"),
            "world.module.[]"
        );
        assert_eq!(fold("world.module"), "world.module");
    }

    #[test]
    fn folded_sums_the_same_field_of_every_world() {
        let inner = world(300, BTreeMap::new());
        let mut kept = BTreeMap::new();
        kept.insert(
            "m1".to_owned(),
            world(200, [("m0".to_owned(), inner)].into()),
        );
        let body = Body {
            content: vec!["x".into()],
            world: world(100, kept),
        };
        let blob = to_vec(&body).expect("encodes");
        let p = size_profile(&blob, 64).expect("profiles");
        let f = folded(&p);
        let modules = f.get("world.module").expect("module");
        assert_eq!(modules.count, 3, "one per world");
        let each: u64 = [
            "world.module",
            "world.transit.kept.{}.module",
            "world.transit.kept.{}.transit.kept.{}.module",
        ]
        .iter()
        .map(|k| p.paths.get(*k).expect("path").bytes)
        .sum();
        assert_eq!(modules.bytes, each);
        assert!(!f.contains_key("world.transit"));
        let text = render(&p, &SizeOptions::default());
        assert!(text.contains("m1 (with kept worlds inside)"), "{text}");
        assert!(text.contains("(current)"), "{text}");
        assert!(text.contains("module"), "{text}");
    }
}
