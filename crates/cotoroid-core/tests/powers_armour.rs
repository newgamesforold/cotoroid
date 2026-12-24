// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0028 amendment 9: a power whose `forbiditemmask`
//! overlaps the caster's equipment bits is refused (armour of the six armour
//! base items sets one bit each; robes and clothing set none), and a saber
//! throw without a lightsaber reports `MissingEquipment`. Synthetic tables.

use crate::combat_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::ai::tactics::friendly_talents;
use cotoroid_core::items::slots;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{
    CastFailure, CastRefusal, CommandOutcome, CoreCommand, CoreEvent, EntityId, QueueMode,
    RejectReason,
};

use combat_common::{cmd, creature, idle, load, outcome, player};
use items_common::{baseitems_table, equip_entry, items_module, tag_of, uti};
use scripts_common::{E, TestModule, act, call, d, tag};

/// Row 0: forbidden in armour (`0x003f`), personal, 10 Force points.
const WARD: i32 = 0;
/// Row 1: no mask, personal.
const FREE: i32 = 1;
/// Row 2: a saber throw (needs a lightsaber).
const THROW: i32 = 2;

const ROBE: i32 = 35;
const PLATE: i32 = 38;
const LAST_ARMOUR: i32 = 43;
const SABER: i32 = 8;
/// Rows past the K1 ones (see `itemtype_table`).
const MOD_PLATE: i32 = 44;
const HELMET: i32 = 45;
const MOD_SABER: i32 = 46;

fn spells_2da() -> Vec<u8> {
    let cols = [
        "label",
        "name",
        "forcepoints",
        "masterspell",
        "usertype",
        "iconresref",
        "category",
        "maxcr",
        "range",
        "impactscript",
        "conjtime",
        "casttime",
        "catchtime",
        "catchanim",
        "castanim",
        "conjanim",
        "hostilesetting",
        "inate",
        "forbiditemmask",
    ];
    let row = |label: &'static str, range: &'static str, mask: &'static str| {
        [
            label, "50", "10", "****", "1", "ip0", "0x1408", "3", range, "syn_imp", "1700", "1330",
            "0", "hand", "hand", "hand", "0", "2", mask,
        ]
    };
    let ward = row("Ward", "P", "0x003f");
    let free = row("Free", "P", "0x0000");
    let mut throw = row("Throw", "L", "****");
    throw[13] = "CATCH";
    throw[14] = "throw";
    throw[15] = "throw";
    throw[16] = "1";
    throw[6] = "0x1101";
    cotoroid_rules::testing::table(&cols, &[ward.as_slice(), free.as_slice(), throw.as_slice()])
        .to_binary()
        .unwrap()
}

/// The synthetic `baseitems.2da` with an `itemtype` column: the shared rows 0 to 5 (no type), pads for rows 6 to 43, and three
/// rows at non-standard places. Rows 38 to 43 are types 31 to 36 (the six
/// armour classes), rows 8 to 10 are types 41, 39 and 40 (the lightsabers).
fn itemtype_table() -> cotoroid_formats::twoda::TwoDa {
    let shared = baseitems_table();
    let cols = [
        "label",
        "equipableslots",
        "stacking",
        "rangedweapon",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "weapontype",
        "itemtype",
    ];
    let mut table =
        cotoroid_formats::twoda::TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    let mut push = |cells: Vec<Option<String>>, itemtype: Option<i32>| {
        let mut cells = cells;
        cells.resize(9, None);
        cells.push(itemtype.map(|t| t.to_string()));
        table.push_row(cells);
    };
    for row in 0..shared.row_count() {
        let cells = (0..9)
            .map(|c| shared.cell(row, c).map(str::to_owned))
            .collect();
        push(cells, None);
    }
    let pad = |label: String, slots: &str| {
        vec![
            Some(label),
            Some(slots.to_owned()),
            Some("1".to_owned()),
            Some("0".to_owned()),
        ]
    };
    for i in 6..=LAST_ARMOUR {
        let itemtype = match i {
            8 => Some(41),
            9 => Some(39),
            10 => Some(40),
            38..=43 => Some(31 + (i - 38)),
            _ => None,
        };
        push(pad(format!("syn_pad{i}"), "0x2"), itemtype);
    }
    // Not where the K1 rows are: armour class 6 (type 33) as a mod adds it,
    // a type 31 helmet, and a type 40 weapon in a hand slot.
    push(pad("syn_modplate".into(), "0x2"), Some(33));
    push(pad("syn_helmet".into(), "0x1"), Some(31));
    push(pad("syn_modsaber".into(), "0x10"), Some(40));
    table
}

/// A module where `SYN_CREATURE` wears `body` (a base item) and casts `spell`
/// on itself when the module loads.
fn module(body: Option<i32>, spell: i32) -> TestModule {
    let mut m = items_module();
    let table = itemtype_table();
    m.file("baseitems.2da", table.to_binary().unwrap());
    for (name, base) in [
        ("syn_plate", PLATE),
        ("syn_robe", ROBE),
        ("syn_saber", SABER),
    ] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![("BaseItem", Value::Int(base)), ("Tag", tag_of(name))],
            ),
        );
    }
    let worn: Vec<Struct> = body
        .map(|b| {
            let name = if b == ROBE { "syn_robe" } else { "syn_plate" };
            vec![equip_entry(slots::flag(slots::BODY), name)]
        })
        .unwrap_or_default();
    m.set("syn_c.utc", "Equip_ItemList", Value::List(worn));
    m.file("repute.2da", combat_common::repute());
    m.file("spells.2da", spells_2da());
    m.script("syn_imp", vec![]);
    m.script(
        "syn_pw_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d(
                    "ActionCastSpellAtObject",
                    vec![
                        E::I(spell),
                        if spell == THROW {
                            call("GetFirstPC", vec![])
                        } else {
                            tag("SYN_CREATURE")
                        },
                        E::I(0),
                        E::I(0),
                        E::I(0),
                        E::I(0),
                        E::I(0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_pw_load");
    m
}

fn world(body: Option<i32>, spell: i32) -> World {
    let mut w = load(&module(body, spell), 0);
    // Known before the first tick, so the script's cast is not refused.
    w.learn_power(creature(), spell);
    for who in [creature(), player()] {
        w.learn_power(who, WARD);
        w.learn_power(who, FREE);
        let hp = w.sheet(who).unwrap().hit_points;
        w.test_set_points(who, hp, 100, 100);
    }
    w
}

fn failures(events: &[CoreEvent]) -> Vec<CastFailure> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastFailed { reason, .. } | CoreEvent::CastCut { reason, .. } => {
                Some(*reason)
            }
            _ => None,
        })
        .collect()
}

fn completed(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::CastCompleted { .. }))
        .count()
}

fn force(w: &World, who: EntityId) -> i32 {
    w.sheet(who).unwrap().force_points
}

/// Puts armour of `base_item` in the pack of `who` and wears it on the body.
fn wear(w: &mut World, who: EntityId, base_item: i32) {
    wear_in(w, who, base_item, slots::BODY);
}

/// Puts an item of `base_item` in the pack of `who` and wears it in `slot`.
fn wear_in(w: &mut World, who: EntityId, base_item: i32, slot: u8) {
    let item = w
        .add_item(Item {
            template: None,
            tag: "syn_worn".into(),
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
            texture_variation: 1,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(who),
        })
        .unwrap();
    w.equip_item(who, item, slot).unwrap();
}

#[test]
fn a_forbidden_power_in_armour_fails_and_spends_nothing() {
    for armour in PLATE..=LAST_ARMOUR {
        let mut w = world(Some(armour), WARD);
        let before = force(&w, creature());
        let ev = idle(&mut w, 200);
        assert_eq!(
            failures(&ev),
            vec![CastFailure::ForbiddenEquipment],
            "base item {armour}"
        );
        assert_eq!(completed(&ev), 0);
        assert_eq!(force(&w, creature()), before, "nothing spent");
    }
}

#[test]
fn the_same_power_in_a_robe_or_without_armour_succeeds() {
    for body in [Some(ROBE), None] {
        let mut w = world(body, WARD);
        let before = force(&w, creature());
        let ev = idle(&mut w, 200);
        assert!(failures(&ev).is_empty(), "{body:?}: {:?}", failures(&ev));
        assert_eq!(completed(&ev), 1, "{body:?}");
        assert_eq!(force(&w, creature()), before - 10);
    }
}

#[test]
fn an_unforbidden_power_in_armour_succeeds() {
    let mut w = world(Some(PLATE), FREE);
    let ev = idle(&mut w, 200);
    assert!(failures(&ev).is_empty());
    assert_eq!(completed(&ev), 1);
}

#[test]
fn armour_put_on_during_the_cast_aborts_it() {
    let mut w = world(Some(ROBE), WARD);
    let before = force(&w, creature());
    let mut ev = idle(&mut w, 20);
    assert!(failures(&ev).is_empty(), "started in the robe");
    // The robe is replaced by plate while the power is gathering.
    wear(&mut w, creature(), PLATE);
    ev.extend(idle(&mut w, 200));
    assert_eq!(failures(&ev), vec![CastFailure::ForbiddenEquipment]);
    assert_eq!(completed(&ev), 0);
    assert_eq!(force(&w, creature()), before, "nothing spent");
}

#[test]
fn a_player_cast_in_armour_is_refused() {
    let mut w = world(None, FREE);
    idle(&mut w, 2);
    wear(&mut w, player(), PLATE);
    let cast = |power| CoreCommand::CastPower {
        actor: player(),
        power,
        target: player(),
        queue: QueueMode::Replace,
    };
    let (ev, _) = w.step(&[cmd(1, cast(WARD))]);
    assert_eq!(
        outcome(&ev, 1),
        Some(CommandOutcome::Rejected(RejectReason::CannotCast(
            CastRefusal::ForbiddenEquipment
        )))
    );
    let (ev, _) = w.step(&[cmd(2, cast(FREE))]);
    assert!(!matches!(
        outcome(&ev, 2),
        Some(CommandOutcome::Rejected(_))
    ));
}

#[test]
fn the_power_list_marks_what_the_gear_blocks() {
    let mut w = world(None, FREE);
    idle(&mut w, 2);
    let blocked = |w: &World| -> Vec<(i32, Option<CastRefusal>)> {
        w.power_views(player())
            .iter()
            .map(|p| (p.spell, p.blocked))
            .collect()
    };
    assert_eq!(blocked(&w), vec![(WARD, None), (FREE, None)]);
    wear(&mut w, player(), PLATE);
    assert_eq!(
        blocked(&w),
        vec![(WARD, Some(CastRefusal::ForbiddenEquipment)), (FREE, None)]
    );
    wear(&mut w, player(), ROBE);
    assert_eq!(blocked(&w), vec![(WARD, None), (FREE, None)]);
}

#[test]
fn the_armour_card_lists_the_powers_it_blocks() {
    let mut w = world(None, FREE);
    idle(&mut w, 2);
    assert_eq!(w.powers_blocked_by_armour(player(), PLATE), vec![WARD]);
    assert_eq!(
        w.powers_blocked_by_armour(player(), LAST_ARMOUR),
        vec![WARD]
    );
    assert!(w.powers_blocked_by_armour(player(), ROBE).is_empty());
    assert!(w.powers_blocked_by_armour(player(), 1).is_empty());
    assert_eq!(w.base_item_equipment_bits(PLATE), 1);
    assert_eq!(w.base_item_equipment_bits(LAST_ARMOUR), 1 << 5);
    assert_eq!(w.base_item_equipment_bits(ROBE), 0);
    assert_eq!(w.equipment_bits(player()), 0);
    wear(&mut w, player(), PLATE);
    assert_eq!(w.equipment_bits(player()), 1);
}

#[test]
fn the_bits_come_from_the_itemtype_of_every_slot_not_from_the_row_or_the_body_slot() {
    let mut w = world(None, FREE);
    idle(&mut w, 2);
    // An armour class at a row no K1 constant names: type 33 sets bit 2.
    assert_eq!(w.base_item_equipment_bits(MOD_PLATE), 1 << 2);
    wear(&mut w, player(), MOD_PLATE);
    assert_eq!(w.equipment_bits(player()), 1 << 2);
    assert_eq!(
        w.equipment_refusal_for(player(), WARD),
        Some(CastRefusal::ForbiddenEquipment)
    );
    assert_eq!(w.powers_blocked_by_armour(player(), MOD_PLATE), vec![WARD]);
    // A type 31 item in the head slot sets bit 0 as well.
    wear_in(&mut w, player(), HELMET, slots::HEAD);
    assert_eq!(w.equipment_bits(player()), (1 << 2) | 1);
    // A robe sets none, in the body slot too: only the helmet is left.
    wear(&mut w, player(), ROBE);
    assert_eq!(w.equipment_bits(player()), 1);
}

#[test]
fn a_lightsaber_bit_comes_from_itemtype_39_to_41() {
    let mut w = world(None, THROW);
    idle(&mut w, 2);
    w.learn_power(player(), THROW);
    assert_eq!(
        w.equipment_refusal_for(player(), THROW),
        Some(CastRefusal::MissingEquipment)
    );
    for base in [SABER, MOD_SABER] {
        assert_eq!(w.base_item_equipment_bits(base), 0x40, "base item {base}");
    }
    wear_in(&mut w, player(), MOD_SABER, slots::RIGHT_WEAPON);
    assert_eq!(w.equipment_bits(player()), 0x40);
    assert_eq!(w.equipment_refusal_for(player(), THROW), None);
}

#[test]
fn a_saber_throw_without_a_lightsaber_reports_missing_equipment() {
    let mut w = world(None, THROW);
    let ev = idle(&mut w, 120);
    assert_eq!(failures(&ev), vec![CastFailure::MissingEquipment]);
    assert_eq!(completed(&ev), 0);
}

#[test]
fn the_tactician_never_picks_a_power_the_gear_blocks() {
    let mut w = world(None, FREE);
    idle(&mut w, 2);
    let spells = |w: &World| -> Vec<i32> {
        friendly_talents(w, creature())
            .into_iter()
            .map(|t| t.spell)
            .collect()
    };
    assert!(spells(&w).contains(&WARD));
    wear(&mut w, creature(), PLATE);
    let in_armour = spells(&w);
    assert!(!in_armour.contains(&WARD), "{in_armour:?}");
    assert!(in_armour.contains(&FREE));
}
