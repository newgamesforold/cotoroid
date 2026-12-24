// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The KotOR II routines that change the world's rules or objects
//! (`k2_world_routines.rs`, `script/duel.rs`):
//! `AdjustCreatureAttributes`, `SetForfeitConditions` and
//! `GetLastForfeitViolation`, `SpawnMine`, `GetOwnerDemolitionsSkill` and
//! `DetonateMine`, `RemoveEffectByID` and `RemoveEffectByExactMatch`, and
//! `SetDisableTransit`. Synthetic modules and tables; scripts are compiled
//! against the synthetic `nwscript.nss` with the K2 declarations (`k2_common`).
//! Tests that pin a provisional choice say so.

use crate::combat_common::{attack, cmd, creature, idle, player};
use crate::items_common::{baseitems_table, set_itemtypes};
use crate::k2_common::K2Module;
use crate::scripts_common::{E, St, TestModule, act, are_file, call, d, s, tag};
use crate::transition_common::{self, MOD_B, WP_B_IN, link};
use crate::use_common::{
    self, GRENADE, MEDPAC, ZAP, cast_power, module_local, module_slot, script_runs, send, use_item,
};

use cotoroid_core::items::{Item, ItemLocation, slots};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, World};
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, EntityKind, Position, QueueMode, ScriptHook, ScriptSource,
};
use cotoroid_save::native::NativeSave;

// ---- the synthetic module ----------------------------------------------------------

/// Spell 3: an item power of the shield group (category `0x1808`, no
/// exclusion).
const SHIELD: i32 = 3;
const TRAP_ROW: i32 = 2;
const DEMOLITIONS_ROW: i32 = 3;

fn spells_2da() -> Vec<u8> {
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
        ],
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_zap", "170", "1330",
                "0", "hand", "1",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "syn_heal", "170",
                "1330", "0", "hand", "0",
            ],
            &[
                "ItemNade", "52", "0", "****", "4", "ip2", "0x1101", "3", "L", "syn_nade", "170",
                "1330", "0", "throw", "1",
            ],
            &[
                "ItemShield",
                "53",
                "0",
                "****",
                "4",
                "ip3",
                "0x1808",
                "3",
                "T",
                "syn_heal",
                "170",
                "1330",
                "0",
                "hand",
                "0",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

fn traps_2da() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "trapscript",
            "setdc",
            "detectdcmod",
            "disarmdcmod",
            "trapname",
            "resref",
            "iconresref",
            "name",
            "model",
            "explosionsound",
        ],
        &[
            &[
                "T0", "****", "5", "5", "5", "1", "****", "****", "1", "****", "****",
            ],
            &[
                "T1", "****", "10", "10", "10", "1", "****", "****", "1", "****", "****",
            ],
            &[
                "T2", "syn_mine", "10", "12", "14", "1", "****", "****", "1", "v_mine", "snd",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

/// The use module (powers, items, a hostile creature 2 m east of the player)
/// with the K2 declarations, a lightsaber base item (row 8), a shield power,
/// `traps.2da`, and the area's `OnUserDefined` script `k2_ud`, which records
/// whether the event number is 4001 (module local 0) and
/// `GetLastForfeitViolation` (local 1). `load` runs when the module loads.
fn base(load: Vec<St>) -> TestModule {
    let mut m = use_common::module();
    m.file("spells.2da", spells_2da());
    m.file("traps.2da", traps_2da());
    let mut items = baseitems_table();
    for label in ["syn_a", "syn_b", "syn_saber", "syn_bands"] {
        let cells = [label, "0x10", "1", "0", "1", "8", "2", "2", "1"];
        items.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
    }
    set_itemtypes(&mut items, &[(8, 41), (9, 20)]);
    m.file("baseitems.2da", items.to_binary().expect("2da"));
    m.script(
        "syn_mine",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(9)]),
                call("GetEnteringObject", vec![]),
                E::F(0.0),
            ],
        )],
    );
    m.with_k2_nss();
    m.k2_script(
        "k2_ud",
        vec![
            module_local(
                0,
                E::EqI(
                    Box::new(call("GetUserDefinedEventNumber", vec![])),
                    Box::new(E::I(4001)),
                ),
            ),
            module_local(1, call("GetLastForfeitViolation", vec![])),
        ],
    );
    m.hook(&are_file(), "OnUserDefined", "k2_ud");
    m.k2_script("k2_load", load);
    m.on_module_load("k2_load");
    m
}

/// The base item row of the synthetic shield (`itemtype` 20).
const BANDS: i32 = 9;

fn world(m: &TestModule) -> World {
    use_common::load(m)
}

fn forfeit(flags: i32) -> Vec<St> {
    vec![d("SetForfeitConditions", vec![E::I(flags)])]
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn who() -> E {
    tag("SYN_CREATURE")
}

/// An item of base item `base_item` with tag `tag`, in `owner`'s pack.
fn gear(w: &mut World, owner: EntityId, tag: &str, base_item: i32) -> cotoroid_protocol::ItemId {
    w.add_item(Item {
        template: None,
        tag: tag.into(),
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
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(owner),
    })
    .expect("the owner holds items")
}

/// The runs of the area's `OnUserDefined` script in `events`.
fn area_runs(events: &[CoreEvent]) -> usize {
    script_runs(events)
        .iter()
        .filter(|(_, s)| *s == ScriptSource::Hook(ScriptHook::UserDefined))
        .count()
}

fn round_trip(m: &TestModule, w: &World) -> World {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world
}

// ---- AdjustCreatureAttributes -------------------------------------------------------

fn score(w: &World, who: EntityId, ability: i32) -> i32 {
    w.sheet(who).unwrap().abilities.get(ability).unwrap()
}

fn max_hp(w: &World, who: EntityId) -> i32 {
    w.derived(who).unwrap().max_hit_points
}

#[test]
fn an_ability_score_moves_for_good_on_a_creature_that_is_not_in_the_party() {
    let m = base(vec![
        d("AdjustCreatureAttributes", vec![who(), E::I(0), E::I(3)]),
        d("AdjustCreatureAttributes", vec![who(), E::I(5), E::I(-2)]),
    ]);
    let mut w = world(&m);
    let before: Vec<i32> = (0..6).map(|a| score(&w, creature(), a)).collect();
    let player_before = w.sheet(player()).unwrap().abilities;
    use_common::run(&mut w, 3);
    assert_eq!(score(&w, creature(), 0), before[0] + 3);
    assert_eq!(score(&w, creature(), 5), before[5] - 2);
    for a in 1..5 {
        assert_eq!(score(&w, creature(), a), before[a as usize], "ability {a}");
    }
    assert_eq!(w.sheet(player()).unwrap().abilities, player_before);
}

#[test]
fn constitution_moves_the_maximum_hit_points_as_a_level_up_point_does() {
    let m = base(vec![d(
        "AdjustCreatureAttributes",
        vec![pc(), E::I(2), E::I(4)],
    )]);
    let mut w = world(&m);
    let (hp_before, con_before) = (max_hp(&w, player()), score(&w, player(), 2));
    let levels: i32 = w
        .sheet(player())
        .unwrap()
        .classes
        .iter()
        .map(|c| i32::from(c.level))
        .sum();
    use_common::run(&mut w, 3);
    let con_after = score(&w, player(), 2);
    assert_eq!(con_after, con_before + 4);
    let step =
        cotoroid_rules::ability_modifier(con_after) - cotoroid_rules::ability_modifier(con_before);
    assert!(step > 0);
    assert_eq!(max_hp(&w, player()) - hp_before, levels * step);
}

#[test]
fn the_score_wraps_as_a_byte_and_a_bad_ability_is_refused() {
    let m = base(vec![
        d("AdjustCreatureAttributes", vec![who(), E::I(1), E::I(-500)]),
        d("AdjustCreatureAttributes", vec![who(), E::I(6), E::I(1)]),
        d("AdjustCreatureAttributes", vec![who(), E::I(-1), E::I(1)]),
        d(
            "AdjustCreatureAttributes",
            vec![tag("SYN_DOOR"), E::I(0), E::I(1)],
        ),
    ]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    // 10 - 500, as a byte.
    assert_eq!(score(&w, creature(), 1), 22);
    assert_eq!(w.presentation_stats().count("adjust_attribute_refused"), 3);
}

#[test]
fn an_adjusted_score_survives_a_save_and_a_load() {
    let m = base(vec![d(
        "AdjustCreatureAttributes",
        vec![pc(), E::I(2), E::I(-3)],
    )]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let restored = round_trip(&m, &w);
    assert_eq!(
        restored.sheet(player()).unwrap().abilities,
        w.sheet(player()).unwrap().abilities
    );
    assert_eq!(max_hp(&restored, player()), max_hp(&w, player()));
}

// ---- the duel conditions ------------------------------------------------------------

#[test]
fn a_force_power_breaks_flag_one_and_the_area_hears_4001_each_time() {
    let m = base(forfeit(1));
    // Two casts of 5 points each.
    let mut w = use_common::load_with(&m, &use_common::spec(30, 10), 0);
    // The load script (which sets the conditions) runs on the first step.
    use_common::run(&mut w, 2);
    let (_, first) = send(&mut w, 1, cast_power(ZAP, creature()));
    let mut events = first;
    events.extend(use_common::run(&mut w, 120));
    assert_eq!(w.last_forfeit_violation(), 1);
    assert_eq!(area_runs(&events), 1, "the first cast reports");
    // The script read event 4001 and the flag.
    assert_eq!((module_slot(&w, 0), module_slot(&w, 1)), (1, 1));
    // A second cast is another offence.
    let (_, again) = send(&mut w, 2, cast_power(ZAP, creature()));
    let mut events = again;
    events.extend(use_common::run(&mut w, 120));
    assert_eq!(area_runs(&events), 1);
    assert_eq!(w.forfeit_conditions(), 1, "the conditions stay in force");
}

#[test]
fn nothing_is_sent_without_conditions_or_for_a_creature_outside_the_party() {
    let m = base(Vec::new());
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let (_, mut events) = send(&mut w, 1, cast_power(ZAP, creature()));
    events.extend(use_common::run(&mut w, 120));
    assert_eq!(area_runs(&events), 0);
    assert_eq!(w.last_forfeit_violation(), 0);
    // Armed, a creature of the other side breaks nothing.
    let m = base(forfeit(4 | 8 | 16 | 32 | 64));
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let sword = gear(&mut w, creature(), "SYN_OTHER", 0);
    let _ = w.equip_item(creature(), sword, slots::RIGHT_WEAPON);
    let events = use_common::run(&mut w, 5);
    assert_eq!(area_runs(&events), 0);
    assert_eq!(w.last_forfeit_violation(), 0);
}

#[test]
fn an_item_breaks_flag_two_and_a_shield_is_the_one_item_flag_128_allows() {
    let run_item = |flags: i32, spell: i32, base_item: i32| {
        let m = base(forfeit(flags));
        let mut w = world(&m);
        use_common::run(&mut w, 2);
        let item = use_common::give_base(&mut w, spell, base_item, 1, 0);
        let (_, mut events) = send(&mut w, 1, use_item(item, player()));
        events.extend(use_common::run(&mut w, 120));
        (w.last_forfeit_violation(), area_runs(&events))
    };
    let run = |flags, spell| run_item(flags, spell, 0);
    assert_eq!(run(2, MEDPAC), (2, 1));
    assert_eq!(run(2, SHIELD), (2, 1));
    assert_eq!(run(128, GRENADE), (128, 1));
    assert_eq!(run(128, MEDPAC), (128, 1));
    // The base item makes a shield, not its power.
    assert_eq!(run(128, SHIELD), (128, 1));
    assert_eq!(run_item(128, SHIELD, BANDS), (0, 0), "a shield is allowed");
    assert_eq!(run_item(2, SHIELD, BANDS), (2, 1));
    // Flag 1 alone does not bar items.
    assert_eq!(run(1, MEDPAC), (0, 0));
    // Flags 2 and 128 do not bar powers.
    let m = base(forfeit(2 | 128));
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let (_, mut events) = send(&mut w, 1, cast_power(ZAP, creature()));
    events.extend(use_common::run(&mut w, 120));
    assert_eq!(w.last_forfeit_violation(), 0);
    assert_eq!(area_runs(&events), 0);
}

/// What a party member equipping `base_item` with `tag` in `slot` breaks
/// under `flags`: the flag and the runs of the area script.
fn equip_breaks(flags: i32, tag: &str, base_item: i32, slot: u8) -> (i32, usize) {
    let m = base(forfeit(flags));
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let item = gear(&mut w, player(), tag, base_item);
    w.equip_item(player(), item, slot).expect("equipped");
    let events = use_common::run(&mut w, 5);
    (w.last_forfeit_violation(), area_runs(&events))
}

#[test]
fn equipping_what_the_conditions_bar_is_a_violation() {
    let hand = slots::RIGHT_WEAPON;
    assert_eq!(equip_breaks(4, "SYN_X", 0, hand), (4, 1));
    // Flag 8: only the sword of the contract, or nothing.
    assert_eq!(equip_breaks(8, "SYN_X", 0, hand), (8, 1));
    assert_eq!(equip_breaks(8, "pl_sword", 0, hand), (0, 0));
    assert_eq!(equip_breaks(8, "PL_SWORD", 0, hand), (0, 0));
    // Flag 32: ranged weapons (base item 1 is the synthetic blaster).
    assert_eq!(equip_breaks(32, "SYN_X", 1, hand), (32, 1));
    assert_eq!(equip_breaks(32, "SYN_X", 0, hand), (0, 0));
    // Flag 64: lightsabers (base item 8).
    assert_eq!(equip_breaks(64, "SYN_X", 8, hand), (64, 1));
    assert_eq!(equip_breaks(64, "SYN_X", 0, hand), (0, 0));
    // Flag 16: body armour (base item 2).
    assert_eq!(equip_breaks(16, "SYN_X", 2, slots::BODY), (16, 1));
    assert_eq!(equip_breaks(4, "SYN_X", 2, slots::BODY), (0, 0));
}

#[test]
fn a_barred_weapon_in_hand_breaks_the_conditions_when_an_attack_starts() {
    let m = base(forfeit(4));
    let mut w = world(&m);
    // Worn before the conditions are set (the load script runs on the first
    // step): nothing is read until the attack.
    let sword = gear(&mut w, player(), "SYN_X", 0);
    w.equip_item(player(), sword, slots::RIGHT_WEAPON).unwrap();
    let (mut events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events.extend(idle(&mut w, 200));
    assert_eq!(w.last_forfeit_violation(), 4);
    assert_eq!(area_runs(&events), 1);
}

#[test]
fn armour_is_read_as_it_is_put_on_and_not_when_an_attack_starts() {
    let m = base(forfeit(16));
    let mut w = world(&m);
    let armour = gear(&mut w, player(), "SYN_X", 2);
    w.equip_item(player(), armour, slots::BODY).unwrap();
    let (mut events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events.extend(idle(&mut w, 200));
    assert_eq!(w.last_forfeit_violation(), 0);
    assert_eq!(area_runs(&events), 0);
}

#[test]
fn setting_the_conditions_reads_nothing_and_zero_clears_them() {
    let m = base(forfeit(4));
    let mut w = world(&m);
    let sword = gear(&mut w, player(), "SYN_X", 0);
    w.equip_item(player(), sword, slots::RIGHT_WEAPON).unwrap();
    let events = use_common::run(&mut w, 5);
    assert_eq!(w.forfeit_conditions(), 4);
    assert_eq!(area_runs(&events), 0, "what is worn is not read when set");

    let mut load = forfeit(4);
    load.extend(forfeit(0));
    let m = base(load);
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let item = gear(&mut w, player(), "SYN_X", 0);
    w.equip_item(player(), item, slots::RIGHT_WEAPON).unwrap();
    let events = use_common::run(&mut w, 5);
    assert_eq!(w.forfeit_conditions(), 0);
    assert_eq!(area_runs(&events), 0);
}

#[test]
fn the_duel_state_is_saved_and_a_default_state_adds_nothing() {
    let m = base(forfeit(4 | 16));
    let mut w = world(&m);
    use_common::run(&mut w, 2);
    let item = gear(&mut w, player(), "SYN_X", 0);
    w.equip_item(player(), item, slots::RIGHT_WEAPON).unwrap();
    use_common::run(&mut w, 5);
    let mut restored = round_trip(&m, &w);
    assert_eq!(restored.forfeit_conditions(), 4 | 16);
    assert_eq!(restored.last_forfeit_violation(), 4);
    // Reported already: the restored world does not report a second time.
    let second = gear(&mut restored, player(), "SYN_Y", 0);
    let _ = restored.equip_item(player(), second, slots::LEFT_WEAPON);
    let events = use_common::run(&mut restored, 5);
    assert_eq!(area_runs(&events), 0);
    // A world that never set any carries nothing for it.
    let plain = world(&base(Vec::new()));
    assert!(plain.scripts().unwrap().rules.is_default());
}

// ---- mines --------------------------------------------------------------------------

fn at(x: f32, y: f32) -> E {
    call("Location", vec![E::V(x, y, 0.0), E::F(0.0)])
}

fn spawn(x: f32, y: f32, creator: E) -> St {
    d(
        "SpawnMine",
        vec![E::I(TRAP_ROW), at(x, y), E::I(5), E::I(7), creator],
    )
}

fn only_mine(w: &World) -> EntityId {
    let mines: Vec<_> = w.traps().traps.keys().copied().collect();
    assert_eq!(mines.len(), 1, "{mines:?}");
    mines[0]
}

#[test]
fn a_spawned_mine_without_a_creator_is_hostile_hidden_and_has_the_summed_dcs() {
    let m = base(vec![spawn(8.0, 0.5, E::Invalid)]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let id = only_mine(&w);
    let t = w.trap_info(id).unwrap();
    assert_eq!(t.trap_type, TRAP_ROW);
    assert_eq!((t.detect_dc, t.disarm_dc), (5 + 12, 7 + 14));
    assert_eq!(t.faction, Some(1), "the hostile faction");
    assert_eq!(t.creator, None);
    assert!(t.armed && t.detectable && t.disarmable && t.one_shot);
    assert!(!t.flagged && !t.laid && t.spawned);
    assert!(
        w.snapshot()
            .entities
            .iter()
            .any(|e| e.id == id && e.kind == EntityKind::Trigger)
    );
    assert!(w.snapshot().traps.is_empty(), "not seen until found");
}

#[test]
fn a_spawned_mine_takes_its_creators_faction_and_is_known_when_the_party_made_it() {
    let m = base(vec![spawn(8.0, 0.5, pc())]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let t = w.trap_info(only_mine(&w)).unwrap();
    assert_eq!(t.creator, Some(player()));
    assert_eq!(t.faction, w.faction_of(player()));
    assert!(t.flagged && t.laid);

    let m = base(vec![spawn(8.0, 0.5, who())]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let t = w.trap_info(only_mine(&w)).unwrap();
    assert_eq!(t.creator, Some(creature()));
    assert_eq!(t.faction, w.faction_of(creature()));
    assert!(
        !t.flagged && !t.laid,
        "a foe's mine is for the party to find"
    );
}

#[test]
fn a_hostile_spawned_mine_fires_on_the_party_once_and_is_gone() {
    let m = base(vec![spawn(8.0, 0.5, E::Invalid)]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let id = only_mine(&w);
    let hp_before = use_common::hp(&w, player());
    w.test_enter_trap(id, player());
    assert_eq!(w.trap_info(id).unwrap().fired, 1);
    use_common::run(&mut w, 5);
    assert!(use_common::hp(&w, player()) < hp_before, "its script hurt");
    assert!(!w.contains(id), "a spent mine is removed");
}

#[test]
fn a_spawned_mine_of_the_partys_own_faction_does_not_fire_on_it() {
    let m = base(vec![spawn(8.0, 0.5, pc())]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let id = only_mine(&w);
    w.test_enter_trap(id, player());
    use_common::run(&mut w, 5);
    assert!(w.contains(id));
    assert_eq!(w.trap_info(id).unwrap().fired, 0);
}

#[test]
fn an_unknown_mine_type_places_nothing() {
    let m = base(vec![d(
        "SpawnMine",
        vec![E::I(40), at(8.0, 0.5), E::I(5), E::I(7), E::Invalid],
    )]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    assert!(w.traps().traps.is_empty());
    assert_eq!(w.traps().stats.counts.get("spawn_refused"), Some(&1));
}

#[test]
fn the_owner_demolitions_skill_is_the_creators_and_zero_without_one() {
    let read = |creator: E| {
        let load = vec![
            spawn(8.0, 0.5, creator),
            module_local(
                0,
                call(
                    "GetOwnerDemolitionsSkill",
                    vec![call("GetNearestTrapToObject", vec![pc(), E::I(0)])],
                ),
            ),
        ];
        let m = base(load);
        let mut spec = use_common::spec(10, 10);
        spec.skills.push((DEMOLITIONS_ROW, 6));
        let mut w = use_common::load_with(&m, &spec, 0);
        use_common::run(&mut w, 3);
        let expected = w.skill_value(player(), DEMOLITIONS_ROW).unwrap();
        (i32::from(module_slot(&w, 0)), expected)
    };
    let (got, expected) = read(pc());
    assert!(expected > 0);
    assert_eq!(got, expected);
    assert_eq!(read(E::Invalid).0, 0);
}

#[test]
fn a_detonated_mine_goes_at_once_without_firing() {
    let m = base(vec![
        spawn(8.0, 0.5, E::Invalid),
        d(
            "DetonateMine",
            vec![call("GetNearestTrapToObject", vec![pc(), E::I(0)])],
        ),
    ]);
    let mut w = world(&m);
    let (mut events, _) = w.step(&[]);
    events.extend(use_common::run(&mut w, 3));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::TrapTriggered { .. }))
    );
    assert!(w.traps().traps.is_empty(), "the mine is gone");
    assert_eq!(w.traps().stats.counts.get("detonated"), Some(&1));
}

#[test]
fn a_spawned_mine_survives_a_save_and_a_load() {
    let m = base(vec![spawn(8.0, 0.5, E::Invalid)]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    let id = only_mine(&w);
    let restored = round_trip(&m, &w);
    let t = restored.trap_info(id).unwrap();
    assert!(t.spawned && t.armed && !t.flagged);
    assert_eq!((t.detect_dc, t.disarm_dc), (17, 21));
    assert_eq!(restored.created_descriptors().len(), 1);
    assert_eq!(
        restored.created_descriptors()[0].model.as_deref(),
        Some("v_mine")
    );
}

// ---- effects ------------------------------------------------------------------------

fn apply(effect: E) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(2), effect, who(), E::F(0.0)],
    )
}

fn visual(n: i32) -> St {
    apply(call("EffectVisualEffect", vec![E::I(n)]))
}

fn ability_up(ability: i32, by: i32) -> E {
    call("EffectAbilityIncrease", vec![E::I(ability), E::I(by)])
}

fn visuals(w: &World) -> Vec<i32> {
    w.effects_of(creature())
        .iter()
        .filter_map(|e| match e.kind {
            EffectKind::Visual { vfx } => Some(vfx),
            _ => None,
        })
        .collect()
}

fn others(w: &World) -> Vec<Vec<i32>> {
    w.effects_of(creature())
        .iter()
        .filter(|e| !matches!(e.kind, EffectKind::Visual { .. }))
        .map(|e| e.kind.values())
        .collect()
}

#[test]
fn remove_effect_by_id_removes_every_effect_whose_first_number_it_is() {
    let m = base(vec![
        visual(8000),
        visual(2067),
        apply(ability_up(0, 2)),
        apply(ability_up(1, 2)),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![
                    d("RemoveEffectByID", vec![who(), E::I(8000)]),
                    // Any type counts.
                    d("RemoveEffectByID", vec![who(), E::I(1)]),
                ]),
            ],
        ),
    ]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    assert_eq!(visuals(&w), vec![8000, 2067]);
    use_common::run(&mut w, 60);
    assert_eq!(visuals(&w), vec![2067]);
    assert_eq!(others(&w), vec![vec![0, 2]]);
}

#[test]
fn remove_effect_by_exact_match_takes_the_same_type_with_the_same_first_two_numbers() {
    let m = base(vec![
        apply(ability_up(0, 2)),
        apply(ability_up(0, 3)),
        visual(1001),
        visual(1002),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![
                    d("RemoveEffectByExactMatch", vec![who(), ability_up(0, 3)]),
                    d(
                        "RemoveEffectByExactMatch",
                        vec![who(), call("EffectVisualEffect", vec![E::I(1002)])],
                    ),
                    // No such effect: nothing goes.
                    d("RemoveEffectByExactMatch", vec![who(), ability_up(1, 3)]),
                ]),
            ],
        ),
    ]);
    let mut w = world(&m);
    use_common::run(&mut w, 3);
    assert_eq!(others(&w).len(), 2);
    use_common::run(&mut w, 60);
    assert_eq!(others(&w), vec![vec![0, 2]]);
    assert_eq!(visuals(&w), vec![1001]);
}

// ---- transit ------------------------------------------------------------------------

fn transit_modules(load: Vec<St>) -> (TestModule, TestModule) {
    let mut a = transition_common::module_a();
    link(&mut a, "TriggerList", 0, MOD_B, WP_B_IN, 2);
    a.k2_script("k2_load", load);
    a.on_module_load("k2_load");
    (a, transition_common::module_b())
}

fn walk_into_the_trigger(w: &mut World, ticks: u64) -> Vec<CoreEvent> {
    let (mut events, _) = w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: transition_common::player(),
            target: Position::new(5_000, 1_500, 0),
        },
    )]);
    for _ in 0..ticks {
        events.extend(w.step(&[]).0);
    }
    events
}

/// The switch refuses the map's return button and nothing
/// else.
#[test]
fn a_disabled_transit_leaves_transition_triggers_working() {
    let (a, b) = transit_modules(vec![d("SetDisableTransit", vec![E::I(1)])]);
    let mut w = transition_common::world(&a, &b);
    w.step(&[]);
    assert!(w.transit_disabled());
    assert!(!w.return_button_shown());
    let events = walk_into_the_trigger(&mut w, 1_200);
    assert_eq!(transition_common::changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(MOD_B));
}

/// The switch starts as the area is authored, and a script
/// may turn it off.
#[test]
fn the_transit_switch_starts_as_the_area_is_authored() {
    let authored = |load: Vec<St>| {
        let (mut a, b) = transit_modules(load);
        a.set(
            &crate::scripts_common::are_file(),
            "DisableTransit",
            cotoroid_formats::gff::Value::Byte(1),
        );
        let mut w = transition_common::world(&a, &b);
        w.step(&[]);
        w
    };
    let mut w = authored(vec![]);
    assert!(w.transit_disabled());
    let events = walk_into_the_trigger(&mut w, 1_200);
    assert_eq!(transition_common::changes(&events).len(), 1);
    assert!(!w.transit_disabled(), "the next area is not authored so");
    let w = authored(vec![d("SetDisableTransit", vec![E::I(0)])]);
    assert!(!w.transit_disabled());
}

#[test]
fn a_script_may_start_a_module_while_transit_is_disabled_and_the_next_area_starts_free() {
    let (a, b) = transit_modules(vec![
        d("SetDisableTransit", vec![E::I(1)]),
        d("StartNewModule", vec![s(MOD_B), s("WP_B_IN")]),
    ]);
    let mut w = transition_common::world(&a, &b);
    let (events, _) = w.step(&[]);
    assert_eq!(transition_common::changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert!(!w.transit_disabled(), "cleared with the area");
}

#[test]
fn the_transit_switch_is_saved() {
    let (a, b) = transit_modules(vec![d("SetDisableTransit", vec![E::I(1)])]);
    let mut w = transition_common::world(&a, &b);
    w.step(&[]);
    assert!(w.transit_disabled());
    let restored = round_trip(&a, &w);
    assert!(restored.transit_disabled());
}

// ---- research of 13 December ----------------------------------------------------------

/// The current Force points fall with the maximum, and do
/// not rise with it.
#[test]
fn a_wisdom_change_takes_force_points_but_gives_none() {
    let by = |amount: i32| {
        let m = base(vec![d(
            "AdjustCreatureAttributes",
            vec![pc(), E::I(4), E::I(amount)],
        )]);
        let mut w = use_common::load_with(&m, &use_common::spec(30, 10), 0);
        w.set_game_for_test(cotoroid_resources::GameId::K2);
        w.test_add_class(player(), 3);
        w.test_edit_sheet(player(), |s| {
            for c in &mut s.classes {
                c.level = c.level.max(4);
            }
            (s.force_points, s.max_force_points) = (30, 60);
        });
        use_common::run(&mut w, 2);
        let s = w.sheet(player()).unwrap();
        (s.force_points, s.max_force_points)
    };
    let (now, max) = by(4);
    assert_eq!(now, 30);
    assert!(max > 60, "{max}");
    let (now, max) = by(-4);
    assert!(max < 60, "{max}");
    assert_eq!(now, 30 - (60 - max));
}
