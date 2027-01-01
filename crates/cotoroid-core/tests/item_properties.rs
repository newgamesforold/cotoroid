// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Item properties that act while an item is worn, and the equip
//! restrictions (ADR-0030 amendment 2, `specs/items.md` section
//! 14) on the synthetic module with the synthetic rules tables and a
//! synthetic `baseitems.2da` and cost tables. Tests that pin a provisional
//! choice say so in their doc comment. No game
//! content.

use crate::combat_common;
use crate::interact_common;
use crate::items_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::effects::StateKind;
use cotoroid_core::items::{Item, ItemLocation, slots};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, ItemProp, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    Command, CommandOutcome, CoreCommand, CoreEvent, EntityId, EquipRefusal, ItemId, RejectReason,
};
use cotoroid_save::native::NativeSave;

use combat_common::{cmd, creature, module, outcome, player};
use items_common::{entry, equip_entry, rr, uti};

// ---- the synthetic tables ---------------------------------------------------------

const BLADE: i32 = 0;
const GREAT: i32 = 1;
const PLATE: i32 = 2;
const DROID_PLATE: i32 = 3;
const GAUNTLETS: i32 = 4;
const ROBE: i32 = 5;
const BELT: i32 = 6;
const PISTOL: i32 = 7;
const CLAW: i32 = 8;
const ODD: i32 = 9;
const DUO: i32 = 10;

/// The feat the blade needs.
const BLADE_FEAT: i32 = 20;
/// The second required feat of the `Duo` blade, and the all-proficiency feat.
const DUO_SECOND_FEAT: i32 = 21;
const PROFICIENCY_ALL: i32 = 93;

// Property ids of the K1 declarations (the synthetic registry has none, so the
// layer's fallbacks are what these are).
const P_ABILITY: i32 = 0;
const P_AC: i32 = 1;
const P_ENHANCE: i32 = 5;
const P_ATTACK_PENALTY: i32 = 8;
const P_FEAT: i32 = 9;
const P_DAMAGE: i32 = 11;
const P_IMMUNITY: i32 = 24;
const P_SAVE_ELEMENT: i32 = 26;
const P_SAVE_SPECIFIC: i32 = 27;
const P_SKILL: i32 = 36;
const P_ATTACK: i32 = 38;
const P_LIMIT_ALIGN: i32 = 43;
const P_LIMIT_CLASS: i32 = 44;
const P_LIMIT_RACE: i32 = 45;
const P_DECR_ABILITY: i32 = 19;
const P_LIMIT_FEAT: i32 = 57;
const P_DAMAGE_IMMUNITY: i32 = 14;
const P_DAMAGE_RESIST: i32 = 17;
const P_FORCE_RESIST: i32 = 25;
const P_KEEN: i32 = 28;
const P_LIGHT: i32 = 29;
const P_ON_HIT: i32 = 32;
const P_TRUE_SEEING: i32 = 47;
const P_DEFLECT: i32 = 55;
const P_DEFLECT_DECREASE: i32 = 56;

// Cost tables (rows of the synthetic `iprp_costtable.2da`).
const T_BONUS: i32 = 1;
const T_MELEE: i32 = 2;
const T_DAMAGE: i32 = 4;
const T_NEG5: i32 = 20;
const T_IMMUNE: i32 = 5;
const T_RESIST: i32 = 7;
const T_SR: i32 = 11;
const T_ONHIT_DC: i32 = 25;

fn table(cols: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for r in rows {
        t.push_row(
            r.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap()
}

/// The synthetic `baseitems.2da`: the columns the rules read, plus the
/// restriction columns.
fn baseitems() -> Vec<u8> {
    let cols = [
        "label",
        "name",
        "equipableslots",
        "itemclass",
        "weaponwield",
        "weapontype",
        "damageflags",
        "weaponsize",
        "rangedweapon",
        "maxattackrange",
        "prefattackdist",
        "minrange",
        "maxrange",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "baseac",
        "dexbonus",
        "reqfeat0",
        "reqfeat1",
        "reqfeat2",
        "reqfeat3",
        "reqfeat4",
        "ammunitiontype",
        "specfeat",
        "focfeat",
        "basecost",
        "itemtype",
        "droidorhuman",
        "denysubrace",
    ];
    let weapon = |label: &str, slots: &str, wield: &str, req: &str| -> Vec<String> {
        [
            label, "30", slots, "i_blade", wield, "3", "1", "3", "****", "****", "1.5", "0", "100",
            "1", "8", "2", "2", "****", "0", req, "****", "****", "****", "****", "****", "2", "1",
            "2.5", "1", "0", "0",
        ]
        .map(str::to_owned)
        .to_vec()
    };
    let other = |label: &str, slots: &str, baseac: &str, dex: &str, droid: &str, deny: &str| {
        [
            label, "32", slots, "i_plate", "****", "****", "****", "****", "****", "****", "****",
            "0", "100", "****", "****", "****", "****", baseac, dex, "****", "****", "****",
            "****", "****", "****", "****", "****", "9", "3", droid, deny,
        ]
        .map(str::to_owned)
        .to_vec()
    };
    // A blade listing two required feats.
    let mut duo = weapon("Duo", "0x0030", "2", "20");
    duo[20] = "21".to_owned();
    // A blade whose focus feat is the lightsaber's.
    let mut saber = weapon("Saber", "0x0030", "2", "****");
    saber[26] = "36".to_owned();
    let rows = [
        weapon("Blade", "0x0030", "2", "20"),
        weapon("Great", "0x0010", "3", "****"),
        other("Plate", "0x0002", "5", "2", "0", "0"),
        other("DroidPlate", "0x0002", "3", "6", "2", "0"),
        other("Gauntlets", "0x0008", "****", "****", "1", "0"),
        other("Robe", "0x0002", "****", "8", "0", "0x00000002"),
        other("Belt", "0x0400", "****", "****", "0", "0"),
        weapon("Pistol", "0x0030", "4", "****"),
        // A creature weapon: no dice of its own (monster damage gives them).
        other("Claw", "0x1C000", "****", "****", "0", "0"),
        // A droid-or-human value the rule does not know.
        other("Odd", "0x0400", "****", "****", "3", "0"),
        duo,
        saber,
    ];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for r in rows {
        t.push_row(r.iter().map(|c| (c != "****").then(|| c.clone())).collect());
    }
    t.to_binary().unwrap()
}

fn add_tables(m: &mut scripts_common::TestModule) {
    m.file("baseitems.2da", baseitems());
    let mut names = vec!["****"; 26];
    names[1] = "iprp_bonuscost";
    names[2] = "iprp_meleecost";
    names[4] = "iprp_damagecost";
    names[19] = "iprp_monstcost";
    names[20] = "iprp_neg5cost";
    names[5] = "iprp_immuncost";
    names[7] = "iprp_resistcost";
    names[11] = "iprp_srcost";
    names[25] = "iprp_onhitdc";
    let rows: Vec<Vec<&str>> = names.iter().map(|n| vec![*n]).collect();
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file("iprp_costtable.2da", table(&["name"], &refs));
    let plus = table(
        &["label", "value"],
        &[
            &["Random", "0"],
            &["1", "1"],
            &["2", "2"],
            &["3", "3"],
            &["4", "4"],
            &["5", "5"],
        ],
    );
    m.file("iprp_bonuscost.2da", plus.clone());
    m.file("iprp_meleecost.2da", plus);
    m.file(
        "iprp_damagecost.2da",
        table(
            &["label", "numdice", "die"],
            &[
                &["Random", "****", "****"],
                &["1", "****", "****"],
                &["2", "****", "****"],
                &["3", "****", "****"],
                &["4", "****", "****"],
                &["5", "****", "****"],
                &["1d4", "1", "4"],
                &["1d6", "1", "6"],
                &["1d8", "1", "8"],
                &["1d10", "1", "10"],
                &["2d6", "2", "6"],
            ],
        ),
    );
    m.file(
        "iprp_monstcost.2da",
        table(
            &["label", "numdice", "die"],
            &[
                &["Random", "****", "****"],
                &["1d6", "1", "6"],
                &["2d6", "2", "6"],
            ],
        ),
    );
    m.file(
        "iprp_neg5cost.2da",
        table(
            &["label", "value"],
            &[
                &["Random", "0"],
                &["-1", "-1"],
                &["-2", "-2"],
                &["-3", "-3"],
            ],
        ),
    );
}

fn add_meaning_tables(m: &mut scripts_common::TestModule) {
    m.file(
        "iprp_immuncost.2da",
        table(
            &["label", "value"],
            &[&["Random", "0"], &["50", "50"], &["100", "100"]],
        ),
    );
    m.file(
        "iprp_resistcost.2da",
        table(
            &["label", "amount"],
            &[&["Random", "****"], &["5", "5"], &["10", "10"]],
        ),
    );
    m.file(
        "iprp_srcost.2da",
        table(
            &["label", "value"],
            &[&["10", "10"], &["12", "12"], &["14", "14"]],
        ),
    );
    m.file(
        "iprp_onhitdc.2da",
        table(
            &["label", "value"],
            &[&["10", "10"], &["14", "14"], &["18", "18"], &["100", "100"]],
        ),
    );
    let labels = [
        "Backstab",
        "LvL/Ab_drain",
        "MindSpells",
        "Poison",
        "Disease",
        "Fear",
        "Knockdown",
        "Paralysis",
        "Critical_Hits",
        "Death_Magic",
    ];
    let rows: Vec<Vec<&str>> = labels.iter().map(|l| vec![*l]).collect();
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file("iprp_immunity.2da", table(&["label"], &refs));
    m.file(
        "iprp_onhit.2da",
        table(
            &["label", "param1resref"],
            &[
                &["Sleep", "1"],
                &["Stun", "1"],
                &["Paralyze", "1"],
                &["Confusion", "1"],
                &["Fear", "1"],
                &["Slow", "1"],
                &["AbilityDrain", "2"],
                &["ItemPoison", "10"],
                &["SlayRG", "5"],
                &["SlayAG", "3"],
                &["Instant_Death", "****"],
            ],
        ),
    );
    m.file(
        "iprp_onhitdur.2da",
        table(
            &["effectchance", "durationrounds"],
            &[
                &["25", "2"],
                &["50", "3"],
                &["100", "4"],
                &["0", "2"],
                &["100", "0"],
            ],
        ),
    );
    let params = [
        "IPRP_DAMAGETYPE",
        "IPRP_ONHITDUR",
        "IPRP_ABILITIES",
        "IPRP_ALIGNGRP",
        "IPRP_ALIGNMENT",
        "racialtypes",
        "disease",
        "IPRP_AMOUNT",
        "poison",
        "IPRP_COLOR",
        "POISON",
        "IPRP_WEIGHTINC",
    ];
    let rows: Vec<Vec<&str>> = params.iter().map(|l| vec![*l]).collect();
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file("iprp_paramtable.2da", table(&["tableresref"], &refs));
    m.file(
        "poison.2da",
        table(
            &["duration"],
            &[&["36"], &["21"], &["12"], &["30"], &["30"], &["30"]],
        ),
    );
}

fn content() -> scripts_common::TestModule {
    let mut m = module();
    add_tables(&mut m);
    add_meaning_tables(&mut m);
    m
}

fn world() -> World {
    combat_common::load(&content(), 1)
}

// ---- items -------------------------------------------------------------------------

fn prop(name: i32, subtype: i32, table: i32, value: i32) -> ItemProp {
    ItemProp {
        name,
        subtype,
        cost_table: Some(table),
        cost_value: Some(value),
        ..Default::default()
    }
}

fn give(w: &mut World, owner: EntityId, base: i32, props: Vec<ItemProp>) -> ItemId {
    w.add_item(Item {
        template: None,
        tag: format!("t{base}"),
        base_item: base,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: u32::try_from(props.len()).unwrap(),
        props,
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(owner),
    })
    .expect("the owner holds items")
}

fn equip_cmd(actor: EntityId, item: ItemId, slot: u8) -> CoreCommand {
    CoreCommand::Equip { actor, item, slot }
}

fn run(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[cmd(90, body)]);
    (outcome(&events, 90).expect("result"), events)
}

fn equip(w: &mut World, item: ItemId, slot: u8) -> Vec<CoreEvent> {
    let (o, events) = run(w, equip_cmd(player(), item, slot));
    assert_eq!(o, CommandOutcome::Accepted { action: None }, "{events:?}");
    events
}

fn unequip(w: &mut World, item: ItemId) {
    let (o, _) = run(
        w,
        CoreCommand::Unequip {
            actor: player(),
            item,
        },
    );
    assert_eq!(o, CommandOutcome::Accepted { action: None });
}

fn refusal(w: &mut World, item: ItemId, slot: u8) -> EquipRefusal {
    match run(w, equip_cmd(player(), item, slot)).0 {
        CommandOutcome::Rejected(RejectReason::CannotEquip(r)) => r,
        other => panic!("expected an equip refusal, got {other:?}"),
    }
}

fn kinds(w: &World, id: EntityId) -> Vec<EffectKind> {
    w.effects_of(id).iter().map(|e| e.kind).collect()
}

fn derived(w: &World) -> cotoroid_core::Derived {
    w.derived(player()).expect("sheet")
}

// ---- property families -------------------------------------------------------------

#[test]
fn an_ability_bonus_applies_while_the_item_is_worn_and_leaves_with_it() {
    let mut w = world();
    let before = derived(&w).values.abilities.con;
    let belt = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 2, T_BONUS, 3)]);
    equip(&mut w, belt, slots::BELT);
    assert_eq!(derived(&w).values.abilities.con, before + 3);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::AbilityIncrease {
            ability: 2,
            amount: 3
        }]
    );
    unequip(&mut w, belt);
    assert_eq!(derived(&w).values.abilities.con, before);
    assert!(w.effects_of(player()).is_empty());
    assert!(w.item_grant(belt).is_none());
}

#[test]
fn an_ability_penalty_reads_its_negative_cost_row() {
    let mut w = world();
    let before = derived(&w).values.abilities.str;
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_DECR_ABILITY, 0, T_NEG5, 2)],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(derived(&w).values.abilities.str, before - 2);
}

#[test]
fn armour_class_bonuses_are_dodge_on_every_slot_and_sum_without_a_cap() {
    let mut w = world();
    let base = derived(&w).values.defence.effects;
    let plate = give(&mut w, player(), PLATE, vec![prop(P_AC, 0, T_MELEE, 2)]);
    equip(&mut w, plate, slots::BODY);
    assert_eq!(
        w.effects_of(player())[0].kind,
        EffectKind::DefenceIncrease {
            amount: 2,
            modify_type: 0,
            damage_type: 8199
        }
    );
    assert_eq!(derived(&w).values.defence.effects, base + 2);
    let belt = give(&mut w, player(), BELT, vec![prop(P_AC, 0, T_MELEE, 1)]);
    equip(&mut w, belt, slots::BELT);
    assert_eq!(derived(&w).values.defence.effects, base + 3);
    unequip(&mut w, plate);
    assert_eq!(derived(&w).values.defence.effects, base + 1);
    // Past +10 nothing is cut: three slots of +5 count as +15.
    unequip(&mut w, belt);
    let big = give(&mut w, player(), BELT, vec![prop(P_AC, 0, T_MELEE, 5)]);
    equip(&mut w, big, slots::BELT);
    let gloves = give(&mut w, player(), GAUNTLETS, vec![prop(P_AC, 0, T_MELEE, 5)]);
    equip(&mut w, gloves, slots::HANDS);
    equip(&mut w, plate, slots::BODY);
    let plate_again = w.effects_of(player()).len();
    assert!(plate_again >= 3);
    assert_eq!(derived(&w).values.defence.effects, base + 5 + 5 + 2);
}

#[test]
fn an_attack_bonus_and_an_enhancement_add_on_one_weapon() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let atk = derived(&w).values.attack_effects;
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![
            prop(P_ENHANCE, 0, T_MELEE, 2),
            prop(P_ATTACK, 0, T_MELEE, 3),
        ],
    );
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    assert_eq!(derived(&w).values.attack_effects, atk + 5);
}

#[test]
fn armours_dexterity_cap_and_base_class_come_from_its_base_item() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.abilities.dexterity = 20);
    let open = derived(&w).values.defence;
    let plate = give(&mut w, player(), PLATE, vec![]);
    equip(&mut w, plate, slots::BODY);
    let worn = derived(&w).values.defence;
    assert_eq!(worn.armour, 5, "the base item's armour class");
    assert!(
        worn.dexterity <= 2 && worn.dexterity < open.dexterity,
        "the cap of 2 applies: {open:?} then {worn:?}"
    );
}

#[test]
fn weapon_properties_apply_in_a_weapon_slot_and_follow_the_hand() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let atk = derived(&w).values.attack_effects;
    let dmg = derived(&w).values.damage_effects;
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![
            prop(P_ATTACK, 0, T_MELEE, 2),
            prop(P_DAMAGE, 2, T_DAMAGE, 3),
        ],
    );
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    assert_eq!(derived(&w).values.attack_effects, atk + 2);
    // A damage bonus keeps its own damage type and is read
    // at the hit, not worn as a flat effect.
    assert_eq!(derived(&w).values.damage_effects, dmg);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::AttackIncrease {
            amount: 2,
            modifier_type: 1
        }]
    );
    // Moved to the off hand, the attack bonus is the off hand's.
    equip(&mut w, blade, slots::LEFT_WEAPON);
    assert_eq!(
        kinds(&w, player())[0],
        EffectKind::AttackIncrease {
            amount: 2,
            modifier_type: 2
        }
    );
    unequip(&mut w, blade);
    assert_eq!(derived(&w).values.attack_effects, atk);
    assert_eq!(derived(&w).values.damage_effects, dmg);
}

#[test]
fn a_weapon_property_on_a_belt_does_nothing_and_is_counted() {
    let mut w = world();
    let belt = give(&mut w, player(), BELT, vec![prop(P_ATTACK, 0, T_MELEE, 2)]);
    equip(&mut w, belt, slots::BELT);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(
        w.item_stats()
            .unmodelled
            .get("property:weapon_bound_outside_a_weapon_slot"),
        Some(&1)
    );
}

#[test]
fn enhancement_gives_attack_and_damage() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![prop(P_ENHANCE, 0, T_MELEE, 2)],
    );
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    assert_eq!(
        kinds(&w, player()),
        // The damage is read at the hit, not worn.
        vec![EffectKind::AttackIncrease {
            amount: 2,
            modifier_type: 1
        }]
    );
}

#[test]
fn an_attack_penalty_is_an_attack_decrease() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let atk = derived(&w).values.attack_effects;
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![prop(P_ATTACK_PENALTY, 0, T_NEG5, 2)],
    );
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    assert_eq!(derived(&w).values.attack_effects, atk - 2);
}

#[test]
fn saving_throw_and_skill_properties_reach_the_derived_view() {
    let mut w = world();
    let d0 = derived(&w);
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_SAVE_ELEMENT, 0, T_MELEE, 2),
            prop(P_SAVE_SPECIFIC, 3, T_MELEE, 1),
            prop(P_SKILL, 1, T_BONUS, 4),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    let d1 = derived(&w);
    assert_eq!(d1.values.fortitude.effects, d0.values.fortitude.effects + 2);
    assert_eq!(d1.values.will.effects, d0.values.will.effects + 2 + 1);
    assert_eq!(d1.values.skills[1], d0.values.skills[1] + 4);
    unequip(&mut w, belt);
    assert_eq!(derived(&w), d0);
}

#[test]
fn a_bonus_feat_is_on_the_sheet_only_while_worn() {
    let mut w = world();
    assert!(!w.has_feat(player(), 55));
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![ItemProp {
            name: P_FEAT,
            subtype: 55,
            ..Default::default()
        }],
    );
    equip(&mut w, belt, slots::BELT);
    assert!(w.has_feat(player(), 55));
    unequip(&mut w, belt);
    assert!(!w.has_feat(player(), 55));
    // A feat the wearer already has stays after the item goes.
    w.test_edit_sheet(player(), |s| s.progression.feats.push(55));
    equip(&mut w, belt, slots::BELT);
    unequip(&mut w, belt);
    assert!(w.has_feat(player(), 55));
}

#[test]
fn a_property_the_effect_layer_lacks_is_counted_by_name() {
    let mut w = world();
    let belt = give(&mut w, player(), BELT, vec![prop(P_LIGHT, 0, 0, 0)]);
    equip(&mut w, belt, slots::BELT);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(w.item_stats().unmodelled.get("property:LIGHT"), Some(&1));
}

#[test]
fn an_upgrade_gated_property_is_skipped() {
    let mut w = world();
    let mut gated = prop(P_ABILITY, 0, T_BONUS, 2);
    gated.upgrade = Some(1);
    let belt = give(&mut w, player(), BELT, vec![gated]);
    equip(&mut w, belt, slots::BELT);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(
        w.item_stats().unmodelled.get("property:needs_upgrade"),
        Some(&1)
    );
}

// ---- equip, displace, lose ---------------------------------------------------------

#[test]
fn displacing_an_item_takes_back_what_it_gave() {
    let mut w = world();
    let a = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 0, T_BONUS, 2)]);
    let b = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 1, T_BONUS, 4)]);
    equip(&mut w, a, slots::BELT);
    equip(&mut w, b, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::AbilityIncrease {
            ability: 1,
            amount: 4
        }]
    );
    assert!(w.item_grant(a).is_none() && w.item_grant(b).is_some());
}

#[test]
fn destroying_or_giving_away_a_worn_item_takes_back_what_it_gave() {
    let mut w = world();
    let a = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 0, T_BONUS, 2)]);
    equip(&mut w, a, slots::BELT);
    assert!(w.destroy_item(a));
    assert!(w.effects_of(player()).is_empty());
    let b = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 0, T_BONUS, 2)]);
    equip(&mut w, b, slots::BELT);
    w.transfer_item(b, creature()).unwrap();
    assert!(w.effects_of(player()).is_empty());
    assert!(w.item_grant(b).is_none());
}

#[test]
fn what_an_item_gave_survives_a_save_and_restore_and_leaves_with_the_item() {
    let m = content();
    let mut w = combat_common::load(&m, 1);
    let belt = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 2, T_BONUS, 3)]);
    equip(&mut w, belt, slots::BELT);
    let con = derived(&w).values.abilities.con;
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(derived(&restored).values.abilities.con, con);
    assert_eq!(restored.effects_of(player()).len(), 1);
    assert_eq!(restored.item_grant(belt), w.item_grant(belt));
    unequip(&mut restored, belt);
    assert!(restored.effects_of(player()).is_empty());
    assert_eq!(derived(&restored).values.abilities.con, con - 3);
}

#[test]
fn the_same_equips_give_the_same_world() {
    let run_once = || {
        let mut w = world();
        let belt = give(&mut w, player(), BELT, vec![prop(P_ABILITY, 2, T_BONUS, 3)]);
        equip(&mut w, belt, slots::BELT);
        let mut events = Vec::new();
        let mut snap = None;
        for _ in 0..30 {
            let (e, s) = w.step(&[]);
            events.extend(e);
            snap = Some(s);
        }
        cotoroid_core::determinism_hash(&events, &snap.unwrap()).unwrap()
    };
    assert_eq!(run_once(), run_once());
}

// ---- restrictions ------------------------------------------------------------------

#[test]
fn a_weapon_needs_its_proficiency_feat() {
    let mut w = world();
    let blade = give(&mut w, player(), BLADE, vec![]);
    assert_eq!(
        refusal(&mut w, blade, slots::RIGHT_WEAPON),
        EquipRefusal::NotProficient
    );
    assert!(w.item_in_slot(player(), slots::RIGHT_WEAPON).is_none());
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    equip(&mut w, blade, slots::RIGHT_WEAPON);
}

#[test]
fn a_creature_a_script_dresses_is_not_checked() {
    let mut w = world();
    let blade = give(&mut w, creature(), BLADE, vec![]);
    assert!(w.equip_item(creature(), blade, slots::RIGHT_WEAPON).is_ok());
}

#[test]
fn droid_and_human_items_keep_to_their_wearers() {
    let mut w = world();
    let plating = give(&mut w, player(), DROID_PLATE, vec![]);
    let gloves = give(&mut w, player(), GAUNTLETS, vec![]);
    // The synthetic player is not a droid.
    assert_eq!(
        refusal(&mut w, plating, slots::BODY),
        EquipRefusal::WrongBody
    );
    equip(&mut w, gloves, slots::HANDS);
    unequip(&mut w, gloves);
    w.test_edit_sheet(player(), |s| s.race = 5);
    equip(&mut w, plating, slots::BODY);
    assert_eq!(
        refusal(&mut w, gloves, slots::HANDS),
        EquipRefusal::WrongBody
    );
}

#[test]
fn a_denied_sub_race_cannot_wear_it() {
    let mut w = world();
    let robe = give(&mut w, player(), ROBE, vec![]);
    w.test_edit_sheet(player(), |s| s.subrace = 1);
    assert_eq!(refusal(&mut w, robe, slots::BODY), EquipRefusal::WrongBody);
    w.test_edit_sheet(player(), |s| s.subrace = 0);
    equip(&mut w, robe, slots::BODY);
}

#[test]
fn a_class_limit_property_names_the_classes_that_may_use_it() {
    let mut w = world();
    let class = w.sheet(player()).unwrap().classes[0].class;
    let other = class + 1;
    let ok = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_CLASS, class, 0, 0)],
    );
    let no = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_CLASS, other, 0, 0)],
    );
    assert_eq!(refusal(&mut w, no, slots::BELT), EquipRefusal::ClassLimit);
    equip(&mut w, ok, slots::BELT);
    // Either listed class is enough.
    let either = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_LIMIT_CLASS, other, 0, 0),
            prop(P_LIMIT_CLASS, class, 0, 0),
        ],
    );
    equip(&mut w, either, slots::BELT);
}

#[test]
fn feat_race_and_alignment_limits_refuse() {
    let mut w = world();
    let feat = give(&mut w, player(), BELT, vec![prop(P_LIMIT_FEAT, 77, 0, 0)]);
    assert_eq!(refusal(&mut w, feat, slots::BELT), EquipRefusal::FeatLimit);
    w.test_edit_sheet(player(), |s| s.progression.feats.push(77));
    equip(&mut w, feat, slots::BELT);

    let race = w.sheet(player()).unwrap().race;
    let wrong = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_RACE, race + 1, 0, 0)],
    );
    assert_eq!(refusal(&mut w, wrong, slots::BELT), EquipRefusal::WrongBody);
    let right = give(&mut w, player(), BELT, vec![prop(P_LIMIT_RACE, race, 0, 0)]);
    equip(&mut w, right, slots::BELT);

    let dark = give(&mut w, player(), BELT, vec![prop(P_LIMIT_ALIGN, 3, 0, 0)]);
    w.test_edit_sheet(player(), |s| s.good_evil = 90);
    assert_eq!(
        refusal(&mut w, dark, slots::BELT),
        EquipRefusal::AlignmentLimit
    );
    w.test_edit_sheet(player(), |s| s.good_evil = 10);
    equip(&mut w, dark, slots::BELT);
}

#[test]
fn a_weapon_belongs_to_a_family() {
    use cotoroid_core::items::WeaponFamily;
    let mut w = world();
    let mut family = |base| {
        let item = give(&mut w, player(), base, vec![]);
        w.item_weapon_family(item)
    };
    assert_eq!(family(BLADE), Some(WeaponFamily::Melee));
    assert_eq!(family(GREAT), Some(WeaponFamily::Melee));
    assert_eq!(family(PISTOL), Some(WeaponFamily::Pistol));
    assert_eq!(family(BELT), None);
    assert_eq!(WeaponFamily::of_wield(5), Some(WeaponFamily::Rifle));
    assert_eq!(WeaponFamily::of_wield(6), Some(WeaponFamily::Heavy));
    assert_eq!(WeaponFamily::of_wield(0), None);
}

#[test]
fn a_two_handed_weapon_empties_the_off_hand() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let off = give(
        &mut w,
        player(),
        PISTOL,
        vec![prop(P_ATTACK, 0, T_MELEE, 1)],
    );
    let great = give(&mut w, player(), GREAT, vec![]);
    // The panels' flag says so before the equip, and of the one-hander it does not.
    assert!(w.item_uses_both_hands(great));
    assert!(!w.item_uses_both_hands(off));
    equip(&mut w, off, slots::LEFT_WEAPON);
    assert_eq!(w.effects_of(player()).len(), 1);
    let events = equip(&mut w, great, slots::RIGHT_WEAPON);
    assert_eq!(w.item_in_slot(player(), slots::RIGHT_WEAPON), Some(great));
    assert!(w.item_in_slot(player(), slots::LEFT_WEAPON).is_none());
    assert!(w.inventory_of(player()).contains(&off));
    assert!(
        w.effects_of(player()).is_empty(),
        "the off hand's gift went"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::ItemUnequipped { item, slot, .. }
                if *item == off && *slot == slots::LEFT_WEAPON
        )),
        "{events:?}"
    );
}

#[test]
fn an_off_hand_weapon_is_refused_while_a_two_hander_is_wielded() {
    let mut w = world();
    let great = give(&mut w, player(), GREAT, vec![]);
    let off = give(&mut w, player(), PISTOL, vec![]);
    equip(&mut w, great, slots::RIGHT_WEAPON);
    assert_eq!(
        refusal(&mut w, off, slots::LEFT_WEAPON),
        EquipRefusal::OffHandBlocked
    );
    // A one-hander in the main hand leaves the off hand open.
    unequip(&mut w, great);
    let one = give(&mut w, player(), PISTOL, vec![]);
    equip(&mut w, one, slots::RIGHT_WEAPON);
    equip(&mut w, off, slots::LEFT_WEAPON);
}

// ---- from a template ---------------------------------------------------------------

fn property_entry(name: u16, subtype: u16, table: u8, value: u16) -> Struct {
    entry(
        0,
        vec![
            ("PropertyName", Value::Word(name)),
            ("Subtype", Value::Word(subtype)),
            ("CostTable", Value::Byte(table)),
            ("CostValue", Value::Word(value)),
            ("Param1", Value::Byte(255)),
            ("Param1Value", Value::Byte(255)),
            ("UpgradeType", Value::Byte(255)),
        ],
    )
}

#[test]
fn equipment_a_template_lists_gives_its_properties_at_load() {
    let mut m = module();
    add_tables(&mut m);
    m.file(
        "syn_ring.uti",
        uti(
            "syn_ring",
            vec![
                ("BaseItem", Value::Int(BELT)),
                ("Tag", Value::ExoString("SYN_RING".into())),
                (
                    "PropertiesList",
                    Value::List(vec![property_entry(
                        u16::try_from(P_ABILITY).unwrap(),
                        3,
                        u8::try_from(T_BONUS).unwrap(),
                        4,
                    )]),
                ),
            ],
        ),
    );
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![equip_entry(slots::flag(slots::BELT), "syn_ring")]),
    );
    let w = combat_common::load(&m, 1);
    let list = kinds(&w, creature());
    assert_eq!(
        list,
        vec![EffectKind::AbilityIncrease {
            ability: 3,
            amount: 4
        }]
    );
    let _ = rr("x");
}

// ---- a member's gear across a module change ----------------------------

/// A companion who wears an item that gives an effect is taken out of the
/// module being left without a sound (`remove_quietly`): the effect events
/// of dropping its gear are not left in the kept module's event buffer, so a
/// world saved afterwards is accepted ("a world is saved between ticks") and
/// restores to the very bytes it was saved as.
#[test]
fn a_member_wearing_gear_leaves_no_events_in_the_kept_module_and_the_world_saves() {
    let a = content();
    // Module B: the same content and rules tables under another module tag.
    let mut b = content();
    b.set(
        "module.ifo",
        "Mod_Tag",
        Value::ExoString("SYN_MOD_B".into()),
    );
    transition_common::add_waypoint(&mut b, transition_common::WP_B_IN, [8.0, 1.0, 0.5]);
    let mut w = a.load(cotoroid_core::script::ScriptMode::Strict).world;
    w.attach_module_source(transition_common::source(
        &a,
        &b,
        cotoroid_core::script::ScriptMode::Strict,
    ));
    let npc = creature();
    w.party_add_member(2, npc).expect("joins");
    let belt = give(&mut w, npc, BELT, vec![prop(P_ABILITY, 2, T_BONUS, 3)]);
    let (events, _) = w.step(&[cmd(
        91,
        CoreCommand::Equip {
            actor: npc,
            item: belt,
            slot: slots::BELT,
        },
    )]);
    assert_eq!(
        outcome(&events, 91),
        Some(CommandOutcome::Accepted { action: None }),
        "{events:?}"
    );
    assert_eq!(w.effects_of(npc).len(), 1, "the belt gave its effect");

    w.force_transition(transition_common::MOD_B, "");
    let moved = transition_common::run(&mut w, 2);
    assert_eq!(w.module_name(), Some(transition_common::MOD_B));
    assert!(
        !moved
            .iter()
            .any(|e| matches!(e, CoreEvent::EffectRemoved { .. })),
        "dropping a leaving member's gear is quiet: {moved:?}"
    );
    // Between ticks: every world, kept ones included, has an empty buffer.
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let mut saved = save_world(&w, &info).expect("a world between ticks is accepted");
    let bytes = saved.to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = a.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(transition_common::source(
                &a,
                &b,
                cotoroid_core::script::ScriptMode::Strict,
            )),
        },
    )
    .expect("restores")
    .world;
    assert_eq!(
        without_debug(&save_world(&restored, &info).unwrap().to_bytes().unwrap()),
        without_debug(&bytes)
    );
}

// ---- immunity, resistance, Force resistance, on-hit -------------------

/// The `iprp_immunity.2da` rows of the synthetic table.
const IMM_BACKSTAB: i32 = 0;
const IMM_DRAIN: i32 = 1;
const IMM_DISEASE: i32 = 4;
const IMM_POISON: i32 = 3;
const IMM_DEATH: i32 = 9;

fn permanent() -> cotoroid_protocol::EffectDuration {
    cotoroid_protocol::EffectDuration::Permanent
}

#[test]
fn an_immunity_property_is_the_effect_its_table_row_names() {
    let mut w = world();
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_IMMUNITY, IMM_POISON, 0, 0),
            prop(P_IMMUNITY, IMM_DEATH, 0, 0),
            prop(P_IMMUNITY, IMM_BACKSTAB, 0, 0),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![
            EffectKind::Immunity { immunity: 2 },
            EffectKind::Immunity { immunity: 32 },
            EffectKind::Immunity { immunity: 30 },
        ]
    );
    assert!(w.is_immune_to(player(), 2));
    assert!(!w.is_immune_to(player(), 6));
    // The immunity stops the effect it names, and leaves with the item.
    let poison = EffectKind::Poison { poison_type: 3 };
    assert!(
        w.test_apply_effect(player(), poison, permanent(), 0, None)
            .is_none(),
        "an immune wearer is not poisoned"
    );
    unequip(&mut w, belt);
    assert!(!w.is_immune_to(player(), 2));
    assert!(
        w.test_apply_effect(player(), poison, permanent(), 0, None)
            .is_some()
    );
}

#[test]
fn a_drain_immunity_gives_both_constants_and_an_unknown_row_is_counted() {
    let mut w = world();
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_IMMUNITY, IMM_DRAIN, 0, 0),
            prop(P_IMMUNITY, IMM_DISEASE, 0, 0),
            prop(P_IMMUNITY, 99, 0, 0),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![
            EffectKind::Immunity { immunity: 19 },
            EffectKind::Immunity { immunity: 29 },
            EffectKind::Immunity { immunity: 3 },
        ]
    );
    assert_eq!(
        w.item_stats().unmodelled.get("property:no_meaning"),
        Some(&1)
    );
}

#[test]
fn a_creature_hide_gives_its_properties_and_a_claw_keeps_them_for_its_strike() {
    let mut m = content();
    let resist = || {
        Value::List(vec![property_entry(
            u16::try_from(P_DAMAGE_RESIST).unwrap(),
            5,
            u8::try_from(T_RESIST).unwrap(),
            2,
        )])
    };
    for (name, base) in [("syn_hide", BELT), ("syn_claw", CLAW)] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![
                    ("BaseItem", Value::Int(base)),
                    ("Tag", Value::ExoString(name.to_uppercase())),
                    ("PropertiesList", resist()),
                ],
            ),
        );
    }
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![
            equip_entry(slots::flag(slots::CREATURE_ARMOUR), "syn_hide"),
            equip_entry(slots::flag(slots::CREATURE_RIGHT), "syn_claw"),
        ]),
    );
    let w = combat_common::load(&m, 1);
    assert_eq!(
        kinds(&w, creature()),
        vec![EffectKind::DamageResistance {
            damage_type: 32,
            amount: 10,
            limit: 0,
            absorbed: 0
        }],
        "the hide acts, once; the claw gives nothing while it is only worn"
    );
}

#[test]
fn damage_resistance_and_damage_immunity_read_the_damage_type_row_and_the_cost() {
    let mut w = world();
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            // Row 5 of `iprp_damagetype` is cold (bit 32); cost row 2 is 10.
            prop(P_DAMAGE_RESIST, 5, T_RESIST, 2),
            // Row 8 is fire (bit 256); cost row 1 is 50 per cent.
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 1),
            // A cost row with no value gives nothing and is counted.
            prop(P_DAMAGE_RESIST, 5, T_RESIST, 0),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![
            EffectKind::DamageResistance {
                damage_type: 32,
                amount: 10,
                limit: 0,
                absorbed: 0
            },
            EffectKind::DamageImmunityIncrease {
                damage_type: 256,
                percent: 50
            },
        ]
    );
    assert_eq!(w.item_stats().unmodelled.get("property:no_value"), Some(&1));
    unequip(&mut w, belt);
    assert!(w.effects_of(player()).is_empty());
}

#[test]
fn force_resistance_true_seeing_and_deflection_map_to_their_effects() {
    let mut w = world();
    let before = w.deflection_bonus(player());
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_FORCE_RESIST, 0, T_SR, 2),
            prop(P_TRUE_SEEING, 0, 0, 0),
            prop(P_DEFLECT, 0, T_BONUS, 3),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![
            EffectKind::ForceResistanceIncrease { value: 14 },
            EffectKind::TrueSeeing,
            EffectKind::BlasterDeflectionIncrease { percent: 3 },
        ]
    );
    // An item's value is added to the deflection roll.
    assert_eq!(w.deflection_bonus(player()), before + 3);
}

#[test]
fn a_gated_immunity_acts_only_while_its_upgrade_is_installed() {
    let mut w = world();
    let mut gated = prop(P_IMMUNITY, IMM_POISON, 0, 0);
    gated.upgrade = Some(1);
    let belt = give(&mut w, player(), BELT, vec![gated]);
    equip(&mut w, belt, slots::BELT);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(
        w.item_stats().unmodelled.get("property:needs_upgrade"),
        Some(&1)
    );
}

#[test]
fn an_immunity_property_without_its_table_is_counted_and_does_nothing() {
    // Content with the cost tables only: no `iprp_immunity.2da`.
    let mut m = module();
    add_tables(&mut m);
    let mut w = combat_common::load(&m, 1);
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_IMMUNITY, IMM_POISON, 0, 0)],
    );
    equip(&mut w, belt, slots::BELT);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(
        w.item_stats().unmodelled.get("property:no_meaning"),
        Some(&1)
    );
}

// ---- on-hit ----------------------------------------------------------------------

const ONHIT_SLEEP: i32 = 0;
const ONHIT_STUN: i32 = 1;
const ONHIT_PARALYZE: i32 = 2;
const ONHIT_DRAIN: i32 = 6;
const ONHIT_POISON: i32 = 7;
const ONHIT_DEATH: i32 = 10;

fn on_hit(subtype: i32, dc_row: i32, param: i32, value: i32) -> ItemProp {
    ItemProp {
        param1: Some(param),
        param1_value: Some(value),
        ..prop(P_ON_HIT, subtype, T_ONHIT_DC, dc_row)
    }
}

fn attack_cmd() -> Command {
    cmd(
        1,
        combat_common::attack(creature(), cotoroid_protocol::QueueMode::Replace),
    )
}

/// A player wielding a blade with `props` and the stun-immunity `immune`
/// effects on the creature; attacks it with the forced `faces` and steps
/// until the hit has landed.
fn swing_at(w: &mut World, props: Vec<ItemProp>, faces: &[u32]) {
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let blade = give(w, player(), BLADE, props);
    equip(w, blade, slots::RIGHT_WEAPON);
    w.force_combat_rolls(faces);
    let (events, _) = w.step(&[attack_cmd()]);
    assert!(combat_common::queued(&events, 1).is_some(), "{events:?}");
    for _ in 0..120 {
        w.step(&[]);
    }
}

fn swing(props: Vec<ItemProp>, faces: &[u32]) -> World {
    let mut w = world();
    swing_at(&mut w, props, faces);
    w
}

fn hit_landed(w: &World) -> bool {
    w.combat_stats().damage_events > 0
}

fn counted(w: &World, key: &str) -> Option<u64> {
    w.item_stats().unmodelled.get(key).copied()
}

#[test]
fn an_on_hit_stun_needs_the_chance_and_a_failed_save_then_lasts_its_rounds() {
    // Duration row 1: 50 per cent, 3 rounds. Faces: attack 15, damage 4,
    // chance 50 (passes), save 1 (a natural 1 fails).
    let w = swing(vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 1]);
    assert!(hit_landed(&w));
    let stun = w
        .effects_of(creature())
        .iter()
        .find(|e| matches!(e.kind, EffectKind::State(StateKind::Stunned)))
        .expect("the target is stunned")
        .clone();
    assert_eq!(stun.creator, Some(player()));
    assert_eq!(stun.expires.map(|t| t - stun.applied), Some(3 * 360));
    assert_eq!(counted(&w, "property:on_hit_applied"), Some(1));
}

#[test]
fn an_on_hit_that_misses_its_chance_rolls_no_save() {
    let mut w = swing(vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 51]);
    assert!(hit_landed(&w));
    assert!(w.effects_of(creature()).is_empty());
    assert_eq!(counted(&w, "property:on_hit_chance_failed"), Some(1));
    let _ = w.test_take_events();
}

#[test]
fn an_on_hit_the_target_saves_against_does_nothing() {
    // A natural 20 always succeeds.
    let w = swing(vec![on_hit(ONHIT_PARALYZE, 2, 1, 2)], &[15, 4, 20]);
    assert!(hit_landed(&w));
    assert!(w.effects_of(creature()).is_empty());
    assert_eq!(counted(&w, "property:on_hit_resisted"), Some(1));
}

#[test]
fn an_on_hit_instant_death_kills_on_a_failed_save_and_poison_uses_its_table() {
    let w = swing(vec![on_hit(ONHIT_DEATH, 1, 255, 0)], &[15, 4, 1]);
    assert!(w.is_dead(creature()), "a failed save is death");
    let w = swing(vec![on_hit(ONHIT_POISON, 0, 10, 3)], &[15, 4, 1]);
    let poison = w
        .effects_of(creature())
        .iter()
        .find(|e| matches!(e.kind, EffectKind::Poison { poison_type: 3 }))
        .expect("poisoned")
        .clone();
    // `poison.2da` row 3 lasts 30 seconds.
    assert_eq!(poison.expires.map(|t| t - poison.applied), Some(30 * 60));
}

#[test]
fn an_immune_target_is_not_affected_by_an_on_hit() {
    let mut w = world();
    // `IMMUNITY_TYPE_STUN` is 12.
    w.test_apply_effect(
        creature(),
        EffectKind::Immunity { immunity: 12 },
        permanent(),
        0,
        None,
    );
    swing_at(&mut w, vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 1]);
    assert!(
        !w.effects_of(creature())
            .iter()
            .any(|e| matches!(e.kind, EffectKind::State(_))),
        "stun immunity stops the stun"
    );
}

#[test]
fn an_on_hit_row_with_no_rule_is_counted_not_applied() {
    // The slay rows (subtype 8 and 9 of the synthetic table) have no rule.
    let w = swing(vec![on_hit(9, 0, 3, 1)], &[15, 4]);
    assert!(hit_landed(&w));
    assert!(w.effects_of(creature()).is_empty());
    assert_eq!(counted(&w, "property:ON_HIT_slayag"), Some(1));
}

#[test]
fn a_weapon_with_no_live_on_hit_draws_nothing_extra() {
    // Only the attack and damage dice are forced: a chance or a save would
    // be drawn from the stream and show in the count.
    let plain = swing(Vec::new(), &[15, 4]);
    let base = plain.combat_draws();
    let mut gated = on_hit(ONHIT_SLEEP, 0, 1, 2);
    gated.upgrade = Some(1);
    let waiting = swing(vec![gated], &[15, 4]);
    assert_eq!(waiting.combat_draws(), base, "an upgrade not installed");
    let armed = swing(vec![on_hit(ONHIT_SLEEP, 0, 1, 2)], &[15, 4]);
    assert!(
        armed.combat_draws() > base,
        "a live property draws its rolls"
    );
}

// ---- properties read at the hit --------------------------

// `racialtypes.2da` row of the droids and an `iprp_aligngrp.2da` group, as the
// content numbers them.
const RACE_DROID: i32 = 5;
const RACE_HUMAN: i32 = 6;
const GROUP_DARK: i32 = 3;

const P_ENHANCE_ALIGN: i32 = 6;
const P_ENHANCE_RACIAL: i32 = 7;
const P_DAMAGE_ALIGN: i32 = 12;
const P_DAMAGE_RACIAL: i32 = 13;
const P_REGEN: i32 = 35;
const P_ATTACK_ALIGN: i32 = 39;
const P_REGEN_FORCE: i32 = 54;
const P_MASSIVE: i32 = 49;
const P_MONSTER: i32 = 51;

// Rows of the synthetic `iprp_damagecost.2da`: 3 is a flat 3, 6 is 1d4, 7 is
// 1d6, 10 is 2d6.
const DMG_FLAT_3: i32 = 3;
const DMG_1D4: i32 = 6;
const DMG_1D6: i32 = 7;
const DMG_2D6: i32 = 10;

/// What one attack of the player (a blade with `props`) did to the creature
/// and how many dice it drew.
struct Swing {
    roll: u32,
    bonus: i32,
    hit: bool,
    critical: bool,
    total: Option<i32>,
    draws: u64,
}

/// Runs the first round of the player's attack on the creature in `w`, with
/// the combat dice forced to `faces` (the attack, the confirmation when it
/// threatens, the weapon die, then whatever the properties draw).
fn first_round(w: &mut World, props: Vec<ItemProp>, faces: &[u32]) -> Swing {
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let blade = give(w, player(), BLADE, props);
    equip(w, blade, slots::RIGHT_WEAPON);
    w.force_combat_rolls(faces);
    let before = w.combat_draws();
    let mut events = w.step(&[attack_cmd()]).0;
    for _ in 0..30 {
        events.extend(w.step(&[]).0);
    }
    let (_, roll, bonus, _, hit, critical, total, _, _) =
        *combat_common::resolved(&events).first().expect("a round");
    Swing {
        roll,
        bonus,
        hit,
        critical,
        total,
        draws: w.combat_draws() - before,
    }
}

fn swing_against(edit: impl FnOnce(&mut World), props: Vec<ItemProp>, faces: &[u32]) -> Swing {
    let mut w = world();
    edit(&mut w);
    first_round(&mut w, props, faces)
}

fn race_of_creature(race: i32) -> impl FnOnce(&mut World) {
    move |w| {
        w.test_edit_sheet(creature(), |s| s.race = race);
    }
}

fn alignment_of_creature(good_evil: i32) -> impl FnOnce(&mut World) {
    move |w| {
        w.test_edit_sheet(creature(), |s| s.good_evil = good_evil);
    }
}

#[test]
fn a_damage_bonus_of_dice_against_a_racial_group_adds_those_dice_to_that_race() {
    let prop = prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_1D6);
    let plain = swing_against(race_of_creature(RACE_DROID), Vec::new(), &[15, 4]);
    let hit = swing_against(race_of_creature(RACE_DROID), vec![prop], &[15, 4, 3]);
    assert!(plain.hit && hit.hit);
    assert_eq!(hit.total.unwrap(), plain.total.unwrap() + 3, "1d6 rolled 3");
    assert_eq!(hit.draws, plain.draws + 1, "one more die");
    // Another race: no bonus and no die drawn.
    let other = swing_against(race_of_creature(RACE_HUMAN), vec![prop], &[15, 4]);
    assert_eq!(other.total, plain.total);
    assert_eq!(other.draws, plain.draws);
}

#[test]
fn a_flat_damage_bonus_against_an_alignment_group_adds_its_value() {
    let prop = prop(P_DAMAGE_ALIGN, GROUP_DARK, T_DAMAGE, DMG_FLAT_3);
    let plain = swing_against(alignment_of_creature(10), Vec::new(), &[15, 4]);
    let dark = swing_against(alignment_of_creature(10), vec![prop], &[15, 4]);
    assert_eq!(dark.total.unwrap(), plain.total.unwrap() + 3);
    assert_eq!(dark.draws, plain.draws, "a flat bonus draws nothing");
    let light = swing_against(alignment_of_creature(90), vec![prop], &[15, 4]);
    assert_eq!(light.total, plain.total, "a light-side target is not in it");
}

#[test]
fn an_enhancement_against_a_group_gives_attack_and_damage_only_against_it() {
    let racial = prop(P_ENHANCE_RACIAL, RACE_DROID, T_MELEE, 2);
    let plain = swing_against(race_of_creature(RACE_DROID), Vec::new(), &[15, 4]);
    let against = swing_against(race_of_creature(RACE_DROID), vec![racial], &[15, 4]);
    assert_eq!(against.bonus, plain.bonus + 2);
    assert_eq!(against.total.unwrap(), plain.total.unwrap() + 2);
    let elsewhere = swing_against(race_of_creature(RACE_HUMAN), vec![racial], &[15, 4]);
    assert_eq!(
        (elsewhere.bonus, elsewhere.total),
        (plain.bonus, plain.total)
    );
    // The group `All` of an alignment enhancement is every target.
    let all = prop(P_ENHANCE_ALIGN, 0, T_MELEE, 1);
    let any = swing_against(alignment_of_creature(50), vec![all], &[15, 4]);
    assert_eq!(any.bonus, plain.bonus + 1);
    // An attack bonus against the dark side adds no damage.
    let dark = prop(P_ATTACK_ALIGN, GROUP_DARK, T_MELEE, 2);
    let dark_hit = swing_against(alignment_of_creature(0), vec![dark], &[15, 4]);
    assert_eq!(dark_hit.bonus, plain.bonus + 2);
    assert_eq!(dark_hit.total, plain.total);
}

#[test]
fn a_damage_bonus_of_dice_is_rolled_at_the_hit_not_worn() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let dice = prop(P_DAMAGE, 2, T_DAMAGE, DMG_1D4);
    let blade = give(&mut w, player(), BLADE, vec![dice]);
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    assert!(
        w.effects_of(player()).is_empty(),
        "a row of dice is no flat effect"
    );
    assert_eq!(counted(&w, "property:no_value"), None);
    let plain = swing_against(|_| {}, Vec::new(), &[15, 4]);
    let rolled = swing_against(|_| {}, vec![dice], &[15, 4, 3]);
    assert_eq!(rolled.total.unwrap(), plain.total.unwrap() + 3);
}

#[test]
fn dark_mastery_adds_a_guardians_die_to_a_weapon_hit() {
    let plain = swing_against(|_| {}, Vec::new(), &[15, 4]);
    let hit = swing_against(
        |w| {
            w.test_add_class(player(), 3);
            w.test_set_alignment(player(), 0);
        },
        Vec::new(),
        &[15, 4, 6],
    );
    assert_eq!(hit.total.unwrap(), plain.total.unwrap() + 6, "1d8 rolled 6");
    assert_eq!(hit.draws, plain.draws + 1, "one more die");
}

#[test]
fn massive_criticals_add_dice_after_the_multiplier_on_a_confirmed_critical_only() {
    let massive = prop(P_MASSIVE, 0, T_DAMAGE, DMG_2D6);
    // The blade threatens on 19 and 20 and multiplies by 2.
    let plain = swing_against(|_| {}, Vec::new(), &[20, 20, 4]);
    let crit = swing_against(|_| {}, vec![massive], &[20, 20, 4, 5, 6]);
    assert!(plain.critical && crit.critical);
    assert_eq!(
        crit.total.unwrap(),
        plain.total.unwrap() + 11,
        "2d6 rolled 5 and 6, not multiplied"
    );
    // An ordinary hit draws nothing for them.
    let hit_plain = swing_against(|_| {}, Vec::new(), &[15, 4]);
    let hit = swing_against(|_| {}, vec![massive], &[15, 4]);
    assert!(!hit.critical);
    assert_eq!(hit.total, hit_plain.total);
    assert_eq!(hit.draws, hit_plain.draws);
    // A threat the confirmation does not confirm is an ordinary hit.
    let unconfirmed = swing_against(|_| {}, vec![massive], &[20, 1, 4]);
    assert!(!unconfirmed.critical);
    assert_eq!(unconfirmed.draws, 3);
}

#[test]
fn a_target_immune_to_critical_hits_takes_a_confirmed_threat_as_a_hit() {
    let immune = |w: &mut World| {
        // `IMMUNITY_TYPE_CRITICAL_HIT` is 31.
        w.test_apply_effect(
            creature(),
            EffectKind::Immunity { immunity: 31 },
            permanent(),
            0,
            None,
        );
    };
    let open = swing_against(|_| {}, Vec::new(), &[20, 20, 4]);
    let shielded = swing_against(immune, Vec::new(), &[20, 20, 4]);
    assert!(open.critical && !shielded.critical);
    assert!(shielded.hit);
    let hit = swing_against(|_| {}, Vec::new(), &[15, 4]);
    assert_eq!(shielded.total, hit.total, "an ordinary hit's damage");
    assert_eq!(
        shielded.draws, open.draws,
        "the confirmation is still drawn"
    );
}

#[test]
fn a_keen_weapon_threatens_on_twice_the_range() {
    // The blade threatens on 19 and 20; keen doubles the range to 17 to 20.
    let plain = swing_against(|_| {}, Vec::new(), &[17, 4]);
    assert!(!plain.critical);
    assert_eq!(plain.draws, 2, "no confirmation without a threat");
    let keen = swing_against(|_| {}, vec![prop(P_KEEN, 0, 0, 0)], &[17, 20, 4]);
    assert!(keen.critical && keen.roll == 17);
    assert_eq!(keen.draws, 3);
    // An upgrade that is not installed leaves the range alone.
    let mut gated = prop(P_KEEN, 0, 0, 0);
    gated.upgrade = Some(1);
    let waiting = swing_against(|_| {}, vec![gated], &[17, 4]);
    assert!(!waiting.critical);
}

#[test]
fn the_attack_preview_counts_the_dice_a_weapon_adds() {
    let preview = |props: Vec<ItemProp>| {
        let mut w = world();
        w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
        w.test_edit_sheet(creature(), |s| s.race = RACE_DROID);
        let blade = give(&mut w, player(), BLADE, props);
        equip(&mut w, blade, slots::RIGHT_WEAPON);
        w.attack_preview(player(), creature(), None)
            .expect("a preview")
            .damage
    };
    let plain = preview(Vec::new());
    let dice = preview(vec![prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_2D6)]);
    // The 2d6 adds 2 to 12 to the blade's own 1d8.
    assert_eq!((dice.min - plain.min, dice.max - plain.max), (2, 12));
}

#[test]
fn monster_damage_gives_a_weapon_without_dice_its_own() {
    fn claw(props: Vec<ItemProp>, w: &mut World) {
        w.add_item(Item {
            template: None,
            tag: "claw".into(),
            base_item: CLAW,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: u32::try_from(props.len()).unwrap(),
            props,
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: creature(),
                slot: slots::CREATURE_RIGHT,
            },
        })
        .expect("the creature holds items");
    }
    let mut w = world();
    claw(Vec::new(), &mut w);
    let profile = w.weapon_profile(creature());
    assert_eq!(
        (profile.dice, profile.sides),
        (1, 4),
        "no property: the unarmed die"
    );
    // Row 2 of the synthetic `iprp_monstcost.2da` is 2d6.
    let mut w = world();
    claw(vec![prop(P_MONSTER, 0, 19, 2)], &mut w);
    let profile = w.weapon_profile(creature());
    assert_eq!((profile.dice, profile.sides), (2, 6));
    assert_eq!(
        (profile.threat, profile.multiplier),
        (1, 2),
        "a row with no critical data: the defaults"
    );
    // A random row has no dice and gives none.
    let mut w = world();
    claw(vec![prop(P_MONSTER, 0, 19, 0)], &mut w);
    assert_eq!(w.weapon_profile(creature()).sides, 4);
}

#[test]
fn regeneration_restores_its_amount_every_six_seconds_and_leaves_with_the_item() {
    let mut w = world();
    let max = derived(&w).max_hit_points;
    w.test_edit_sheet(player(), |s| s.hit_points = max - 10);
    let belt = give(&mut w, player(), BELT, vec![prop(P_REGEN, 0, T_MELEE, 2)]);
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::Regenerate {
            amount: 2,
            interval_ticks: 361
        }]
    );
    let hp = |w: &World| w.sheet(player()).unwrap().hit_points;
    for _ in 0..360 {
        w.step(&[]);
    }
    assert_eq!(hp(&w), max - 10, "exactly 6000 ms restores nothing");
    w.step(&[]);
    assert_eq!(hp(&w), max - 8, "the first point past 6000 ms");
    for _ in 0..361 {
        w.step(&[]);
    }
    assert_eq!(hp(&w), max - 6, "and every 361 ticks after");
    unequip(&mut w, belt);
    assert!(w.effects_of(player()).is_empty());
    for _ in 0..200 {
        w.step(&[]);
    }
    assert_eq!(hp(&w), max - 6, "it stopped with the item");
}

#[test]
fn force_regeneration_restores_force_points_and_never_beyond_the_maximum() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| {
        s.max_force_points = 10;
        s.force_points = 8;
    });
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_REGEN_FORCE, 0, T_MELEE, 3)],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::RegenerateForcePoints {
            amount: 3,
            interval_ticks: 361
        }]
    );
    for _ in 0..362 {
        w.step(&[]);
    }
    assert_eq!(w.sheet(player()).unwrap().force_points, 10);
    assert_eq!(
        w.effects_of(player())[0].kind.type_constant(),
        "EFFECT_TYPE_REGENERATE"
    );
}

#[test]
fn a_creature_immune_to_mind_spells_or_disease_makes_no_save_against_them() {
    use cotoroid_protocol::{SaveKind, SaveResult};
    let mut w = world();
    // Subtype 2 of the synthetic `iprp_immunity.2da` is mind spells, 4 is
    // disease.
    let ring = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_IMMUNITY, 2, 0, 0), prop(P_IMMUNITY, 4, 0, 0)],
    );
    equip(&mut w, ring, slots::BELT);
    let before = w.combat_draws();
    // `SAVING_THROW_TYPE_MIND_AFFECTING` is 10, `SAVING_THROW_TYPE_DISEASE` 5.
    assert_eq!(
        w.saving_throw(player(), SaveKind::Will, 10, 10),
        Some(SaveResult::Immune)
    );
    assert_eq!(
        w.saving_throw(player(), SaveKind::Fortitude, 10, 5),
        Some(SaveResult::Immune)
    );
    assert_eq!(w.combat_draws(), before, "no die is drawn");
    // Another type is rolled as before.
    let rolled = w.saving_throw(player(), SaveKind::Will, 10, 8);
    assert!(matches!(
        rolled,
        Some(SaveResult::Succeeded | SaveResult::Failed)
    ));
    assert_eq!(w.combat_draws(), before + 1);
}

/// The player with `main` in the main hand and `off` in the left hand attacks
/// the creature, with the combat dice forced to `faces`.
fn dual_wield(main: Vec<ItemProp>, off: Vec<ItemProp>, faces: &[u32]) -> World {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let main_blade = give(&mut w, player(), BLADE, main);
    equip(&mut w, main_blade, slots::RIGHT_WEAPON);
    let off_blade = give(&mut w, player(), BLADE, off);
    equip(&mut w, off_blade, slots::LEFT_WEAPON);
    w.force_combat_rolls(faces);
    w.step(&[attack_cmd()]);
    for _ in 0..120 {
        w.step(&[]);
    }
    w
}

#[test]
fn an_off_hand_hit_tries_the_on_hit_of_the_left_hand_weapon() {
    // Attack 15 and damage 4 for the main hand, 15 and 3 for the off hand,
    // then the chance (50 passes) and a failed save (1).
    let off_stun = vec![on_hit(ONHIT_STUN, 0, 1, 1)];
    let w = dual_wield(Vec::new(), off_stun.clone(), &[15, 4, 15, 3, 50, 1]);
    assert_eq!(w.combat_stats().off_hand_attacks, 1);
    assert_eq!(counted(&w, "property:on_hit_applied"), Some(1));
    assert!(
        w.effects_of(creature())
            .iter()
            .any(|e| matches!(e.kind, EffectKind::State(StateKind::Stunned)))
    );
    // The same property on the main hand: its hit tries it, the plain left
    // hand's does not (one try for the round, not two).
    let w = dual_wield(off_stun, Vec::new(), &[15, 4, 15, 3, 50, 1]);
    assert_eq!(counted(&w, "property:on_hit_applied"), Some(1));
}

#[test]
fn a_pending_off_hand_hit_is_saved_only_when_it_is_the_off_hand() {
    use cotoroid_core::combat::PendingHit;
    let main = PendingHit {
        hit_tick: 5,
        pending: Some((4, 1)),
        off_hand: false,
        shot_off_hand: None,
    };
    let json = serde_json::to_string(&main).unwrap();
    assert!(!json.contains("off_hand"), "{json}");
    // The shot's hand is saved only when its profile has a mask.
    let masked = PendingHit {
        shot_off_hand: Some(true),
        ..main
    };
    let masked_json = serde_json::to_string(&masked).unwrap();
    assert!(masked_json.contains("shot_off_hand"), "{masked_json}");
    assert_eq!(
        serde_json::from_str::<PendingHit>(&masked_json).unwrap(),
        masked
    );
    let off = PendingHit {
        off_hand: true,
        ..main
    };
    let back: PendingHit = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
    assert_eq!(back, off);
    // A checkpoint from before has no such field.
    let old: PendingHit = serde_json::from_str(&json).unwrap();
    assert!(!old.off_hand);
}

// ---- poison by its table row -------------------------------------------------

fn poison_world() -> World {
    let mut m = content();
    m.file(
        "poison.2da",
        table(
            &[
                "duration", "period", "dam_hp", "dam_fp", "dam_str", "dam_dex", "dam_con",
                "dam_int", "dam_wis", "dam_chr", "abil_dur",
            ],
            &[
                &["6", "3", "4", "0", "0", "0", "0", "0", "0", "0", "****"],
                &["6", "3", "0", "0", "1", "1", "1", "0", "0", "0", "12"],
            ],
        ),
    );
    combat_common::load(&m, 1)
}

fn steps(w: &mut World, n: u32) {
    for _ in 0..n {
        w.step(&[]);
    }
}

#[test]
fn a_damage_poison_takes_its_row_amount_every_period_for_its_duration() {
    let mut w = poison_world();
    let before = w.sheet(creature()).expect("sheet").hit_points;
    // A script's permanent is not what decides: the row does. (This helper
    // makes no first act on arrival; a script's or a weapon's poison does.)
    w.test_apply_effect(
        creature(),
        EffectKind::Poison { poison_type: 0 },
        permanent(),
        0,
        None,
    );
    steps(&mut w, 170);
    assert_eq!(w.sheet(creature()).expect("sheet").hit_points, before);
    steps(&mut w, 20);
    assert_eq!(w.sheet(creature()).expect("sheet").hit_points, before - 4);
    // The act at six seconds would come with the expiry:
    // the poison has left by then.
    steps(&mut w, 180);
    assert_eq!(w.sheet(creature()).expect("sheet").hit_points, before - 4);
    assert!(!w.is_poisoned(creature()), "it left at the end of the row");
}

#[test]
fn an_ability_poison_takes_a_point_every_period_and_gives_them_back_at_its_end() {
    let mut w = poison_world();
    let abilities = |w: &World| w.derived(creature()).expect("derived").values.abilities;
    let before = abilities(&w);
    w.test_apply_effect(
        creature(),
        EffectKind::Poison { poison_type: 1 },
        permanent(),
        0,
        None,
    );
    steps(&mut w, 100);
    assert_eq!(abilities(&w).con, before.con - 1, "tick 1 on arrival");
    steps(&mut w, 90);
    assert_eq!(abilities(&w).con, before.con - 2);
    assert_eq!(abilities(&w).str, before.str - 2);
    assert_eq!(abilities(&w).wis, before.wis, "this row spares wisdom");
    steps(&mut w, 160);
    assert_eq!(abilities(&w).con, before.con - 2);
    // The decrease ends with the row's six-second
    // duration, not its twelve-second `abil_dur`.
    steps(&mut w, 20);
    assert_eq!(abilities(&w).con, before.con);
    assert!(!w.is_poisoned(creature()));
}

/// Row 2: 21 seconds, every 3, one point of Constitution; row 3 the same
/// with 2 hit points and a Fortitude difficulty of 15.
fn long_poison_world() -> World {
    let mut m = content();
    m.file(
        "poison.2da",
        table(
            &[
                "duration", "period", "dam_hp", "dam_fp", "dam_str", "dam_dex", "dam_con",
                "dam_int", "dam_wis", "dam_chr", "abil_dur", "dc_save",
            ],
            &[
                &[
                    "6", "3", "4", "0", "0", "0", "0", "0", "0", "0", "****", "****",
                ],
                &[
                    "6", "3", "0", "0", "1", "1", "1", "0", "0", "0", "12", "****",
                ],
                &[
                    "21", "3", "0", "0", "0", "0", "1", "0", "0", "0", "60", "****",
                ],
                &[
                    "21", "3", "2", "0", "0", "0", "1", "0", "0", "0", "60", "15",
                ],
            ],
        ),
    );
    combat_common::load(&m, 1)
}

#[test]
fn a_second_poison_is_dropped_and_the_first_keeps_its_time() {
    let mut w = long_poison_world();
    let con = |w: &World| w.derived(creature()).expect("derived").values.abilities.con;
    let before = con(&w);
    let apply = |w: &mut World, row: i32| {
        w.test_apply_effect(
            creature(),
            EffectKind::Poison { poison_type: row },
            permanent(),
            0,
            None,
        )
    };
    assert!(apply(&mut w, 2).is_some());
    steps(&mut w, 400);
    assert_eq!(con(&w), before - 3, "the poison's third tick");
    // The same row and another row: neither takes hold, refreshes or resets.
    assert_eq!(apply(&mut w, 2), None);
    assert_eq!(apply(&mut w, 3), None);
    assert_eq!(w.effects_of(creature()).len(), 1);
    assert_eq!(con(&w), before - 3);
    assert_eq!(
        w.effect_stats()
            .not_applied
            .get("EffectPoison:already_poisoned"),
        Some(&2)
    );
    steps(&mut w, 200);
    assert_eq!(con(&w), before - 4, "it ticks on as before");
    // Gone 21 seconds after it arrived; the next one takes hold again.
    steps(&mut w, 700);
    assert_eq!(con(&w), before);
    assert!(!w.is_poisoned(creature()));
    assert!(apply(&mut w, 2).is_some());
}

#[test]
fn a_weapons_poison_on_a_poisoned_target_rolls_no_save() {
    let mut w = long_poison_world();
    w.test_apply_effect(
        creature(),
        EffectKind::Poison { poison_type: 2 },
        permanent(),
        0,
        None,
    );
    swing_at(&mut w, vec![on_hit(ONHIT_POISON, 0, 10, 3)], &[15, 4, 1]);
    assert!(w.effect_stats().saves.is_empty(), "no save is rolled");
    assert_eq!(w.effects_of(creature()).len(), 1);
    assert_eq!(w.effect_stats().over_time.get("poison"), None, "no act");
    assert_eq!(counted(&w, "property:on_hit_refused"), Some(1));
}

#[test]
fn a_weapons_poison_makes_its_own_fortitude_save_and_acts_at_once() {
    // Attack 15, damage 4, then the poison's Fortitude save: 1 fails.
    let mut w = long_poison_world();
    let before = w.sheet(creature()).expect("sheet").hit_points;
    swing_at(&mut w, vec![on_hit(ONHIT_POISON, 0, 10, 3)], &[15, 4, 1]);
    assert_eq!(saves(&w, "fortitude:failed"), 1);
    assert!(w.is_poisoned(creature()));
    assert_eq!(w.effect_stats().over_time.get("poison"), Some(&1), "tick 1");
    assert!(w.sheet(creature()).expect("sheet").hit_points < before - 2);
    // A save that reaches the difficulty refuses it.
    let mut w = long_poison_world();
    swing_at(&mut w, vec![on_hit(ONHIT_POISON, 0, 10, 3)], &[15, 4, 20]);
    assert_eq!(saves(&w, "fortitude:succeeded"), 1);
    assert!(!w.is_poisoned(creature()));
    assert_eq!(counted(&w, "property:on_hit_resisted"), Some(1));
}

// ---- on-hit saves and rounds, drain, equip groups ----------

const ONHIT_SLOW: i32 = 5;
const ONHIT_FEAR: i32 = 4;

fn saves(w: &World, key: &str) -> u64 {
    w.effect_stats().saves.get(key).copied().unwrap_or(0)
}

fn temporary_state(w: &World, state: StateKind) -> Option<u64> {
    w.effects_of(creature())
        .iter()
        .find(|e| matches!(e.kind, EffectKind::State(s) if s == state))
        .and_then(|e| e.expires.map(|t| t - e.applied))
}

#[test]
fn on_hit_stun_and_slow_save_with_will_and_paralysis_with_fortitude() {
    let w = swing(vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 1]);
    assert_eq!(
        (saves(&w, "will:failed"), saves(&w, "fortitude:failed")),
        (1, 0)
    );
    let w = swing(vec![on_hit(ONHIT_SLOW, 0, 1, 1)], &[15, 4, 50, 1]);
    assert_eq!(
        (saves(&w, "will:failed"), saves(&w, "fortitude:failed")),
        (1, 0)
    );
    assert!(
        w.effects_of(creature())
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Slow))
    );
    let w = swing(vec![on_hit(ONHIT_FEAR, 0, 1, 1)], &[15, 4, 50, 1]);
    assert_eq!(saves(&w, "will:failed"), 1);
    let w = swing(vec![on_hit(ONHIT_PARALYZE, 0, 1, 1)], &[15, 4, 50, 1]);
    assert_eq!(
        (saves(&w, "will:failed"), saves(&w, "fortitude:failed")),
        (0, 1)
    );
}

#[test]
fn a_natural_20_does_not_pass_an_on_hit_save_the_total_must_reach_the_dc() {
    // Cost row 3 is the difficulty 100 (the table value, not the row number).
    let w = swing(vec![on_hit(ONHIT_STUN, 3, 1, 1)], &[15, 4, 50, 20]);
    assert_eq!(
        saves(&w, "will:failed"),
        1,
        "20 plus the bonus is below 100"
    );
    assert!(temporary_state(&w, StateKind::Stunned).is_some());
    // Row 0 is the difficulty 10: a 20 reaches it.
    let w = swing(vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 20]);
    assert_eq!(saves(&w, "will:succeeded"), 1);
    assert!(temporary_state(&w, StateKind::Stunned).is_none());
}

#[test]
fn on_hit_duration_rounds_are_six_seconds() {
    // Duration rows: 0 is 2 rounds (25 per cent), 1 is 3 (50), 2 is 4 (100).
    let w = swing(vec![on_hit(ONHIT_SLEEP, 0, 1, 2)], &[15, 4, 1]);
    assert_eq!(
        temporary_state(&w, StateKind::Sleep),
        Some(4 * 6 * 60),
        "4 rounds are 24 seconds"
    );
    let w = swing(vec![on_hit(ONHIT_SLEEP, 0, 1, 0)], &[15, 4, 25, 1]);
    assert_eq!(
        temporary_state(&w, StateKind::Sleep),
        Some(2 * 6 * 60),
        "2 rounds are 12 seconds"
    );
    let w = swing(vec![on_hit(ONHIT_SLEEP, 0, 1, 1)], &[15, 4, 50, 1]);
    assert_eq!(
        temporary_state(&w, StateKind::Sleep),
        Some(3 * 6 * 60),
        "3 rounds are 18 seconds"
    );
}

#[test]
fn a_timed_on_hit_needs_a_positive_chance_and_duration() {
    let plain = swing(Vec::new(), &[15, 4]);
    let base = plain.combat_draws();
    // Row 3: chance 0; row 4: 0 rounds. Neither rolls a chance or a save.
    let zero_chance = swing(vec![on_hit(ONHIT_STUN, 0, 1, 3)], &[15, 4]);
    assert_eq!(zero_chance.combat_draws(), base);
    let zero_rounds = swing(vec![on_hit(ONHIT_STUN, 0, 1, 4)], &[15, 4]);
    assert_eq!(zero_rounds.combat_draws(), base);
    for w in [&zero_chance, &zero_rounds] {
        assert!(w.effects_of(creature()).is_empty());
        assert_eq!(counted(w, "property:on_hit_no_duration"), Some(1));
    }
}

#[test]
fn item_poison_and_instant_death_make_no_dispatcher_save() {
    // Only the attack and damage are forced: a save would add a draw.
    let w = swing(vec![on_hit(ONHIT_DEATH, 1, 255, 0)], &[15, 4]);
    assert!(w.is_dead(creature()));
    assert_eq!(
        saves(&w, "fortitude:failed") + saves(&w, "fortitude:succeeded"),
        0
    );
    let w = swing(vec![on_hit(ONHIT_POISON, 0, 10, 3)], &[15, 4]);
    assert!(
        w.effects_of(creature())
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Poison { poison_type: 3 }))
    );
    assert_eq!(
        saves(&w, "fortitude:failed") + saves(&w, "fortitude:succeeded"),
        0
    );
}

#[test]
fn ability_drain_takes_one_point_for_thirty_seconds_after_a_failed_reflex_save() {
    // Subtype 6, parameter 2 (the ability), difficulty 10; the save fails on a 1.
    let w = swing(vec![on_hit(ONHIT_DRAIN, 0, 2, 2)], &[15, 4, 1]);
    assert_eq!(saves(&w, "reflex:failed"), 1);
    let drain = w
        .effects_of(creature())
        .iter()
        .find(|e| matches!(e.kind, EffectKind::AbilityDecrease { .. }))
        .expect("the ability is drained")
        .clone();
    assert_eq!(
        drain.kind,
        EffectKind::AbilityDecrease {
            ability: 2,
            amount: 1
        }
    );
    assert_eq!(drain.expires.map(|t| t - drain.applied), Some(30 * 60));
    // A save that reaches the difficulty leaves it.
    let w = swing(vec![on_hit(ONHIT_DRAIN, 0, 2, 2)], &[15, 4, 20]);
    assert!(w.effects_of(creature()).is_empty());
    assert_eq!(counted(&w, "property:on_hit_resisted"), Some(1));
}

#[test]
fn on_hit_is_tried_when_the_hit_kills_the_target() {
    let mut w = world();
    w.test_edit_sheet(creature(), |s| s.hit_points = 1);
    swing_at(&mut w, vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 1]);
    assert!(w.is_dead(creature()), "the hit killed it");
    let tried = counted(&w, "property:on_hit_applied").unwrap_or(0)
        + counted(&w, "property:on_hit_dead_target").unwrap_or(0)
        + counted(&w, "property:on_hit_refused").unwrap_or(0)
        + counted(&w, "property:on_hit_resisted").unwrap_or(0);
    assert_eq!(tried, 1, "the property was tried on the dead target");
}

#[test]
fn droid_or_human_one_needs_the_human_group_two_the_droid_group_and_others_fail() {
    let mut w = world();
    let gloves = give(&mut w, player(), GAUNTLETS, vec![]);
    let plating = give(&mut w, player(), DROID_PLATE, vec![]);
    let odd = give(&mut w, player(), ODD, vec![]);
    // Human (6): gloves yes, plating no; an unknown value fails for everyone.
    assert_eq!(
        refusal(&mut w, plating, slots::BODY),
        EquipRefusal::WrongBody
    );
    assert_eq!(refusal(&mut w, odd, slots::BELT), EquipRefusal::WrongBody);
    // Neither human nor droid (a race 7): both refused.
    w.test_edit_sheet(player(), |s| s.race = 7);
    assert_eq!(
        refusal(&mut w, gloves, slots::HANDS),
        EquipRefusal::WrongBody
    );
    assert_eq!(
        refusal(&mut w, plating, slots::BODY),
        EquipRefusal::WrongBody
    );
    // Droid (5): plating yes.
    w.test_edit_sheet(player(), |s| s.race = RACE_DROID);
    equip(&mut w, plating, slots::BODY);
    // Human again: gloves yes.
    w.test_edit_sheet(player(), |s| s.race = RACE_HUMAN);
    equip(&mut w, gloves, slots::HANDS);
}

#[test]
fn every_feat_limit_and_every_alignment_limit_must_hold() {
    let mut w = world();
    let both = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_FEAT, 77, 0, 0), prop(P_LIMIT_FEAT, 78, 0, 0)],
    );
    w.test_edit_sheet(player(), |s| s.progression.feats.push(77));
    assert_eq!(refusal(&mut w, both, slots::BELT), EquipRefusal::FeatLimit);
    w.test_edit_sheet(player(), |s| s.progression.feats.push(78));
    equip(&mut w, both, slots::BELT);
    unequip(&mut w, both);

    // Dark and light together: nobody meets both.
    let impossible = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_ALIGN, 3, 0, 0), prop(P_LIMIT_ALIGN, 2, 0, 0)],
    );
    for good_evil in [10, 90] {
        w.test_edit_sheet(player(), |s| s.good_evil = good_evil);
        assert_eq!(
            refusal(&mut w, impossible, slots::BELT),
            EquipRefusal::AlignmentLimit
        );
    }
    // The same band twice is met.
    let twice = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_ALIGN, 3, 0, 0), prop(P_LIMIT_ALIGN, 3, 0, 0)],
    );
    w.test_edit_sheet(player(), |s| s.good_evil = 10);
    equip(&mut w, twice, slots::BELT);
}

#[test]
fn the_groups_are_checked_together_a_matching_class_does_not_cancel_a_failed_feat() {
    let mut w = world();
    let class = w.sheet(player()).unwrap().classes[0].class;
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_LIMIT_CLASS, class, 0, 0),
            prop(P_LIMIT_FEAT, 79, 0, 0),
        ],
    );
    assert_eq!(refusal(&mut w, belt, slots::BELT), EquipRefusal::FeatLimit);
}

#[test]
fn a_subrace_bit_in_the_deny_mask_refuses_only_that_subrace() {
    // The robe denies mask 0x2: subrace 1 (the Wookiee). A subrace 2 is not
    // refused; the mask is a bit set, not a value.
    let mut w = world();
    let robe = give(&mut w, player(), ROBE, vec![]);
    w.test_edit_sheet(player(), |s| s.subrace = 2);
    equip(&mut w, robe, slots::BODY);
}

// ---- keen, typed bonuses, mitigation ---------

const P_NO_DAMAGE: i32 = 31;
// `iprp_damagecost.2da` rows of the synthetic table: 4 is a flat 4, 7 is 1d6.
const DMG_FLAT_4: i32 = 4;
const COLD: i32 = 32;
const SONIC: i32 = 128;

type ModeFeats<'a> = Option<(cotoroid_protocol::AttackMode, &'a [i32])>;

/// Every event of the first round of the player's attack (a blade with
/// `props`, optionally in a mode with its feats) on the creature, with the
/// combat dice forced to `faces`.
fn round_events(
    w: &mut World,
    props: Vec<ItemProp>,
    mode: ModeFeats<'_>,
    faces: &[u32],
) -> Vec<CoreEvent> {
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    if let Some((_, feats)) = mode {
        w.grant_test_feats(player(), feats);
    }
    let blade = give(w, player(), BLADE, props);
    equip(w, blade, slots::RIGHT_WEAPON);
    w.force_combat_rolls(faces);
    let attack = match mode {
        Some((mode, _)) => CoreCommand::ModeAttack {
            actor: player(),
            target: creature(),
            mode,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
        None => combat_common::attack(creature(), cotoroid_protocol::QueueMode::Replace),
    };
    let mut events = w.step(&[cmd(1, attack)]).0;
    for _ in 0..120 {
        events.extend(w.step(&[]).0);
    }
    events
}

fn fresh_round(props: Vec<ItemProp>, faces: &[u32]) -> Vec<CoreEvent> {
    round_events(&mut world(), props, None, faces)
}

/// `(amount, damage type)` of every `Damaged` event.
fn damaged(events: &[CoreEvent]) -> Vec<(i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                amount,
                damage_type,
                ..
            } => Some((*amount, *damage_type)),
            _ => None,
        })
        .collect()
}

/// `(critical, damage total)` of the first attack.
fn resolved_total(events: &[CoreEvent]) -> (bool, Option<i32>) {
    let r = *combat_common::resolved(events).first().expect("a round");
    (r.5, r.6)
}

#[test]
fn keen_adds_one_base_width_to_the_threat_width() {
    use cotoroid_protocol::AttackMode::CriticalStrike;
    let keen = || vec![prop(P_KEEN, 0, 0, 0)];
    // Confirm with a 20 and give the blade's die a 4.
    let critical = |props: Vec<ItemProp>, mode: ModeFeats<'_>, roll: u32| {
        let events = round_events(&mut world(), props, mode, &[roll, 20, 4]);
        let r = *combat_common::resolved(&events).first().expect("a round");
        assert!(r.4, "the {roll} hits");
        r.5
    };
    // The blade's width is 2 (19, 20): keen alone gives 2w = 4 (17 to 20).
    assert!(!critical(Vec::new(), None, 18));
    assert!(!critical(keen(), None, 16));
    assert!(critical(keen(), None, 17));
    // The mode alone gives 2w, 3w, 4w; with keen, 3w, 4w, 5w.
    let basic: &[i32] = &[8];
    let improved: &[i32] = &[8, 19];
    let master: &[i32] = &[8, 19, 81];
    for (feats, mode_only, with_keen) in [(basic, 17, 15), (improved, 15, 13), (master, 13, 11)] {
        let m = Some((CriticalStrike, feats));
        assert!(critical(Vec::new(), m, mode_only), "mode {feats:?}");
        assert!(!critical(Vec::new(), m, mode_only - 1), "mode {feats:?}");
        assert!(critical(keen(), m, with_keen), "keen and mode {feats:?}");
        assert!(
            !critical(keen(), m, with_keen - 1),
            "keen and mode {feats:?}"
        );
    }
}

#[test]
fn keen_leaves_the_multiplier_and_the_confirmation() {
    let plain = fresh_round(Vec::new(), &[20, 20, 4]);
    let keen = fresh_round(vec![prop(P_KEEN, 0, 0, 0)], &[17, 20, 4]);
    assert_eq!(resolved_total(&plain), resolved_total(&keen));
    // A threat that the confirmation does not confirm is an ordinary hit.
    let unconfirmed = fresh_round(vec![prop(P_KEEN, 0, 0, 0)], &[17, 1, 4]);
    assert!(!resolved_total(&unconfirmed).0);
}

#[test]
fn a_damage_bonus_keeps_its_type_and_is_added_once_on_a_critical() {
    // Subtype 2 is the damage type with bit 4 (`damage_type_bit`).
    let flat = prop(P_DAMAGE, 2, T_DAMAGE, DMG_FLAT_4);
    let plain_hit = fresh_round(Vec::new(), &[15, 4]);
    let hit = fresh_round(vec![flat], &[15, 4]);
    assert_eq!(
        resolved_total(&hit).1.unwrap(),
        resolved_total(&plain_hit).1.unwrap() + 4
    );
    // A confirmed critical multiplies the weapon's damage and not the bonus.
    let plain_crit = fresh_round(Vec::new(), &[20, 20, 4]);
    let crit = fresh_round(vec![flat], &[20, 20, 4]);
    assert!(resolved_total(&crit).0);
    assert_eq!(
        resolved_total(&crit).1.unwrap(),
        resolved_total(&plain_crit).1.unwrap() + 4
    );
}

#[test]
fn a_damage_bonus_of_dice_rolls_once_per_critical_multiplier() {
    // Row 7 is 1d6 of the type with bit 4. The blade multiplies by 2.
    let dice = prop(P_DAMAGE, 2, T_DAMAGE, DMG_1D6);
    let plain_hit = fresh_round(Vec::new(), &[15, 4]);
    let hit = fresh_round(vec![dice], &[15, 4, 3]);
    assert_eq!(
        resolved_total(&hit).1.unwrap(),
        resolved_total(&plain_hit).1.unwrap() + 3
    );
    let plain_crit = fresh_round(Vec::new(), &[20, 20, 4]);
    let crit = fresh_round(vec![dice], &[20, 20, 4, 3, 5]);
    assert_eq!(
        resolved_total(&crit).1.unwrap(),
        resolved_total(&plain_crit).1.unwrap() + 8,
        "the d6 is rolled twice (3 and 5), not multiplied"
    );
}

#[test]
fn a_typed_bonus_meets_the_resistance_of_its_own_type() {
    let resist = |damage_type: i32, amount: i32| {
        move |w: &mut World| {
            w.test_apply_effect(
                creature(),
                EffectKind::DamageResistance {
                    damage_type,
                    amount,
                    limit: 0,
                    absorbed: 0,
                },
                permanent(),
                0,
                None,
            );
        }
    };
    let flat = prop(P_DAMAGE, 5, T_DAMAGE, DMG_FLAT_4); // cold, 32
    let run = |edit: &dyn Fn(&mut World)| {
        let mut w = world();
        edit(&mut w);
        damaged(&round_events(&mut w, vec![flat], None, &[15, 4]))
    };
    let open = run(&|_| {});
    assert_eq!(open.len(), 1);
    let total = open[0].0;
    // Resistance to cold takes from the bonus only.
    assert_eq!(run(&resist(COLD, 3))[0].0, total - 3);
    // Resistance to the weapon's type (1) does not touch the cold part.
    assert_eq!(
        run(&resist(1, 100))[0].0,
        4,
        "only the 4 cold points are left"
    );
    // Another type does nothing.
    assert_eq!(run(&resist(SONIC, 50))[0].0, total);
}

#[test]
fn massive_criticals_add_their_value_once_outside_the_multiplier() {
    let flat = prop(P_MASSIVE, 0, T_DAMAGE, DMG_FLAT_4);
    let plain_crit = fresh_round(Vec::new(), &[20, 20, 4]);
    let crit = fresh_round(vec![flat], &[20, 20, 4]);
    assert_eq!(
        resolved_total(&crit).1.unwrap(),
        resolved_total(&plain_crit).1.unwrap() + 4
    );
    // An ordinary hit gets nothing.
    let plain_hit = fresh_round(Vec::new(), &[15, 4]);
    let hit = fresh_round(vec![flat], &[15, 4]);
    assert_eq!(resolved_total(&hit), resolved_total(&plain_hit));
}

#[test]
fn the_preview_counts_flat_and_typed_bonuses() {
    let preview = |props: Vec<ItemProp>| {
        let mut w = world();
        w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
        let blade = give(&mut w, player(), BLADE, props);
        equip(&mut w, blade, slots::RIGHT_WEAPON);
        w.attack_preview(player(), creature(), None)
            .expect("a preview")
    };
    let plain = preview(Vec::new());
    let both = preview(vec![
        prop(P_DAMAGE, 2, T_DAMAGE, DMG_1D6),
        prop(P_MASSIVE, 0, T_DAMAGE, DMG_FLAT_4),
    ]);
    assert_eq!(both.damage.min - plain.damage.min, 1);
    assert_eq!(both.damage.max - plain.damage.max, 6);
    // On a critical (multiplier 2): the d6 twice, plus the massive 4.
    assert_eq!(both.critical_damage.min - plain.critical_damage.min, 2 + 4);
    assert_eq!(both.critical_damage.max - plain.critical_damage.max, 12 + 4);
}

#[test]
fn no_damage_zeroes_the_base_dice_and_later_modifiers_still_apply() {
    let plain = fresh_round(Vec::new(), &[15, 5]);
    let plain_total = resolved_total(&plain).1.unwrap();
    // The blade's die is not drawn: one die less.
    let mut w = world();
    let before = w.combat_draws();
    let none = round_events(&mut w, vec![prop(P_NO_DAMAGE, 0, 0, 0)], None, &[15]);
    assert_eq!(w.combat_draws() - before, 1, "only the attack die");
    let none_total = resolved_total(&none).1.unwrap();
    assert_eq!(none_total, (plain_total - 5).max(1));
    // A damage bonus after it still lands.
    let bonus = fresh_round(
        vec![
            prop(P_NO_DAMAGE, 0, 0, 0),
            prop(P_DAMAGE, 2, T_DAMAGE, DMG_FLAT_4),
        ],
        &[15],
    );
    assert_eq!(resolved_total(&bonus).1.unwrap(), none_total + 4);
    // The preview agrees: no base dice.
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let blade = give(&mut w, player(), BLADE, vec![prop(P_NO_DAMAGE, 0, 0, 0)]);
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    let p = w
        .attack_preview(player(), creature(), None)
        .expect("a preview");
    assert_eq!(p.damage.min, p.damage.max);
    assert_eq!(p.damage.min, none_total);
}

#[test]
fn critical_immunity_draws_the_confirmation_and_a_confirmed_critical_is_a_hit() {
    let mut w = world();
    w.test_apply_effect(
        creature(),
        EffectKind::Immunity { immunity: 31 },
        permanent(),
        0,
        None,
    );
    let before = w.combat_draws();
    let events = round_events(&mut w, Vec::new(), None, &[20, 20, 4]);
    assert_eq!(w.combat_draws() - before, 3, "attack, confirmation, die");
    let (critical, total) = resolved_total(&events);
    assert!(!critical);
    assert_eq!(total, resolved_total(&fresh_round(Vec::new(), &[15, 4])).1);
}

#[test]
fn one_enhancement_adds_n_to_attack_and_n_to_damage() {
    let plain = fresh_round(Vec::new(), &[15, 4]);
    let enhanced = fresh_round(vec![prop(P_ENHANCE, 0, T_MELEE, 3)], &[15, 4]);
    let (p, e) = (
        *combat_common::resolved(&plain).first().unwrap(),
        *combat_common::resolved(&enhanced).first().unwrap(),
    );
    assert_eq!(e.2, p.2 + 3, "attack");
    assert_eq!(e.6.unwrap(), p.6.unwrap() + 3, "damage");
}

/// Damage the creature takes from a hit of `amount` of `damage_type`.
fn take_hit(w: &mut World, amount: i32, damage_type: i32) -> i32 {
    w.test_apply_effect(
        creature(),
        EffectKind::Damage {
            amount,
            damage_type,
            power: 0,
        },
        cotoroid_protocol::EffectDuration::Instant,
        0,
        None,
    );
    damaged(&w.test_take_events()).last().expect("damaged").0
}

#[test]
fn immunity_comes_first_then_the_greatest_unlimited_resistance() {
    let give_kind = |w: &mut World, kind: EffectKind| {
        w.test_apply_effect(creature(), kind, permanent(), 0, None);
    };
    let resist = |amount: i32, limit: i32| EffectKind::DamageResistance {
        damage_type: 4,
        amount,
        limit,
        absorbed: 0,
    };
    let immune = |percent: i32| EffectKind::DamageImmunityIncrease {
        damage_type: 4,
        percent,
    };
    // 10 damage, 25 per cent immunity (removes 2), resistance 5: 3.
    let mut w = world();
    give_kind(&mut w, immune(25));
    give_kind(&mut w, resist(5, 0));
    assert_eq!(take_hit(&mut w, 10, 4), 3);
    // Several unlimited resistances: the greatest, not the sum.
    let mut w = world();
    give_kind(&mut w, resist(2, 0));
    give_kind(&mut w, resist(5, 0));
    give_kind(&mut w, resist(3, 0));
    assert_eq!(take_hit(&mut w, 10, 4), 5);
    // Clamped at zero.
    let mut w = world();
    give_kind(&mut w, resist(30, 0));
    assert_eq!(take_hit(&mut w, 10, 4), 0);
    // Immunity removes at least 1 for 1 per cent or more, and nothing for 0.
    let mut w = world();
    give_kind(&mut w, immune(5));
    assert_eq!(take_hit(&mut w, 3, 4), 2, "floor(0.15) is 0, so 1 goes");
    let mut w = world();
    assert_eq!(take_hit(&mut w, 3, 4), 3, "no immunity removes nothing");
    // 100 per cent removes it all.
    let mut w = world();
    give_kind(&mut w, immune(100));
    assert_eq!(take_hit(&mut w, 7, 4), 0);
    // A finite resistance keeps its capacity.
    let mut w = world();
    give_kind(&mut w, resist(3, 4));
    assert_eq!(take_hit(&mut w, 10, 4), 7);
    assert_eq!(take_hit(&mut w, 10, 4), 9, "one point of room was left");
}

#[test]
fn item_immunity_and_resistance_cost_values_have_fixed_meanings() {
    // The synthetic cost tables give rows 1 and 2 values of their own and
    // none beyond: the rest take the fixed meanings. Subtype 8 is fire (256).
    let mut w = world();
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 3),
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 4),
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 5),
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 6),
            prop(P_DAMAGE_IMMUNITY, 8, T_IMMUNE, 7),
            prop(P_DAMAGE_RESIST, 8, T_RESIST, 3),
            prop(P_DAMAGE_RESIST, 8, T_RESIST, 4),
            prop(P_DAMAGE_RESIST, 8, T_RESIST, 5),
            prop(P_DAMAGE_RESIST, 8, T_RESIST, 6),
        ],
    );
    equip(&mut w, belt, slots::BELT);
    let immunities: Vec<i32> = kinds(&w, player())
        .iter()
        .filter_map(|k| match k {
            EffectKind::DamageImmunityIncrease { percent, .. } => Some(*percent),
            _ => None,
        })
        .collect();
    assert_eq!(immunities, vec![25, 50, 75, 90, 100]);
    let resistances: Vec<i32> = kinds(&w, player())
        .iter()
        .filter_map(|k| match k {
            EffectKind::DamageResistance { amount, limit, .. } => {
                assert_eq!(*limit, 0, "unlimited");
                Some(*amount)
            }
            _ => None,
        })
        .collect();
    assert_eq!(resistances, vec![15, 20, 25, 30]);
}

#[test]
fn an_enhancement_adds_its_damage_once_on_a_critical() {
    let enhance = prop(P_ENHANCE, 0, T_MELEE, 3);
    let plain_crit = fresh_round(Vec::new(), &[20, 20, 4]);
    let crit = fresh_round(vec![enhance], &[20, 20, 4]);
    assert!(resolved_total(&crit).0);
    assert_eq!(
        resolved_total(&crit).1.unwrap(),
        resolved_total(&plain_crit).1.unwrap() + 3,
        "+3, not +3 times the multiplier"
    );
    // The preview agrees on both an ordinary hit and a critical.
    let preview = |props: Vec<ItemProp>| {
        let mut w = world();
        w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
        let blade = give(&mut w, player(), BLADE, props);
        equip(&mut w, blade, slots::RIGHT_WEAPON);
        w.attack_preview(player(), creature(), None)
            .expect("a preview")
    };
    let (p, e) = (preview(Vec::new()), preview(vec![enhance]));
    assert_eq!(e.damage.min - p.damage.min, 3);
    assert_eq!(e.critical_damage.min - p.critical_damage.min, 3);
    assert_eq!(e.critical_damage.max - p.critical_damage.max, 3);
}

#[test]
fn same_group_attack_bonuses_keep_the_greatest_and_other_groups_add() {
    let plain = swing_against(alignment_of_creature(0), Vec::new(), &[15, 4]);
    let bonus = |props: Vec<ItemProp>| {
        swing_against(alignment_of_creature(0), props, &[15, 4]).bonus - plain.bonus
    };
    // Two attack bonuses against the same group: the greater, not the sum.
    let dark = |v| prop(P_ATTACK_ALIGN, GROUP_DARK, T_MELEE, v);
    assert_eq!(bonus(vec![dark(2), dark(3)]), 3);
    assert_eq!(bonus(vec![dark(3), dark(2)]), 3);
    // An enhancement and an attack bonus against the same group share a key.
    let enhance = prop(P_ENHANCE_ALIGN, GROUP_DARK, T_MELEE, 2);
    assert_eq!(bonus(vec![enhance, dark(3)]), 3);
    // A different group (the group `All`) adds.
    let all = prop(P_ATTACK_ALIGN, 0, T_MELEE, 1);
    assert_eq!(bonus(vec![dark(2), dark(3), all]), 4);
    // An ordinary enhancement adds to a group bonus.
    let ordinary = prop(P_ENHANCE, 0, T_MELEE, 1);
    assert_eq!(bonus(vec![dark(2), dark(3), ordinary]), 4);
}

#[test]
fn same_group_damage_bonuses_keep_the_greatest() {
    let flat = prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_FLAT_3);
    let d6 = prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_1D6);
    let d4 = prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_1D4);
    let plain = swing_against(race_of_creature(RACE_DROID), Vec::new(), &[15, 4]);
    let total = |props: Vec<ItemProp>, faces: &[u32]| {
        swing_against(race_of_creature(RACE_DROID), props, faces)
    };
    // Two flat rows of one group: one of them.
    let twice = total(vec![flat, flat], &[15, 4]);
    assert_eq!(twice.total.unwrap(), plain.total.unwrap() + 3);
    // A flat 3 against a 1d6: the dice have the greater average, so they stay
    // alone, and one die is drawn.
    let mixed = total(vec![flat, d6], &[15, 4, 5]);
    assert_eq!(mixed.total.unwrap(), plain.total.unwrap() + 5);
    assert_eq!(mixed.draws, plain.draws + 1);
    // 1d4 against 1d6: the 1d6.
    let dice = total(vec![d4, d6], &[15, 4, 5]);
    assert_eq!(dice.total.unwrap(), plain.total.unwrap() + 5);
    assert_eq!(dice.draws, plain.draws + 1);
    // Another group (alignment) adds.
    let dark = prop(P_DAMAGE_ALIGN, 0, T_DAMAGE, DMG_FLAT_3);
    let both = total(vec![flat, flat, dark], &[15, 4]);
    assert_eq!(both.total.unwrap(), plain.total.unwrap() + 6);
}

/// The damage the creature takes from one hit of `amount`, with the effects
/// `kinds` on it in order.
fn hit_after(kinds_on: &[EffectKind], amount: i32, damage_type: i32) -> i32 {
    let mut w = world();
    for k in kinds_on {
        w.test_apply_effect(creature(), *k, permanent(), 0, None);
    }
    take_hit(&mut w, amount, damage_type)
}

#[test]
fn immunity_folds_in_application_order_with_a_clamp_each_step() {
    let up = |percent| EffectKind::DamageImmunityIncrease {
        damage_type: 4,
        percent,
    };
    let down = |percent| EffectKind::DamageImmunityDecrease {
        damage_type: 4,
        percent,
    };
    // +100, +50, -50: clamped to 100, still 100, then 50 (a plain sum is 100).
    assert_eq!(hit_after(&[up(100), up(50), down(50)], 10, 4), 5);
    // The other order: -50 first, then +100 and +50: 50, 100 (clamped), 100.
    assert_eq!(hit_after(&[down(50), up(100), up(50)], 10, 4), 0);
    // The example still holds: 25 per cent of 10 removes 2, resistance 5.
    let resist = EffectKind::DamageResistance {
        damage_type: 4,
        amount: 5,
        limit: 0,
        absorbed: 0,
    };
    assert_eq!(hit_after(&[up(25), resist], 10, 4), 3);
}

#[test]
fn a_multi_type_hit_takes_the_lowest_stored_immunity() {
    let immune = |damage_type, percent| EffectKind::DamageImmunityIncrease {
        damage_type,
        percent,
    };
    // Types 4 and 16 are 100 and 50 per cent: the part consults 50.
    assert_eq!(hit_after(&[immune(4, 100), immune(16, 50)], 10, 4 | 16), 5);
    // A type with none stored is 0, the lowest.
    assert_eq!(hit_after(&[immune(4, 100)], 10, 4 | 16), 10);
    // A single type keeps its own value.
    assert_eq!(hit_after(&[immune(4, 100), immune(16, 50)], 10, 4), 0);
}

#[test]
fn only_the_greatest_reduction_whose_threshold_is_not_met_applies() {
    let reduction = |amount, power| EffectKind::DamageReduction {
        amount,
        power,
        limit: 0,
        absorbed: 0,
    };
    // Plain damage (power 0) is below a threshold of 1: the greatest, once.
    assert_eq!(
        hit_after(&[reduction(2, 1), reduction(5, 1), reduction(3, 1)], 10, 4),
        5
    );
    // A threshold of 0 is met by every blow: it never reduces.
    assert_eq!(hit_after(&[reduction(5, 0)], 10, 4), 10);
    // The greatest is chosen among those that apply only.
    assert_eq!(hit_after(&[reduction(2, 1), reduction(9, 0)], 10, 4), 8);
    // Never negative.
    assert_eq!(hit_after(&[reduction(50, 1)], 10, 4), 0);
    // A finite reduction is spent only when it is the one chosen.
    let mut w = world();
    w.test_apply_effect(creature(), reduction(4, 1), permanent(), 0, None);
    w.test_apply_effect(
        creature(),
        EffectKind::DamageReduction {
            amount: 2,
            power: 1,
            limit: 3,
            absorbed: 0,
        },
        permanent(),
        0,
        None,
    );
    assert_eq!(take_hit(&mut w, 10, 4), 6);
    assert_eq!(
        w.effects_of(creature()).len(),
        2,
        "the finite one is intact"
    );
}

#[test]
fn a_weapons_enhancement_decides_whether_a_reduction_applies() {
    let reduction = EffectKind::DamageReduction {
        amount: 3,
        power: 2,
        limit: 0,
        absorbed: 0,
    };
    let struck = |enhancement: Option<i32>, reduced: bool| {
        let mut w = world();
        if reduced {
            w.test_apply_effect(creature(), reduction, permanent(), 0, None);
        }
        let props = enhancement
            .map(|v| vec![prop(P_ENHANCE, 0, T_MELEE, v)])
            .unwrap_or_default();
        let events = round_events(&mut w, props, None, &[15, 4]);
        damaged(&events).last().expect("damaged").0
    };
    // No enhancement and +1 are below the threshold of 2: 3 less, at least 0.
    for enhancement in [None, Some(1)] {
        let free = struck(enhancement, false);
        assert!(free > 0, "the blow does damage");
        assert_eq!(struck(enhancement, true), (free - 3).max(0));
    }
    // +2 and more meet the threshold: the reduction is ignored.
    for enhancement in [Some(2), Some(3)] {
        assert_eq!(struck(enhancement, true), struck(enhancement, false));
    }
}

// ---- the Disguise property ---------------------------------------------------

const P_DISGUISE: i32 = 59;

/// The content with an `appearance.2da` of three full-model rows (the creatures
/// share row 0): `race` models `r0` and `r2`, and row 1 with only a `modela`.
fn disguise_world() -> World {
    let mut m = content();
    m.file(
        "appearance.2da",
        table(
            &["label", "modeltype", "race", "modela", "sizecategory"],
            &[
                &["a0", "F", "r0", "****", "1"],
                &["a1", "F", "****", "mb", "1"],
                &["a2", "F", "r2", "****", "1"],
            ],
        ),
    );
    combat_common::load(&m, 1)
}

/// A Disguise property naming `appearance.2da` row `row`; the content gives it
/// no cost table.
fn disguise_prop(row: i32) -> ItemProp {
    ItemProp {
        name: P_DISGUISE,
        subtype: row,
        ..Default::default()
    }
}

#[test]
fn a_worn_disguise_item_changes_the_appearance_and_unequipping_restores_it_pt8_8() {
    let mut w = disguise_world();
    let own = w.sheet(player()).unwrap().appearance;
    assert_eq!(w.effective_appearance(player()), Some(own));
    let before = w.body_appearance(player());
    assert!(!w.disguise_hides_head(player()));

    let plate = give(&mut w, player(), PLATE, vec![disguise_prop(2)]);
    equip(&mut w, plate, slots::BODY);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::Disguise { appearance: 2 }]
    );
    assert_eq!(w.disguise_of(player()), Some(2));
    assert_eq!(w.effective_appearance(player()), Some(2));
    // The sheet's own appearance is untouched; the model is the row's `race`.
    assert_eq!(w.sheet(player()).unwrap().appearance, own);
    let shown = w
        .body_appearance(player())
        .expect("the disguise row's body");
    assert_eq!((shown.model.as_str(), shown.texture), ("r2", None));
    assert!(w.disguise_hides_head(player()), "a full model has its head");
    // Only the wearer changes.
    assert_eq!(
        w.effective_appearance(creature()),
        w.sheet(creature()).map(|s| s.appearance)
    );

    unequip(&mut w, plate);
    assert!(w.effects_of(player()).is_empty());
    assert_eq!(w.disguise_of(player()), None);
    assert_eq!(w.effective_appearance(player()), Some(own));
    assert_eq!(w.body_appearance(player()), before);
    assert!(!w.disguise_hides_head(player()));
}

#[test]
fn a_disguise_row_without_a_race_model_shows_its_modela_and_a_bad_row_shows_nothing_pt8_8() {
    let mut w = disguise_world();
    // Row 1 has no `race` cell: `modela`.
    let a = give(&mut w, player(), PLATE, vec![disguise_prop(1)]);
    equip(&mut w, a, slots::BODY);
    assert_eq!(w.body_appearance(player()).unwrap().model, "mb");
    unequip(&mut w, a);
    // A row the table lacks is a disguise with no model: the frontend keeps
    // the body it has.
    let b = give(&mut w, player(), PLATE, vec![disguise_prop(900)]);
    equip(&mut w, b, slots::BODY);
    assert_eq!(w.disguise_of(player()), Some(900));
    assert_eq!(w.body_appearance(player()), None);
    // A negative subtype is no disguise.
    unequip(&mut w, b);
    let c = give(&mut w, player(), PLATE, vec![disguise_prop(-1)]);
    equip(&mut w, c, slots::BODY);
    assert_eq!(w.disguise_of(player()), None);
    assert!(w.effects_of(player()).is_empty());
}

#[test]
fn the_newest_disguise_wins_and_ends_with_its_item_pt8_8() {
    let mut w = world();
    let belt = give(&mut w, player(), BELT, vec![disguise_prop(1)]);
    let plate = give(&mut w, player(), PLATE, vec![disguise_prop(2)]);
    equip(&mut w, belt, slots::BELT);
    equip(&mut w, plate, slots::BODY);
    assert_eq!(w.disguise_of(player()), Some(2));
    unequip(&mut w, plate);
    assert_eq!(w.disguise_of(player()), Some(1));
    unequip(&mut w, belt);
    assert_eq!(w.disguise_of(player()), None);
}

#[test]
fn a_disguise_survives_a_save_and_restore_and_leaves_with_the_item_pt8_8() {
    let m = content();
    let mut w = combat_common::load(&m, 1);
    let plate = give(&mut w, player(), PLATE, vec![disguise_prop(2)]);
    equip(&mut w, plate, slots::BODY);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(restored.disguise_of(player()), Some(2));
    assert_eq!(
        restored.body_appearance(player()),
        w.body_appearance(player())
    );
    // Saving the restored world gives the same bytes.
    assert_eq!(
        without_debug(&save_world(&restored, &info).unwrap().to_bytes().unwrap()),
        without_debug(&bytes)
    );
    unequip(&mut restored, plate);
    assert_eq!(restored.disguise_of(player()), None);
}

#[test]
fn a_decrease_deflection_property_adds_its_value_like_an_increase() {
    // The decrease kind adds its value with the same
    // positive sign as the increase kind.
    let mut w = world();
    let before = w.deflection_bonus(player());
    let belt = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_DEFLECT_DECREASE, 0, T_BONUS, 3)],
    );
    equip(&mut w, belt, slots::BELT);
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::BlasterDeflectionDecrease { percent: 3 }]
    );
    assert_eq!(w.deflection_bonus(player()), before + 3);
    // KotOR II subtracts it.
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    assert_eq!(w.deflection_bonus(player()), before - 3);
}

#[test]
fn only_the_first_listed_required_feat_decides_the_equip() {
    let mut w = world();
    let duo = give(&mut w, player(), DUO, vec![]);
    // Neither feat: refused.
    assert_eq!(
        refusal(&mut w, duo, slots::RIGHT_WEAPON),
        EquipRefusal::NotProficient
    );
    // Only the later feat: still refused.
    w.test_edit_sheet(player(), |s| s.progression.feats.push(DUO_SECOND_FEAT));
    assert_eq!(
        refusal(&mut w, duo, slots::RIGHT_WEAPON),
        EquipRefusal::NotProficient
    );
    // Only the first: admitted.
    w.test_edit_sheet(player(), |s| s.progression.feats = vec![BLADE_FEAT]);
    equip(&mut w, duo, slots::RIGHT_WEAPON);
}

#[test]
fn the_all_proficiency_feat_passes_the_required_feat_gate() {
    let mut w = world();
    let duo = give(&mut w, player(), DUO, vec![]);
    w.test_edit_sheet(player(), |s| s.progression.feats.push(PROFICIENCY_ALL));
    equip(&mut w, duo, slots::RIGHT_WEAPON);
}

#[test]
fn the_greatest_resistance_wins_and_a_finite_limit_caps_it() {
    let resist = |damage_type: i32, amount: i32, limit: i32| EffectKind::DamageResistance {
        damage_type,
        amount,
        limit,
        absorbed: 0,
    };
    // A finite 5 (limit 2) beats an unlimited 3 and subtracts only 2.
    let mut w = world();
    w.test_apply_effect(creature(), resist(4, 3, 0), permanent(), 0, None);
    w.test_apply_effect(creature(), resist(4, 5, 2), permanent(), 0, None);
    assert_eq!(take_hit(&mut w, 10, 4), 8, "amount 5, limit 2: 2 off");
    // Its capacity is spent and it ends; the unlimited 3 then counts.
    assert_eq!(take_hit(&mut w, 10, 4), 7);
    // Capacity falls by what was subtracted: limit 3 lasts two hits of 2+1.
    let mut w = world();
    w.test_apply_effect(creature(), resist(4, 2, 3), permanent(), 0, None);
    assert_eq!(take_hit(&mut w, 10, 4), 8);
    assert_eq!(take_hit(&mut w, 10, 4), 9, "one point of room was left");
    assert_eq!(take_hit(&mut w, 10, 4), 10, "spent");
    // A greater amount of another type is no candidate.
    let mut w = world();
    w.test_apply_effect(creature(), resist(16, 9, 0), permanent(), 0, None);
    w.test_apply_effect(creature(), resist(4, 3, 0), permanent(), 0, None);
    assert_eq!(take_hit(&mut w, 10, 4), 7);
}

#[test]
fn a_lasting_on_hit_effect_of_the_killing_hit_is_not_delivered() {
    let mut w = world();
    w.test_edit_sheet(creature(), |s| s.hit_points = 1);
    swing_at(&mut w, vec![on_hit(ONHIT_STUN, 0, 1, 1)], &[15, 4, 50, 1]);
    assert!(w.is_dead(creature()), "the hit killed it");
    assert!(
        !w.effects_of(creature())
            .iter()
            .any(|e| matches!(e.kind, EffectKind::State(StateKind::Stunned))),
        "nothing lasting from the killing hit"
    );
    assert_eq!(counted(&w, "property:on_hit_dead_target"), Some(1));
    assert_eq!(counted(&w, "property:on_hit_applied"), None);
}

// ---- a worn Security bonus counts in the lock check ----------------

/// The content with a door within reach, locked with `dc`.
fn locked_door_world(dc: u8) -> World {
    let mut m = content();
    m.set("syn_d.utd", "Locked", Value::Byte(1));
    m.set("syn_d.utd", "Lockable", Value::Byte(1));
    m.set("syn_d.utd", "OpenLockDC", Value::Byte(dc));
    interact_common::move_object(&mut m, "Door List", 0, 1.0, -1.0);
    let mut w = combat_common::load(&m, 1);
    w.test_edit_sheet(player(), |s| {
        if s.progression.skills.len() < 8 {
            s.progression.skills.resize(8, 0);
        }
        s.progression.skills[1] = 2;
    });
    w
}

fn try_security_on_door(w: &mut World) {
    let (o, events) = run(
        w,
        CoreCommand::UseSkill {
            actor: player(),
            skill: 1,
            target: interact_common::door(),
            item: None,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
    );
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    let _ = (events, combat_common::idle(w, 240));
}

#[test]
fn a_worn_security_bonus_item_counts_in_the_lock_check() {
    // The skill value the check reads, with nothing worn.
    let probe = locked_door_world(0);
    let base = probe.security_value(player()).expect("a derived view");
    // The fixed outside-combat 20 plus the skill value falls one short of
    // the DC: the bare attempt fails.
    let dc = u8::try_from(20 + base + 1).expect("a small DC");
    let mut bare = locked_door_world(dc);
    try_security_on_door(&mut bare);
    assert!(bare.is_locked(interact_common::door()), "short by one");
    // A worn belt with +1 Security (a skill bonus item property) tips it.
    let mut worn = locked_door_world(dc);
    let belt = give(
        &mut worn,
        player(),
        BELT,
        vec![prop(P_SKILL, 1, T_BONUS, 1)],
    );
    equip(&mut worn, belt, slots::BELT);
    assert_eq!(worn.security_value(player()), Some(base + 1));
    let draws = worn.combat_draws();
    try_security_on_door(&mut worn);
    assert!(!worn.is_locked(interact_common::door()), "the bonus counts");
    assert_eq!(
        worn.combat_draws(),
        draws,
        "fixed 20 outside combat: no die"
    );
    // A Security penalty item counts the same way, against it.
    let mut cursed = locked_door_world(dc - 1);
    let cuff = give(&mut cursed, player(), BELT, vec![prop(21, 1, T_BONUS, 1)]);
    equip(&mut cursed, cuff, slots::BELT);
    assert_eq!(cursed.security_value(player()), Some(base - 1));
    try_security_on_door(&mut cursed);
    assert!(
        cursed.is_locked(interact_common::door()),
        "the penalty counts"
    );
}

/// The `ItemOptions` comparison of `item` in the main hand.
fn main_hand_comparison(w: &World, item: ItemId) -> i32 {
    w.item_options_view(player(), item)
        .expect("options")
        .equipment
        .iter()
        .find(|o| o.slot == slots::RIGHT_WEAPON)
        .and_then(|o| o.comparison)
        .expect("comparison")
}

#[test]
fn the_main_hand_comparison_rates_an_enhanced_blade_above_a_plain_one() {
    // The comparison reads what a round would roll: the enhancement's attack
    // (worn as an effect on the wearer) and its damage (read at the hit).
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let plain = give(&mut w, player(), BLADE, Vec::new());
    let sharp = give(
        &mut w,
        player(),
        BLADE,
        vec![prop(P_ENHANCE, 0, T_MELEE, 2)],
    );
    equip(&mut w, plain, slots::RIGHT_WEAPON);
    assert!(main_hand_comparison(&w, sharp) > 0);
    // Held, the enhanced blade's attack is on the wearer; the plain one in the
    // pack does not keep it.
    equip(&mut w, sharp, slots::RIGHT_WEAPON);
    assert!(main_hand_comparison(&w, plain) < 0);
}

/// A weapon is judged with the off hand it would have, not
/// the one of the weapon in hand, so of two weapons one is the better whichever
/// is held. A double weapon fought with the other's two-weapon penalty before,
/// and both rated above the other.
#[test]
fn of_two_weapons_one_is_the_better_whichever_is_held() {
    let mut w = world();
    w.test_edit_sheet(player(), |s| s.progression.feats.push(BLADE_FEAT));
    let blade = give(&mut w, player(), BLADE, Vec::new());
    let great = give(&mut w, player(), GREAT, Vec::new());
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    let great_over_blade = main_hand_comparison(&w, great);
    equip(&mut w, great, slots::RIGHT_WEAPON);
    let blade_over_great = main_hand_comparison(&w, blade);
    assert_ne!(great_over_blade, 0);
    assert_eq!(great_over_blade, -blade_over_great);
    // A blade in each hand: the double weapon would empty the left one, whose
    // attack bonus goes with it.
    equip(&mut w, blade, slots::RIGHT_WEAPON);
    let left = give(&mut w, player(), BLADE, vec![prop(P_ATTACK, 0, T_MELEE, 2)]);
    equip(&mut w, left, slots::LEFT_WEAPON);
    let beside_left = main_hand_comparison(&w, great);
    assert!(
        beside_left < great_over_blade,
        "{beside_left} {great_over_blade}"
    );
}

/// Dueling counts for the weapon it would be fought with. The
/// weapon in hand decided it for both before, so beside a double weapon the
/// one-handed blade was judged without it, and the double weapon with it.
#[test]
fn dueling_is_judged_with_the_weapon_compared() {
    let gap = |feats: &[i32], blade_held: bool| {
        let mut w = world();
        w.test_edit_sheet(player(), |s| {
            s.progression.feats.push(BLADE_FEAT);
            s.progression.feats.extend_from_slice(feats);
        });
        let blade = give(&mut w, player(), BLADE, Vec::new());
        let great = give(&mut w, player(), GREAT, Vec::new());
        if blade_held {
            equip(&mut w, blade, slots::RIGHT_WEAPON);
            assert_eq!(
                w.dueling_rank(player()),
                i32::try_from(feats.len()).unwrap()
            );
            -main_hand_comparison(&w, great)
        } else {
            equip(&mut w, great, slots::RIGHT_WEAPON);
            assert_eq!(w.dueling_rank(player()), 0);
            main_hand_comparison(&w, blade)
        }
    };
    let dueller = [113, 114, 115];
    assert_eq!(gap(&dueller, true), gap(&dueller, false));
    assert!(
        gap(&dueller, true) > gap(&[], true),
        "the feat favours the blade"
    );
}

/// The `ItemOptions` comparison of `item` on the body.
fn body_comparison(w: &World, item: ItemId) -> i32 {
    w.item_options_view(player(), item)
        .expect("options")
        .equipment
        .iter()
        .find(|o| o.slot == slots::BODY)
        .and_then(|o| o.comparison)
        .expect("comparison")
}

/// ADR-0035: an armour's comparison is the difference in total defence, its
/// own defence properties included, for the one worn as for the candidate.
#[test]
fn the_armour_comparison_counts_the_items_own_defence_bonus() {
    let mut w = world();
    let plain = give(&mut w, player(), PLATE, vec![]);
    let fine = give(&mut w, player(), PLATE, vec![prop(P_AC, 0, T_MELEE, 2)]);
    equip(&mut w, plain, slots::BODY);
    let before = derived(&w).values.defence.total();
    assert_eq!(body_comparison(&w, fine), 2);
    equip(&mut w, fine, slots::BODY);
    assert_eq!(derived(&w).values.defence.total() - before, 2);
    assert_eq!(body_comparison(&w, plain), -2);
}

// ---- the whole damage on the item card ----------------------------

/// The player with Strength 18 and the blade's feats (2 is its specialisation).
fn strong_world() -> World {
    let mut w = world();
    w.test_edit_sheet(player(), |s| {
        s.progression.feats.extend([BLADE_FEAT, 2]);
        s.abilities.strength = 18;
    });
    w
}

/// The card's total equals the preview a fight gives, before the weapon is
/// worn and after.
fn assert_total_is_the_fights(w: &mut World, item: ItemId, slot: u8) {
    let before = w.weapon_total(player(), item, slot).expect("a weapon");
    equip(w, item, slot);
    let worn = w.weapon_total(player(), item, slot).expect("a weapon");
    assert_eq!(before, worn, "worn or not, the same total");
    let fight = w.attack_preview(player(), creature(), None).unwrap();
    assert_eq!(worn.damage, (fight.damage.min, fight.damage.max));
    assert_eq!(
        worn.critical,
        (fight.critical_damage.min, fight.critical_damage.max)
    );
}

/// KotOR II: each class of the Guardian's
/// family brings the dark mastery's die; KotOR I has one.
#[test]
fn each_guardian_class_adds_its_die_in_kotor_two() {
    let dice = |game, classes: &[i32]| {
        let mut w = strong_world();
        w.set_game_for_test(game);
        let blade = give(&mut w, player(), BLADE, vec![]);
        w.test_edit_sheet(player(), |s| {
            s.good_evil = 0;
            s.classes = classes
                .iter()
                .map(|c| cotoroid_core::ClassEntry {
                    class: *c,
                    level: 1,
                })
                .collect();
        });
        w.weapon_total(player(), blade, slots::RIGHT_WEAPON)
            .expect("a weapon")
            .wielder_dice
    };
    use cotoroid_resources::GameId::{K1, K2};
    assert_eq!(dice(K2, &[3, 11]), [(1, 8), (1, 8)]);
    assert_eq!(dice(K2, &[3]), [(1, 8)]);
    assert_eq!(dice(K2, &[5, 11]), [(1, 8)]);
    assert!(dice(K2, &[4, 15]).is_empty());
    assert_eq!(dice(K1, &[3, 11]), [(1, 8)]);
}

#[test]
fn a_weapons_total_counts_the_wielder_and_its_dice_as_the_fight_does() {
    let mut w = strong_world();
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![
            prop(P_DAMAGE, 2, T_DAMAGE, DMG_2D6),
            prop(P_ENHANCE, 0, T_MELEE, 2),
        ],
    );
    // 1d8 + 2d6 + 2, Strength 4, specialisation 2.
    let t = w
        .weapon_total(player(), blade, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(t.damage, (11, 28));
    assert_eq!(t.wielder.iter().map(|m| m.value).sum::<i32>(), 6);
    assert_total_is_the_fights(&mut w, blade, slots::RIGHT_WEAPON);
}

/// (ADR-0022 amendment 39) KotOR II: a two-handed or double weapon takes one
/// and a half times the Strength bonus, its other end and a left-hand weapon
/// half, on the card as in the fight; KotOR I takes it whole everywhere.
#[test]
fn in_kotor_two_the_strength_in_a_weapons_total_follows_its_grip() {
    use cotoroid_resources::GameId::{K1, K2};
    let strength = |w: &World, item, slot| {
        let t = w.weapon_total(player(), item, slot).expect("a weapon");
        t.wielder
            .iter()
            .find(|m| m.source == cotoroid_protocol::ModifierSource::Strength)
            .map(|m| m.value)
    };
    for (game, great_value, off_value) in [(K2, 7, 2), (K1, 5, 5)] {
        let mut w = strong_world();
        w.set_game_for_test(game);
        w.test_edit_sheet(player(), |s| s.abilities.strength = 20);
        let blade = give(&mut w, player(), BLADE, Vec::new());
        let great = give(&mut w, player(), GREAT, Vec::new());
        assert_eq!(strength(&w, blade, slots::RIGHT_WEAPON), Some(5));
        assert_eq!(strength(&w, blade, slots::LEFT_WEAPON), Some(off_value));
        assert_eq!(strength(&w, great, slots::RIGHT_WEAPON), Some(great_value));
        assert_total_is_the_fights(&mut w, great, slots::RIGHT_WEAPON);
        assert_total_is_the_fights(&mut w, blade, slots::RIGHT_WEAPON);
    }
}

#[test]
fn a_weapon_not_worn_is_judged_without_the_effects_of_the_one_it_replaces() {
    let mut w = strong_world();
    let strong = give(
        &mut w,
        player(),
        BLADE,
        vec![prop(P_ABILITY, 0, T_BONUS, 2)],
    );
    let plain = give(&mut w, player(), BLADE, Vec::new());
    equip(&mut w, strong, slots::RIGHT_WEAPON);
    // The held blade's Strength goes with it.
    let t = w
        .weapon_total(player(), plain, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(t.damage, (1 + 4 + 2, 8 + 4 + 2));
    assert_total_is_the_fights(&mut w, plain, slots::RIGHT_WEAPON);
    // And back: its own Strength counts before it is in the hand.
    assert_total_is_the_fights(&mut w, strong, slots::RIGHT_WEAPON);
}

#[test]
fn a_bonus_against_one_race_is_not_in_the_total_and_armour_has_none() {
    let mut w = strong_world();
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![prop(P_DAMAGE_RACIAL, RACE_DROID, T_DAMAGE, DMG_2D6)],
    );
    let t = w
        .weapon_total(player(), blade, slots::RIGHT_WEAPON)
        .unwrap();
    assert_eq!(t.damage, (7, 14));
    let belt = give(&mut w, player(), BELT, Vec::new());
    assert_eq!(w.weapon_total(player(), belt, slots::BELT), None);
}

#[test]
fn the_card_reads_a_damage_rows_dice_not_its_number() {
    let mut w = world();
    let blade = give(
        &mut w,
        player(),
        BLADE,
        vec![
            prop(P_DAMAGE, 2, T_DAMAGE, DMG_2D6),
            prop(P_DAMAGE, 2, T_DAMAGE, DMG_FLAT_3),
        ],
    );
    let card = w.item_card(blade).unwrap();
    assert_eq!((card.damage_bonus, card.damage_dice), (3, vec![(2, 6)]));
}

#[test]
fn the_kind_of_each_property_is_known_to_a_screen() {
    use cotoroid_core::items::card::PropertyKind;
    let w = world();
    // By their rows in `itempropdef.2da`, as both games have them.
    for (row, kind) in [
        (0, PropertyKind::AbilityBonus),
        (19, PropertyKind::AbilityPenalty),
        (17, PropertyKind::DamageResistance),
        (13, PropertyKind::DamageAgainstRace),
        (45, PropertyKind::NeedsRace),
        (57, PropertyKind::NeedsFeat),
        (69, PropertyKind::NeedsAbility),
        (52, PropertyKind::Other),
    ] {
        assert_eq!(w.property_kind(row), kind, "{row}");
    }
}

// ---- worn-item effects outlast clears and death (ADR-0026 amendment 38) ----------

/// A worn belt of poison immunity and an effect a script gave, on the
/// player.
fn worn_and_scripted(w: &mut World) -> (ItemId, u64) {
    let belt = give(w, player(), BELT, vec![prop(P_IMMUNITY, IMM_POISON, 0, 0)]);
    equip(w, belt, slots::BELT);
    let scripted = w
        .test_apply_effect(
            player(),
            EffectKind::AttackIncrease {
                amount: 1,
                modifier_type: 1,
            },
            permanent(),
            0,
            None,
        )
        .expect("kept");
    (belt, scripted)
}

#[test]
fn clear_all_effects_leaves_what_worn_items_give_amendment_38() {
    let mut w = world();
    let (belt, scripted) = worn_and_scripted(&mut w);
    assert_eq!(w.test_clear_all_effects(player()), 1, "the script's effect");
    assert!(w.effects_of(player()).iter().all(|e| e.id != scripted));
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::Immunity { immunity: 2 }]
    );
    assert!(w.is_immune_to(player(), 2), "the belt still protects");
    assert_eq!(w.effect_stats().removed.get("refused:worn_item"), Some(&1));
    let poison = EffectKind::Poison { poison_type: 3 };
    assert!(
        w.test_apply_effect(player(), poison, permanent(), 0, None)
            .is_none()
    );
    // Taking the belt off still removes it.
    unequip(&mut w, belt);
    assert!(!w.is_immune_to(player(), 2));
}

/// A script's loop over the effects never sees what a
/// worn item gives, wherever it stands in the list.
#[test]
fn the_effect_loop_passes_over_what_worn_items_give_amendment_44() {
    let mut w = world();
    let (belt, scripted) = worn_and_scripted(&mut w);
    assert_eq!(w.effects_of(player()).len(), 2);
    assert_eq!(w.test_enumerate_effects(player()), vec![scripted]);
    unequip(&mut w, belt);
    equip(&mut w, belt, slots::BELT);
    assert_eq!(w.test_enumerate_effects(player()), vec![scripted], "last");
    w.test_remove_effect_by_script(player(), scripted);
    assert!(w.test_enumerate_effects(player()).is_empty());
}

#[test]
fn remove_effect_leaves_what_worn_items_give_amendment_38() {
    let mut w = world();
    let (_, scripted) = worn_and_scripted(&mut w);
    let ids: Vec<u64> = w.effects_of(player()).iter().map(|e| e.id).collect();
    for id in ids {
        w.test_remove_effect_by_script(player(), id);
    }
    assert!(w.effects_of(player()).iter().all(|e| e.id != scripted));
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::Immunity { immunity: 2 }]
    );
}

#[test]
fn death_leaves_what_worn_items_give_amendment_38() {
    let mut w = world();
    let (_, scripted) = worn_and_scripted(&mut w);
    w.test_apply_effect(
        player(),
        EffectKind::Death,
        cotoroid_protocol::EffectDuration::Instant,
        0,
        None,
    );
    assert!(w.effects_of(player()).iter().all(|e| e.id != scripted));
    assert_eq!(
        kinds(&w, player()),
        vec![EffectKind::Immunity { immunity: 2 }]
    );
    assert!(w.is_immune_to(player(), 2));
}

// ---- KotOR II's own limits (ADR-0030 amendment 21) -----------------------------------

const P_LIMIT_GENDER: i32 = 60;
const P_LIMIT_MEMBER: i32 = 62;
const P_ARMOUR_DEX: i32 = 68;
const P_LIMIT_ABILITY: i32 = 69;
const CONSTITUTION: i32 = 2;

fn k2_world() -> World {
    let mut m = content();
    m.file(
        "iprp_pc.2da",
        table(
            &["label", "expectedtag"],
            &[&["Player", "****"], &["Mate", "SYN_MATE"]],
        ),
    );
    combat_common::load(&m, 1)
}

/// An implant asks for a score: too low refuses it, the score itself is
/// enough, and a bonus in force counts.
#[test]
fn an_ability_limit_asks_for_the_base_score() {
    let mut w = k2_world();
    let least = |n| vec![prop(P_LIMIT_ABILITY, CONSTITUTION, T_BONUS, n)];
    let implant = give(&mut w, player(), BELT, least(5));
    w.test_edit_sheet(player(), |s| s.abilities.constitution = 4);
    assert_eq!(
        refusal(&mut w, implant, slots::BELT),
        EquipRefusal::AbilityLimit
    );
    w.test_apply_effect(
        player(),
        EffectKind::AbilityIncrease {
            ability: CONSTITUTION,
            amount: 1,
        },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(
        refusal(&mut w, implant, slots::BELT),
        EquipRefusal::AbilityLimit,
        "a bonus in force does not count"
    );
    w.test_edit_sheet(player(), |s| s.abilities.constitution = 5);
    equip(&mut w, implant, slots::BELT);
    // It stays on when the score falls.
    w.test_edit_sheet(player(), |s| s.abilities.constitution = 4);
    w.step(&[]);
    assert_eq!(w.items().equipped(player(), slots::BELT), Some(implant));
}

/// An item for named members: one listed is enough, the player's own
/// character is the row without a tag.
#[test]
fn a_member_limit_names_who_may_wear_it() {
    let mut w = k2_world();
    let mate = give(&mut w, player(), BELT, vec![prop(P_LIMIT_MEMBER, 1, 0, 0)]);
    assert_eq!(refusal(&mut w, mate, slots::BELT), EquipRefusal::WrongBody);
    let both = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_MEMBER, 1, 0, 0), prop(P_LIMIT_MEMBER, 0, 0, 0)],
    );
    equip(&mut w, both, slots::BELT);
}

#[test]
fn a_gender_limit_refuses_the_other() {
    let mut w = k2_world();
    let gender = w.sheet(player()).unwrap().gender;
    let other = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_GENDER, gender + 1, 0, 0)],
    );
    assert_eq!(refusal(&mut w, other, slots::BELT), EquipRefusal::WrongBody);
    let own = give(
        &mut w,
        player(),
        BELT,
        vec![prop(P_LIMIT_GENDER, gender, 0, 0)],
    );
    equip(&mut w, own, slots::BELT);
}

/// The plate lets 2 points of Dexterity through; its property adds 1.
#[test]
fn an_armours_property_raises_its_dexterity_cap() {
    let mut w = k2_world();
    w.test_edit_sheet(player(), |s| s.abilities.dexterity = 18);
    for (props, dexterity) in [(vec![], 2), (vec![prop(P_ARMOUR_DEX, 0, T_BONUS, 1)], 3)] {
        let plate = give(&mut w, player(), PLATE, props);
        equip(&mut w, plate, slots::BODY);
        assert_eq!(derived(&w).values.defence.dexterity, dexterity);
        assert_eq!(w.item_card(plate).unwrap().dex_cap, Some(dexterity));
    }
}

#[test]
fn in_kotor_two_superior_focus_adds_its_rank_with_a_lightsaber_only() {
    use cotoroid_resources::GameId::{K1, K2};
    /// The row of the synthetic lightsaber.
    const SABER: i32 = 11;
    for (feats, gain) in [
        (&[36][..], 1),
        (&[36, 156][..], 2),
        (&[36, 156, 157][..], 3),
        (&[36, 156, 157, 158][..], 4),
    ] {
        let mut w = world();
        w.grant_test_feats(player(), feats);
        w.set_game_for_test(K2);
        assert_eq!(w.weapon_feat_bonuses(player(), SABER).0, gain);
        assert_eq!(w.weapon_feat_bonuses(player(), 0).0, 0, "another weapon");
        w.set_game_for_test(K1);
        assert_eq!(w.weapon_feat_bonuses(player(), SABER).0, 1);
    }
}
