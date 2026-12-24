// SPDX-License-Identifier: GPL-3.0-or-later

//! Item talents and the sources of power talents (ADR-0022 amendment 21): the
//! power an item carries is a talent of the creature that holds it, beside
//! its special abilities and its class powers. Synthetic content only: the
//! `use_common` module with its own `spells.2da` (below), which adds the
//! `exclusion` column, a stim, a shield band and an item copy of the Force
//! power.

use crate::combat_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::{ItemProp, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{CoreEvent, EntityId, ItemId};

use combat_common::{creature, player};
use scripts_common::{E, St, TestModule, act, call, d, tag};
use use_common::{
    ACTIVATE, GRENADE, MEDPAC, ZAP, hp, item_used, load, module, module_local, module_slot, pc, run,
};

/// Row 3: a stim (category 0x1808, `exclusion` 2), an item power.
const STIM: i32 = 3;
/// Row 4: a shield band's power (category 0x1808, `exclusion` 0).
const BAND: i32 = 4;
/// Row 5: an item power in the Force power's category (0x1101).
const ITEM_ZAP: i32 = 5;
/// Row 6: a droid repair kit's power (category 0x1404, the healing family).
const KIT: i32 = 6;
/// Row 7: a hostile item power with no range (not thrown).
const HEX: i32 = 7;

/// Base item 3 of the synthetic `baseitems.2da` has no equipment slots (a
/// consumable); base item 2 is worn on the body (slot 1).
const CONSUMABLE: i32 = 3;
const WEARABLE: i32 = 2;
const BODY_SLOT: u8 = 1;

/// A Jedi class row (`CLASS_TYPE_JEDIGUARDIAN`'s default, 3) and a class
/// that is not one (row 0).
const JEDI: i32 = 3;
const OTHER: i32 = 0;
/// A class with a Force die (row 1 of the synthetic table, not a Jedi class
/// for the item rules), so the creature keeps its Force points.
const FORCE_USER: i32 = 1;

fn spells_2da() -> Vec<u8> {
    let row = |label: &'static str,
               points: &'static str,
               category: &'static str,
               range: &'static str,
               impact: &'static str,
               hostile: &'static str,
               exclusion: &'static str| {
        [
            label, "50", points, "****", "4", "ip0", category, "3", range, impact, "170", "1330",
            "0", "hand", hostile, exclusion,
        ]
    };
    let rows = [
        row("Zap", "5", "0x1101", "M", "syn_zap", "1", "0x00"),
        row("ItemMed", "0", "0x1408", "T", "syn_heal", "0", "0x02"),
        row("ItemNade", "0", "****", "L", "syn_nade", "1", "0x02"),
        row("ItemStim", "0", "0x1808", "T", "syn_heal", "0", "0x02"),
        row("ItemBand", "0", "0x1808", "T", "syn_heal", "0", "0x00"),
        row("ItemZap", "0", "0x1101", "M", "syn_zap", "1", "0x02"),
        row("ItemKit", "0", "0x1404", "T", "syn_heal", "0", "0x01"),
        row("ItemHex", "0", "0x1101", "****", "syn_zap", "1", "0x00"),
    ];
    let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
    cotoroid_rules::testing::table(
        &[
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
            "conjanim",
            "hostilesetting",
            "exclusion",
        ],
        &refs,
    )
    .to_binary()
    .expect("2da")
}

fn spell_entry(spell: i32) -> Struct {
    let mut e = Struct::new(0);
    e.push(
        "Spell",
        Value::Word(u16::try_from(spell).expect("small row")),
    );
    e
}

/// The module with the creature's classes (one level each; the first
/// knows `powers` and has 20 Force points) and special abilities.
fn module_for(classes: &[i32], powers: &[i32], specials: &[i32]) -> TestModule {
    let mut m = module();
    m.file("spells.2da", spells_2da());
    if !classes.is_empty() {
        let list = classes
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut s = Struct::new(2);
                s.push("Class", Value::Int(*c));
                s.push("ClassLevel", Value::Short(1));
                if i == 0 {
                    s.push(
                        "KnownList0",
                        Value::List(powers.iter().map(|p| spell_entry(*p)).collect()),
                    );
                }
                s
            })
            .collect();
        m.set("syn_c.utc", "ClassList", Value::List(list));
    }
    m.set(
        "syn_c.utc",
        "SpecAbilityList",
        Value::List(specials.iter().map(|p| spell_entry(*p)).collect()),
    );
    m.set("syn_c.utc", "ForcePoints", Value::Short(20));
    m.set("syn_c.utc", "CurrentForce", Value::Short(20));
    m
}

/// The module and a script that, one second in, has the creature run
/// `body`.
fn with_script(mut m: TestModule, body: Vec<St>) -> TestModule {
    let script: Vec<St> = vec![d(
        "DelayCommand",
        vec![
            E::F(1.0),
            act(vec![d("AssignCommand", vec![syn_creature(), act(body)])]),
        ],
    )];
    m.script("syn_it_load", script);
    m.on_module_load("syn_it_load");
    m
}

fn syn_creature() -> E {
    tag("SYN_CREATURE")
}

/// An item of base item `base` and `stack` units whose activation power
/// is `spell`, at `location`.
fn item_at(world: &mut World, location: ItemLocation, base: i32, spell: i32, stack: u32) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_USABLE".into(),
            base_item: base,
            stack_size: stack,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: false,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: spell,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location,
        })
        .expect("the creature holds items")
}

/// A consumable in `owner`'s pack.
fn carry(world: &mut World, owner: EntityId, spell: i32, stack: u32) -> ItemId {
    item_at(
        world,
        ItemLocation::Inventory(owner),
        CONSUMABLE,
        spell,
        stack,
    )
}

/// A wearable band worn by `owner`.
fn wear_band(world: &mut World, owner: EntityId) -> ItemId {
    item_at(
        world,
        ItemLocation::Equipped {
            owner,
            slot: BODY_SLOT,
        },
        WEARABLE,
        BAND,
        1,
    )
}

fn best(category: i32) -> E {
    call(
        "GetCreatureTalentBest",
        vec![
            E::I(category),
            E::I(20),
            E::SelfObj,
            E::I(0),
            E::I(-1),
            E::I(-1),
        ],
    )
}

fn random(category: i32) -> E {
    call(
        "GetCreatureTalentRandom",
        vec![E::I(category), E::SelfObj, E::I(0)],
    )
}

fn id_of(t: E) -> E {
    call("GetIdFromTalent", vec![t])
}

fn valid(t: E) -> E {
    call("GetIsTalentValid", vec![t])
}

fn has(spell: i32) -> E {
    call(
        "GetCreatureHasTalent",
        vec![call("TalentSpell", vec![E::I(spell)]), E::SelfObj],
    )
}

fn use_on_pc(t: E) -> St {
    d("ActionUseTalentOnObject", vec![t, pc()])
}

/// The numbers in module slots `0..n`.
fn slots(world: &World, n: u8) -> Vec<i8> {
    (0..n).map(|i| module_slot(world, i)).collect()
}

// ---- items as talents --------------------------------------------

#[test]
fn a_creature_finds_the_grenade_in_its_pack_by_a_blank_request_and_throws_it() {
    let m = with_script(
        module_for(&[], &[], &[]),
        vec![
            module_local(4, valid(best(0x0000))),
            module_local(5, id_of(best(0x0000))),
            // The grenade's category is blank: 0xF8FF never names it.
            module_local(6, valid(best(0xF8FF))),
            use_on_pc(best(0x0000)),
        ],
    );
    let mut world = load(&m);
    let nade = carry(&mut world, creature(), GRENADE, 2);
    let before = hp(&world, player());
    let events = run(&mut world, 400);
    assert_eq!(
        module_slot(&world, 4),
        1,
        "the search finds the item talent"
    );
    assert_eq!(i32::from(module_slot(&world, 5)), GRENADE);
    assert_eq!(module_slot(&world, 6), 0);
    let used = item_used(&events);
    assert_eq!(used.len(), 1, "the talent is the item's use: {used:?}");
    let (_, spell, _, stack_left, consumed) = used[0];
    assert_eq!((spell, stack_left, consumed), (GRENADE, 1, false));
    assert_eq!(world.item(nade).map(|i| i.stack_size), Some(1));
    assert_eq!(
        hp(&world, player()),
        before - 4,
        "the power's impact script ran"
    );
    assert_eq!(world.ai_stats().talent_uses.get("item:use"), Some(&1));
}

#[test]
fn without_the_item_there_is_no_item_talent() {
    let m = with_script(
        module_for(&[], &[], &[]),
        vec![
            module_local(4, valid(best(0x0000))),
            use_on_pc(best(0x0000)),
        ],
    );
    let mut world = load(&m);
    let before = hp(&world, player());
    let events = run(&mut world, 400);
    assert_eq!(module_slot(&world, 4), 0, "nothing is found");
    assert!(item_used(&events).is_empty());
    assert_eq!(hp(&world, player()), before);
    assert_eq!(world.ai_stats().talent_uses.get("item:use"), None);
}

#[test]
fn a_carried_wearable_is_no_talent_and_a_worn_one_is() {
    let m = module_for(&[OTHER], &[], &[]);
    let mut world = load(&m);
    let carried = item_at(
        &mut world,
        ItemLocation::Inventory(creature()),
        WEARABLE,
        BAND,
        1,
    );
    assert!(world.item_talents(creature()).is_empty());
    assert!(!world.owns_item_talent(creature(), BAND));
    assert_eq!(
        world.item_for_talent(creature(), BAND),
        None,
        "a use does not find it either"
    );
    let worn = wear_band(&mut world, creature());
    let talents = world.item_talents(creature());
    assert_eq!(talents.len(), 1);
    assert_eq!(
        (talents[0].spell, talents[0].item, talents[0].worn),
        (BAND, worn, true)
    );
    assert!(world.owns_item_talent(creature(), BAND));
    assert_eq!(world.item_for_talent(creature(), BAND), Some(worn));
    assert_ne!(carried, worn);
}

#[test]
fn a_use_by_row_spends_the_most_recently_added_stack() {
    let m = with_script(
        module_for(&[], &[], &[]),
        vec![use_on_pc(call("TalentSpell", vec![E::I(GRENADE)]))],
    );
    let mut world = load(&m);
    let older = carry(&mut world, creature(), GRENADE, 2);
    let newer = carry(&mut world, creature(), GRENADE, 2);
    let events = run(&mut world, 400);
    assert_eq!(item_used(&events).len(), 1);
    assert_eq!(world.item(older).map(|i| i.stack_size), Some(2));
    assert_eq!(world.item(newer).map(|i| i.stack_size), Some(1));
}

#[test]
fn a_party_member_reads_the_shared_pack() {
    let m = module_for(&[], &[], &[]);
    let mut world = load(&m);
    world
        .party_add_member(2, creature())
        .expect("the creature joins");
    let pack_med = carry(&mut world, player(), MEDPAC, 2);
    let own_nade = carry(&mut world, creature(), GRENADE, 1);
    let rows: Vec<(i32, ItemId)> = world
        .item_talents(creature())
        .iter()
        .map(|t| (t.spell, t.item))
        .collect();
    assert_eq!(rows, vec![(GRENADE, own_nade), (MEDPAC, pack_med)]);
    assert_eq!(world.item_for_talent(player(), GRENADE), Some(own_nade));
}

// ---- Jedi classes -------------------------------------------------------

#[test]
fn a_jedi_only_creature_owns_no_item_talent_but_draws_and_uses_carried_ones() {
    let m = with_script(
        module_for(&[JEDI], &[], &[]),
        vec![
            // The worn band is never offered; the carried stim is, although
            // its exclusion cell is 2.
            module_local(4, id_of(best(0xF8FF))),
            module_local(5, has(GRENADE)),
            module_local(6, has(BAND)),
            module_local(7, has(STIM)),
            use_on_pc(call("TalentSpell", vec![E::I(GRENADE)])),
        ],
    );
    let mut world = load(&m);
    assert!(!world.has_non_jedi_class(creature()));
    wear_band(&mut world, creature());
    carry(&mut world, creature(), STIM, 1);
    let nade = carry(&mut world, creature(), GRENADE, 1);
    let before = hp(&world, player());
    let events = run(&mut world, 400);
    assert_eq!(i32::from(module_slot(&world, 4)), STIM);
    assert_eq!(
        [
            module_slot(&world, 5),
            module_slot(&world, 6),
            module_slot(&world, 7)
        ],
        [0, 0, 0],
        "the ownership query says no for every item"
    );
    // The use by row has no ownership test.
    assert_eq!(item_used(&events).len(), 1);
    assert!(world.item(nade).is_none());
    assert_eq!(hp(&world, player()), before - 4);
}

#[test]
fn one_class_that_is_not_jedi_is_enough() {
    let m = module_for(&[JEDI, OTHER], &[], &[]);
    let mut world = load(&m);
    wear_band(&mut world, creature());
    assert!(world.has_non_jedi_class(creature()));
    assert!(world.owns_item_talent(creature(), BAND));
}

// ---- sources in order and the exclusion cell ---------------------------

#[test]
fn a_class_power_of_the_category_supplies_the_pool_before_items() {
    let mut body = Vec::new();
    for i in 0..4 {
        body.push(module_local(i, id_of(random(0x1101))));
    }
    body.push(module_local(4, id_of(best(0x1408))));
    let m = with_script(module_for(&[FORCE_USER], &[ZAP], &[]), body);
    let mut world = load(&m);
    carry(&mut world, creature(), ITEM_ZAP, 1);
    carry(&mut world, creature(), MEDPAC, 1);
    run(&mut world, 200);
    assert_eq!(
        slots(&world, 4),
        vec![0, 0, 0, 0],
        "the class power, never the item"
    );
    assert_eq!(
        i32::from(module_slot(&world, 4)),
        MEDPAC,
        "the item, for a request the power does not match"
    );
}

#[test]
fn a_class_power_is_owned_only_while_it_can_be_paid_for() {
    let mut m = module_for(&[OTHER], &[ZAP], &[]);
    m.set("syn_c.utc", "CurrentForce", Value::Short(2));
    let m = with_script(m, vec![module_local(4, has(ZAP))]);
    let mut world = load(&m);
    run(&mut world, 200);
    assert_eq!(module_slot(&world, 4), 0);
}

#[test]
fn special_abilities_come_first_without_the_excluded_and_need_a_class_that_is_not_jedi() {
    let body = || {
        let mut body: Vec<St> = (0..4)
            .map(|i| module_local(i, id_of(random(0xF8FF))))
            .collect();
        body.push(module_local(4, has(STIM)));
        body.push(module_local(5, has(BAND)));
        body.push(module_local(6, valid(random(0xF8FF))));
        body
    };
    let m = with_script(module_for(&[OTHER], &[], &[BAND, STIM]), body());
    let mut world = load(&m);
    assert_eq!(world.special_abilities(creature()), vec![BAND, STIM]);
    carry(&mut world, creature(), STIM, 1);
    run(&mut world, 200);
    let band = i8::try_from(BAND).expect("small");
    assert_eq!(
        slots(&world, 4),
        vec![band; 4],
        "the stim's exclusion keeps it out, and the sources do not merge"
    );
    assert_eq!(
        [module_slot(&world, 4), module_slot(&world, 5)],
        [1, 1],
        "both are owned"
    );

    let m = with_script(module_for(&[JEDI], &[], &[BAND, STIM]), body());
    let mut world = load(&m);
    run(&mut world, 200);
    assert_eq!(
        [
            module_slot(&world, 4),
            module_slot(&world, 5),
            module_slot(&world, 6)
        ],
        [0, 0, 0],
        "a Jedi-only creature owns and draws neither"
    );
}

#[test]
fn a_special_ability_is_cast_at_no_cost() {
    // The Force power as a special ability (exclusion 0), not known as a
    // class power, with no Force points left.
    let mut m = module_for(&[OTHER], &[], &[ZAP]);
    m.set("syn_c.utc", "CurrentForce", Value::Short(0));
    let m = with_script(m, vec![use_on_pc(random(0x1101))]);
    let mut world = load(&m);
    let before = hp(&world, player());
    let events = run(&mut world, 400);
    assert!(item_used(&events).is_empty(), "no item");
    assert_eq!(hp(&world, player()), before - 3);
    assert_eq!(world.ai_stats().talent_uses.get("spell:cast"), Some(&1));
    assert_eq!(world.power_stats().points_spent, 0);
}

#[test]
fn an_item_activation_stamps_the_row_its_property_names() {
    let target = || call("GetSpellTargetObject", vec![]);
    let mut m = module_for(&[], &[], &[]);
    m.script(
        "syn_nade",
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectAttackDecrease", vec![E::I(1), E::I(0)]),
                    target(),
                    E::F(60.0),
                ],
            ),
            module_local(4, call("GetHasSpellEffect", vec![E::I(GRENADE), target()])),
            module_local(5, call("GetSpellId", vec![])),
        ],
    );
    let m = with_script(m, vec![use_on_pc(call("TalentSpell", vec![E::I(GRENADE)]))]);
    let mut world = load(&m);
    carry(&mut world, creature(), GRENADE, 1);
    let events = run(&mut world, 400);
    assert_eq!(item_used(&events).len(), 1);
    assert_eq!(module_slot(&world, 4), 1, "the effect stores the row");
    assert_eq!(i32::from(module_slot(&world, 5)), GRENADE);
}

// ---- the property gate and one talent per property ---------------------

/// A property that casts `spell`, needing upgrade row `gate` when given.
fn activation(spell: i32, gate: Option<i32>) -> ItemProp {
    ItemProp {
        name: ACTIVATE,
        subtype: spell,
        uses_per_day: None,
        upgrade: gate,
        ..Default::default()
    }
}

/// A consumable in `owner`'s pack with `props` and the upgrade rows
/// `installed`.
fn carry_props(
    world: &mut World,
    owner: EntityId,
    props: Vec<ItemProp>,
    installed: &[u16],
) -> ItemId {
    let plain = Item {
        template: None,
        tag: "SYN_USABLE".into(),
        base_item: CONSUMABLE,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: false,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(owner),
    };
    let upgrades = installed
        .iter()
        .map(|row| cotoroid_core::items::upgrades::InstalledUpgrade {
            row: *row,
            item: Box::new(plain.clone()),
        })
        .collect();
    world
        .add_item(Item {
            properties: u32::try_from(props.len()).expect("few"),
            props,
            upgrades,
            ..plain
        })
        .expect("the creature holds items")
}

#[test]
fn a_gated_power_counts_only_with_its_upgrade_and_each_property_is_a_talent() {
    let m = module_for(&[OTHER], &[], &[]);
    let mut world = load(&m);
    let props = || {
        vec![
            activation(STIM, None),
            activation(BAND, Some(4)),
            activation(GRENADE, None),
        ]
    };
    let bare = carry_props(&mut world, creature(), props(), &[]);
    assert_eq!(world.item_activation_spells(bare), vec![STIM, GRENADE]);
    assert_eq!(world.item_activation_spell(bare), Some(STIM));
    let rows =
        |w: &World| -> Vec<i32> { w.item_talents(creature()).iter().map(|t| t.spell).collect() };
    assert_eq!(rows(&world), vec![STIM, GRENADE], "one talent per property");
    assert_eq!(world.item_for_talent(creature(), BAND), None);
    // A different upgrade does not open the gate; the right one does.
    let wrong = carry_props(&mut world, creature(), props(), &[3]);
    assert_eq!(world.item_activation_spells(wrong), vec![STIM, GRENADE]);
    let fitted = carry_props(&mut world, creature(), props(), &[4]);
    assert_eq!(
        world.item_activation_spells(fitted),
        vec![STIM, BAND, GRENADE]
    );
    assert_eq!(world.item_for_talent(creature(), BAND), Some(fitted));
    assert_eq!(world.item_for_talent(creature(), GRENADE), Some(fitted));
}

#[test]
fn an_item_whose_only_power_is_gated_is_usable_once_the_upgrade_is_installed() {
    let m = module_for(&[OTHER], &[], &[]);
    let mut world = load(&m);
    let bare = carry_props(
        &mut world,
        creature(),
        vec![activation(MEDPAC, Some(2))],
        &[],
    );
    assert_eq!(world.item_activation_spell(bare), None);
    assert!(!world.item_usable(bare));
    let fitted = carry_props(
        &mut world,
        creature(),
        vec![activation(MEDPAC, Some(2))],
        &[2],
    );
    assert_eq!(world.item_activation_spell(fitted), Some(MEDPAC));
    assert!(world.item_usable(fitted));
}

#[test]
fn a_use_by_row_activates_the_matching_property_of_a_multi_power_item() {
    let m = with_script(
        module_for(&[], &[], &[]),
        vec![use_on_pc(call("TalentSpell", vec![E::I(GRENADE)]))],
    );
    let mut world = load(&m);
    carry_props(
        &mut world,
        creature(),
        vec![activation(MEDPAC, None), activation(GRENADE, None)],
        &[],
    );
    let events = run(&mut world, 400);
    let used = item_used(&events);
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].1, GRENADE, "the second property, not the first");
}

#[test]
fn a_talent_from_the_special_list_casts_the_special_way_though_a_class_lists_it() {
    // The power is a special ability and a known class power, with no Force
    // points: the selector's talent casts free; the same row built by hand
    // takes the class gate and is refused.
    let mut m = module_for(&[FORCE_USER], &[ZAP], &[ZAP]);
    m.set("syn_c.utc", "CurrentForce", Value::Short(0));
    let m = with_script(m, vec![use_on_pc(best(0x1101))]);
    let mut world = load(&m);
    let before = hp(&world, player());
    run(&mut world, 400);
    assert_eq!(hp(&world, player()), before - 3);
    assert_eq!(world.power_stats().points_spent, 0);
    assert_eq!(
        world.ai_stats().talent_uses.get("spell:cast"),
        Some(&1),
        "the special path"
    );
}

#[test]
fn a_row_talent_with_no_source_at_no_force_points_is_refused_though_the_special_list_has_it() {
    let mut m = module_for(&[FORCE_USER], &[ZAP], &[ZAP]);
    m.set("syn_c.utc", "CurrentForce", Value::Short(0));
    let m = with_script(m, vec![use_on_pc(call("TalentSpell", vec![E::I(ZAP)]))]);
    let mut world = load(&m);
    let before = hp(&world, player());
    run(&mut world, 400);
    assert_eq!(hp(&world, player()), before);
    assert_eq!(world.ai_stats().talent_uses.get("spell:refused"), Some(&1));
}

/// A use request that finds no item becomes an ordinary cast
/// that need not know the power: it is paid for (5 points) and cast with
/// the points to pay, and refused without them.
#[test]
fn a_row_talent_with_no_item_casts_an_unknown_power_it_can_afford() {
    let m = with_script(
        module_for(&[FORCE_USER], &[], &[]),
        vec![use_on_pc(call("TalentSpell", vec![E::I(ZAP)]))],
    );
    let mut world = load(&m);
    assert!(!world.knows_power(creature(), ZAP), "not known");
    let before = hp(&world, player());
    run(&mut world, 400);
    assert_eq!(hp(&world, player()), before - 3, "cast");
    assert_eq!(world.power_stats().points_spent, 5, "paid for");

    let mut m = module_for(&[FORCE_USER], &[], &[]);
    m.set("syn_c.utc", "CurrentForce", Value::Short(0));
    let m = with_script(m, vec![use_on_pc(call("TalentSpell", vec![E::I(ZAP)]))]);
    let mut world = load(&m);
    let before = hp(&world, player());
    run(&mut world, 400);
    assert_eq!(hp(&world, player()), before, "refused without the points");
    assert_eq!(world.ai_stats().talent_uses.get("spell:refused"), Some(&1));
}

// ---- quick-slot groups (ADR-0047 amendment 6) ------------------------------------

#[test]
fn the_quickbar_groups_items_by_category_exclusion_and_throw() {
    use cotoroid_protocol::QuickGroup;
    let m = module_for(&[], &[], &[]);
    let mut world = load(&m);
    world
        .party_add_member(2, creature())
        .expect("the creature joins");
    carry(&mut world, player(), MEDPAC, 2);
    carry(&mut world, creature(), KIT, 1);
    carry(&mut world, player(), STIM, 1);
    carry(&mut world, player(), BAND, 1);
    carry(&mut world, creature(), GRENADE, 3);
    carry(&mut world, player(), HEX, 1);
    let groups: Vec<(i32, QuickGroup)> = world
        .quickbar_view(player())
        .iter()
        .map(|e| (e.power, e.group))
        .collect();
    assert_eq!(
        groups,
        vec![
            (MEDPAC, QuickGroup::Healing),
            (GRENADE, QuickGroup::Grenades),
            (STIM, QuickGroup::Stims),
            (BAND, QuickGroup::Shields),
            (KIT, QuickGroup::Healing),
            (HEX, QuickGroup::Other),
        ]
    );
}

/// (provisional) The script that raises the worn band on its
/// wearer and, `clear` seconds later, clears the queue, as the stock AI's
/// second decision of one sighting does.
fn raise_band_then_clear(clear: f32) -> TestModule {
    with_script(
        module_for(&[OTHER], &[], &[]),
        vec![
            d(
                "ActionUseTalentOnObject",
                vec![call("TalentSpell", vec![E::I(BAND)]), E::SelfObj],
            ),
            d(
                "DelayCommand",
                vec![E::F(clear), act(vec![d("ClearAllActions", vec![])])],
            ),
        ],
    )
}

#[test]
fn a_worn_items_power_on_its_wearer_is_in_effect_before_a_later_clear() {
    let mut world = load(&raise_band_then_clear(0.47));
    let band = wear_band(&mut world, creature());
    let events = run(&mut world, 400);
    let start = cast_start(&events, BAND);
    // Conjuration is 170 ms, 10 ticks: the effect is on the next tick.
    let used = item_used(&events);
    assert_eq!(used.len(), 1, "{used:?}");
    assert_eq!((used[0].0, used[0].1), (start + 11, BAND));
    assert!(world.item(band).is_none(), "its only unit is spent");
    // The clear does not touch a use that has begun.
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::CastCut { .. } | CoreEvent::CastFailed { .. }))
    );
}

/// Removed while it waits in the queue: no effect, no spend.
#[test]
fn a_clear_before_an_item_use_begins_loses_it() {
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![use_band_on_self(), d("ClearAllActions", vec![])],
    );
    let mut world = load(&m);
    let band = wear(&mut world, DROID_SHIELD, BAND, 10, 6);
    let events = run(&mut world, 400);
    assert!(item_used(&events).is_empty());
    assert_eq!(world.item(band).map(|i| i.charges), Some(10));
}

/// Every other begun use outlives the clear too, and what is
/// queued after the clear waits for its end.
#[test]
fn what_follows_a_clear_waits_for_the_begun_item_use() {
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![
            use_band_on_self(),
            d("ActionWait", vec![E::F(30.0)]),
            d(
                "DelayCommand",
                vec![
                    E::F(0.1),
                    act(vec![d("ClearAllActions", vec![]), use_band_on_self()]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    let item = wear(&mut world, MEDICAL, BAND, 5, 6);
    let events = run(&mut world, 400);
    let starts: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { tick, .. } => Some(tick.0),
            _ => None,
        })
        .collect();
    // The 30 s wait was cleared; the second use follows the first's 1.5 s.
    assert_eq!(starts.len(), 2);
    assert!((90..=91).contains(&(starts[1] - starts[0])), "{starts:?}");
    assert_eq!(world.item(item).map(|i| i.charges), Some(3));
}

/// A grenade is not in that rule: a clear before its release keeps it.
#[test]
fn a_clear_still_stops_a_throw() {
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![
            d(
                "ActionUseTalentOnObject",
                vec![call("TalentSpell", vec![E::I(GRENADE)]), pc()],
            ),
            d(
                "DelayCommand",
                vec![E::F(0.2), act(vec![d("ClearAllActions", vec![])])],
            ),
        ],
    );
    let mut world = load(&m);
    carry(&mut world, creature(), GRENADE, 1);
    let events = run(&mut world, 400);
    cast_start(&events, GRENADE);
    assert!(item_used(&events).is_empty());
}

#[test]
fn a_worn_items_power_keeps_its_wearer_for_the_whole_action() {
    let mut world = load(&raise_band_then_clear(6.0));
    wear_band(&mut world, creature());
    let events = run(&mut world, 400);
    let round = events.iter().find_map(|e| match e {
        CoreEvent::CastStarted {
            tick,
            spell,
            impact_tick,
            end_tick,
            ..
        } if *spell == BAND => Some((impact_tick.0 - tick.0, end_tick.0 - tick.0)),
        _ => None,
    });
    assert_eq!(round, Some((11, 179)));
}

#[test]
fn a_carried_items_power_on_its_user_keeps_the_old_time() {
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![d(
            "ActionUseTalentOnObject",
            vec![call("TalentSpell", vec![E::I(STIM)]), E::SelfObj],
        )],
    );
    let mut world = load(&m);
    carry(&mut world, creature(), STIM, 1);
    let events = run(&mut world, 400);
    assert_eq!(item_used(&events)[0].0, cast_start(&events, STIM) + 90);
}

fn cast_start(events: &[CoreEvent], power: i32) -> u64 {
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::CastStarted { tick, spell, .. } if *spell == power => Some(tick.0),
            _ => None,
        })
        .expect("the cast starts")
}

/// Base items of the research's families (`nwscript.nss` constants).
const DROID_SHIELD: i32 = 75;
const FOREARM_BANDS: i32 = 46;
const MEDICAL: i32 = 55;
const DROID_DEVICE: i32 = 76;

/// An item of base item `base` worn by the creature, with `charges` and the
/// `iprp_chargecost.2da` row `cost`.
fn wear(world: &mut World, base: i32, spell: i32, charges: i32, cost: i32) -> ItemId {
    let id = item_at(
        world,
        ItemLocation::Equipped {
            owner: creature(),
            slot: BODY_SLOT,
        },
        base,
        spell,
        1,
    );
    world.update_item(id, |i| {
        i.charges = charges;
        i.props[0].cost_table = Some(3);
        i.props[0].cost_value = Some(cost);
    });
    id
}

fn use_band_on_self() -> St {
    d(
        "ActionUseTalentOnObject",
        vec![call("TalentSpell", vec![E::I(BAND)]), E::SelfObj],
    )
}

/// `(effect, last tick)` of the cast of `power`, from its start.
fn cast_span(events: &[CoreEvent], power: i32) -> (u64, u64) {
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::CastStarted {
                tick,
                spell,
                impact_tick,
                end_tick,
                ..
            } if *spell == power => Some((impact_tick.0 - tick.0, end_tick.0 - tick.0)),
            _ => None,
        })
        .expect("the cast starts")
}

fn band_world(clear: Option<f32>, base: i32, charges: i32, cost: i32) -> (World, ItemId) {
    let m = match clear {
        Some(at) => raise_band_then_clear(at),
        None => with_script(module_for(&[OTHER], &[], &[]), vec![use_band_on_self()]),
    };
    let mut world = load(&m);
    let item = wear(&mut world, base, BAND, charges, cost);
    (world, item)
}

#[test]
fn a_droid_shield_is_up_at_once_whenever_it_is_cleared() {
    for clear in [0.1, 0.5, 1.0] {
        let (mut world, shield) = band_world(Some(clear), DROID_SHIELD, 10, 6);
        let events = run(&mut world, 400);
        let used = item_used(&events);
        assert_eq!(used.len(), 1, "cleared after {clear} s");
        assert_eq!(used[0].0, cast_start(&events, BAND));
        assert_eq!(world.item(shield).map(|i| i.charges), Some(9));
    }
    let (mut world, _) = band_world(None, DROID_SHIELD, 10, 6);
    // `casttime` plus 1 ms: 1331 ms, 80 ticks.
    assert_eq!(cast_span(&run(&mut world, 400), BAND), (0, 79));
}

#[test]
fn a_forearm_band_takes_600_ms() {
    for clear in [0.1, 0.5, 1.0] {
        let (mut world, band) = band_world(Some(clear), FOREARM_BANDS, 5, 6);
        let events = run(&mut world, 400);
        let used = item_used(&events);
        assert_eq!(used.len(), 1, "cleared after {clear} s");
        assert_eq!(used[0].0, cast_start(&events, BAND) + 36);
        assert_eq!(world.item(band).map(|i| i.charges), Some(4));
    }
    let (mut world, _) = band_world(None, FOREARM_BANDS, 5, 6);
    assert_eq!(cast_span(&run(&mut world, 400), BAND), (36, 59));
}

#[test]
fn a_medical_item_takes_750_ms_and_a_droid_device_300() {
    let (mut world, _) = band_world(None, MEDICAL, 0, 1);
    assert_eq!(cast_span(&run(&mut world, 400), BAND), (45, 89));

    // The device's power is hostile and has a range, as a grenade's: it is
    // not thrown, so it has no release and no flight.
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![d(
            "ActionUseTalentOnObject",
            vec![call("TalentSpell", vec![E::I(ITEM_ZAP)]), pc()],
        )],
    );
    let mut world = load(&m);
    let device = wear(&mut world, DROID_DEVICE, ITEM_ZAP, 10, 6);
    assert!(!world.item_is_thrown(device));
    let events = run(&mut world, 400);
    assert_eq!(cast_span(&events, ITEM_ZAP), (18, 89));
    assert_eq!(
        item_used(&events)[0].0,
        cast_start(&events, ITEM_ZAP) + 18,
        "spent with the effect"
    );
}

#[test]
fn an_unlimited_item_costs_nothing() {
    for charges in [0, 10] {
        let (mut world, shield) = band_world(None, DROID_SHIELD, charges, 13);
        let events = run(&mut world, 400);
        assert_eq!(item_used(&events).len(), 1);
        assert_eq!(world.item(shield).map(|i| i.charges), Some(charges));
        assert!(world.item_activation_spells(shield).contains(&BAND));
    }
}

#[test]
fn a_timed_shield_without_charges_works_once_and_is_kept() {
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![
            use_band_on_self(),
            d(
                "DelayCommand",
                vec![E::F(4.0), act(vec![use_band_on_self()])],
            ),
        ],
    );
    let mut world = load(&m);
    let shield = wear(&mut world, DROID_SHIELD, BAND, 0, 16);
    assert!(world.owns_item_talent(creature(), BAND));
    let events = run(&mut world, 600);
    assert_eq!(item_used(&events).len(), 1, "the second use is refused");
    let it = world.item(shield).expect("the item is kept");
    assert!(it.props[0].spent);
    assert_eq!(it.charges, 0);
    assert!(!world.owns_item_talent(creature(), BAND));
}

#[test]
fn five_charges_a_use_and_counted_uses() {
    let (mut world, band) = band_world(None, FOREARM_BANDS, 9, 2);
    run(&mut world, 400);
    assert_eq!(world.item(band).map(|i| i.charges), Some(4));
    assert!(
        world.item_activation_spells(band).is_empty(),
        "four charges do not cover five"
    );

    // Two uses: one is left after the first.
    let (mut world, band) = band_world(None, FOREARM_BANDS, 0, 9);
    run(&mut world, 400);
    let p = world.item(band).expect("kept").props[0];
    assert_eq!((p.uses_per_day, p.spent), (Some(1), false));
}

#[test]
fn the_last_charge_takes_the_item_as_original_saves_show() {
    let (mut world, shield) = band_world(None, DROID_SHIELD, 1, 6);
    run(&mut world, 400);
    assert!(world.item(shield).is_none());
}

#[test]
fn an_item_used_inside_a_running_round_does_not_wait() {
    // The first use starts a round and holds its user for 1 s, whatever is
    // cleared; the band is then used again inside that round.
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![
            use_band_on_self(),
            d(
                "DelayCommand",
                vec![
                    E::F(0.8),
                    act(vec![d("ClearAllActions", vec![]), use_band_on_self()]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    let band = wear(&mut world, FOREARM_BANDS, BAND, 5, 6);
    let events = run(&mut world, 400);
    let starts: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { tick, .. } => Some(tick.0),
            _ => None,
        })
        .collect();
    let used: Vec<u64> = item_used(&events).iter().map(|u| u.0).collect();
    assert_eq!(starts.len(), 2);
    assert!((60..=61).contains(&(starts[1] - starts[0])), "{starts:?}");
    // Each is measured from its own start.
    assert_eq!(used, [starts[0] + 36, starts[1] + 36]);
    assert_eq!(world.item(band).map(|i| i.charges), Some(3));
}

/// The band on its wearer, used `uses` times, every two seconds.
fn use_band_every_two_seconds(uses: u8) -> TestModule {
    let later = |i: u8| {
        d(
            "DelayCommand",
            vec![
                E::F(f32::from(i) * 2.0 + 0.1),
                act(vec![use_band_on_self()]),
            ],
        )
    };
    with_script(
        module_for(&[OTHER], &[], &[]),
        (0..uses).map(later).collect(),
    )
}

/// Design decision (against the research suggestion): the last
/// charge does not take the units that are left.
#[test]
fn a_worn_stack_of_three_gives_a_script_fifteen_uses() {
    // One request more than the three units have charges.
    let mut world = load(&use_band_every_two_seconds(16));
    let shields = wear(&mut world, DROID_SHIELD, BAND, 5, 6);
    world.update_item(shields, |i| i.stack_size = 3);
    let mut events = run(&mut world, 125);
    // The first use: one unit stays worn, the others are in the pack, full.
    let rest = world.item(world.inventory_of(creature())[0]).expect("rest");
    assert_eq!((rest.stack_size, rest.charges), (2, 5));
    events.extend(run(&mut world, 2500));
    let left: Vec<(i32, u32, bool)> = item_used(&events).iter().map(|u| (u.2, u.3, u.4)).collect();
    let unit = |last: (i32, u32, bool)| {
        [
            (4, 1, false),
            (3, 1, false),
            (2, 1, false),
            (1, 1, false),
            last,
        ]
    };
    assert_eq!(
        left,
        [unit((0, 0, true)), unit((0, 0, true)), unit((0, 0, true))].concat()
    );
    // Nothing takes the place of the worn unit by itself.
    assert_eq!(world.item_in_slot(creature(), BODY_SLOT), None);
    assert!(world.inventory_of(creature()).is_empty());
}

#[test]
fn a_timed_use_of_a_stack_leaves_the_other_units_ready() {
    let mut world = load(&use_band_every_two_seconds(1));
    let shields = wear(&mut world, DROID_SHIELD, BAND, 0, 16);
    world.update_item(shields, |i| i.stack_size = 3);
    run(&mut world, 400);
    let used = world.item(shields).expect("kept");
    assert_eq!((used.stack_size, used.props[0].spent), (1, true));
    let rest = world.item(world.inventory_of(creature())[0]).expect("rest");
    assert_eq!((rest.stack_size, rest.props[0].spent), (2, false));
}

#[test]
fn a_single_use_item_gives_a_unit_and_no_charge() {
    let mut world = load(&use_band_every_two_seconds(1));
    let item = wear(&mut world, MEDICAL, BAND, 5, 1);
    world.update_item(item, |i| i.stack_size = 3);
    run(&mut world, 400);
    let left = world.item(item).map(|i| (i.stack_size, i.charges));
    assert_eq!(left, Some((2, 5)));
}

#[test]
fn a_timed_shield_works_again_after_its_minutes() {
    // Row 16: one use in three minutes.
    let again = |at: f32| {
        d(
            "DelayCommand",
            vec![E::F(at), act(vec![use_band_on_self()])],
        )
    };
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![use_band_on_self(), again(170.0), again(185.0)],
    );
    let mut world = load(&m);
    let shield = wear(&mut world, DROID_SHIELD, BAND, 0, 16);
    let events = run(&mut world, 11_500);
    let used: Vec<u64> = item_used(&events).iter().map(|u| u.0).collect();
    assert_eq!(used.len(), 2, "{used:?}");
    assert!(used[1] - used[0] >= 10_800);
    let p = world.item(shield).expect("kept").props[0];
    assert_eq!((p.spent, p.ready_at), (true, Some(used[1] + 10_800)));
}

/// Two decisions due in one update: both run before the creature acts, so
/// the second clears a use that has not begun.
#[test]
fn a_second_decision_of_the_same_tick_removes_the_use() {
    let decide = |then: Vec<St>| {
        let mut body = vec![d("ClearAllActions", vec![])];
        body.extend(then);
        d("DelayCommand", vec![E::F(0.0), act(body)])
    };
    let m = with_script(
        module_for(&[OTHER], &[], &[]),
        vec![decide(vec![use_band_on_self()]), decide(vec![])],
    );
    let mut world = load(&m);
    let shield = wear(&mut world, DROID_SHIELD, BAND, 10, 6);
    let events = run(&mut world, 400);
    assert!(item_used(&events).is_empty());
    assert_eq!(world.item(shield).map(|i| i.charges), Some(10));
}

#[test]
fn kotor_two_counts_the_prestige_classes_as_jedi() {
    const PRESTIGE: i32 = 11;
    let mut world = load(&module_for(&[JEDI, PRESTIGE], &[], &[]));
    wear_band(&mut world, creature());
    assert!(world.owns_item_talent(creature(), BAND), "KotOR I has none");
    world.set_game_for_test(cotoroid_resources::GameId::K2);
    assert!(!world.has_non_jedi_class(creature()));
    assert!(!world.owns_item_talent(creature(), BAND));

    let mut world = load(&module_for(&[OTHER, PRESTIGE], &[], &[]));
    wear_band(&mut world, creature());
    world.set_game_for_test(cotoroid_resources::GameId::K2);
    assert!(world.owns_item_talent(creature(), BAND));
}
