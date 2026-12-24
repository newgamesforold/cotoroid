// SPDX-License-Identifier: GPL-3.0-or-later

//! `content holders`: where an item comes from.
//!
//! Given an item tag (`--tag`) and/or template resrefs (`--template`), the
//! report finds, over the winning resources of the global stack and of each
//! module's capsules:
//!
//! - the UTI templates whose `Tag` equals the tag (case-insensitive);
//! - the UTC, UTP, UTM, UTD, UTT and GIT files that carry one of those
//!   templates (or the tag) in a resref or string field, with the field path;
//! - the NCS scripts whose bytes contain the tag or a template name
//!   (case-insensitive), so that a `CreateItemOnObject` or a tag lookup that
//!   names them can be read with `ncs run --disasm`.
//!
//! The output names resrefs, labels and counts. It prints no game text. Save
//! it under `private/logs/`, never in the repository.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::uti::Uti;
use cotoroid_resources::{
    ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType, SharedProvider, StackOptions,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content holders`.
#[derive(Debug, Args)]
pub struct HoldersArgs {
    /// An item tag to follow (case-insensitive); repeatable.
    #[arg(long, value_name = "TAG")]
    tag: Vec<String>,
    /// An item template resref to follow in addition to the ones the tags
    /// resolve to; repeatable.
    #[arg(long, value_name = "RESREF")]
    template: Vec<String>,
    /// Only this module's capsules (and the global stack).
    #[arg(long, value_name = "MODULE")]
    module: Option<String>,
}

const GFF_KINDS: [ResourceType; 7] = [
    ResourceType::Utc,
    ResourceType::Utp,
    ResourceType::Utm,
    ResourceType::Utd,
    ResourceType::Utt,
    ResourceType::Git,
    ResourceType::Uti,
];

fn keys_of(
    providers: &mut dyn Iterator<Item = &SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype == ResourceType::Ncs || GFF_KINDS.contains(&k.restype)),
        );
    }
    Ok(keys)
}

/// One scope: the global stack (`None`) or a module.
struct Scope {
    name: Option<ResRef>,
    keys: BTreeSet<ResourceKey>,
}

/// Walks a struct and records every resref or string field equal to a needle.
fn walk(
    s: &Struct,
    path: &mut Vec<String>,
    needles: &BTreeSet<String>,
    hits: &mut Vec<(String, String)>,
) {
    for f in &s.fields {
        path.push(f.label.clone());
        match &f.value {
            Value::ResRef(r) if needles.contains(&r.as_str().to_ascii_lowercase()) => {
                hits.push((path.join("/"), r.as_str().to_ascii_lowercase()));
            }
            Value::ExoString(t) if needles.contains(&t.to_ascii_lowercase()) => {
                hits.push((path.join("/"), t.to_ascii_lowercase()));
            }
            Value::Struct(inner) => walk(inner, path, needles, hits),
            Value::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    path.push(i.to_string());
                    walk(item, path, needles, hits);
                    path.pop();
                }
            }
            _ => {}
        }
        path.pop();
    }
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && hay.len() >= needle.len()
        && hay
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Runs `content holders`.
///
/// # Errors
///
/// Configuration and resource errors, or neither `--tag` nor `--template`.
pub fn run(a: &HoldersArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    anyhow::ensure!(
        !a.tag.is_empty() || !a.template.is_empty(),
        "give at least one --tag or --template"
    );
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;

    let mut scopes = vec![Scope {
        name: None,
        keys: keys_of(&mut manager.providers())?,
    }];
    let names: Vec<ResRef> = match &a.module {
        Some(m) => vec![
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ],
        None => manager.module_names()?,
    };
    for name in &names {
        manager.set_module_by_name(Some(name))?;
        let keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            keys_of(&mut layers)?
        };
        if !keys.is_empty() {
            scopes.push(Scope {
                name: Some(*name),
                keys,
            });
        }
    }
    manager.set_module_by_name(None)?;

    let tags: BTreeSet<String> = a.tag.iter().map(|t| t.to_ascii_lowercase()).collect();
    let mut templates: BTreeSet<String> =
        a.template.iter().map(|t| t.to_ascii_lowercase()).collect();

    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(out, "tags: {tags:?}");

    // Pass 1: the UTI templates with the tag.
    let _ = writeln!(out, "-- item templates (UTI) with the tag");
    let mut seen = BTreeSet::new();
    for scope in &scopes {
        manager.set_module_by_name(scope.name.as_ref())?;
        for key in scope.keys.iter().filter(|k| k.restype == ResourceType::Uti) {
            let Some(found) = manager.resolve(key)? else {
                continue;
            };
            if !seen.insert((found.provider.to_string(), key.resref.to_string())) {
                continue;
            }
            let Some(uti) = Gff::parse(&found.bytes)
                .ok()
                .and_then(|g| Uti::from_gff(&g).ok())
            else {
                continue;
            };
            let tag = uti.tag.as_deref().unwrap_or("").to_ascii_lowercase();
            if tags.contains(&tag) || templates.contains(&key.resref.to_string()) {
                let _ = writeln!(
                    out,
                    "uti {} tag {:?} base_item {} stack {:?} plot {:?} cost {:?} provider {}",
                    key.resref,
                    uti.tag.as_deref().unwrap_or(""),
                    uti.base_item,
                    uti.stack_size,
                    uti.plot,
                    uti.cost,
                    found.provider
                );
                templates.insert(key.resref.to_string());
            }
        }
    }
    let _ = writeln!(out, "templates followed: {templates:?}");

    let mut needles: BTreeSet<String> = templates.clone();
    needles.extend(tags.iter().cloned());

    // Pass 2: holders and scripts.
    let _ = writeln!(
        out,
        "-- holders (resref or string fields equal to a needle)"
    );
    let mut script_hits: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for scope in &scopes {
        manager.set_module_by_name(scope.name.as_ref())?;
        let scope_name = scope
            .name
            .as_ref()
            .map_or_else(|| "(global)".to_string(), ToString::to_string);
        for key in &scope.keys {
            let Some(found) = manager.resolve(key)? else {
                continue;
            };
            if !seen.insert((
                found.provider.to_string(),
                key.restype.extension(),
                key.resref.to_string(),
            )) {
                continue;
            }
            if key.restype == ResourceType::Ncs {
                let hit: Vec<String> = needles
                    .iter()
                    .filter(|n| contains_ci(&found.bytes, n.as_bytes()))
                    .cloned()
                    .collect();
                if !hit.is_empty() {
                    script_hits.push((scope_name.clone(), key.resref.to_string(), hit));
                }
                continue;
            }
            if key.restype == ResourceType::Uti {
                continue;
            }
            let Ok(gff) = Gff::parse(&found.bytes) else {
                continue;
            };
            let mut hits = Vec::new();
            walk(&gff.root, &mut Vec::new(), &needles, &mut hits);
            for (path, what) in hits {
                let _ = writeln!(
                    out,
                    "{scope_name} {}.{} {path} = {what}",
                    key.resref,
                    key.restype.extension().unwrap_or("?")
                );
            }
        }
    }
    manager.set_module_by_name(None)?;
    let _ = writeln!(out, "-- scripts whose bytes name a needle");
    for (scope, script, hit) in &script_hits {
        let _ = writeln!(out, "{scope} {script}.ncs names {hit:?}");
    }
    let _ = writeln!(out, "scripts: {}", script_hits.len());
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::ResRef as GffResRef;

    fn needles(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    fn entry(label: &str, value: Value) -> Struct {
        let mut s = Struct::new(0);
        s.push(label, value);
        s
    }

    #[test]
    fn a_walk_finds_resrefs_and_strings_in_nested_lists_with_their_paths() {
        let mut root = Struct::new(u32::MAX);
        root.push("Tag", Value::ExoString("Syn_Tag".to_owned()));
        root.push(
            "ItemList",
            Value::List(vec![
                entry("InventoryRes", Value::ResRef(GffResRef::new("other"))),
                entry("InventoryRes", Value::ResRef(GffResRef::new("SYN_ITEM"))),
            ]),
        );
        let mut inner = Struct::new(0);
        inner.push(
            "Deep",
            Value::List(vec![entry("Name", Value::ExoString("syn_item".to_owned()))]),
        );
        root.push("Store", Value::Struct(Box::new(inner)));
        let mut hits = Vec::new();
        walk(
            &root,
            &mut Vec::new(),
            &needles(&["syn_item", "syn_tag"]),
            &mut hits,
        );
        assert_eq!(
            hits,
            vec![
                ("Tag".to_owned(), "syn_tag".to_owned()),
                ("ItemList/1/InventoryRes".to_owned(), "syn_item".to_owned()),
                ("Store/Deep/0/Name".to_owned(), "syn_item".to_owned()),
            ]
        );
    }

    #[test]
    fn a_byte_search_ignores_case_and_an_empty_needle_matches_nothing() {
        assert!(contains_ci(b"..PTAR_Papers..", b"ptar_papers"));
        assert!(!contains_ci(b"..ptar..", b"ptar_papers"));
        assert!(!contains_ci(b"abc", b""));
        assert!(!contains_ci(b"", b"a"));
    }
}
