// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Item names in the panels' adapter (protocol v20, ADR-0025 amendment 2),
//! without a Godot process, on synthetic content and a synthetic talk table:
//! the container panel, the leader's pack and the store panel carry the name
//! and description the core resolved, the opening events carry references
//! only, and a world with another talk table replays the same commands to the
//! same hash. The stepper resolves nothing: every string is the core's.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_formats::gff::{Gff, LocString, ResRef, Struct, Value};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_godot::stepper::{Stepper, StepperConfig};
use cotoroid_protocol::EntityId;
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const PLC: EntityId = EntityId::new(3, 0);
const SWORD: i32 = 0;
const MEDPAC: i32 = 1;

fn baseitems() -> Vec<u8> {
    let cols = ["label", "equipableslots", "stacking"];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for (label, slots, stack) in [("syn_sword", "0x10", "1"), ("syn_medpac", "0", "20")] {
        t.push_row(vec![
            Some(label.into()),
            Some(slots.into()),
            Some(stack.into()),
        ]);
    }
    t.to_binary().unwrap()
}

/// A template named by table entry `name` and described by `plain` (not
/// identified) and `ident` (identified).
fn uti(resref: &str, base: i32, name: u32, plain: u32, ident: u32, identified: bool) -> Vec<u8> {
    let loc = |n: u32| {
        Value::LocString(LocString {
            strref: Some(n),
            substrings: Vec::new(),
        })
    };
    let mut g = Gff::new(cotoroid_formats::gff::FileType(*b"UTI "));
    g.root
        .push("TemplateResRef", Value::ResRef(ResRef::new(resref)));
    g.root.push("BaseItem", Value::Int(base));
    g.root.push("StackSize", Value::Word(1));
    g.root.push("Cost", Value::Dword(10));
    g.root.push("AddCost", Value::Dword(0));
    g.root.push("Identified", Value::Byte(u8::from(identified)));
    g.root.push("LocalizedName", loc(name));
    g.root.push("Description", loc(plain));
    g.root.push("DescIdentified", loc(ident));
    g.root
        .push("Tag", Value::ExoString(resref.to_ascii_uppercase()));
    g.to_bytes().unwrap()
}

fn entry(resref: &str) -> Struct {
    let mut s = Struct::new(0);
    s.push("InventoryRes", Value::ResRef(ResRef::new(resref)));
    s.push("Infinite", Value::Byte(0));
    s
}

fn edit(files: &mut [(String, Vec<u8>)], name: &str, f: impl FnOnce(&mut Gff)) {
    let slot = files.iter_mut().find(|(n, _)| n == name).unwrap();
    let mut g = Gff::parse(&slot.1).unwrap();
    f(&mut g);
    slot.1 = g.to_bytes().unwrap();
}

fn set(g: &mut Gff, label: &str, value: Value) {
    if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        g.root.push(label, value);
    }
}

/// A container holding the sword (entries 1, 2, 3; identified) and a store
/// stocking the medpac (entries 4, 5, 6; not identified).
fn files() -> Vec<(String, Vec<u8>)> {
    let mut files = synthetic::module_files();
    files.push(("nwscript.nss".into(), NSS.to_vec()));
    files.push(("baseitems.2da".into(), baseitems()));
    files.push((
        "syn_sword.uti".into(),
        uti("syn_sword", SWORD, 1, 2, 3, true),
    ));
    files.push((
        "syn_medpac.uti".into(),
        uti("syn_medpac", MEDPAC, 4, 5, 6, false),
    ));
    edit(&mut files, "syn_p.utp", |g| {
        set(g, "Useable", Value::Byte(1));
        set(g, "HasInventory", Value::Byte(1));
        set(g, "ItemList", Value::List(vec![entry("syn_sword")]));
    });
    edit(&mut files, "syn_m.utm", |g| {
        set(g, "BuySellFlag", Value::Byte(3));
        set(g, "ItemList", Value::List(vec![entry("syn_medpac")]));
    });
    files
}

fn talk(language: u32, prefix: &str) -> Arc<TalkTable> {
    let mut tlk = Tlk::new(language);
    for n in 0..=6 {
        tlk.push(TlkRecord::with_text(&format!("{prefix} {n}")).unwrap());
    }
    Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

fn world(table: Option<Arc<TalkTable>>) -> World {
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in &files() {
        p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    let mut w = load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("module")
        .world;
    if let Some(t) = table {
        w.attach_talk_table(t);
    }
    let store = w.store_entities()[0];
    assert!(w.open_store(store, None, 0, 0));
    w
}

fn stepper(table: Option<Arc<TalkTable>>) -> Stepper {
    Stepper::with_world(
        world(table),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

/// Opens the container and takes everything into the leader's pack.
fn take_everything(s: &mut Stepper) {
    let index = s.index_of(PLC).expect("container index");
    s.interact(index).expect("queued");
    for _ in 0..600 {
        s.advance(DT);
        if s.container_shown().is_some() {
            break;
        }
    }
    assert!(s.container_shown().is_some(), "the container opened");
}

#[test]
fn the_container_pack_and_store_panels_carry_the_cores_names() {
    let mut s = stepper(Some(talk(0, "syn")));
    // The store panel: the medpac, not identified, so the plain description.
    let shown = s.store_shown().expect("a store is open").clone();
    let stock = &shown.view.stock[0].item.text;
    assert_eq!(stock.name.as_deref(), Some("syn 4"));
    assert_eq!(stock.description.as_deref(), Some("syn 5"));
    assert!(!stock.identified);
    // The container panel: the sword, identified, so its identified text.
    take_everything(&mut s);
    let held = &s.container_shown().unwrap().items;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].text.name.as_deref(), Some("syn 1"));
    assert_eq!(held[0].text.description.as_deref(), Some("syn 3"));
    assert!(held[0].text.identified);
    // Taking it moves it to the leader's pack, with the same text.
    s.take_all().expect("queued");
    for _ in 0..3 {
        s.advance(DT);
    }
    let leader = s.leader().unwrap();
    let pack = s.inventory(leader);
    assert_eq!(pack.len(), 1);
    assert_eq!(pack[0].text.name.as_deref(), Some("syn 1"));
    // The store panel's pack offers name the same item.
    let view = s.store_shown().unwrap();
    assert_eq!(view.view.pack.len(), 1);
}

#[test]
fn without_a_talk_table_the_panels_have_references_and_no_names() {
    let mut s = stepper(None);
    take_everything(&mut s);
    let held = &s.container_shown().unwrap().items;
    assert_eq!(held[0].text.name, None);
    assert_eq!(held[0].text.name_ref, Some(1));
    assert_eq!(held[0].text.description_ref, Some(3));
}

#[test]
fn the_same_commands_hash_alike_whatever_the_talk_table_says() {
    // The stepper records its commands; replaying them in a world with a
    // table of another language gives the same hash although the names the
    // panels show differ.
    let run = |table: Option<Arc<TalkTable>>| {
        let mut s = stepper(table);
        take_everything(&mut s);
        s.take_all().expect("queued");
        for _ in 0..5 {
            s.advance(DT);
        }
        let name = s
            .inventory(s.leader().unwrap())
            .first()
            .and_then(|i| i.text.name.clone());
        (s.determinism_hash().unwrap().expect("recorded"), name)
    };
    let (a, name_a) = run(Some(talk(0, "alpha")));
    let (b, name_b) = run(Some(talk(3, "beta")));
    let (c, name_c) = run(None);
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(name_a.as_deref(), Some("alpha 1"));
    assert_eq!(name_b.as_deref(), Some("beta 1"));
    assert_eq!(name_c, None);
}
