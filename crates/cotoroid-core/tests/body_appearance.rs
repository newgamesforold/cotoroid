// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The body a humanoid shows from its body-slot armour
//! (`specs/module-loading.md` "Armour bodies"): the letter of the base item's
//! `bodyvar`, the appearance row's `model<letter>` / `tex<letter>` and the
//! item's `TextureVar`, on the synthetic module with synthetic `appearance`
//! and `baseitems` tables. No game content.

use crate::combat_common;
use crate::items_common;

use cotoroid_core::items::{BodyAppearance, Item, ItemLocation, slots};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::gff::Value;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::uti::Uti;
use cotoroid_protocol::EntityId;
use cotoroid_resources::GameId;

use combat_common::{creature, load, module, player};

/// `appearance.2da` columns the tests use. Row 0 is the one the synthetic
/// creature and the player share.
const COLUMNS: [&str; 10] = [
    "label",
    "modeltype",
    "race",
    "modela",
    "modelb",
    "modelc",
    "texa",
    "texb",
    "texc",
    "sizecategory",
];

fn appearance(row0: [&str; 9]) -> Vec<u8> {
    let mut t = TwoDa::new(COLUMNS.iter().map(|c| (*c).to_owned()).collect());
    let mut cells: Vec<&str> = row0.to_vec();
    cells.push("1");
    t.push_row(
        cells
            .iter()
            .map(|c| (*c != "****").then(|| (*c).to_owned()))
            .collect(),
    );
    t.to_binary().unwrap()
}

/// The synthetic `baseitems` with a `bodyvar` column: row 0 (a blade) and
/// row 1 (a rifle) have none, row 2 (plate) is body type `b`, row 3 is `c`,
/// row 4 (clothes) has none.
fn baseitems() -> Vec<u8> {
    let mut t = cotoroid_rules::testing::baseitems();
    t.columns.push("bodyvar".into());
    for (row, v) in t.rows.iter_mut().zip(["****", "****", "B", "c", "****"]) {
        row.cells.push((v != "****").then(|| v.to_owned()));
    }
    t.to_binary().unwrap()
}

/// The default row: a split body whose `modelb` is `syn_mb`, `modelc` blank;
/// textures `Syn_Ta`, `syn_tb`, and `texc` blank.
const SPLIT: [&str; 9] = [
    "syn", "B", "syn_mc", "syn_mc", "syn_mb", "****", "Syn_Ta", "syn_tb", "****",
];

fn world_with(row0: [&str; 9]) -> World {
    world_from(appearance(row0))
}

fn world_from(appearance: Vec<u8>) -> World {
    let mut m = module();
    m.file("appearance.2da", appearance);
    m.file("baseitems.2da", baseitems());
    load(&m, 0)
}

fn armour(base_item: i32, texture_variation: u8, owner: EntityId) -> Item {
    Item {
        template: None,
        tag: "syn_armour".into(),
        base_item,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Equipped {
            owner,
            slot: slots::BODY,
        },
    }
}

fn shown(model: &str, texture: Option<&str>) -> Option<BodyAppearance> {
    Some(BodyAppearance {
        model: model.into(),
        texture: texture.map(str::to_owned),
    })
}

#[test]
fn nothing_worn_shows_the_default_body_with_texture_variation_one() {
    let w = world_with(SPLIT);
    // Lowercase resrefs; `texa` + "01".
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_ta01"))
    );
    assert_eq!(
        w.body_appearance(player()),
        shown("syn_mc", Some("syn_ta01"))
    );
}

#[test]
fn armour_selects_its_letter_model_and_texture_with_the_variation() {
    let mut w = world_with(SPLIT);
    // Base item 2 is body type `b` (the column is read case-insensitively).
    w.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mb", Some("syn_tb05"))
    );
    // Only the wearer changes.
    assert_eq!(
        w.body_appearance(player()),
        shown("syn_mc", Some("syn_ta01"))
    );
}

#[test]
fn a_texture_variation_of_zero_is_one_and_two_digits_are_kept() {
    let mut w = world_with(SPLIT);
    let id = w.add_item(armour(2, 0, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mb", Some("syn_tb01"))
    );
    assert!(w.update_item(id, |i| i.texture_variation = 12));
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mb", Some("syn_tb12"))
    );
}

#[test]
fn a_blank_model_cell_falls_back_to_modela_and_a_blank_texture_names_none() {
    let mut w = world_with(SPLIT);
    // Base item 3 is type `c`: `modelc` and `texc` are blank.
    w.add_item(armour(3, 4, creature())).unwrap();
    assert_eq!(w.body_appearance(creature()), shown("syn_mc", None));
}

#[test]
fn a_body_item_without_a_body_type_shows_the_default_letter() {
    let mut w = world_with(SPLIT);
    // Base item 0 has no `bodyvar`: letter `a`, with the item's variation.
    w.add_item(armour(0, 3, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_ta03"))
    );
    // A base item outside the table does the same.
    let mut w = world_with(SPLIT);
    w.add_item(armour(99, 2, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_ta02"))
    );
}

#[test]
fn unequipping_restores_the_default_body() {
    let mut w = world_with(SPLIT);
    let id = w.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mb", Some("syn_tb05"))
    );
    w.unequip_item(creature(), id).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_ta01"))
    );
}

#[test]
fn only_the_body_slot_counts() {
    let mut w = world_with(SPLIT);
    let mut head = armour(2, 5, creature());
    head.location = ItemLocation::Equipped {
        owner: creature(),
        slot: slots::HEAD,
    };
    w.add_item(head).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_ta01"))
    );
}

#[test]
fn a_blank_default_texture_names_none() {
    let row = [
        "syn", "B", "syn_mc", "syn_mc", "syn_mb", "****", "****", "syn_tb", "****",
    ];
    let mut w = world_with(row);
    assert_eq!(w.body_appearance(creature()), shown("syn_mc", None));
    w.add_item(armour(2, 2, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mb", Some("syn_tb02"))
    );
}

#[test]
fn a_creature_that_is_not_a_split_body_gets_none() {
    for modeltype in ["S", "L", "F"] {
        let row = [
            "syn", modeltype, "syn_mc", "syn_mc", "syn_mb", "****", "syn_ta", "syn_tb", "****",
        ];
        let mut w = world_with(row);
        w.add_item(armour(2, 5, creature())).unwrap();
        assert_eq!(w.body_appearance(creature()), None, "{modeltype}");
    }
}

#[test]
fn a_full_model_shows_the_colours_its_row_names_whatever_it_wears() {
    let mut t = TwoDa::new(
        ["label", "modeltype", "race", "racetex", "sizecategory"]
            .map(str::to_owned)
            .to_vec(),
    );
    t.push_row(
        ["syn", "F", "syn_mc", "Syn_Race03", "1"]
            .map(|c| Some(c.to_owned()))
            .to_vec(),
    );
    let mut w = world_from(t.to_binary().unwrap());
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_race03"))
    );
    w.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_race03"))
    );
}

#[test]
fn a_body_the_descriptor_built_from_another_model_gets_none() {
    // `modela` names no model of the stack: the descriptor fell back to the
    // `race` model, which is a different body.
    let row = [
        "syn", "B", "syn_mc", "syn_gone", "syn_mb", "****", "syn_ta", "syn_tb", "****",
    ];
    let mut w = world_with(row);
    w.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(w.body_appearance(creature()), None);
}

#[test]
fn doors_placeables_and_unknown_handles_get_none() {
    let w = world_with(SPLIT);
    assert_eq!(w.body_appearance(combat_common::door()), None);
    assert_eq!(w.body_appearance(EntityId::new(999, 0)), None);
}

#[test]
fn the_synthetic_world_without_rules_gets_none() {
    let w = cotoroid_core::World::new(1);
    assert_eq!(w.body_appearance(EntityId::new(0, 0)), None);
}

#[test]
fn the_query_changes_nothing() {
    let mut w = world_with(SPLIT);
    w.add_item(armour(2, 5, creature())).unwrap();
    let before = (
        determinism_hash(&[], &w.snapshot()).unwrap(),
        w.snapshot(),
        w.saved_items(),
    );
    for id in w
        .snapshot()
        .entities
        .iter()
        .map(|e| e.id)
        .collect::<Vec<_>>()
    {
        let _ = w.body_appearance(id);
    }
    let after = (
        determinism_hash(&[], &w.snapshot()).unwrap(),
        w.snapshot(),
        w.saved_items(),
    );
    assert_eq!(before, after);
}

#[test]
fn equipping_armour_does_not_move_the_determinism_hash() {
    // The body is presentation: the snapshot and so the hash carry no trace
    // of it, so a run with armour equals the same run without it.
    let plain = world_with(SPLIT);
    let mut worn = world_with(SPLIT);
    worn.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(
        determinism_hash(&[], &plain.snapshot()).unwrap(),
        determinism_hash(&[], &worn.snapshot()).unwrap()
    );
}

#[test]
fn a_template_item_reads_its_texture_variation_from_texturevar() {
    let bytes = items_common::uti(
        "syn_armour_t",
        vec![
            ("BaseItem", Value::Int(2)),
            ("ModelVariation", Value::Byte(1)),
            ("TextureVar", Value::Byte(6)),
        ],
    );
    let uti = Uti::from_gff(&Gff::parse(&bytes).unwrap()).unwrap();
    let item = Item::from_uti(&uti, ItemLocation::Inventory(creature()));
    assert_eq!((item.model_variation, item.texture_variation), (1, 6));
    // Without `TextureVar` the item keeps 0 (the rule reads it as 1).
    let bytes = items_common::uti("syn_armour_u", vec![("BaseItem", Value::Int(2))]);
    let uti = Uti::from_gff(&Gff::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        Item::from_uti(&uti, ItemLocation::Inventory(creature())).texture_variation,
        0
    );
}

fn in_pack(mut item: Item) -> Item {
    item.location = ItemLocation::Inventory(item.location.owner());
    item
}

#[test]
fn the_preview_equals_the_body_after_really_equipping() {
    // (base item, texture variation): letters b, c, none, outside the table.
    for (base, var) in [(2, 5), (3, 4), (0, 3), (99, 2), (2, 0), (2, 12)] {
        let mut preview = world_with(SPLIT);
        let id = preview
            .add_item(in_pack(armour(base, var, creature())))
            .unwrap();
        let hash = determinism_hash(&[], &preview.snapshot()).unwrap();
        let saved = preview.saved_items();
        let shown_for = preview.body_appearance_with(creature(), Some(id));
        // The query changed nothing.
        assert_eq!(determinism_hash(&[], &preview.snapshot()).unwrap(), hash);
        assert_eq!(preview.saved_items(), saved);
        assert_eq!(
            preview.body_appearance(creature()),
            shown("syn_mc", Some("syn_ta01"))
        );

        let mut worn = world_with(SPLIT);
        worn.add_item(armour(base, var, creature())).unwrap();
        assert_eq!(shown_for, worn.body_appearance(creature()), "{base}/{var}");
    }
}

#[test]
fn the_preview_of_nothing_is_the_unequipped_body() {
    let mut w = world_with(SPLIT);
    let id = w.add_item(armour(2, 5, creature())).unwrap();
    let bare = world_with(SPLIT).body_appearance(creature());
    assert_eq!(w.body_appearance_with(creature(), None), bare);
    // The worn item is still worn, and previewing it shows it.
    assert_eq!(
        w.body_appearance_with(creature(), Some(id)),
        w.body_appearance(creature())
    );
    assert_eq!(
        w.body_appearance_with(creature(), Some(id)),
        shown("syn_mb", Some("syn_tb05"))
    );
    // An unknown item behaves as nothing.
    assert_eq!(
        w.body_appearance_with(creature(), Some(cotoroid_core::items::ItemId(9999))),
        bare
    );
}

#[test]
fn the_icon_resref_is_i_itemclass_and_three_digit_variation() {
    let mut w = world_with(SPLIT);
    // Armour (worn on the body): its texture variation, not its model
    // variation, which for armour is the `BodyVariation` (9 for every
    // Jedi robe).
    let mut item = armour(2, 7, creature());
    item.model_variation = 9;
    let id = w.add_item(in_pack(item)).unwrap();
    assert_eq!(w.item_icon_resref(id).as_deref(), Some("ii_plate_007"));
    assert!(w.update_item(id, |i| i.texture_variation = 0));
    assert_eq!(w.item_icon_resref(id).as_deref(), Some("ii_plate_001"));
    // A weapon: its model variation.
    let mut blade = armour(0, 7, creature());
    blade.model_variation = 4;
    let blade = w.add_item(in_pack(blade)).unwrap();
    assert_eq!(w.item_icon_resref(blade).as_deref(), Some("ii_blade_004"));
    assert!(w.update_item(blade, |i| i.model_variation = 0));
    assert_eq!(w.item_icon_resref(blade).as_deref(), Some("ii_blade_001"));
    // A base item without an itemclass, or outside the table: no icon.
    let blank = w.add_item(in_pack(armour(3, 1, creature()))).unwrap();
    assert_eq!(w.item_icon_resref(blank), None);
    let gone = w.add_item(in_pack(armour(99, 1, creature()))).unwrap();
    assert_eq!(w.item_icon_resref(gone), None);
    assert_eq!(w.item_icon_resref(cotoroid_core::items::ItemId(9999)), None);
}

#[test]
fn the_head_gear_preview_equals_the_head_gear_after_really_equipping() {
    // Base item 0 has itemclass `i_blade`; 99 is outside the table.
    for (base, expected) in [(0, Some("i_blade_001")), (99, None)] {
        let mut preview = world_with(SPLIT);
        let id = preview
            .add_item(in_pack(armour(base, 1, creature())))
            .unwrap();
        let hash = determinism_hash(&[], &preview.snapshot()).unwrap();
        let shown_for = preview.head_gear_model_with(creature(), Some(id));
        assert_eq!(determinism_hash(&[], &preview.snapshot()).unwrap(), hash);
        assert_eq!(preview.equipped_weapon_model(creature(), slots::HEAD), None);

        let mut worn = world_with(SPLIT);
        let mut item = armour(base, 1, creature());
        item.location = ItemLocation::Equipped {
            owner: creature(),
            slot: slots::HEAD,
        };
        worn.add_item(item).unwrap();
        let after = worn.equipped_weapon_model(creature(), slots::HEAD);
        assert_eq!(shown_for, after, "{base}");
        assert_eq!(after.as_deref(), expected);
    }
    let w = world_with(SPLIT);
    assert_eq!(w.head_gear_model_with(creature(), None), None);
    assert_eq!(
        w.head_gear_model_with(combat_common::door(), Some(cotoroid_core::items::ItemId(1))),
        None
    );
}

#[test]
fn the_held_preview_equals_the_wielded_model_after_really_equipping() {
    let mut preview = world_with(SPLIT);
    let id = preview.add_item(in_pack(armour(0, 1, creature()))).unwrap();
    let shown_for = preview.held_model_with(creature(), id);
    let mut worn = world_with(SPLIT);
    let mut item = armour(0, 1, creature());
    item.location = ItemLocation::Equipped {
        owner: creature(),
        slot: slots::RIGHT_WEAPON,
    };
    worn.add_item(item).unwrap();
    assert_eq!(
        shown_for,
        worn.equipped_weapon_model(creature(), slots::RIGHT_WEAPON)
    );
    assert_eq!(shown_for.as_deref(), Some("i_blade_001"));
}

#[test]
fn body_appearance_for_equals_body_appearance_with_for_a_worn_and_an_unworn_item() {
    let mut w = world_with(SPLIT);
    let id = w.add_item(armour(2, 5, creature())).unwrap();
    let rules = w.rules().unwrap();
    // Worn: base item 2 (`b`), variation 5.
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 0, Some((2, 5)), 50),
        w.body_appearance_with(creature(), Some(id))
    );
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 0, Some((2, 5)), 50),
        shown("syn_mb", Some("syn_tb05"))
    );
    // Unworn: the default letter and variation one.
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 0, None, 50),
        w.body_appearance_with(creature(), None)
    );
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 0, None, 50),
        shown("syn_mc", Some("syn_ta01"))
    );
    // A variation of zero is one; an unknown base item or row is the default / none.
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 0, Some((99, 0)), 50),
        shown("syn_mc", Some("syn_ta01"))
    );
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, 7, None, 50),
        None
    );
    assert_eq!(
        cotoroid_core::items::body_appearance_for(rules, -1, None, 50),
        None
    );
}

#[test]
fn a_disguise_replaces_the_worn_armour_body_pt8_8() {
    // The player wears plate (body type `b`); a disguise as the same split row
    // shows that row's default body, not the armour's.
    let mut w = world_with(SPLIT);
    w.add_item(armour(2, 5, player())).unwrap();
    assert_eq!(
        w.body_appearance(player()),
        shown("syn_mb", Some("syn_tb05"))
    );
    let disguise = w.test_apply_effect(
        player(),
        cotoroid_core::EffectKind::Disguise { appearance: 0 },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    );
    assert!(disguise.is_some());
    assert_eq!(
        w.body_appearance(player()),
        shown("syn_mc", Some("syn_ta01"))
    );
    // A split-body disguise keeps the wearer's head.
    assert!(!w.disguise_hides_head(player()));
    let id = disguise.unwrap();
    assert_eq!(w.test_remove_effect(player(), id), 1);
    assert_eq!(
        w.body_appearance(player()),
        shown("syn_mb", Some("syn_tb05"))
    );
}

/// [`SPLIT`] with dark textures for the bare body and for type `b`, or only for
/// the bare body, in a world of `game`.
fn dark_world(game: GameId, good_evil: i32, b_evil: &str) -> World {
    let mut m = module();
    let mut t = TwoDa::parse(&appearance(SPLIT)).unwrap();
    for (column, cell) in [("texaevil", "Syn_Dark"), ("texbevil", b_evil)] {
        t.columns.push(column.into());
        t.rows[0]
            .cells
            .push((cell != "****").then(|| cell.to_owned()));
    }
    m.file("appearance.2da", t.to_binary().unwrap());
    m.file("baseitems.2da", baseitems());
    let mut w = crate::k2_balance::enter(&m, game, 1);
    w.test_set_alignment(creature(), good_evil);
    w
}

#[test]
fn a_bare_body_turns_dark_at_each_games_alignment() {
    // 30 in KotOR I, 40 in KotOR II.
    for (game, good_evil, dark) in [
        (GameId::K1, 0, true),
        (GameId::K1, 30, true),
        (GameId::K1, 31, false),
        (GameId::K1, 100, false),
        (GameId::K2, 40, true),
        (GameId::K2, 41, false),
    ] {
        let w = dark_world(game, good_evil, "****");
        let texture = if dark { "syn_dark01" } else { "syn_ta01" };
        assert_eq!(
            w.body_appearance(creature()),
            shown("syn_mc", Some(texture)),
            "{game:?} {good_evil}"
        );
        // Each by its own alignment.
        assert_eq!(
            w.body_appearance(player()),
            shown("syn_mc", Some("syn_ta01"))
        );
    }
}

#[test]
fn armour_turns_dark_only_where_the_table_has_a_dark_texture_for_it() {
    for (b_evil, texture) in [("Syn_DarkB", "syn_darkb01"), ("****", "syn_tb05")] {
        let mut w = dark_world(GameId::K2, 10, b_evil);
        w.add_item(armour(2, 5, creature())).unwrap();
        assert_eq!(
            w.body_appearance(creature()),
            shown("syn_mb", Some(texture))
        );
    }
}

#[test]
fn a_letter_past_j_selects_its_own_columns() {
    // KotOR II has `a` to `n`.
    let mut m = module();
    let mut t = TwoDa::parse(&appearance(SPLIT)).unwrap();
    for (column, cell) in [("modeln", "Syn_MN"), ("texn", "Syn_TN")] {
        t.columns.push(column.into());
        t.rows[0].cells.push(Some(cell.to_owned()));
    }
    m.file("appearance.2da", t.to_binary().unwrap());
    let mut b = TwoDa::parse(&baseitems()).unwrap();
    let last = b.columns.len() - 1;
    b.rows[2].cells[last] = Some("N".to_owned());
    m.file("baseitems.2da", b.to_binary().unwrap());
    let mut w = load(&m, 0);
    w.add_item(armour(2, 3, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mn", Some("syn_tn03"))
    );
}

/// A row of full clothes (type `b`) whose other bodies are another row's split
/// ones, and that row, which points back for the clothes (the shape of
/// KotOR II's Handmaiden).
fn linked_world(stored_row: u16, good_evil: i32) -> World {
    let mut m = module();
    let mut t = TwoDa::parse(&appearance([
        "full", "F", "syn_mc", "&1", "syn_mc", "&1", "****", "****", "****",
    ]))
    .unwrap();
    t.push_row(
        [
            "split",
            "B",
            "****",
            "syn_bare",
            "&0",
            "syn_mk",
            "syn_tbare",
            "****",
            "syn_tk",
            "1",
        ]
        .iter()
        .map(|c| (*c != "****").then(|| (*c).to_owned()))
        .collect(),
    );
    t.columns.push("texbevil".into());
    for (row, cell) in t.rows.iter_mut().zip(["Syn_Dark", "syn_never"]) {
        row.cells.push(Some(cell.to_owned()));
    }
    m.file("appearance.2da", t.to_binary().unwrap());
    m.file("baseitems.2da", baseitems());
    m.set("syn_c.utc", "Appearance_Type", Value::Word(stored_row));
    let mut w = crate::k2_balance::enter(&m, GameId::K2, 1);
    w.test_set_alignment(creature(), good_evil);
    w
}

#[test]
fn a_row_that_points_at_another_shows_that_rows_body() {
    for stored in [0, 1] {
        // Nothing worn: the split row's bare body, with a separate head.
        let mut w = linked_world(stored, 90);
        assert_eq!(
            w.body_appearance(creature()),
            shown("syn_bare", Some("syn_tbare01")),
            "row {stored}"
        );
        assert!(!w.body_hides_head(creature()));
        // Her own clothes (type `b`): the full model, which has its head.
        let clothes = w.add_item(armour(2, 5, creature())).unwrap();
        assert_eq!(w.body_appearance(creature()), shown("syn_mc", None));
        assert!(w.body_hides_head(creature()));
        // The preview of nothing worn, with the clothes on.
        assert!(!w.body_hides_head_with(creature(), None));
        // Any other armour: the split row's, with the item's variation.
        assert!(w.update_item(clothes, |i| i.base_item = 3));
        assert_eq!(
            w.body_appearance(creature()),
            shown("syn_mk", Some("syn_tk05"))
        );
        assert!(!w.body_hides_head(creature()));
    }
    // The dark texture of the full model, always number 01.
    let mut w = linked_world(0, 10);
    w.add_item(armour(2, 5, creature())).unwrap();
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_mc", Some("syn_dark01"))
    );
}

fn stored_row(w: &World) -> i32 {
    w.sheet(creature()).unwrap().appearance
}

#[test]
fn a_pointer_row_is_stored_anew_when_the_body_switches() {
    // Loading rebuilds the body: the clothes row, wearing nothing, becomes the split row.
    let mut w = linked_world(0, 90);
    assert_eq!(stored_row(&w), 1);
    let bare = w.body_appearance(creature());
    assert_eq!(bare, shown("syn_bare", Some("syn_tbare01")));
    // Her own clothes (letter b) put the full row back.
    let clothes = w.add_item(in_pack(armour(2, 5, creature()))).unwrap();
    w.equip_item(creature(), clothes, slots::BODY).unwrap();
    assert_eq!(stored_row(&w), 0);
    assert_eq!(w.body_appearance(creature()), shown("syn_mc", None));
    assert!(w.body_hides_head(creature()));
    // Other clothes (letter a): the split row again, with the item's variation.
    let other = w.add_item(in_pack(armour(4, 4, creature()))).unwrap();
    w.equip_item(creature(), other, slots::BODY).unwrap();
    assert_eq!(stored_row(&w), 1);
    assert_eq!(
        w.body_appearance(creature()),
        shown("syn_bare", Some("syn_tbare04"))
    );
    // Taking it off: still the split row, the bare body as before.
    w.unequip_item(creature(), other).unwrap();
    assert_eq!(stored_row(&w), 1);
    assert_eq!(w.body_appearance(creature()), bare);
    // The clothes off again after wearing them.
    w.equip_item(creature(), clothes, slots::BODY).unwrap();
    assert_eq!(stored_row(&w), 0);
    w.unequip_item(creature(), clothes).unwrap();
    assert_eq!(stored_row(&w), 1);
    assert_eq!(w.body_appearance(creature()), bare);
}

#[test]
fn a_disguise_leaves_the_stored_pointer_row_alone() {
    let mut w = linked_world(1, 90);
    assert!(
        w.test_apply_effect(
            creature(),
            cotoroid_core::EffectKind::Disguise { appearance: 0 },
            cotoroid_protocol::EffectDuration::Permanent,
            0,
            None,
        )
        .is_some()
    );
    let clothes = w.add_item(in_pack(armour(2, 5, creature()))).unwrap();
    w.equip_item(creature(), clothes, slots::BODY).unwrap();
    assert_eq!(stored_row(&w), 1);
}
