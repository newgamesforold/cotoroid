// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Item names and descriptions in the views (ADR-0025 amendment 2, protocol
//! v20) on the synthetic module: the strings of a UTI resolved through a
//! synthetic talk table, the embedded-substring fallback, the identified and
//! unidentified descriptions, the container and store events that carry
//! references and no strings, and the determinism hash that does not depend
//! on the language of the table. Tests that pin a provisional choice say so in their doc comment. Nothing here comes from game
//! content: every string is made up for the test.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use std::sync::Arc;

use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::{LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, ItemId, ItemText, ItemView, Query, QueryResult, QueueMode,
};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;

use interact_common::{cmd, creature, interact, load, player, plc, queued_action, until_outcome};
use items_common::{BLASTER, MEDPAC, SWORD, items_module, rr};
use scripts_common::{E, TestModule, call, d, tag};

/// A talk table of the given language whose entry `n` is `texts[n]`.
pub(crate) fn talk(language: u32, texts: &[&str]) -> Arc<TalkTable> {
    let mut tlk = Tlk::new(language);
    for t in texts {
        tlk.push(TlkRecord::with_text(t).unwrap());
    }
    Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

fn loc(strref: Option<u32>, embedded: &[(u32, &str)]) -> Value {
    Value::LocString(LocString {
        strref,
        substrings: embedded
            .iter()
            .map(|(id, text)| LocSubstring {
                id: *id,
                text: (*text).to_owned(),
            })
            .collect(),
    })
}

/// Sets the three strings of a template.
fn texts(m: &mut TestModule, file: &str, name: Value, plain: Value, ident: Value) {
    m.set(file, "LocalizedName", name);
    m.set(file, "Description", plain);
    m.set(file, "DescIdentified", ident);
}

/// The blaster (in the container, not identified) has table entries 1 to 3
/// and an embedded name; the sword (on the creature, identified) has entry 4
/// and an embedded identified description only; the medpac has embedded text
/// only.
fn text_module() -> TestModule {
    let mut m = items_module();
    m.set("syn_blaster.uti", "Identified", Value::Byte(0));
    texts(
        &mut m,
        "syn_blaster.uti",
        loc(Some(1), &[(0, "embedded blaster")]),
        loc(Some(2), &[]),
        loc(Some(3), &[]),
    );
    texts(
        &mut m,
        "syn_sword.uti",
        loc(Some(4), &[]),
        loc(None, &[]),
        loc(None, &[(0, "embedded sword description")]),
    );
    texts(
        &mut m,
        "syn_medpac.uti",
        loc(None, &[(0, "embedded medpac")]),
        loc(None, &[]),
        loc(None, &[]),
    );
    m
}

fn english() -> Arc<TalkTable> {
    talk(
        0,
        &[
            "unused",
            "syn blaster",
            "syn blaster, plain",
            "syn blaster, identified",
            "syn sword",
        ],
    )
}

fn inventory(w: &World, owner: EntityId) -> Vec<ItemView> {
    match &w.query(&[Query::Inventory { owner }])[0] {
        QueryResult::Inventory(v) => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn of_base(views: &[ItemView], base: i32) -> &ItemView {
    views
        .iter()
        .find(|v| v.base_item == base)
        .unwrap_or_else(|| panic!("no item of base {base}"))
}

/// `w` saved and restored on the content of `m`.
fn restored(m: &TestModule, w: &World, talk: Arc<TalkTable>) -> World {
    let bytes = save_world(w, &info()).unwrap().to_bytes().unwrap();
    let mut manager: ResourceManager = m.manager();
    restore_world(
        &NativeSave::parse(&bytes).unwrap(),
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: Some(talk),
            module_source: None,
        },
    )
    .unwrap()
    .world
}

/// A mod's template is often a renamed copy that keeps the old name in its
/// `TemplateResRef`: an item in a pack and a worn one are named by the file
/// they came from, before and after a save.
#[test]
fn an_item_is_named_by_its_file_not_by_the_name_inside_it() {
    let mut m = text_module();
    for file in ["syn_blaster.uti", "syn_sword.uti"] {
        m.set(file, "TemplateResRef", rr("syn_old_name"));
    }
    let mut w = load(&m);
    w.attach_talk_table(english());
    let check = |w: &World| {
        for (owner, base, template, name) in [
            (plc(), BLASTER, "syn_blaster", "syn blaster"),
            (creature(), SWORD, "syn_sword", "syn sword"),
        ] {
            let views = inventory(w, owner);
            let view = of_base(&views, base);
            assert_eq!(view.text.name.as_deref(), Some(name));
            let item = w.item(view.item).unwrap();
            assert_eq!(item.template.as_deref(), Some(template));
        }
    };
    check(&w);
    check(&restored(&m, &w, english()));
}

#[test]
fn a_templates_strings_resolve_through_the_talk_table() {
    let mut w = load(&text_module());
    w.attach_talk_table(english());
    let held = inventory(&w, plc());
    let blaster = &of_base(&held, BLASTER).text;
    assert_eq!(blaster.name.as_deref(), Some("syn blaster"));
    // Not identified: the plain description.
    assert!(!blaster.identified);
    assert_eq!(blaster.description.as_deref(), Some("syn blaster, plain"));
    assert_eq!(
        (blaster.name_ref, blaster.description_ref),
        (Some(1), Some(2))
    );
    // The creature's sword is identified; its identified description is
    // embedded only (no reference).
    let crew = inventory(&w, creature());
    let sword = &of_base(&crew, SWORD).text;
    assert!(sword.identified);
    assert_eq!(sword.name.as_deref(), Some("syn sword"));
    assert_eq!(
        sword.description.as_deref(),
        Some("embedded sword description")
    );
    assert_eq!((sword.name_ref, sword.description_ref), (Some(4), None));
}

#[test]
fn an_identified_item_shows_its_identified_description() {
    // The choice between `Description` and `DescIdentified` follows
    // `Identified`, and each falls back to the other when it says nothing.
    let mut m = text_module();
    m.set("syn_blaster.uti", "Identified", Value::Byte(1));
    let mut w = load(&m);
    w.attach_talk_table(english());
    let blaster = of_base(&inventory(&w, plc()), BLASTER).text.clone();
    assert!(blaster.identified);
    assert_eq!(
        blaster.description.as_deref(),
        Some("syn blaster, identified")
    );
    assert_eq!(blaster.description_ref, Some(3));
    // Fallback to the other description when the preferred one is empty.
    m.set("syn_blaster.uti", "DescIdentified", loc(None, &[]));
    let mut w = load(&m);
    w.attach_talk_table(english());
    let blaster = of_base(&inventory(&w, plc()), BLASTER).text.clone();
    assert_eq!(blaster.description.as_deref(), Some("syn blaster, plain"));
    assert_eq!(blaster.description_ref, Some(2));
}

#[test]
fn embedded_text_is_used_without_a_reference_or_when_the_table_has_no_text() {
    let mut w = load(&text_module());
    // No talk table: only the embedded strings; the references still show.
    let bare = inventory(&w, plc());
    let blaster = &of_base(&bare, BLASTER).text;
    assert_eq!(blaster.name.as_deref(), Some("embedded blaster"));
    assert_eq!(blaster.description, None);
    assert_eq!(blaster.name_ref, Some(1));
    // The medpac has no reference at all.
    let medpac = &of_base(&bare, MEDPAC).text;
    assert_eq!(medpac.name.as_deref(), Some("embedded medpac"));
    assert_eq!((medpac.name_ref, medpac.description_ref), (None, None));
    // A table too short for the reference falls back to the embedded name.
    w.attach_talk_table(talk(0, &["only one entry"]));
    let blaster = of_base(&inventory(&w, plc()), BLASTER).text.clone();
    assert_eq!(blaster.name.as_deref(), Some("embedded blaster"));
    assert_eq!(blaster.description, None);
}

#[test]
fn the_embedded_substring_of_the_tables_language_is_preferred() {
    let mut m = text_module();
    m.set(
        "syn_medpac.uti",
        "LocalizedName",
        loc(
            None,
            &[
                (2, "language 1"),
                (1, "language 0 female"),
                (0, "language 0"),
            ],
        ),
    );
    let mut w = load(&m);
    let name = |w: &World| {
        of_base(&inventory(w, plc()), MEDPAC)
            .text
            .name
            .clone()
            .unwrap()
    };
    w.attach_talk_table(talk(0, &[]));
    assert_eq!(name(&w), "language 0");
    w.attach_talk_table(talk(1, &[]));
    assert_eq!(name(&w), "language 1");
    // A language the string lacks: the first substring.
    w.attach_talk_table(talk(5, &[]));
    assert_eq!(name(&w), "language 1");
}

#[test]
fn the_item_view_and_the_inventory_query_carry_the_same_text() {
    let mut w = load(&text_module());
    w.attach_talk_table(english());
    let held = inventory(&w, plc());
    let blaster = of_base(&held, BLASTER);
    assert_eq!(w.item_view(blaster.item).as_ref(), Some(blaster));
    assert_eq!(w.item_text(blaster.item), blaster.text);
    // The event form of the text is the same references without strings.
    assert_eq!(
        w.item_text_refs(blaster.item),
        blaster.text.without_resolved()
    );
    // An item the world does not know has no text.
    assert_eq!(w.item_text(ItemId(9_999)), ItemText::default());
}

#[test]
fn a_container_opening_event_carries_references_and_no_strings() {
    let mut w = load(&text_module());
    w.attach_talk_table(english());
    let (mut events, _) = w.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&events, 1).expect("accepted");
    events.extend(until_outcome(&mut w, action, 3_000));
    let opened = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ContainerOpened { items, .. } => Some(items.clone()),
            _ => None,
        })
        .expect("a container opened");
    let blaster = &of_base(&opened, BLASTER).text;
    assert_eq!(
        (blaster.name_ref, blaster.description_ref),
        (Some(1), Some(2))
    );
    assert!(!blaster.identified);
    assert!(
        opened
            .iter()
            .all(|v| v.text.name.is_none() && v.text.description.is_none())
    );
    // The query still gives the strings.
    assert!(inventory(&w, plc()).iter().any(|v| v.text.name.is_some()));
}

const STORE_TAG: &str = "SYN_STORE";

/// The text module with a store that opens at module load and stocks the
/// blaster and medpacs.
fn store_text_module() -> TestModule {
    let mut m = text_module();
    let stock = |res: &str| {
        let mut e = Struct::new(0);
        e.push("InventoryRes", Value::ResRef(ResRef::new(res)));
        e.push("Infinite", Value::Byte(0));
        e
    };
    m.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![stock("syn_blaster"), stock("syn_medpac")]),
    );
    let pc = || call("GetFirstPC", vec![]);
    m.script(
        "syn_shop",
        vec![d("OpenStore", vec![tag(STORE_TAG), pc(), E::I(0), E::I(0)])],
    );
    m.on_module_load("syn_shop");
    m
}

fn store_world(table: Option<Arc<TalkTable>>) -> (World, Vec<CoreEvent>) {
    let mut w = store_text_module().load(ScriptMode::Strict).world;
    if let Some(t) = table {
        w.attach_talk_table(t);
    }
    // The module-load script runs in the first step.
    let (events, _) = w.step(&[]);
    (w, events)
}

#[test]
fn a_store_view_has_the_strings_and_its_opening_event_only_references() {
    let (w, events) = store_world(Some(english()));
    let stock = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::StoreOpened { stock, .. } => Some(stock.clone()),
            _ => None,
        })
        .expect("the store opened");
    assert_eq!(stock.len(), 2);
    let items: Vec<ItemView> = stock.iter().map(|s| s.item.clone()).collect();
    let blaster = &of_base(&items, BLASTER).text;
    assert_eq!(
        (blaster.name_ref, blaster.description_ref),
        (Some(1), Some(2))
    );
    assert!(
        items
            .iter()
            .all(|v| v.text.name.is_none() && v.text.description.is_none())
    );
    // The query names the same stock with its strings.
    let store = w.store_entities()[0];
    let view = match &w.query(&[Query::Store { store }])[0] {
        QueryResult::Store(Some(v)) => v.clone(),
        other => panic!("{other:?}"),
    };
    let names: Vec<_> = view
        .stock
        .iter()
        .map(|s| s.item.text.name.clone())
        .collect();
    assert_eq!(
        names,
        vec![
            Some("syn blaster".to_owned()),
            Some("embedded medpac".to_owned())
        ]
    );
    assert_eq!(
        view.stock[0].item.text.description.as_deref(),
        Some("syn blaster, plain")
    );
}

/// Opens the store and a container, closes the store, and hashes every event
/// with the last snapshot.
fn run_hashed(table: Option<Arc<TalkTable>>) -> String {
    let (mut w, mut events) = store_world(table);
    let (more, _) = w.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&more, 1).expect("accepted");
    events.extend(more);
    events.extend(until_outcome(&mut w, action, 3_000));
    let (closed, _) = w.step(&[cmd(2, CoreCommand::CloseStore { actor: player() })]);
    events.extend(closed);
    let (more, snapshot) = w.step(&[]);
    events.extend(more);
    determinism_hash(&events, &snapshot).unwrap()
}

#[test]
fn the_determinism_hash_does_not_depend_on_the_talk_tables_text_or_language() {
    // Two tables with the same entries in different text and language, and
    // no table at all: the events and the snapshot are the same, so are the
    // hashes, although the strings the queries give are not.
    let a = run_hashed(Some(english()));
    let b = run_hashed(Some(talk(
        3,
        &[
            "x",
            "ein Blaster mit einem langen Namen",
            "schlicht",
            "erkannt",
            "ein Schwert",
        ],
    )));
    let none = run_hashed(None);
    assert_eq!(a, b);
    assert_eq!(a, none);
    let (wa, _) = store_world(Some(english()));
    let (wb, _) = store_world(Some(talk(3, &["x", "ein Blaster"])));
    let name = |w: &World| {
        let held = inventory(w, plc());
        of_base(&held, BLASTER).text.name.clone()
    };
    assert_ne!(name(&wa), name(&wb));
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

#[test]
fn a_checkpoint_round_trip_resolves_the_same_text() {
    // The strings are the template's (content, re-read by name on restore),
    // so a world restored from its checkpoint answers the same text.
    let m = text_module();
    let mut w = m.load(ScriptMode::Strict).world;
    w.attach_talk_table(english());
    w.step(&[]);
    let before = inventory(&w, plc());
    let mut restored = restored(&m, &w, english());
    restored.step(&[]);
    assert_eq!(inventory(&restored, plc()), before);
}

/// A name that is only
/// an identifier (the item's tag, or one word with an underscore) is not text
/// for a player; the base item's name (`baseitems.2da` `name`) stands in.
#[test]
fn an_identifier_for_a_name_falls_back_to_the_base_items_name() {
    let mut texts_ = vec!["x".to_owned(); 40];
    texts_[30] = "Base Blade".into();
    texts_[31] = "Base Rifle".into();
    let refs: Vec<&str> = texts_.iter().map(String::as_str).collect();
    let mut m = text_module();
    // The sword's name is its own tag; the blaster's a resref-like string; the medpac keeps
    // a real name.
    texts(
        &mut m,
        "syn_sword.uti",
        loc(None, &[(0, "SYN_SWORD")]),
        loc(None, &[]),
        loc(None, &[]),
    );
    texts(
        &mut m,
        "syn_blaster.uti",
        loc(None, &[(0, "end_something")]),
        loc(None, &[]),
        loc(None, &[]),
    );
    let mut w = load(&m);
    w.set_rules(Arc::new(
        cotoroid_rules::RulesTables::load(&cotoroid_rules::testing::synthetic_source()).unwrap(),
    ));
    w.attach_talk_table(talk(0, &refs));
    let held = inventory(&w, plc());
    assert_eq!(
        of_base(&held, BLASTER).text.name.as_deref(),
        Some("Base Rifle")
    );
    let crew = inventory(&w, creature());
    assert_eq!(
        of_base(&crew, SWORD).text.name.as_deref(),
        Some("Base Blade")
    );
    assert_eq!(
        of_base(&held, MEDPAC).text.name.as_deref(),
        Some("embedded medpac")
    );
    // Without rules the identifier is all there is: a row is never blank.
    let mut bare = load(&m);
    bare.attach_talk_table(talk(0, &refs));
    assert_eq!(
        of_base(&inventory(&bare, plc()), BLASTER)
            .text
            .name
            .as_deref(),
        Some("end_something")
    );
}

/// A plot item tagged in lower case whose real
/// name is the same word capitalised (the made-up `kitbox` / `Kitbox` here)
/// keeps its name; only the tag written as an identifier (all one case)
/// gives way to the base item's name.
#[test]
fn a_real_name_that_spells_the_tag_in_mixed_case_is_kept() {
    let mut texts_ = vec!["x".to_owned(); 40];
    texts_[31] = "Base Rifle".into();
    let refs: Vec<&str> = texts_.iter().map(String::as_str).collect();
    let name_of = |name: &str| {
        let mut m = text_module();
        m.set("syn_blaster.uti", "Tag", Value::ExoString("kitbox".into()));
        texts(
            &mut m,
            "syn_blaster.uti",
            loc(None, &[(0, name)]),
            loc(None, &[]),
            loc(None, &[]),
        );
        let mut w = load(&m);
        w.set_rules(Arc::new(
            cotoroid_rules::RulesTables::load(&cotoroid_rules::testing::synthetic_source())
                .unwrap(),
        ));
        w.attach_talk_table(talk(0, &refs));
        of_base(&inventory(&w, plc()), BLASTER).text.name.clone()
    };
    assert_eq!(name_of("Kitbox").as_deref(), Some("Kitbox"));
    assert_eq!(name_of("KitBox").as_deref(), Some("KitBox"));
    assert_eq!(name_of("kitbox").as_deref(), Some("Base Rifle"));
    assert_eq!(name_of("KITBOX").as_deref(), Some("Base Rifle"));
}

#[test]
fn an_item_can_be_named_after_the_player() {
    let mut m = text_module();
    texts(
        &mut m,
        "syn_blaster.uti",
        loc(None, &[(0, "<FullName>'s rifle")]),
        loc(None, &[(0, "Made for <FirstName>.")]),
        loc(None, &[]),
    );
    let text_for = |name: Option<cotoroid_core::PlayerName>| {
        let spec = cotoroid_core::PlayerSpec {
            name,
            ..cotoroid_core::PlayerSpec::default()
        };
        let options = cotoroid_core::LoadOptions::default();
        let module = cotoroid_core::synthetic::SYNTHETIC_MODULE;
        let w = cotoroid_core::load_module_with_player(&m.manager(), module, 0, &options, &spec)
            .unwrap()
            .world;
        of_base(&inventory(&w, plc()), BLASTER).text.clone()
    };
    let named = text_for(cotoroid_core::PlayerName::parse("Ana:Vel"));
    assert_eq!(named.name.as_deref(), Some("Ana Vel's rifle"));
    assert_eq!(named.description.as_deref(), Some("Made for Ana."));
    let nameless = text_for(None);
    assert_eq!(nameless.name.as_deref(), Some("<FullName>'s rifle"));
}

#[test]
fn an_items_card_has_its_dice_and_the_defence_of_armour() {
    let mut w = load(&text_module());
    w.set_rules(Arc::new(
        cotoroid_rules::RulesTables::load(&cotoroid_rules::testing::synthetic_source()).unwrap(),
    ));
    let crew = inventory(&w, creature());
    let sword = of_base(&crew, SWORD);
    let card = w.item_card(sword.item).unwrap();
    // The synthetic blade: 1d8, threatens 19-20, x2; the base row has no armour class.
    assert_eq!(card.dice, Some((1, 8)));
    assert_eq!((card.crit_from, card.crit_multiplier), (Some(19), Some(2)));
    assert!(!card.ranged);
    assert_eq!(card.base_defence, None);
    let held = inventory(&w, plc());
    let rifle = w.item_card(of_base(&held, BLASTER).item).unwrap();
    assert_eq!(rifle.dice, Some((2, 6)));
    assert!(rifle.ranged);
    assert!(w.item_card(ItemId(u32::MAX)).is_none());
}

/// The container panel is titled with the
/// placeable's own name (`LocName` through the talk table), never its tag. A
/// blank name on the instance does not hide the template's, and the name is
/// not saved (a save's bytes do not change).
#[test]
fn a_placeable_has_its_localized_name() {
    let mut w = load(&text_module());
    assert_eq!(
        w.placeable_name(plc()),
        None,
        "no talk table, no embedded text"
    );
    w.attach_talk_table(talk(0, &["a", "b", "c", "d", "e", "the container"]));
    assert_eq!(w.placeable_name(plc()).as_deref(), Some("the container"));
    // The creature is not a placeable.
    assert_eq!(w.placeable_name(creature()), None);
}

/// (ADR-0018 amendment 48) KotOR II's writers put notes in braces into names as
/// well, and most of those stand in the template itself, not in the talk table.
#[test]
fn a_name_in_the_template_has_its_notes_hidden_in_kotor_two_only() {
    use cotoroid_core::ai::{CreatureName, NamePart};
    use cotoroid_resources::GameId;
    let own = |text: &str| NamePart {
        strref: None,
        text: Some(text.into()),
    };
    let named = |game: GameId| {
        let mut m = text_module();
        texts(
            &mut m,
            "syn_blaster.uti",
            loc(None, &[(0, "{28}Long Rifle")]),
            loc(None, &[(0, "{x} Old.")]),
            loc(None, &[(0, "{x} Old.")]),
        );
        let mut w = load(&m);
        w.set_game_for_test(game);
        w.attach_talk_table(talk(0, &[]));
        w.set_creature_name(
            creature(),
            CreatureName {
                first: own("{2}Hall Guard"),
                last: own("{tall}"),
            },
        );
        w.set_placeable_name(
            plc(),
            CreatureName {
                first: own("{MHC}Crate"),
                last: NamePart::default(),
            },
        );
        let item = of_base(&inventory(&w, plc()), BLASTER).text.clone();
        [
            item.name,
            item.description,
            w.creature_display_name(creature()),
            w.placeable_name(plc()),
        ]
        .map(Option::unwrap_or_default)
    };
    assert_eq!(
        named(GameId::K2),
        ["Long Rifle", "Old.", "Hall Guard", "Crate"]
    );
    assert_eq!(
        named(GameId::K1),
        [
            "{28}Long Rifle",
            "{x} Old.",
            "{2}Hall Guard {tall}",
            "{MHC}Crate"
        ]
    );
}
