// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Which area a module entry loads when the IFO's entry area and its area
//! list disagree. The synthetic module with its IFO
//! edited; no game content.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{LoadedModule, ModuleError, load_module};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

/// The synthetic module loaded with this entry area and this area list.
fn load_with_areas(entry: &str, listed: &[&str]) -> Result<LoadedModule, ModuleError> {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    let mut ifo = Gff::parse(&files["module.ifo"]).unwrap();
    for field in &mut ifo.root.fields {
        match field.label.as_str() {
            "Mod_Entry_Area" => field.value = Value::ResRef(ResRef::new(entry)),
            "Mod_Area_list" => {
                field.value = Value::List(
                    listed
                        .iter()
                        .map(|name| {
                            let mut area = Struct::new(6);
                            area.push("Area_Name", Value::ResRef(ResRef::new(name)));
                            area
                        })
                        .collect(),
                );
            }
            _ => {}
        }
    }
    files.insert("module.ifo".to_owned(), ifo.to_bytes().unwrap());
    let mut provider = MemoryProvider::new("synthetic-entry-area", ProviderKind::Override);
    for (name, bytes) in files {
        provider.push(ResourceKey::parse(&name).unwrap(), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let manager = ResourceManager::from_layers(layers).unwrap();
    load_module(&manager, SYNTHETIC_MODULE, 1)
}

#[test]
fn an_entry_area_that_does_not_exist_gives_way_to_the_listed_one() {
    let LoadedModule { report, .. } =
        load_with_areas("no_such_area", &["nor_this", SYNTHETIC_AREA]).unwrap();
    assert_eq!(report.area, SYNTHETIC_AREA);
    assert!(
        report.notes.iter().any(|n| n.contains("no_such_area")),
        "the fallback is noted: {:?}",
        report.notes
    );
}

#[test]
fn an_entry_area_that_exists_wins_over_the_list() {
    let LoadedModule { report, .. } = load_with_areas(SYNTHETIC_AREA, &["no_such_area"]).unwrap();
    assert_eq!(report.area, SYNTHETIC_AREA);
}

#[test]
fn with_no_area_at_all_the_entry_area_is_reported_missing() {
    let error = load_with_areas("no_such_area", &["nor_this"])
        .err()
        .unwrap();
    assert!(
        matches!(&error, ModuleError::Missing { key } if key == "no_such_area.are"),
        "{error}"
    );
}
