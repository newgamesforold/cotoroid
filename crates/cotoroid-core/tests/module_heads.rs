// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Creature head models in the module descriptors (ADR-0010 amendment,
//! `specs/module-loading.md` "Creature head models"): the synthetic module's
//! only creature (`Appearance_Type` 0) is given different synthetic
//! `appearance.2da` / `heads.2da` tables and the descriptor and the report
//! are checked. No game content.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{LoadedModule, load_module};
use cotoroid_formats::mdl::synthetic::SyntheticModel;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const APPEARANCE_COLUMNS: [&str; 6] = [
    "label",
    "modeltype",
    "race",
    "modela",
    "normalhead",
    "backuphead",
];

fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap()
}

/// The synthetic module with `appearance.2da` row 0 (the creature's) and the
/// `heads.2da` replaced; `heads` of `None` removes the table.
fn load_with(appearance_row0: &[&str], heads: Option<&[&[&str]]>) -> LoadedModule {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    files.insert(
        "appearance.2da".into(),
        twoda(&APPEARANCE_COLUMNS, &[appearance_row0]),
    );
    match heads {
        Some(rows) => {
            files.insert("heads.2da".into(), twoda(&["label", "head"], rows));
        }
        None => {
            files.remove("heads.2da");
        }
    }
    for head in ["syn_h0", "syn_h1"] {
        let (mdl, mdx) = SyntheticModel::new(head).build();
        files.insert(format!("{head}.mdl"), mdl);
        files.insert(format!("{head}.mdx"), mdx);
    }
    let mut provider = MemoryProvider::new("synthetic-heads", ProviderKind::Override);
    for (name, bytes) in files {
        provider.push(ResourceKey::parse(&name).unwrap(), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let manager = ResourceManager::from_layers(layers).unwrap();
    load_module(&manager, SYNTHETIC_MODULE, 1).unwrap()
}

/// `(model, head)` of the creature.
fn creature(m: &LoadedModule) -> (Option<String>, Option<String>) {
    let view = m.world.module_view().unwrap();
    let c = view
        .entities
        .iter()
        .find(|e| e.kind == EntityKind::Creature)
        .unwrap();
    (c.model.clone(), c.head.clone())
}

const HEADS: &[&[&str]] = &[
    &["h0", "SYN_H0"],
    &["h1", "syn_h1"],
    &["gone", "syn_nohead"],
];

#[test]
fn a_split_body_gets_the_head_of_its_normalhead_row() {
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "0", "1"], Some(HEADS));
    // The resref of the heads table is lowercased at the load boundary.
    assert_eq!(creature(&m), (Some("syn_mc".into()), Some("syn_h0".into())));
    let h = &m.report.heads;
    assert_eq!((h.attached, h.via_backup, h.no_head_by_type), (1, 0, 0));
}

#[test]
fn a_full_model_has_no_head_even_when_its_row_names_one() {
    let m = load_with(&["f", "F", "syn_mc", "****", "0", "****"], Some(HEADS));
    assert_eq!(creature(&m), (Some("syn_mc".into()), None));
    assert_eq!(m.report.heads.no_head_by_type, 1);
    assert_eq!(m.report.heads.attached, 0);
}

#[test]
fn backuphead_is_used_only_when_normalhead_names_no_head() {
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "****", "1"], Some(HEADS));
    assert_eq!(creature(&m), (Some("syn_mc".into()), Some("syn_h1".into())));
    assert_eq!(m.report.heads.via_backup, 1);
    // A negative id is "no head" as well; a valid normalhead wins.
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "-1", "1"], Some(HEADS));
    assert_eq!(creature(&m).1.as_deref(), Some("syn_h1"));
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "0", "1"], Some(HEADS));
    assert_eq!(creature(&m).1.as_deref(), Some("syn_h0"));
}

#[test]
fn unusable_head_data_is_recorded_not_fatal() {
    // No head named at all.
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "****", "****"], Some(HEADS));
    assert_eq!(creature(&m), (Some("syn_mc".into()), None));
    assert_eq!(m.report.heads.no_head_row, 1);
    // A row beyond the end of heads.2da.
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "99", "****"], Some(HEADS));
    assert_eq!(creature(&m), (Some("syn_mc".into()), None));
    assert_eq!(m.report.heads.row_unusable, 1);
    // A heads.2da that is not in the stack.
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "0", "****"], None);
    assert_eq!(creature(&m), (Some("syn_mc".into()), None));
    assert_eq!(m.report.heads.row_unusable, 1);
    // A row whose model is not in the stack: the normal head is not replaced
    // by the backup one (only an absent normalhead is).
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "2", "1"], Some(HEADS));
    assert_eq!(creature(&m), (Some("syn_mc".into()), None));
    assert_eq!(m.report.heads.model_missing, 1);
    // A garbage id.
    let m = load_with(&["b", "B", "syn_md", "syn_mc", "x", "****"], Some(HEADS));
    assert_eq!(creature(&m).1, None);
}

#[test]
fn a_split_row_that_falls_back_to_its_full_model_takes_no_head() {
    // `modela` names no model in the stack: the creature shows its `race`
    // model, which has no head hook of the split body.
    let m = load_with(
        &["b", "B", "syn_md", "syn_nomodel", "0", "****"],
        Some(HEADS),
    );
    assert_eq!(creature(&m), (Some("syn_md".into()), None));
    assert_eq!(m.report.heads.attached, 0);
    assert_eq!(m.report.heads.no_head_by_type, 1);
}

#[test]
fn heads_do_not_change_the_determinism_hash() {
    // The head is a static descriptor: the snapshot (and so the hash) is the
    // same whether or not a head resolved.
    let hash =
        |m: &LoadedModule| cotoroid_core::determinism_hash(&[], &m.world.snapshot()).unwrap();
    let with = load_with(&["b", "B", "syn_md", "syn_mc", "0", "1"], Some(HEADS));
    let without = load_with(&["b", "B", "syn_md", "syn_mc", "****", "****"], Some(HEADS));
    assert_eq!(hash(&with), hash(&without));
}
