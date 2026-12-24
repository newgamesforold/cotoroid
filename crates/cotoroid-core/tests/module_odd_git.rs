// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! GIT entries the module loader meets in shipped KotOR II content and must
//! not refuse a module over: a placeable whose template field holds a name
//! longer than 16 bytes (no valid resref, rule N3) and a list entry that is
//! an empty struct. The synthetic module with its GIT edited; no game
//! content.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{LoadedModule, load_module};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_resources::{
    GameId, MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

/// The synthetic module with its GIT passed through `edit`.
fn load_with_git(edit: impl FnOnce(&mut Gff)) -> LoadedModule {
    load_for(GameId::K1, edit)
}

/// As [`load_with_git`], for `game`; the first placeable's template is also
/// there under a name of 16 bytes.
fn load_for(game: GameId, edit: impl FnOnce(&mut Gff)) -> LoadedModule {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    let placeable = files["syn_p.utp"].clone();
    files.insert("syn_placeable_xy.utp".to_owned(), placeable);
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&files[&name]).unwrap();
    edit(&mut git);
    files.insert(name, git.to_bytes().unwrap());
    let mut provider = MemoryProvider::new("synthetic-odd-git", ProviderKind::Override);
    for (name, bytes) in files {
        provider.push(ResourceKey::parse(&name).unwrap(), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let mut manager = ResourceManager::from_layers(layers).unwrap();
    manager.set_game_for_test(game);
    load_module(&manager, SYNTHETIC_MODULE, 1).unwrap()
}

fn list_mut<'a>(git: &'a mut Gff, label: &str) -> &'a mut Vec<Struct> {
    let field = git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == label)
        .unwrap();
    match &mut field.value {
        Value::List(l) => l,
        _ => panic!("{label} is not a list"),
    }
}

#[test]
fn a_template_name_over_16_bytes_is_listed_and_the_module_loads() {
    let plain = load_with_git(|_| {});
    let long = "syn_placeable_xyz"; // 17 bytes
    assert_eq!(long.len(), 17);
    let m = load_with_git(|git| {
        let first = &mut list_mut(git, "Placeable List")[0];
        let field = first
            .fields
            .iter_mut()
            .find(|f| f.label == "TemplateResRef")
            .unwrap();
        field.value = Value::ResRef(ResRef::new(long));
    });
    assert_eq!(m.report.template_names_invalid, vec![long.to_owned()]);
    // Not counted as missing: the report says why.
    assert_eq!(m.report.templates_missing, plain.report.templates_missing);
    assert!(plain.report.template_names_invalid.is_empty());
    // The object is still an entity, as one with a missing template is.
    assert_eq!(m.report.entities, plain.report.entities);
}

/// KotOR II reads the first 16 bytes.
#[test]
fn kotor_ii_cuts_a_template_name_over_16_bytes() {
    let long = |git: &mut Gff| {
        let first = &mut list_mut(git, "Placeable List")[0];
        let field = first
            .fields
            .iter_mut()
            .find(|f| f.label == "TemplateResRef")
            .unwrap();
        field.value = Value::ResRef(ResRef::new("syn_placeable_xyz"));
    };
    let held = |m: &LoadedModule| {
        m.world
            .module_view()
            .unwrap()
            .entities
            .iter()
            .any(|d| d.template.as_deref() == Some("syn_placeable_xy"))
    };
    let k2 = load_for(GameId::K2, long);
    assert!(k2.report.template_names_invalid.is_empty());
    assert!(held(&k2));
    assert!(!held(&load_for(GameId::K1, long)));
}

#[test]
fn an_empty_git_entry_is_skipped_and_the_module_loads() {
    let plain = load_with_git(|_| {});
    let m = load_with_git(|git| list_mut(git, "TriggerList").push(Struct::new(0)));
    assert_eq!(m.report.entities, plain.report.entities);
    assert_eq!(m.report.git_counts, plain.report.git_counts);
}
