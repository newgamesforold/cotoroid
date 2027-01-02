// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Mines and traps (ADR-0030 amendment 3, `specs/traps.md`) on
//! the synthetic combat module with a synthetic `skills.2da` (rows: 0
//! computer use, 1 security, 2 repair, 3 demolitions, 4 stealth, 5
//! awareness, 6 persuade, 7 treat injury) and a three-row synthetic
//! `traps.2da` (row 1: a trap of the content with the script `syn_tr`; row
//! 2: a mine type with the script `syn_mine` and the kit `syn_kit`). Rolls
//! are forced with `force_trap_rolls`. A Demolitions check outside combat
//! rolls a fixed 20 and draws nothing, so the tests that
//! need a die put the player in combat with `force_in_combat`; the mine
//! search is `d10 + Awareness + 10`. Every number the content does
//! not give is provisional.

use crate::combat_common;
use crate::interact_common;
use crate::items_common;
use crate::perception_common;
use crate::scripts_common;
use crate::transition_common;
use crate::use_common;

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{ItemProp, PlayerSpec, World, determinism_hash};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, EntityKind, ItemId, PartyTactics, Position,
    QueueMode, RejectReason, SkillEffect, TrapRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{creature, player};
use interact_common::{move_object, num, plc};
use scripts_common::{E, TestModule, call, d, s, tag};
use use_common::*;

pub const DEMOLITIONS: i32 = 3;
const AWARENESS: i32 = 5;
pub const TRAP_KIT: i32 = 58;
pub const TRAP_PROP: i32 = 46;
const TOOLSET_TYPE: i32 = 1;
const MINE_TYPE: i32 = 2;
const BLAST_TYPE: i32 = 3;
const BLAST_OPEN_TYPE: i32 = 4;

pub fn skills_2da() -> Vec<u8> {
    let rows: Vec<Vec<String>> = [
        ("CompUse", "1"),
        ("Sec", "0"),
        ("Repair", "1"),
        ("Demo", "0"),
        ("Stealth", "0"),
        ("Aware", "1"),
        ("Persuade", "1"),
        ("Treat", "1"),
    ]
    .iter()
    .map(|(label, untrained)| {
        [
            label, "20", "21", "s0", untrained, "INT", "0", "1", "0", "S_X", "1", "1", "0", "****",
            "0", "****", "1", "1",
        ]
        .iter()
        .map(|v| (*v).to_owned())
        .collect()
    })
    .collect();
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let rows: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "description",
            "icon",
            "untrained",
            "keyability",
            "armorcheckpenalty",
            "allclassescanuse",
            "hostileskill",
            "constant",
            "aa_class",
            "aa_reco",
            "bb_class",
            "bb_reco",
            "cc_class",
            "cc_reco",
            "droidcanuse",
            "npccanuse",
        ],
        &rows,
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
                "T1", "syn_tr", "10", "10", "10", "1", "****", "****", "1", "****", "****",
            ],
            &[
                "T2", "syn_mine", "10", "12", "14", "1", "syn_kit", "****", "1", "v_mine", "snd",
            ],
            &[
                "T3",
                "syn_blast",
                "10",
                "12",
                "14",
                "1",
                "****",
                "****",
                "1",
                "v_mine",
                "snd",
            ],
            &[
                "T4",
                "syn_blast_open",
                "10",
                "12",
                "14",
                "1",
                "****",
                "****",
                "1",
                "v_mine",
                "snd",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

/// Distance the synthetic player's entry leaves the trap trigger, in metres.
fn trap_module() -> TestModule {
    let mut m = module();
    m.file("skills.2da", skills_2da());
    m.file("traps.2da", traps_2da());
    m.file(
        "syn_kit.uti",
        items_common::uti(
            "syn_kit",
            vec![
                ("BaseItem", Value::Int(TRAP_KIT)),
                ("Tag", items_common::tag_of("syn_kit")),
            ],
        ),
    );
    // The trap script of the content: records the type it read, hurts the
    // creature that entered by 9 and counts its runs.
    m.script(
        "syn_tr",
        vec![
            module_local(0, call("GetTrapBaseType", vec![E::SelfObj])),
            module_local(1, call("GetIsTrapped", vec![E::SelfObj])),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDamage", vec![E::I(9)]),
                    call("GetEnteringObject", vec![]),
                    E::F(0.0),
                ],
            ),
        ],
    );
    m.script(
        "syn_mine",
        vec![
            module_local(2, call("GetTrapBaseType", vec![E::SelfObj])),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDamage", vec![E::I(9)]),
                    call("GetEnteringObject", vec![]),
                    E::F(0.0),
                ],
            ),
        ],
    );
    // The blast of a content mine: a 3.3 m sphere around the mine, with the
    // line-of-sight flag TRUE or FALSE, marking each creature
    // it finds with its place in the list.
    for (name, los) in [("syn_blast", 1), ("syn_blast_open", 0)] {
        let found = |routine: &'static str, k: i32| {
            d(
                "SetLocalNumber",
                vec![
                    call(
                        routine,
                        vec![
                            E::I(4),
                            E::F(3.3),
                            call("GetLocation", vec![E::SelfObj]),
                            E::I(los),
                            E::I(1),
                            E::V(0.0, 0.0, 0.0),
                        ],
                    ),
                    E::I(0),
                    E::I(k),
                ],
            )
        };
        m.script(
            name,
            vec![
                found("GetFirstObjectInShape", 1),
                found("GetNextObjectInShape", 2),
                found("GetNextObjectInShape", 3),
                found("GetNextObjectInShape", 4),
            ],
        );
    }
    m.script(
        "syn_disarmed",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(6)])],
    );
    // The trigger is a trap of the content: found at 10, disarmed at 12.
    m.set("syn_t.utt", "TrapFlag", Value::Byte(1));
    m.set("syn_t.utt", "TrapType", Value::Byte(TOOLSET_TYPE as u8));
    m.set("syn_t.utt", "TrapDetectable", Value::Byte(1));
    m.set("syn_t.utt", "TrapDetectDC", Value::Byte(10));
    m.set("syn_t.utt", "TrapDisarmable", Value::Byte(1));
    m.set("syn_t.utt", "DisarmDC", Value::Byte(12));
    m.set("syn_t.utt", "TrapOneShot", Value::Byte(1));
    m.set("syn_t.utt", "Faction", Value::Word(1));
    m.hook("syn_t.utt", "OnDisarm", "syn_disarmed");
    m
}

fn player_spec(demolitions: i32, awareness: i32) -> PlayerSpec {
    let mut p = spec(10, 0);
    p.skills = vec![(DEMOLITIONS, demolitions), (AWARENESS, awareness)];
    p
}

fn load_traps(m: &TestModule, demolitions: i32, awareness: i32) -> World {
    load_with(m, &player_spec(demolitions, awareness), 0)
}

fn player_at(world: &World) -> Position {
    world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("the player")
        .position
}

/// Moves the trap trigger so that its unit square is `dx` metres east of the
/// player's entry (its middle is half a metre further).
fn trigger_east(m: &mut TestModule, dx: f32) {
    let probe = load_traps(m, 1, 1);
    let p = player_at(&probe);
    #[allow(clippy::cast_precision_loss)]
    let (x, y) = (p.x_mm as f32 / 1000.0, p.y_mm as f32 / 1000.0);
    move_object(m, "TriggerList", 0, x + dx, y - 0.5);
}

/// Keeps the hostile creature out of the way.
fn creature_away(m: &mut TestModule) {
    move_object(m, "Creature List", 0, 40.0, 40.0);
}

fn trap_entity(world: &World) -> EntityId {
    *world
        .traps()
        .traps
        .iter()
        .find(|(_, t)| !t.laid)
        .map(|(id, _)| id)
        .expect("a trap of the content")
}

/// Whether the object is out of the world (a script finds it no more).
fn gone(world: &World, id: EntityId) -> bool {
    world.snapshot().entities.iter().all(|e| e.id != id)
}

fn mine_entity(world: &World) -> Option<EntityId> {
    world
        .traps()
        .traps
        .iter()
        .find(|(_, t)| t.laid)
        .map(|(id, _)| *id)
}

fn disarm(target: EntityId) -> CoreCommand {
    CoreCommand::DisarmTrap {
        actor: player(),
        target,
        queue: QueueMode::Replace,
    }
}

fn recover(target: EntityId) -> CoreCommand {
    CoreCommand::RecoverTrap {
        actor: player(),
        target,
        queue: QueueMode::Replace,
    }
}

fn set_trap(item: ItemId) -> CoreCommand {
    CoreCommand::SetTrap {
        actor: player(),
        item,
        queue: QueueMode::Replace,
    }
}

fn kit(world: &mut World, trap_type: i32) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_KIT".into(),
            base_item: TRAP_KIT,
            stack_size: 2,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: TRAP_PROP,
                subtype: trap_type,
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
            location: ItemLocation::Inventory(player()),
        })
        .expect("the player holds items")
}

fn refusal(outcome: CommandOutcome) -> TrapRefusal {
    match rejected(outcome) {
        RejectReason::CannotTrap(r) => r,
        other => panic!("not a trap refusal: {other:?}"),
    }
}

fn used(events: &[CoreEvent]) -> Vec<(Option<u32>, i32, i32, SkillEffect)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SkillUsed {
                roll,
                bonus,
                dc,
                effect,
                ..
            } => Some((*roll, *bonus, *dc, *effect)),
            _ => None,
        })
        .collect()
}

fn detected(events: &[CoreEvent]) -> Vec<(EntityId, EntityId, u32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::TrapDetected {
                trap,
                detector,
                roll,
                dc,
                ..
            } => Some((*trap, *detector, *roll, *dc)),
            _ => None,
        })
        .collect()
}

fn fired(events: &[CoreEvent]) -> Vec<(EntityId, Option<EntityId>, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::TrapTriggered {
                trap,
                victim,
                base_type,
                ..
            } => Some((*trap, *victim, *base_type)),
            _ => None,
        })
        .collect()
}

fn searched(world: &World) -> u64 {
    world
        .traps()
        .stats
        .counts
        .get("searched")
        .copied()
        .unwrap_or(0)
}

/// A module whose trap is 3 m away (found by the far search), the creature
/// out of the way; the trap is found by forcing a high roll.
fn found_trap_world(demolitions: i32) -> (World, EntityId) {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let mut world = load_traps(&m, demolitions, 5);
    world.force_trap_rolls([20]);
    let events = run(&mut world, 10);
    assert_eq!(detected(&events).len(), 1, "found");
    let trap = trap_entity(&world);
    (world, trap)
}

// ---- content ----------------------------------------------------------------------

#[test]
fn the_load_reads_the_trap_fields_and_counts_their_structure() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let loaded = m.load(cotoroid_core::script::ScriptMode::Strict);
    let d = &loaded.report.use_actions.trap_detail;
    assert_eq!(d.total, 1);
    assert_eq!((d.detectable, d.disarmable, d.one_shot), (1, 1, 1));
    assert_eq!(d.with_faction, 1);
    assert_eq!(d.by_type.get(&TOOLSET_TYPE), Some(&1));
    assert_eq!(d.detect_dc, Some((10, 10)));
    assert_eq!(d.disarm_dc, Some((12, 12)));
    let world = loaded.world;
    assert_eq!(world.traps().rows.len(), 5, "the table is read");
    let info = world.trap_info(trap_entity(&world)).expect("read");
    assert_eq!(info.trap_type, TOOLSET_TYPE);
    assert!(info.armed && !info.flagged && !info.laid);
    assert_eq!((info.detect_dc, info.disarm_dc), (10, 12));
    // A world without trap content keeps the state out of its checkpoint.
    let plain = load(&module());
    assert!(plain.traps().is_default());
}

// ---- detect -----------------------------------------------------------------------

#[test]
fn a_party_member_in_range_finds_the_trap_and_the_snapshot_lists_it() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let mut world = load_traps(&m, 1, 5);
    assert!(world.snapshot().traps.is_empty());
    world.force_trap_rolls([20]);
    let events = run(&mut world, 10);
    let found = detected(&events);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, player());
    assert_eq!(found[0].2, 10, "a forced 20 is clamped to the d10");
    assert_eq!(found[0].3, 10, "the trap's DC alone: distance adds nothing");
    let snap = world.snapshot();
    assert_eq!(snap.traps.len(), 1);
    assert_eq!(snap.traps[0].base_type, TOOLSET_TYPE);
    assert!(snap.traps[0].disarmable && !snap.traps[0].laid);
    assert!(world.trap_seen(trap_entity(&world)));
    // Found once: no more searches of it.
    let n = searched(&world);
    run(&mut world, 30);
    assert_eq!(searched(&world), n);
}

/// A world whose trap (DC no roll reaches) lies `metres` east of the entry,
/// the player standing idle, or held in combat (the short tier) when `moving`.
fn search_counter(metres: f32, moving: bool, ticks: u64) -> u64 {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, metres);
    m.set("syn_t.utt", "TrapDetectDC", Value::Byte(120));
    let mut world = load_traps(&m, 1, 0);
    if moving {
        world.force_in_combat(player());
    }
    run(&mut world, ticks);
    searched(&world)
}

#[test]
fn a_standing_creature_searches_every_tenth_of_a_second() {
    assert_eq!(search_counter(3.0, false, 60), 10, "6 ticks apart");
    assert_eq!(search_counter(3.0, false, 120), 20);
}

#[test]
fn a_creature_on_the_move_searches_every_three_seconds() {
    // 3 s (180 ticks).
    assert_eq!(search_counter(2.0, true, 179), 0);
    assert_eq!(search_counter(2.0, true, 270), 1);
    assert_eq!(search_counter(2.0, true, 540), 3);
}

#[test]
fn the_moving_reach_is_three_metres_and_the_standing_reach_twenty() {
    // The middle of the trap is half a metre past the trigger's west edge.
    assert!(search_counter(2.0, true, 200) > 0, "2.5 m: inside 3 m");
    assert_eq!(search_counter(3.0, true, 200), 0, "3.5 m: beyond 3 m");
    assert!(search_counter(18.0, false, 20) > 0, "18.5 m: inside 20 m");
    assert_eq!(search_counter(20.0, false, 20), 0, "20.5 m: beyond 20 m");
}

#[test]
fn a_walking_creature_uses_the_short_tier() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 8.0);
    m.set("syn_t.utt", "TrapDetectDC", Value::Byte(120));
    let mut world = load_traps(&m, 1, 0);
    // Walking: the trap stays beyond 3 m for the whole second, so there is
    // no search at all while the standing tier would have made ten.
    let (o, _) = send(
        &mut world,
        1,
        CoreCommand::Steer {
            actor: player(),
            heading: cotoroid_protocol::Facing(0),
            gait: cotoroid_protocol::Gait::Walk,
        },
    );
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    run(&mut world, 60);
    assert_eq!(searched(&world), 0, "on the move the reach is 3 m");
}

#[test]
fn the_search_dice_are_seeded_and_replay_identically() {
    let run_once = |seed: u64| {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 3.0);
        let mut world = load_with(&m, &player_spec(1, 5), seed);
        let events = run(&mut world, 10);
        (detected(&events), searched(&world))
    };
    assert_eq!(run_once(7), run_once(7));
}

/// The Awareness value of the test player (ranks plus the key ability's
/// modifier).
fn awareness_value() -> i32 {
    let world = load_traps(&trap_module(), 1, 5);
    world.skill_value(player(), AWARENESS).expect("value")
}

/// The found events of one passive search of a trap `metres` east, with the
/// trap's DC set to `dc`, Awareness 5 ranks and the first die forced to
/// `face`.
fn search_at(metres: f32, dc: i32, face: u32) -> Vec<(EntityId, EntityId, u32, i32)> {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, metres);
    m.set(
        "syn_t.utt",
        "TrapDetectDC",
        Value::Byte(u8::try_from(dc).expect("a small DC")),
    );
    let mut world = load_traps(&m, 1, 5);
    world.force_trap_rolls([face]);
    detected(&run(&mut world, 10))
}

#[test]
fn the_mine_search_is_d10_plus_awareness_plus_ten_at_its_boundary() {
    // The total is d10 + Awareness + 10 (the placeholder). The DC is the
    // trap's alone.
    let top = awareness_value() + 10 + 10;
    let found = search_at(3.0, top, 10);
    assert_eq!(found.len(), 1, "10 + Awareness + 10 reaches DC {top}");
    assert_eq!((found[0].2, found[0].3), (10, top));
    assert!(
        search_at(3.0, top, 9).is_empty(),
        "one face less misses DC {top}"
    );
    // The lowest face just reaches DC (Awareness + 11), not one more.
    let low = awareness_value() + 10 + 1;
    assert_eq!(search_at(3.0, low, 1).len(), 1);
    assert!(search_at(3.0, low + 1, 1).is_empty());
    // A forced face above the die is clamped to it: a d10, not a d20.
    assert_eq!(search_at(3.0, top, 20)[0].2, 10);
}

#[test]
fn the_mine_search_event_carries_the_awareness_and_the_ten() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let mut world = load_traps(&m, 1, 5);
    world.force_trap_rolls([10]);
    let events = run(&mut world, 10);
    let bonus = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::TrapDetected { bonus, .. } => Some(*bonus),
            _ => None,
        })
        .expect("found");
    assert_eq!(
        bonus,
        awareness_value() + 10,
        "Awareness plus the ten out of combat"
    );
}

/// The ten belongs to the standing tier; a searcher in
/// combat is not standing idle and rolls `d10 + Awareness` alone.
#[test]
fn a_searcher_in_combat_has_no_ten_point_bonus() {
    let search = |dc: i32, in_combat: bool| {
        let mut m = trap_module();
        creature_away(&mut m);
        // 2.5 m: inside the short tier's 3 m too.
        trigger_east(&mut m, 2.0);
        m.set(
            "syn_t.utt",
            "TrapDetectDC",
            Value::Byte(u8::try_from(dc).expect("a small DC")),
        );
        let mut world = load_traps(&m, 1, 5);
        if in_combat {
            world.force_in_combat(player());
        }
        world.force_trap_rolls([10]);
        detected(&run(&mut world, 200))
    };
    // A face of 10 against Awareness + 20: found only with the ten.
    let dc = awareness_value() + 20;
    assert_eq!(search(dc, false).len(), 1, "out of combat");
    assert!(search(dc, true).is_empty(), "in combat: no ten");
    // Against Awareness + 10 the face alone is enough in combat.
    let found = search(awareness_value() + 10, true);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].3, awareness_value() + 10);
}

#[test]
fn distance_no_longer_raises_the_mine_search_dc() {
    // The same face and DC decide the first search at 5.5 m and at 3 m; the
    // old rule added one to the DC per 2 m.
    let top = awareness_value() + 10 + 10;
    for metres in [3.0_f32, 4.0, 5.5] {
        let found = search_at(metres, top, 10);
        assert_eq!(found.len(), 1, "{metres} m");
        assert_eq!(found[0].3, top, "{metres} m: the DC is the trap's alone");
        assert!(search_at(metres, top, 9).is_empty(), "{metres} m");
    }
}

/// The world of [`search_counter`] standing idle, with the wall of
/// `perception_common` (on `x = 3.5 m`, `y` 0 to 3 m) when `walled`.
fn search_counter_walled(metres: f32, walled: bool, ticks: u64) -> (World, u64) {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, metres);
    m.set("syn_t.utt", "TrapDetectDC", Value::Byte(120));
    if walled {
        m.file("surfacemat.2da", perception_common::surfacemat());
        m.file("syn_r0.wok", perception_common::room0_with_wall());
    }
    let mut world = load_traps(&m, 1, 0);
    run(&mut world, ticks);
    let n = searched(&world);
    (world, n)
}

#[test]
fn a_trap_behind_a_wall_is_not_searched_owner_2026_12_05() {
    // The player stands at (0.5, 0.5); the trap's middle is 6.5 m east, past
    // the wall on x = 3.5 m. Within the standing reach either way.
    let (_, n_open) = search_counter_walled(6.0, false, 60);
    assert_eq!(n_open, 10, "no wall: searched every 6 ticks");
    let (walled, n_walled) = search_counter_walled(6.0, true, 60);
    assert_eq!(n_walled, 0, "the wall hides the trap");
    assert_eq!(
        walled.traps().stats.counts.get("search_unseen").copied(),
        Some(10),
        "each search the wall stopped is counted"
    );
    assert!(!walled.trap_seen(trap_entity(&walled)));
    // On the near side of the wall the search goes on.
    let (_, n_near) = search_counter_walled(1.5, true, 60);
    assert_eq!(n_near, 10, "2 m, in front of the wall");
}

// ---- disarm -----------------------------------------------------------------------

#[test]
fn a_demolitions_check_disarms_a_found_trap_and_it_no_longer_fires() {
    let (mut world, trap) = found_trap_world(3);
    let draws = world.traps().draws;
    let (o, mut events) = send(&mut world, 1, disarm(trap));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(&mut world, 600));
    let u = used(&events);
    assert_eq!(u.len(), 1, "the leader walks up and tries once");
    assert_eq!(u[0].0, Some(20), "fixed 20 outside combat");
    assert_eq!(world.traps().draws, draws, "no die drawn");
    assert_eq!(u[0].2, 12, "the trap's DisarmDC");
    assert_eq!(u[0].3, SkillEffect::TrapDisarmed);
    assert!(!world.is_trapped(trap));
    assert!(world.snapshot().traps.is_empty());
    assert_eq!(num(&world, "syn_num"), Some(6), "OnDisarm ran");
    assert!(gone(&world, trap), "the mine is removed");
    assert!(fired(&events).is_empty(), "walking onto it fires nothing");
}

#[test]
fn disarm_refusals() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let trap = trap_entity(&world);
    // Not found yet.
    let (o, _) = send(&mut world, 1, disarm(trap));
    assert_eq!(refusal(o), TrapRefusal::NotDetected);
    // Not a trap.
    let (o, _) = send(&mut world, 2, disarm(creature()));
    assert_eq!(refusal(o), TrapRefusal::NotATrap);
    let (o, _) = send(&mut world, 3, disarm(plc()));
    assert_eq!(refusal(o), TrapRefusal::NotATrap);
    // No kit to recover from a type without one.
    let (o, _) = send(&mut world, 4, recover(trap));
    assert_eq!(refusal(o), TrapRefusal::NotDetected);
    // Untrained: the synthetic Demolitions cannot be used without ranks.
    let (mut world, trap) = found_trap_world(0);
    assert!(world.demolitions_untrained(player()));
    let (o, _) = send(&mut world, 1, disarm(trap));
    assert_eq!(refusal(o), TrapRefusal::Untrained);
    assert!(!found_trap_world(1).0.demolitions_untrained(player()));
    // Found but not disarmable.
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    m.set("syn_t.utt", "TrapDisarmable", Value::Byte(0));
    let mut world = load_traps(&m, 3, 5);
    world.force_trap_rolls([20]);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    let (o, _) = send(&mut world, 1, disarm(trap));
    assert_eq!(refusal(o), TrapRefusal::NotDisarmable);
    assert!(!world.snapshot().traps[0].disarmable);
}

#[test]
fn a_plain_failure_leaves_the_trap_armed_and_a_bad_one_sets_it_off() {
    let (mut world, trap) = found_trap_world(3);
    // A die is only rolled in combat.
    world.force_in_combat(player());
    let bonus = world.skill_value(player(), DEMOLITIONS).expect("value");
    // A miss by two: nothing happens, the trap stays, the attempt can be repeated.
    let roll = u32::try_from(12 - bonus - 2).expect("a small bonus");
    assert!((2..20).contains(&roll), "bonus {bonus}");
    world.force_trap_rolls([roll]);
    let (_, mut events) = send(&mut world, 1, disarm(trap));
    events.extend(run(&mut world, 600));
    assert_eq!(used(&events)[0].3, SkillEffect::Failed);
    assert!(world.is_trapped(trap));
    assert!(fired(&events).is_empty());
    // A natural 1 alone is no bad failure now: the trap stays.
    world.force_trap_rolls([1]);
    let (_, mut events) = send(&mut world, 2, disarm(trap));
    events.extend(run(&mut world, 300));
    assert_eq!(used(&events)[0].3, SkillEffect::Failed);
    assert!(world.is_trapped(trap));
    // A bad one (a total more than ten under the DC) fires the trap with the
    // actor as the victim.
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let bonus = load_traps(&m, 3, 5)
        .skill_value(player(), DEMOLITIONS)
        .expect("value");
    let dc = u8::try_from(bonus + 15).expect("small");
    m.set("syn_t.utt", "DisarmDC", Value::Byte(dc));
    let mut world = load_traps(&m, 3, 5);
    world.force_trap_rolls([20]);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    world.force_in_combat(player());
    world.force_trap_rolls([4]);
    let (_, mut events) = send(&mut world, 1, disarm(trap));
    events.extend(run(&mut world, 600));
    assert_eq!(used(&events)[0].3, SkillEffect::TrapSetOff);
    assert_eq!(fired(&events), vec![(trap, Some(player()), TOOLSET_TYPE)]);
    assert_eq!(module_slot(&world, 0), TOOLSET_TYPE as i8, "its script ran");
    assert!(!world.is_trapped(trap), "a one-shot trap is spent");
}

// ---- recover ----------------------------------------------------------------------

#[test]
fn recover_is_harder_than_disarm_and_gives_the_kit_back() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    // The trap is of the mine type: the kit of its row comes back.
    m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
    let mut world = load_traps(&m, 3, 5);
    world.force_trap_rolls([20]);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    world.force_in_combat(player());
    let bonus = world.skill_value(player(), DEMOLITIONS).expect("value");
    // Enough to disarm (DC 12) but not to recover (DC 22), by less than the bad
    // margin (a total of 17 to 21).
    assert!(bonus >= 2, "a 20 must reach DC 22 (bonus {bonus})");
    let roll = u32::try_from(19 - bonus).expect("a small bonus");
    assert!((2..20).contains(&roll), "bonus {bonus}");
    world.force_trap_rolls([roll, 20]);
    let (_, mut events) = send(&mut world, 1, recover(trap));
    events.extend(run(&mut world, 600));
    let u = used(&events);
    assert_eq!(u[0].2, 12 + 10, "harder than the disarm");
    assert_eq!(u[0].3, SkillEffect::Failed);
    assert!(world.is_trapped(trap));
    let (_, mut events) = send(&mut world, 2, recover(trap));
    events.extend(run(&mut world, 300));
    assert_eq!(used(&events)[0].3, SkillEffect::TrapRecovered);
    assert!(!world.is_trapped(trap));
    let held = world
        .inventory_of(player())
        .iter()
        .filter(|i| {
            world
                .item(**i)
                .is_some_and(|it| it.template.as_deref() == Some("syn_kit"))
        })
        .count();
    assert_eq!(held, 1, "the kit is in the pack");
}

/// The tick of the `SkillUsed` event among `events` (first step is tick 1 of
/// the run that follows the command).
fn used_at(events: &[CoreEvent]) -> Option<u64> {
    events.iter().find_map(|e| match e {
        CoreEvent::SkillUsed { tick, .. } => Some(tick.0),
        _ => None,
    })
}

#[test]
fn disable_and_recover_wait_four_and_a_half_seconds_in_reach() {
    for op in [false, true] {
        let mut m = trap_module();
        creature_away(&mut m);
        // Already in reach: the wait is all there is.
        trigger_east(&mut m, 0.5);
        m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
        let mut world = load_traps(&m, 8, 5);
        world.force_trap_rolls([20]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        let cmd = if op { recover(trap) } else { disarm(trap) };
        let (_, first) = send(&mut world, 1, cmd);
        let started = world.tick().0;
        assert!(used_at(&first).is_none());
        let early = run(&mut world, 260);
        assert!(used(&early).is_empty(), "still working at 4.3 s");
        assert!(world.is_trapped(trap));
        let late = run(&mut world, 30);
        let at = used_at(&late).expect("resolved");
        assert!(
            (started + 268..=started + 275).contains(&at),
            "resolved at {at} after start {started}"
        );
        assert!(!world.is_trapped(trap), "{op}");
    }
}

#[test]
fn a_recovered_mine_gives_exactly_one_kit_and_is_removed() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 0.5);
    m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
    let mut world = load_traps(&m, 8, 5);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    let (_, mut events) = send(&mut world, 1, recover(trap));
    events.extend(run(&mut world, 400));
    assert_eq!(used(&events)[0].3, SkillEffect::TrapRecovered);
    assert!(!world.is_trapped(trap));
    assert!(world.snapshot().traps.is_empty(), "the mine is gone");
    let kits = world
        .inventory_of(player())
        .iter()
        .filter(|i| {
            world
                .item(**i)
                .is_some_and(|it| it.template.as_deref() == Some("syn_kit"))
        })
        .map(|i| world.item(*i).unwrap().stack_size)
        .sum::<u32>();
    assert_eq!(kits, 1, "exactly one kit");
}

#[test]
fn a_replaced_queue_drops_the_staged_disarm_unresolved() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 0.5);
    let mut world = load_traps(&m, 8, 5);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    let _ = send(&mut world, 1, disarm(trap));
    run(&mut world, 100);
    // Provisional: an interruption drops it with no check and no cost.
    let (o, _) = send(
        &mut world,
        2,
        CoreCommand::Steer {
            actor: player(),
            heading: cotoroid_protocol::Facing(0),
            gait: cotoroid_protocol::Gait::Walk,
        },
    );
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    let ev = run(&mut world, 400);
    assert!(used(&ev).is_empty());
    assert!(world.is_trapped(trap));
}

#[test]
fn a_type_without_a_kit_cannot_be_recovered() {
    let (mut world, trap) = found_trap_world(3);
    let (o, _) = send(&mut world, 1, recover(trap));
    assert_eq!(refusal(o), TrapRefusal::NotRecoverable);
}

// ---- set --------------------------------------------------------------------------

#[test]
fn laying_a_mine_spends_a_kit_and_makes_a_trap_of_the_party() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let (o, mut events) = send(&mut world, 1, set_trap(item));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(&mut world, 130));
    let u = used(&events);
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].2, 10, "the row's setdc");
    let SkillEffect::MineLaid { trap } = u[0].3 else {
        panic!("not laid: {:?}", u[0].3);
    };
    assert_eq!(
        world.item(item).map(|i| i.stack_size),
        Some(1),
        "one kit spent"
    );
    assert_eq!(mine_entity(&world), Some(trap));
    let info = world.trap_info(trap).expect("the mine");
    assert!(info.laid && info.armed && info.flagged);
    assert_eq!(info.creator, Some(player()));
    assert_eq!((info.detect_dc, info.disarm_dc), (12, 14), "the row's mods");
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::ObjectCreated { descriptor, creator, .. }
                if descriptor.id == trap
                    && descriptor.kind == EntityKind::Trigger
                    && descriptor.model.as_deref() == Some("v_mine")
                    && *creator == Some(player())
        )),
        "announced with the row's model"
    );
    let snap = world.snapshot();
    assert!(snap.traps.iter().any(|t| t.entity == trap && t.laid));
    let at = player_at(&world);
    assert_eq!(
        snap.entities
            .iter()
            .find(|e| e.id == trap)
            .map(|e| e.position),
        Some(at)
    );
}

#[test]
fn set_refusals_and_a_failed_set_keep_the_kit() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    // A kit for a row the table lacks, and an item that is no kit.
    let bad_row = kit(&mut world, 9);
    let (o, _) = send(&mut world, 1, set_trap(bad_row));
    assert_eq!(refusal(o), TrapRefusal::WrongItem);
    let (o, _) = send(&mut world, 2, set_trap(ItemId(9_999)));
    assert_eq!(refusal(o), TrapRefusal::WrongItem);
    // A miss by a little keeps the kit and lays nothing.
    let item = kit(&mut world, MINE_TYPE);
    world.force_in_combat(player());
    let bonus = world.skill_value(player(), DEMOLITIONS).expect("value");
    let roll = u32::try_from(10 - bonus - 2).expect("a small bonus");
    assert!((2..20).contains(&roll), "bonus {bonus}");
    world.force_trap_rolls([roll]);
    let (_, mut events) = send(&mut world, 3, set_trap(item));
    events.extend(run(&mut world, 130));
    assert_eq!(used(&events)[0].3, SkillEffect::Failed);
    assert_eq!(world.item(item).map(|i| i.stack_size), Some(2));
    assert!(mine_entity(&world).is_none());
    // Untrained.
    let mut world = load_traps(&m, 0, 5);
    let item = kit(&mut world, MINE_TYPE);
    let (o, _) = send(&mut world, 1, set_trap(item));
    assert_eq!(refusal(o), TrapRefusal::Untrained);
}

#[test]
fn a_bad_failure_to_set_spends_the_kit_and_sets_the_mine_off_at_the_actor() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let before = hp(&world, player());
    world.force_in_combat(player());
    world.force_trap_rolls([1]);
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    let more = run(&mut world, 130);
    events.extend(more.iter().cloned());
    assert_eq!(used(&events)[0].3, SkillEffect::TrapSetOff);
    assert_eq!(world.item(item).map(|i| i.stack_size), Some(1));
    assert_eq!(fired(&events).len(), 1);
    assert!(
        hp(&world, player()) < before,
        "the mine's script hurt the actor"
    );
    let _ = more;
}

// ---- trigger ----------------------------------------------------------------------

#[test]
fn a_hostile_walking_into_a_set_mine_fires_it_once_and_the_mine_is_gone() {
    let mut m = trap_module();
    trigger_east(&mut m, 25.0);
    // The hostile creature stands 1.5 m east of the entry, inside the mine's
    // square once it is laid there.
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let creature_before = hp(&world, creature());
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    events.extend(run(&mut world, 130));
    let mine = mine_entity(&world).or_else(|| {
        events.iter().find_map(|e| match e {
            CoreEvent::SkillUsed {
                effect: SkillEffect::MineLaid { trap },
                ..
            } => Some(*trap),
            _ => None,
        })
    });
    let mine = mine.expect("laid");
    let f = fired(&events);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0], (mine, Some(creature()), MINE_TYPE));
    assert!(
        hp(&world, creature()) < creature_before,
        "its script hurt the victim"
    );
    assert_eq!(module_slot(&world, 2), MINE_TYPE as i8);
    assert!(!world.contains(mine), "a spent mine is destroyed");
    assert!(world.snapshot().traps.is_empty());
    // And it does not fire again.
    assert!(fired(&run(&mut world, 30)).is_empty());
}

#[test]
fn the_party_does_not_set_off_its_own_mine() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    events.extend(run(&mut world, 190));
    let mine = mine_entity(&world).expect("laid");
    assert!(fired(&events).is_empty());
    assert!(
        world.is_trapped(mine),
        "the actor stands in it and it holds"
    );
}

#[test]
fn a_trap_of_the_content_fires_when_the_party_enters_and_a_one_shot_is_spent() {
    let mut m = trap_module();
    creature_away(&mut m);
    // The trigger covers the player's entry: the player is placed inside.
    trigger_east(&mut m, -0.5);
    let mut world = load_traps(&m, 3, 5);
    let trap = trap_entity(&world);
    let events = run(&mut world, 5);
    let f = fired(&events);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0].1, Some(player()));
    assert_eq!(f[0].2, TOOLSET_TYPE);
    assert_eq!(module_slot(&world, 0), TOOLSET_TYPE as i8);
    assert_eq!(module_slot(&world, 1), 1, "armed while its script runs");
    assert!(!world.is_trapped(trap), "TrapOneShot spends it");
    assert!(gone(&world, trap), "the mine is removed");
}

#[test]
fn a_trap_that_is_not_one_shot_stays_armed() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, -0.5);
    m.set("syn_t.utt", "TrapOneShot", Value::Byte(0));
    let mut world = load_traps(&m, 3, 5);
    run(&mut world, 5);
    assert!(world.is_trapped(trap_entity(&world)));
    assert!(!gone(&world, trap_entity(&world)), "it fires again");
}

#[test]
fn the_object_s_own_trap_script_runs_in_place_of_the_table_s() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, -0.5);
    m.script(
        "syn_own",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(8)])],
    );
    m.hook("syn_t.utt", "OnTrapTriggered", "syn_own");
    let mut world = load_traps(&m, 3, 5);
    run(&mut world, 5);
    assert_eq!(num(&world, "syn_num"), Some(8));
    assert_eq!(module_slot(&world, 0), 0, "the table's script did not run");
}

// ---- routines ---------------------------------------------------------------------

#[test]
fn the_trap_routines_answer_from_the_trap_data() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    // Out of reach of any search (d10 + 0 + 10 at most 20), so it is unfound
    // when the probe runs.
    m.set("syn_t.utt", "TrapDetectDC", Value::Byte(30));
    let trap = tag("SYN_TRIG");
    let on_trap = |slot: i32, e: E| d("SetLocalNumber", vec![tag("SYN_TRIG"), E::I(slot), e]);
    m.script(
        "syn_probe",
        vec![
            module_local(0, call("GetTrapDetectDC", vec![trap.clone()])),
            module_local(1, call("GetTrapDisarmDC", vec![trap.clone()])),
            module_local(2, call("GetTrapDisarmable", vec![trap.clone()])),
            module_local(3, call("GetTrapDetectable", vec![trap.clone()])),
            module_local(4, call("GetTrapOneShot", vec![trap.clone()])),
            module_local(5, call("GetTrapBaseType", vec![trap.clone()])),
            module_local(6, call("GetIsTrapped", vec![trap.clone()])),
            module_local(7, call("GetTrapFlagged", vec![trap.clone()])),
            on_trap(0, call("GetTrapDetectedBy", vec![trap.clone(), pc()])),
            on_trap(
                1,
                call(
                    "GetIsObjectValid",
                    vec![call("GetTrapCreator", vec![trap.clone()])],
                ),
            ),
            on_trap(2, call("SetTrapDetectedBy", vec![trap.clone(), pc()])),
            on_trap(3, call("GetTrapFlagged", vec![trap.clone()])),
            on_trap(4, call("GetTrapDetectedBy", vec![trap.clone(), pc()])),
            on_trap(
                5,
                call(
                    "GetIsObjectValid",
                    vec![call("GetNearestTrapToObject", vec![pc(), E::I(1)])],
                ),
            ),
            on_trap(
                6,
                call(
                    "GetIsObjectValid",
                    vec![call("GetLastTrapDetected", vec![pc()])],
                ),
            ),
            d("SetTrapDisabled", vec![trap.clone()]),
            on_trap(7, call("GetIsTrapped", vec![trap])),
        ],
    );
    m.on_module_load("syn_probe");
    let mut world = load_traps(&m, 3, 0);
    run(&mut world, 2);
    let slots: Vec<i8> = (0..8).map(|i| module_slot(&world, i)).collect();
    assert_eq!(slots, vec![30, 12, 1, 1, 1, 1, 1, 0], "{slots:?}");
    let id = trap_entity(&world);
    let on: Vec<i8> = (0..8u8)
        .map(|i| {
            world
                .scripts()
                .and_then(|s| s.objects.get(&id))
                .and_then(|o| o.locals.numbers.get(&i).copied())
                .unwrap_or(0)
        })
        .collect();
    // Not detected, no creator; then detected, flagged, nearest and last
    // found; then disabled.
    assert_eq!(on, vec![0, 0, 1, 1, 1, 1, 1, 0], "{on:?}");
    assert!(!world.is_trapped(id), "disabled");
}

#[test]
fn a_script_can_recover_a_trap_with_actionuseskill_and_the_sub_skill() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
    m.script(
        "syn_assign",
        vec![
            d("SetTrapDetectedBy", vec![tag("SYN_TRIG"), pc()]),
            d(
                "AssignCommand",
                vec![
                    pc(),
                    scripts_common::act(vec![d(
                        "ActionUseSkill",
                        vec![E::I(DEMOLITIONS), tag("SYN_TRIG"), E::I(101), E::Invalid],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_assign");
    let mut world = load_traps(&m, 3, 5);
    let events = run(&mut world, 600);
    let u = used(&events);
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].3, SkillEffect::TrapRecovered);
}

// ---- fixed 20 outside combat, d20 in combat -----------------------

#[test]
fn outside_combat_demolitions_use_a_fixed_twenty_and_draw_nothing() {
    for seed in [1_u64, 2, 3] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 3.0);
        // The mine type: a recover gives the kit back.
        m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
        let mut world = load_with(&m, &player_spec(3, 5), seed);
        world.force_trap_rolls([20]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        assert!(!world.in_combat(player()));
        // A forced 1 is never consumed: nothing is rolled.
        world.force_trap_rolls([1]);
        let draws = world.traps().draws;
        let (_, mut events) = send(&mut world, 1, recover(trap));
        events.extend(run(&mut world, 600));
        let u = used(&events);
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].0, Some(20), "seed {seed}");
        assert_eq!(u[0].3, SkillEffect::TrapRecovered, "seed {seed}");
        let item = kit(&mut world, MINE_TYPE);
        let (_, mut events) = send(&mut world, 2, set_trap(item));
        events.extend(run(&mut world, 130));
        let u = used(&events);
        assert_eq!(u[0].0, Some(20));
        assert!(matches!(u[0].3, SkillEffect::MineLaid { .. }));
        assert_eq!(world.traps().draws, draws, "no die drawn, seed {seed}");
        assert_eq!(
            world.traps().forced.len(),
            1,
            "the forced face is untouched"
        );
    }
}

#[test]
fn outside_combat_a_hard_demolitions_check_is_decided_by_twenty_plus_skill() {
    // Raise the trap's DisarmDC to the edge of 20 + the skill value.
    for (dc_over, opens) in [(0, true), (1, false)] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 3.0);
        let probe = load_traps(&m, 3, 5);
        let bonus = probe.skill_value(player(), DEMOLITIONS).expect("value");
        let dc = 20 + bonus + dc_over;
        m.set(
            "syn_t.utt",
            "DisarmDC",
            Value::Byte(u8::try_from(dc).expect("a small DC")),
        );
        let mut world = load_traps(&m, 3, 5);
        world.force_trap_rolls([10]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        let (_, mut events) = send(&mut world, 1, disarm(trap));
        events.extend(run(&mut world, 600));
        let u = used(&events);
        assert_eq!(u[0].0, Some(20));
        assert_eq!(u[0].2, dc);
        assert_eq!(
            u[0].3 == SkillEffect::TrapDisarmed,
            opens,
            "20 + {bonus} against {dc}"
        );
        // A fixed 20 is never a natural 1; a miss by one is a plain failure.
        if !opens {
            assert_eq!(u[0].3, SkillEffect::Failed);
        }
    }
}

#[test]
fn in_combat_demolitions_draw_one() {
    let (mut world, trap) = found_trap_world(3);
    world.force_in_combat(player());
    assert!(world.in_combat(player()));
    world.force_trap_rolls([7]);
    let draws = world.traps().draws;
    let (_, mut events) = send(&mut world, 1, disarm(trap));
    events.extend(run(&mut world, 600));
    let u = used(&events);
    assert_eq!(u[0].0, Some(7), "the drawn face");
    assert_eq!(world.traps().draws, draws + 1, "one die drawn");
    // Without a forced face the seeded d20 is still one die in 1..=20.
    let (mut world, trap) = found_trap_world(3);
    world.force_in_combat(player());
    let (_, mut events) = send(&mut world, 1, disarm(trap));
    events.extend(run(&mut world, 600));
    let roll = used(&events)[0].0.expect("a roll");
    assert!((1..=20).contains(&roll), "{roll}");
}

/// The player at `ranks` Demolitions lays a mine in combat with the die
/// forced to `face`; the check event.
fn lay_in_combat(ranks: i32, face: u32) -> (Option<u32>, i32, i32, SkillEffect) {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, ranks, 5);
    let item = kit(&mut world, MINE_TYPE);
    world.force_in_combat(player());
    world.force_trap_rolls([face]);
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    events.extend(run(&mut world, 130));
    used(&events)[0]
}

fn demolitions_value(ranks: i32) -> i32 {
    load_traps(&trap_module(), ranks, 5)
        .skill_value(player(), DEMOLITIONS)
        .expect("value")
}

#[test]
fn laying_a_mine_adds_two_from_five_trained_ranks() {
    // The row's setdc is 10. Pick the face that, with the value at 5 ranks
    // and no bonus, misses by one: the +2 is what makes it succeed. At 4
    // ranks the value is one lower, there is no bonus, and it misses.
    let (v4, v5) = (demolitions_value(4), demolitions_value(5));
    assert_eq!(v5, v4 + 1, "a rank is one point");
    let face = u32::try_from(10 - v5 - 1).expect("a small value");
    assert!((2..20).contains(&face), "no natural 1: {face}");
    let (roll, bonus, dc, effect) = lay_in_combat(4, face);
    assert_eq!((roll, bonus, dc), (Some(face), v4, 10), "4 ranks: no bonus");
    assert_eq!(effect, SkillEffect::Failed);
    let (roll, bonus, dc, effect) = lay_in_combat(5, face);
    assert_eq!(
        (roll, bonus, dc),
        (Some(face), v5 + 2, 10),
        "5 ranks: the +2 is in the bonus"
    );
    assert!(matches!(effect, SkillEffect::MineLaid { .. }), "{effect:?}");
    // More ranks keep the +2 (it is not stacked per rank).
    assert_eq!(lay_in_combat(9, face).1, demolitions_value(9) + 2);
}

#[test]
fn the_rank_bonus_is_for_laying_only() {
    // Disarming at 5 ranks adds nothing.
    let (mut world, trap) = found_trap_world(5);
    world.force_in_combat(player());
    let value = world.skill_value(player(), DEMOLITIONS).expect("value");
    world.force_trap_rolls([12]);
    let (_, mut events) = send(&mut world, 1, disarm(trap));
    events.extend(run(&mut world, 600));
    assert_eq!(used(&events)[0].1, value);
}

// ---- save -------------------------------------------------------------------------

#[test]
fn traps_and_mines_survive_a_cotoroid_save() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    let mut w = load_traps(&m, 3, 5);
    w.force_trap_rolls([20]);
    run(&mut w, 3);
    let item = kit(&mut w, MINE_TYPE);
    let _ = send(&mut w, 1, set_trap(item));
    run(&mut w, 130);
    assert!(mine_entity(&w).is_some());
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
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
    .expect("restores")
    .world;
    assert_eq!(w.snapshot().traps, restored.snapshot().traps);
    assert_eq!(w.snapshot().traps.len(), 2, "the found trap and the mine");
    assert_eq!(w.traps().traps, restored.traps().traps);
    // The restored world goes on the same way: disarm the found trap.
    let trap = trap_entity(&w);
    let (_, mut a) = send(&mut w, 2, disarm(trap));
    let (_, mut b) = send(&mut restored, 2, disarm(trap));
    a.extend(run(&mut w, 600));
    b.extend(run(&mut restored, 600));
    assert_eq!(a, b);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).expect("hash"),
        determinism_hash(&b, &restored.snapshot()).expect("hash")
    );
}

#[test]
fn the_synthetic_world_keeps_its_snapshot_without_traps() {
    let world = load(&module());
    let json = serde_json::to_string(&world.snapshot()).expect("json");
    assert!(!json.contains("\"traps\""), "left out while empty");
    assert_eq!(world.snapshot().protocol_version, 54);
}

// ---- the disable and recover thresholds -----------------------------

type Attempts = (Vec<SkillEffect>, bool, usize);

/// Demolitions attempts in combat on a trap of difficulty `bonus + above` (so
/// a roll of `r` is a total of `difficulty - above + r`), the die forced to
/// `rolls` in turn until the trap is gone. Returns the effect of each
/// attempt, whether the trap still stands, and how many times it fired.
fn attempts(above: i32, recover_op: bool, rolls: &[u32]) -> Attempts {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 3.0);
    if recover_op {
        m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
    }
    let bonus = load_traps(&m, 3, 5)
        .skill_value(player(), DEMOLITIONS)
        .expect("value");
    let dc = u8::try_from(bonus + above).expect("small");
    m.set("syn_t.utt", "DisarmDC", Value::Byte(dc));
    let mut world = load_traps(&m, 3, 5);
    world.force_trap_rolls([20]);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    world.force_in_combat(player());
    let (mut out, mut shots) = (Vec::new(), 0);
    for (i, r) in rolls.iter().enumerate() {
        world.force_trap_rolls([*r]);
        let n = u64::try_from(i).expect("few") + 1;
        let cmd = if recover_op {
            recover(trap)
        } else {
            disarm(trap)
        };
        let (_, mut events) = send(&mut world, n, cmd);
        events.extend(run(&mut world, 600));
        out.extend(used(&events).iter().map(|u| u.3));
        shots += fired(&events).len();
        if !world.is_trapped(trap) {
            break;
        }
    }
    let standing = world.is_trapped(trap);
    (out, standing, shots)
}

#[test]
fn disable_needs_the_dc_and_sets_off_only_below_dc_minus_ten() {
    // D = bonus + 15: a roll r gives a total of D - 15 + r.
    let one = |r: u32| attempts(15, false, &[r]);
    assert_eq!(
        one(15),
        (vec![SkillEffect::TrapDisarmed], false, 0),
        "S = D"
    );
    assert_eq!(one(14), (vec![SkillEffect::Failed], true, 0), "S = D - 1");
    assert_eq!(
        one(5),
        (vec![SkillEffect::Failed], true, 0),
        "S = D - 10 is not below D - 10"
    );
    assert_eq!(
        one(4),
        (vec![SkillEffect::TrapSetOff], false, 1),
        "S = D - 11"
    );
}

#[test]
fn recover_needs_the_dc_plus_ten_and_sets_off_only_below_dc_plus_five() {
    // D = bonus + 5: a roll r gives a total of D - 5 + r; recover is D + 10.
    let one = |r: u32| attempts(5, true, &[r]);
    assert_eq!(
        one(15),
        (vec![SkillEffect::TrapRecovered], false, 0),
        "S = D + 10"
    );
    assert_eq!(one(14), (vec![SkillEffect::Failed], true, 0), "S = D + 9");
    assert_eq!(
        one(10),
        (vec![SkillEffect::Failed], true, 0),
        "S = D + 5 is not below D + 5"
    );
    assert_eq!(
        one(9),
        (vec![SkillEffect::TrapSetOff], false, 1),
        "S = D + 4"
    );
}

#[test]
fn an_intermediate_failure_is_a_free_retry_and_a_natural_one_sets_nothing_off() {
    // D = bonus + 5: a natural 1 is a total of D - 4, a plain failure for a
    // disable (no natural-1 rule); the retry at 15 then reaches D + 10.
    assert_eq!(
        attempts(5, false, &[1]),
        (vec![SkillEffect::Failed], true, 0)
    );
    assert_eq!(
        attempts(5, false, &[1, 15]),
        (
            vec![SkillEffect::Failed, SkillEffect::TrapDisarmed],
            false,
            0
        ),
        "no blast on the way"
    );
    // A recover that misses by less than ten but not five is free too.
    assert_eq!(
        attempts(5, true, &[10, 15]),
        (
            vec![SkillEffect::Failed, SkillEffect::TrapRecovered],
            false,
            0
        )
    );
}

// ---- the footprint and the blast -----------------------------

/// A hostile creature stands `(dx, dy)` metres from the player's entry when
/// the player lays a mine there: how many times the mine fired.
fn mine_fires(dx: f32, dy: f32) -> usize {
    let mut m = trap_module();
    let p = player_at(&load_traps(&m, 3, 5));
    #[allow(clippy::cast_precision_loss)]
    let (x, y) = (p.x_mm as f32 / 1000.0, p.y_mm as f32 / 1000.0);
    move_object(&mut m, "Creature List", 0, x + dx, y + dy);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    events.extend(run(&mut world, 130));
    fired(&events).len()
}

#[test]
fn a_mine_is_four_metres_square_around_where_it_was_laid() {
    for (dx, dy) in [(1.9, 0.0), (-1.9, 0.0), (0.0, 1.9), (0.0, -1.9), (1.9, 1.9)] {
        assert_eq!(mine_fires(dx, dy), 1, "{dx}, {dy} is inside");
    }
    for (dx, dy) in [(2.1, 0.0), (-2.1, 0.0), (0.0, 2.1), (0.0, -2.1), (2.1, 2.1)] {
        assert_eq!(mine_fires(dx, dy), 0, "{dx}, {dy} is outside");
    }
}

/// The blast of a walled module's mine: which of the two bystanders the
/// script found.
fn blast(trap_type: i32) -> Vec<&'static str> {
    let mut m = trap_module();
    m.file("surfacemat.2da", perception_common::surfacemat());
    m.file("syn_r0.wok", perception_common::room0_with_wall());
    let p = player_at(&load_traps(&m, 3, 5));
    #[allow(clippy::cast_precision_loss)]
    let (x, y) = (p.x_mm as f32 / 1000.0, p.y_mm as f32 / 1000.0);
    // The hostile one steps on the mine; the wall (x = 3.5 m, y 0..3 m) hides
    // the second from it (3.2 m away); the third is in the clear.
    move_object(&mut m, "Creature List", 0, x + 1.5, y);
    perception_common::add_creature(&mut m, "t_hid", "T_HID", (3.7, y, 0.0), 3, None);
    perception_common::add_creature(&mut m, "t_clr", "T_CLR", (x, y + 2.5, 0.0), 3, None);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, trap_type);
    let (_, mut events) = send(&mut world, 1, set_trap(item));
    events.extend(run(&mut world, 130));
    assert_eq!(fired(&events).len(), 1, "the mine fired once");
    let marked = |tag: &str| {
        world
            .scripts()
            .expect("scripts")
            .objects
            .get(&perception_common::by_tag(&world, tag))
            .is_some_and(|o| o.locals.numbers.contains_key(&0))
    };
    ["T_HID", "T_CLR"]
        .into_iter()
        .filter(|t| marked(t))
        .collect()
}

#[test]
fn a_mine_blast_spares_a_creature_the_wall_hides() {
    // The content passes the line-of-sight flag TRUE (read with
    // `ncs run --disasm`); the shape routine honours it.
    assert_eq!(blast(BLAST_TYPE), vec!["T_CLR"]);
    // The same blast without the flag reaches both.
    assert_eq!(blast(BLAST_OPEN_TYPE), vec!["T_HID", "T_CLR"]);
}

fn player_facing(world: &World) -> cotoroid_protocol::Facing {
    world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("the player")
        .facing
}

#[test]
fn disable_and_recover_face_the_mine_before_the_wait() {
    for op in [false, true] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 0.5);
        m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
        let mut world = load_traps(&m, 8, 5);
        world.force_trap_rolls([20]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        let here = player_at(&world);
        let there = world.trap_center(trap).expect("centre");
        let want = cotoroid_core::angle::facing_from_direction(
            there.x_mm - here.x_mm,
            there.y_mm - here.y_mm,
        )
        .expect("a direction");
        assert_ne!(
            player_facing(&world),
            want,
            "the test must start turned away"
        );
        let cmd = if op { recover(trap) } else { disarm(trap) };
        send(&mut world, 1, cmd);
        run(&mut world, 130);
        assert!(world.is_trapped(trap), "still working");
        assert_eq!(player_facing(&world), want, "{op}");
    }
}

/// The combat model `syn_mc` (the player's) with only the work clips.
pub(crate) fn disarm_model() -> Vec<u8> {
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
    let mut m = SyntheticModel::new("syn_mc");
    m.animations.push(SynAnimation {
        name: "disablemine".to_owned(),
        length: 4.5,
        transition: 0.0,
        root: "syn_mc".to_owned(),
        events: Vec::new(),
        nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
    });
    m.animations.push(SynAnimation {
        name: "unlockdr".to_owned(),
        length: 2.0,
        transition: 0.0,
        root: "syn_mc".to_owned(),
        events: Vec::new(),
        nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
    });
    m.animations.push(SynAnimation {
        name: "setmine".to_owned(),
        length: 2.0,
        transition: 0.0,
        root: "syn_mc".to_owned(),
        events: Vec::new(),
        nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
    });
    m.build().0
}

/// The player's `AnimationStarted` cues: tick, clip, looping, ticks.
fn player_cues(events: &[CoreEvent]) -> Vec<(u64, String, bool, Option<u64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                tick,
                entity,
                animation,
                looping,
                ticks,
                ..
            } if *entity == player() => Some((tick.0, animation.clone(), *looping, *ticks)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_staged_disarm_plays_the_models_disarm_clip_for_the_wait() {
    for (with_clip, op) in [(true, false), (true, true), (false, false)] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 0.5);
        m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
        if with_clip {
            m.file("syn_mc.mdl", disarm_model());
        }
        let mut world = load_traps(&m, 8, 5);
        world.force_trap_rolls([20]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        let cmd = if op { recover(trap) } else { disarm(trap) };
        let (_, mut events) = send(&mut world, 1, cmd);
        events.extend(run(&mut world, 300));
        let cues: Vec<_> = player_cues(&events)
            .into_iter()
            .filter(|c| c.1 == "disablemine")
            .collect();
        if with_clip {
            assert_eq!(cues.len(), 1, "one cue for the whole wait: {cues:?}");
            assert_eq!((cues[0].2, cues[0].3), (false, Some(270)));
            assert!(!world.is_trapped(trap), "the check still resolves");
        } else {
            assert!(cues.is_empty(), "no clip, no cue");
        }
    }
}

#[test]
fn laying_a_mine_plays_the_models_set_clip_for_its_own_length() {
    for with_clip in [true, false] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 25.0);
        if with_clip {
            m.file("syn_mc.mdl", disarm_model());
        }
        let mut world = load_traps(&m, 3, 5);
        let item = kit(&mut world, MINE_TYPE);
        let (_, mut events) = send(&mut world, 1, set_trap(item));
        events.extend(run(&mut world, 130));
        let cues: Vec<_> = player_cues(&events)
            .into_iter()
            .filter(|c| c.1 == "setmine")
            .collect();
        if with_clip {
            assert_eq!(cues.len(), 1, "{cues:?}");
            assert_eq!((cues[0].2, cues[0].3), (false, Some(120)), "2 s at 60 Hz");
        } else {
            assert!(cues.is_empty());
        }
        // The mine is laid once the 2 s hold ends, either way.
        assert!(matches!(
            used(&events).first().map(|u| u.3),
            Some(SkillEffect::MineLaid { .. })
        ));
    }
}

// ---- Set Mine hold, trigger gates ------------------------------

#[test]
fn set_mine_holds_two_seconds_before_the_check() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    let (_, early) = send(&mut world, 1, set_trap(item));
    let mut events = early;
    events.extend(run(&mut world, 110));
    assert!(used(&events).is_empty(), "still holding at 1.8 s");
    assert!(mine_entity(&world).is_none());
    events.extend(run(&mut world, 20));
    assert!(matches!(
        used(&events).first().map(|u| u.3),
        Some(SkillEffect::MineLaid { .. })
    ));
    assert!(mine_entity(&world).is_some());
}

#[test]
fn a_replaced_queue_drops_the_set_hold_and_keeps_the_kit() {
    let mut m = trap_module();
    creature_away(&mut m);
    trigger_east(&mut m, 25.0);
    let mut world = load_traps(&m, 3, 5);
    let item = kit(&mut world, MINE_TYPE);
    send(&mut world, 1, set_trap(item));
    run(&mut world, 30);
    send(
        &mut world,
        2,
        CoreCommand::Steer {
            actor: player(),
            heading: cotoroid_protocol::Facing(0),
            gait: cotoroid_protocol::Gait::Walk,
        },
    );
    let events = run(&mut world, 200);
    assert!(used(&events).is_empty(), "no check, no cost");
    assert!(mine_entity(&world).is_none());
}

fn immune_to_traps(world: &mut World, who: EntityId) {
    use cotoroid_core::EffectKind;
    let _ = world.test_apply_effect(
        who,
        EffectKind::Immunity { immunity: 5 },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    );
}

#[test]
fn the_step_on_gate_is_reputation_faction_and_trap_immunity() {
    // The test factions: 0 the party, 1 hostile to it, 2 friendly to it.
    let enter = |trap_faction: u16, mover_is_creature: bool, immune: bool| {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 25.0);
        m.set("syn_t.utt", "TrapOneShot", Value::Byte(0));
        m.set("syn_t.utt", "Faction", Value::Word(trap_faction));
        let mut world = load_traps(&m, 1, 1);
        let trap = trap_entity(&world);
        let mover = if mover_is_creature {
            creature()
        } else {
            player()
        };
        if immune {
            immune_to_traps(&mut world, mover);
        }
        world.test_enter_trap(trap, mover);
        world.trap_info(trap).map_or(0, |t| t.fired)
    };
    // A hostile non-party creature sets off a trap of the party's faction.
    assert_eq!(enter(0, true, false), 1);
    // Immune to traps: nothing.
    assert_eq!(enter(0, true, true), 0);
    // The same faction as the trap: nothing (the creature is faction 1).
    assert_eq!(enter(1, true, false), 0);
    // Not hostile to the trap's faction (the party toward faction 2).
    assert_eq!(enter(2, false, false), 0);
    // The party sets off a trap of the hostile faction, unless immune.
    assert_eq!(enter(1, false, false), 1);
    assert_eq!(enter(1, false, true), 0);
    // And not one of its own faction.
    assert_eq!(enter(0, false, false), 0);
}

#[test]
fn an_immune_party_member_is_not_hurt_by_a_severe_disarm_failure() {
    for immune in [false, true] {
        let mut m = trap_module();
        creature_away(&mut m);
        trigger_east(&mut m, 3.0);
        let bonus = load_traps(&m, 3, 5)
            .skill_value(player(), DEMOLITIONS)
            .expect("value");
        // Far over the total of a natural 4: under DisarmDC - 10.
        m.set(
            "syn_t.utt",
            "DisarmDC",
            Value::Byte(u8::try_from(bonus + 25).expect("small")),
        );
        let mut world = load_traps(&m, 3, 5);
        world.force_trap_rolls([20]);
        run(&mut world, 10);
        let trap = trap_entity(&world);
        world.force_in_combat(player());
        if immune {
            immune_to_traps(&mut world, player());
        }
        world.force_trap_rolls([4]);
        let (_, mut events) = send(&mut world, 1, disarm(trap));
        events.extend(run(&mut world, 600));
        let setoff = used(&events)
            .iter()
            .any(|u| matches!(u.3, SkillEffect::TrapSetOff));
        assert_eq!(setoff, !immune, "immune: {immune}");
        assert_eq!(fired(&events).len(), usize::from(!immune));
    }
}

// ---- where one stops to work on a mine ----------------------------------------------

/// The outline of a mine, in metres from its middle.
type Outline = [(f32, f32); 4];
/// Met over an edge from the south: 2 m to each side.
const EDGE_ON: Outline = [(-2.0, -2.0), (2.0, -2.0), (2.0, 2.0), (-2.0, 2.0)];
/// Met over a corner from the south: 2 m to each corner.
const CORNER_ON: Outline = [(0.0, -2.0), (2.0, 0.0), (0.0, 2.0), (-2.0, 0.0)];
/// The middle of that mine.
const MINE_AT: (f32, f32) = (3.0, 6.5);

/// A found mine of the content with a kit, in a room without walls, and the
/// player 5 m south of its middle.
fn wide_mine_world(outline: Outline, demolitions: i32) -> (World, EntityId) {
    let world = load_traps(&wide_mine_module(outline), demolitions, 5);
    let mut world = five_metres_south(world);
    world.force_trap_rolls([20]);
    run(&mut world, 10);
    let trap = trap_entity(&world);
    assert!(world.trap_seen(trap), "found");
    (world, trap)
}

fn five_metres_south(mut world: World) -> World {
    assert!(world.test_set_position(player(), Position::new(3_000, 1_500, 0)));
    world
}

/// The room of [`wide_mine_world`] with its mine.
fn wide_mine_module(outline: Outline) -> TestModule {
    let mut m = trap_module();
    creature_away(&mut m);
    m.file("surfacemat.2da", perception_common::surfacemat());
    m.file(
        "syn_r0.wok",
        crate::party_tactics_movement::open_room(6, 10),
    );
    m.set("syn_t.utt", "TrapType", Value::Byte(MINE_TYPE as u8));
    move_object(&mut m, "TriggerList", 0, MINE_AT.0, MINE_AT.1);
    let corners = outline
        .iter()
        .map(|(x, y)| {
            let mut p = cotoroid_formats::gff::Struct::new(0);
            p.push("PointX", Value::Float(*x));
            p.push("PointY", Value::Float(*y));
            p.push("PointZ", Value::Float(0.0));
            p
        })
        .collect();
    let geometry = Value::List(corners);
    transition_common::set_git_field(&mut m, "TriggerList", 0, "Geometry", geometry);
    m
}

/// How far south of the mine's nearest point the player stands (mm).
fn south_of_the_mine(world: &World) -> i64 {
    4_500 - player_at(world).y_mm
}

/// Disarms and then recovers such a mine: what went off, what came of the check
/// and whether the player stopped just outside.
fn worked_on(outline: Outline) -> Vec<(usize, Vec<SkillEffect>, bool)> {
    [false, true]
        .map(|op| {
            let (mut world, trap) = wide_mine_world(outline, 8);
            let cmd = if op { recover(trap) } else { disarm(trap) };
            let (o, mut events) = send(&mut world, 1, cmd);
            assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
            events.extend(run(&mut world, 600));
            let effects = used(&events).iter().map(|u| u.3).collect();
            let stopped = (150..=250).contains(&south_of_the_mine(&world));
            (fired(&events).len(), effects, stopped)
        })
        .to_vec()
}

#[test]
fn who_disarms_or_recovers_a_mine_stops_well_short_of_its_middle_over_an_edge() {
    let want = [SkillEffect::TrapDisarmed, SkillEffect::TrapRecovered];
    assert_eq!(worked_on(EDGE_ON), want.map(|e| (0, vec![e], true)));
}

#[test]
fn who_disarms_or_recovers_a_mine_stops_well_short_of_its_middle_over_a_corner() {
    let want = [SkillEffect::TrapDisarmed, SkillEffect::TrapRecovered];
    assert_eq!(worked_on(CORNER_ON), want.map(|e| (0, vec![e], true)));
}

/// The reach is measured from the middle: a small mine is worked on from as far
/// as a large one.
#[test]
fn the_size_of_a_mine_does_not_change_where_one_stops_to_disarm_it() {
    for outline in [SMALL, EDGE_ON] {
        let (mut world, trap) = wide_mine_world(outline, 8);
        let middle = world.trap_center(trap).unwrap();
        let (_, mut events) = send(&mut world, 1, disarm(trap));
        events.extend(run(&mut world, 600));
        assert!(fired(&events).is_empty());
        let short = middle.y_mm - player_at(&world).y_mm;
        assert!((2_150..=2_250).contains(&short), "{short} mm");
    }
}

/// KotOR II: Mine Immunity keeps a mine from firing under its holder, and
/// Point Guard of the leader keeps it from firing under the whole party.
#[test]
fn the_mine_feats_of_kotor_two_keep_a_mine_from_firing() {
    use cotoroid_resources::GameId::{K1, K2};
    for (game, feat, goes_off) in [
        (K2, None, true),
        (K2, Some(238), false),
        (K2, Some(239), false),
        (K1, Some(238), true),
        (K1, Some(239), true),
    ] {
        let (mut world, trap) = wide_mine_world(EDGE_ON, 8);
        world.set_game_for_test(game);
        if let Some(feat) = feat {
            world.grant_test_feats(player(), &[feat]);
        }
        let over = CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(3_000, 9_500, 0),
        };
        let (_, mut events) = send(&mut world, 1, over);
        events.extend(run(&mut world, 300));
        let want: &[_] = &[(trap, Some(player()), MINE_TYPE)];
        let want = if goes_off { want } else { &[] };
        assert_eq!(fired(&events), want, "{game:?} {feat:?}");
    }
}

#[test]
fn a_bad_failure_beside_a_mine_still_sets_it_off() {
    let (mut world, trap) = wide_mine_world(EDGE_ON, 1);
    world.force_in_combat(player());
    world.force_trap_rolls([1]);
    let (_, mut events) = send(&mut world, 1, recover(trap));
    events.extend(run(&mut world, 600));
    let effects: Vec<_> = used(&events).iter().map(|u| u.3).collect();
    assert_eq!(effects, [SkillEffect::TrapSetOff], "by the check");
    assert_eq!(fired(&events), [(trap, Some(player()), MINE_TYPE)]);
    assert!(south_of_the_mine(&world) > 0, "not by standing on it");
}

#[test]
fn a_walk_over_a_found_mine_still_sets_it_off() {
    let (mut world, trap) = wide_mine_world(EDGE_ON, 8);
    let (_, mut events) = send(
        &mut world,
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(3_000, 9_500, 0),
        },
    );
    events.extend(run(&mut world, 300));
    assert_eq!(fired(&events), [(trap, Some(player()), MINE_TYPE)]);
}

// ---- found mines on the way to an ordered action -------------------------------------

/// 0.6 m to each side.
const SMALL: Outline = [(-0.6, -0.6), (0.6, -0.6), (0.6, 0.6), (-0.6, 0.6)];

/// A copy of the content's mine at `at` (metres), of the same kind.
fn another_mine(m: &mut TestModule, at: (f32, f32)) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    let list = git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "TriggerList");
    let Some(Value::List(triggers)) = list.map(|f| &mut f.value) else {
        panic!("no triggers");
    };
    let copy = triggers[0].clone();
    triggers.push(copy);
    let last = triggers.len() - 1;
    m.file(&name, git.to_bytes().expect("git bytes"));
    move_object(m, "TriggerList", last, at.0, at.1);
}

/// The player 5 m south of a found mine, and other ones, found or not.
/// Returns the first one.
fn mines_in_the_way(others: &[(f32, f32)], are_found: bool) -> (World, EntityId) {
    let mut m = wide_mine_module(SMALL);
    for at in others {
        another_mine(&mut m, *at);
    }
    // Who never searches with success finds none.
    let mut world = load_traps(&m, 8, 5);
    world.force_trap_rolls(vec![1; 200]);
    let mut world = five_metres_south(world);
    let mines: Vec<EntityId> = world.traps().traps.keys().copied().collect();
    assert_eq!(mines.len(), 1 + others.len());
    let middle = Position::new(3_000, 6_500, 0);
    let own = mines
        .iter()
        .find(|id| world.trap_center(**id) == Some(middle));
    let own = *own.expect("the mine to work on");
    for id in mines {
        if are_found || id == own {
            world.test_find_trap(id);
        }
    }
    (world, own)
}

/// What went off, and what came of the work, after an order.
fn ordered(world: &mut World, order: CoreCommand) -> (usize, Vec<SkillEffect>) {
    let (o, mut events) = send(world, 1, order);
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(world, 900));
    let effects = used(&events).iter().map(|u| u.3).collect();
    (fired(&events).len(), effects)
}

/// Right on the way from the player to the mine to work on.
const BETWEEN: (f32, f32) = (3.0, 4.0);

#[test]
fn who_is_sent_to_a_mine_walks_round_another_one_that_was_found() {
    let (mut world, mine) = mines_in_the_way(&[BETWEEN], true);
    let done = ordered(&mut world, disarm(mine));
    assert_eq!(done, (0, vec![SkillEffect::TrapDisarmed]));
    let (mut world, mine) = mines_in_the_way(&[BETWEEN], true);
    let done = ordered(&mut world, recover(mine));
    assert_eq!(done, (0, vec![SkillEffect::TrapRecovered]));
}

#[test]
fn who_is_sent_to_use_something_walks_round_a_found_mine_with_either_tactics() {
    for tactics in [PartyTactics::Smart, PartyTactics::Classic] {
        let mut m = wide_mine_module(SMALL);
        m.set("syn_p.utp", "Useable", Value::Byte(1));
        move_object(&mut m, "Placeable List", 0, 3.0, 9.0);
        let mut world = five_metres_south(load_traps(&m, 8, 5));
        world.test_find_trap(trap_entity(&world));
        send(&mut world, 9, CoreCommand::SetPartyTactics { tactics });
        let order = interact_common::interact(plc(), QueueMode::Replace);
        assert_eq!(ordered(&mut world, order), (0, Vec::new()));
        let at = player_at(&world);
        assert!(at.y_mm > 7_100, "{tactics:?}: it got past the mine: {at:?}");
    }
}

#[test]
fn who_is_sent_to_a_mine_does_not_know_of_one_that_was_not_found() {
    let (mut world, mine) = mines_in_the_way(&[BETWEEN], false);
    assert_eq!(ordered(&mut world, disarm(mine)).0, 1);
}

#[test]
fn who_is_sent_to_a_mine_goes_straight_if_there_is_no_way_round() {
    // From one wall of the room to the other.
    let row = [0.5, 1.75, 3.0, 4.25, 5.5].map(|x| (x, 4.0));
    let (mut world, mine) = mines_in_the_way(&row, true);
    let (gone_off, effects) = ordered(&mut world, disarm(mine));
    assert!(gone_off > 0);
    assert_eq!(effects, [SkillEffect::TrapDisarmed]);
}

#[test]
fn a_walk_the_player_steers_goes_over_a_found_mine() {
    let (mut world, _) = mines_in_the_way(&[BETWEEN], true);
    let target = Position::new(3_000, 5_200, 0);
    let entity = player();
    let done = ordered(&mut world, CoreCommand::MoveIntent { entity, target });
    assert_eq!(done, (1, Vec::new()));
}
