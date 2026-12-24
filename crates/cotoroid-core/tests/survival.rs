// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Survival (ADR-0027 amendment 8): a
//! downed companion and its revival after the fight, the party down,
//! regeneration over time (`regeneration.2da`), and resting. Synthetic
//! content only; every number below is computed by hand from the module.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::combat::IN_COMBAT_TICKS;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::survival::{REGEN_INTERVAL_TICKS, REVIVE_HIT_POINTS, RegenRates};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    Command, CommandId, LoadOptions, PlayerSpec, World, determinism_hash, load_module_with_player,
};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, QueueMode, RejectReason, RestRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{attack, cmd, creature, module, player};
use perception_common::{add_creature, by_tag};
use scripts_common::{E, St, TestModule, call, d, tag};

const COMPANION: &str = "SU_B";

fn regeneration(rows: [[&str; 2]; 2]) -> Vec<u8> {
    let mut t = TwoDa::new(vec![
        "label".into(),
        "healthregen".into(),
        "forceregen".into(),
    ]);
    for (label, [h, f]) in ["in combat", "out of combat"].iter().zip(rows) {
        t.push_row(vec![
            Some((*label).into()),
            Some(h.to_string()),
            Some(f.to_string()),
        ]);
    }
    t.to_binary().expect("2da")
}

/// What the original's table says: nothing for hit points, 1.0 Force point
/// out of combat.
fn original_table() -> Vec<u8> {
    regeneration([["0.0", "0.0"], ["0.0", "1.0"]])
}

fn damage(amount: i32, target: E) -> St {
    d(
        "ApplyEffectToObject",
        vec![
            E::I(0),
            call("EffectDamage", vec![E::I(amount)]),
            target,
            E::F(0.0),
        ],
    )
}

/// The combat module with a friendly companion `SU_B` (20 hit points) that
/// is in the party after the load, a script `su_kill_b` that kills it and
/// `su_kill_pc` that kills the player.
fn party_module() -> TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_b", COMPANION, (1.0, 1.5, 0.0), 2, None);
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_b.utc", label, Value::Short(20));
    }
    m
}

/// Runs `steps` (seconds after the load, a statement) from the module-load
/// script.
fn delayed(m: &mut TestModule, steps: Vec<(f32, St)>) {
    let body = steps
        .into_iter()
        .map(|(s, st)| d("DelayCommand", vec![E::F(s), scripts_common::act(vec![st])]))
        .collect();
    m.script("su_load", body);
    m.on_module_load("su_load");
}

fn kill_b() -> St {
    damage(500, tag(COMPANION))
}

fn kill_pc() -> St {
    damage(500, call("GetFirstPC", vec![]))
}

fn load(m: &TestModule) -> World {
    let spec = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    let mut w = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world;
    let b = by_tag(&w, COMPANION);
    w.party_add_member(2, b).expect("joins");
    w
}

fn events(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

fn revived(ev: &[CoreEvent]) -> Vec<(u64, EntityId, i32)> {
    ev.iter()
        .filter_map(|e| match e {
            CoreEvent::Revived {
                tick,
                entity,
                hit_points,
                ..
            } => Some((tick.0, *entity, *hit_points)),
            _ => None,
        })
        .collect()
}

fn died(ev: &[CoreEvent]) -> Vec<(u64, EntityId)> {
    ev.iter()
        .filter_map(|e| match e {
            CoreEvent::Died { tick, entity, .. } => Some((tick.0, *entity)),
            _ => None,
        })
        .collect()
}

fn party_down_events(ev: &[CoreEvent]) -> usize {
    ev.iter()
        .filter(|e| matches!(e, CoreEvent::PartyDown { .. }))
        .count()
}

fn rest(world: &mut World) -> (CommandOutcome, Vec<CoreEvent>) {
    // The original has no rest; the kept rules are reached only by tests.
    world.allow_rest_for_tests();
    let (ev, _) = world.step(&[cmd(900, CoreCommand::Rest)]);
    let outcome = combat_common::outcome(&ev, 900).expect("result");
    (outcome, ev)
}

#[test]
fn a_downed_companion_gets_up_at_one_hit_point_when_no_fight_goes_on() {
    let mut m = party_module();
    delayed(&mut m, vec![(1.0, kill_b())]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    let ev = events(&mut w, 100);
    assert_eq!(died(&ev).len(), 1, "it fell once");
    assert_eq!(died(&ev)[0].1, b);
    let r = revived(&ev);
    assert_eq!(r.len(), 1, "and got up: {r:?}");
    assert_eq!((r[0].1, r[0].2), (b, REVIVE_HIT_POINTS));
    assert!(!w.is_dead(b), "alive again");
    assert_eq!(combat_common::hp(&w, b), 1);
    assert!(w.control().in_party(b), "still a member");
    assert_eq!(w.survival_stats().revived, 1);
    assert_eq!(party_down_events(&ev), 0);
}

#[test]
fn the_downed_companion_waits_until_the_leader_is_out_of_combat() {
    let mut m = party_module();
    // The player fights the hostile creature; the companion falls in the
    // fight and must not get up while the leader is in combat.
    delayed(&mut m, vec![(2.0, kill_b())]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    let mut ev = Vec::new();
    let (e, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    ev.extend(e);
    // Tick 150: the companion fell at 120 and the first round is still on.
    ev.extend(events(&mut w, 150));
    assert!(died(&ev).iter().any(|(_, e)| *e == b), "the companion fell");
    assert!(w.in_combat(player()), "the leader is in combat");
    assert!(w.is_dead(b), "so the companion is still down");
    assert!(revived(&ev).is_empty());
    // Let the fight finish and the combat window run out.
    ev.extend(events(&mut w, 3 * IN_COMBAT_TICKS));
    let ended = ev
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CombatRoundEnded { tick, .. } => Some(tick.0),
            _ => None,
        })
        .max()
        .expect("rounds were fought");
    let r = revived(&ev);
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(
        r[0].0 > ended + IN_COMBAT_TICKS,
        "got up at {} after the last round at {ended}",
        r[0].0
    );
    assert!(!w.is_dead(b));
}

#[test]
fn when_every_member_is_down_the_party_is_down_and_nobody_gets_up() {
    let mut m = party_module();
    delayed(&mut m, vec![(0.5, kill_b()), (0.5, kill_pc())]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    let ev = events(&mut w, 2 * IN_COMBAT_TICKS);
    assert_eq!(died(&ev).len(), 2);
    assert!(w.is_dead(b) && w.is_dead(player()));
    assert!(w.party_down());
    assert_eq!(party_down_events(&ev), 1, "sent once");
    assert!(revived(&ev).is_empty(), "nobody gets up");
    assert_eq!(w.survival_stats().party_down, 1);
    // Resting has nobody to rest.
    let (outcome, _) = rest(&mut w);
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotRest(RestRefusal::PartyDown))
    );
}

#[test]
fn the_player_dying_runs_the_module_hook_and_a_companion_does_not() {
    let mut m = party_module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("n0".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.script(
        "su_plr_death",
        vec![d("SetGlobalNumber", vec![scripts_common::s("n0"), E::I(7)])],
    );
    m.hook("module.ifo", "Mod_OnPlrDeath", "su_plr_death");
    delayed(&mut m, vec![(0.5, kill_b()), (3.0, kill_pc())]);
    let mut w = load(&m);
    events(&mut w, 120);
    assert_eq!(
        combat_common::num(&w, "n0").unwrap_or(0),
        0,
        "a companion: no hook"
    );
    assert_eq!(w.last_player_died(), None);
    events(&mut w, 120);
    assert_eq!(combat_common::num(&w, "n0"), Some(7), "the hook ran");
    assert_eq!(w.last_player_died(), Some(player()));
}

#[test]
fn the_table_rate_serves_creatures_outside_the_party_and_hit_points_do_not_return() {
    let mut m = party_module();
    m.file("regeneration.2da", original_table());
    force_class(&mut m, "syn_c.utc");
    force_class(&mut m, "syn_b.utc");
    m.set("syn_c.utc", "ForcePoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentForce", Value::Short(4));
    m.set("syn_b.utc", "ForcePoints", Value::Short(10));
    m.set("syn_b.utc", "CurrentForce", Value::Short(4));
    let mut w = load(&m);
    assert_eq!(w.regen_rates().map(|r| r.out_of_combat), Some((0, 1)));
    let b = by_tag(&w, COMPANION);
    let force = |w: &World, id| w.sheet(id).unwrap().force_points;
    let wound = combat_common::hp(&w, b);
    // A creature outside the party takes the table's step; a party member takes
    // the base rule instead (1 % of 10 a second: a point every 600 ticks).
    events(&mut w, REGEN_INTERVAL_TICKS - 1);
    assert_eq!(force(&w, creature()), 4, "nothing before the first step");
    assert_eq!(force(&w, b), 4);
    events(&mut w, 1);
    assert_eq!(force(&w, creature()), 5, "one point at the first step");
    assert_eq!(force(&w, b), 4, "the table does not touch a party member");
    events(&mut w, 600 - REGEN_INTERVAL_TICKS);
    assert_eq!(force(&w, b), 5, "a point after ten seconds");
    events(&mut w, 10 * REGEN_INTERVAL_TICKS);
    assert_eq!(force(&w, creature()), 10, "never past the maximum");
    assert_eq!(force(&w, b), 10);
    assert_eq!(combat_common::hp(&w, b), wound, "no hit-point recovery");
    assert!(w.survival_stats().regen_steps >= 4);
}

#[test]
fn the_rates_come_from_the_table_and_the_combat_row_applies_in_combat() {
    // Hit points 2 a step out of combat, Force 3 a step in combat only.
    let mut m = party_module();
    m.file(
        "regeneration.2da",
        regeneration([["0.0", "3.0"], ["2.0", "0.0"]]),
    );
    force_class(&mut m, "syn_c.utc");
    m.set("syn_c.utc", "ForcePoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentForce", Value::Short(0));
    m.set("syn_b.utc", "CurrentHitPoints", Value::Short(5));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    // The creature is in a round at tick 360 (rounds run 1..180, 181..360):
    // the in-combat row gives it 3 Force points, and it gains no hit points.
    events(&mut w, REGEN_INTERVAL_TICKS - 1);
    assert!(w.in_combat(creature()));
    assert_eq!(w.sheet(creature()).unwrap().force_points, 3);
    // The companion is not in the fight: the out-of-combat row, 2 hit points
    // a step; two steps have passed.
    assert_eq!(combat_common::hp(&w, b), 5 + 2);
}

#[test]
fn a_table_with_a_fraction_rounds_and_a_short_table_is_refused() {
    let mut t = TwoDa::new(vec![
        "label".into(),
        "healthregen".into(),
        "forceregen".into(),
    ]);
    t.push_row(vec![
        Some("a".into()),
        Some("0.4".into()),
        Some("1.6".into()),
    ]);
    t.push_row(vec![
        Some("b".into()),
        Some("-1.0".into()),
        Some("****".into()),
    ]);
    let rates = RegenRates::from_twoda(&t).expect("two rows");
    assert_eq!(rates.in_combat, (0, 2), "to the nearest");
    assert_eq!(rates.out_of_combat, (1, 0), "magnitude; a blank cell is 0");
    t = TwoDa::new(vec![
        "label".into(),
        "healthregen".into(),
        "forceregen".into(),
    ]);
    t.push_row(vec![Some("a".into()), Some("1".into()), Some("1".into())]);
    assert!(RegenRates::from_twoda(&t).is_none());
    t = TwoDa::new(vec!["label".into(), "other".into()]);
    t.push_row(vec![Some("a".into()), Some("1".into())]);
    t.push_row(vec![Some("b".into()), Some("1".into())]);
    assert!(RegenRates::from_twoda(&t).is_none());
}

#[test]
fn rest_is_refused_because_the_original_has_none() {
    let mut m = party_module();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    delayed(&mut m, vec![(0.5, damage(9, tag(COMPANION)))]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    events(&mut w, 60);
    let (ev, _) = w.step(&[cmd(900, CoreCommand::Rest)]);
    assert_eq!(
        combat_common::outcome(&ev, 900),
        Some(CommandOutcome::Rejected(RejectReason::CannotRest(
            RestRefusal::NotInGame
        )))
    );
    assert_eq!(combat_common::hp(&w, b), 11, "nothing restored");
    assert_eq!(w.survival_stats().rest_refused.get("not_in_game"), Some(&1));
}

#[test]
fn rest_restores_hit_points_and_force_points_and_passes_no_time() {
    let mut m = party_module();
    force_class(&mut m, "syn_b.utc");
    m.set("syn_b.utc", "ForcePoints", Value::Short(10));
    m.set("syn_b.utc", "CurrentForce", Value::Short(2));
    // Nobody hostile: the fighting creature is faction 1, so make it friendly.
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    delayed(&mut m, vec![(0.5, damage(9, tag(COMPANION)))]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    events(&mut w, 60);
    assert_eq!(combat_common::hp(&w, b), 11);
    let tick = w.tick();
    let (outcome, ev) = rest(&mut w);
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    assert_eq!(combat_common::hp(&w, b), 20);
    assert_eq!(w.sheet(b).unwrap().force_points, 10);
    let members: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Rested { members, .. } => Some(members.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(members.len(), 1);
    assert!(
        members[0]
            .iter()
            .any(|r| r.entity == b && r.hit_points == 20)
    );
    assert_eq!(w.tick().0, tick.0 + 1, "one ordinary tick, no game time");
    assert_eq!(w.survival_stats().rests, 1);
    // No limit: it may be asked again at once.
    let (again, _) = rest(&mut w);
    assert!(matches!(again, CommandOutcome::Accepted { .. }));
}

#[test]
fn rest_is_refused_in_combat_and_with_a_hostile_in_sight() {
    let mut m = party_module();
    m.file("ranges.2da", perception_common::ranges());
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(1));
    let mut w = load(&m);
    // A hostile creature 2 m away that sees the party: refused (in sight)
    // once the perception pass has run.
    events(&mut w, 130);
    assert!(w.party_sees_hostile(), "the creature sees the player");
    let (outcome, _) = rest(&mut w);
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotRest(RestRefusal::HostileInSight))
    );
    // In combat: refused with `InCombat`, checked before the sight rule.
    let mut w = load(&m);
    w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events(&mut w, 200);
    assert!(w.in_combat(player()));
    let (outcome, _) = rest(&mut w);
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotRest(RestRefusal::InCombat))
    );
    assert_eq!(w.survival_stats().rest_refused.get("in_combat"), Some(&1));
}

#[test]
fn rest_is_refused_where_the_area_forbids_it_and_accepted_when_the_hostile_is_gone() {
    let mut m = party_module();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    // The area's `NoRest` byte, as in an ARE.
    let are = scripts_common::are_file();
    m.set(&are, "NoRest", Value::Byte(1));
    let mut w = load(&m);
    assert!(w.area_no_rest());
    let (outcome, _) = rest(&mut w);
    assert_eq!(
        outcome,
        CommandOutcome::Rejected(RejectReason::CannotRest(RestRefusal::NoRestHere))
    );
    let mut m = party_module();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    let mut w = load(&m);
    assert!(!w.area_no_rest());
    let (outcome, _) = rest(&mut w);
    assert!(matches!(outcome, CommandOutcome::Accepted { .. }));
}

#[test]
fn a_downed_companion_survives_a_save_and_gets_up_after_the_restore() {
    let mut m = party_module();
    // The companion falls one second into the fight the player starts, so
    // the revival waits for the combat window.
    delayed(&mut m, vec![(1.0, kill_b())]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events(&mut w, 100);
    assert!(w.is_dead(b), "down in the fight");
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
    assert!(restored.is_dead(b), "still down after the restore");
    assert!(restored.control().in_party(b));
    // Both worlds go on: the same events, the same hashes, and he gets up.
    let a = events(&mut w, 2_000);
    let c = events(&mut restored, 2_000);
    assert_eq!(a, c, "the restored run is the uninterrupted one");
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&c, &restored.snapshot()).unwrap()
    );
    assert!(!restored.is_dead(b) || restored.party_down());
    assert_eq!(revived(&a).len(), revived(&c).len());
}

#[test]
fn a_world_that_never_met_survival_saves_no_survival_state() {
    let save_bytes = |w: &World| {
        let info = SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        };
        save_world(w, &info)
            .expect("saves")
            .to_bytes()
            .expect("writes")
    };
    let has = |bytes: &[u8], needle: &[u8]| {
        // ADR-0060: the file stores a zstd frame; search the payload.
        let p = NativeSave::parse(bytes).map_or_else(|_| bytes.to_vec(), |s| s.payload);
        p.windows(needle.len()).any(|x| x == needle)
    };
    let m = party_module();
    let mut w = load(&m);
    events(&mut w, 5);
    let bytes = save_bytes(&w);
    assert!(!has(&bytes, b"last_player_died"));
    assert!(!has(&bytes, b"no_rest"));
    // The positive controls: a forbidden area and a dead player save theirs.
    let mut m = party_module();
    m.set(&scripts_common::are_file(), "NoRest", Value::Byte(1));
    delayed(&mut m, vec![(0.5, kill_pc())]);
    let mut w = load(&m);
    events(&mut w, 60);
    let bytes = save_bytes(&w);
    assert!(has(&bytes, b"no_rest"));
    assert!(has(&bytes, b"last_player_died"));
    let _ = Command::new(CommandId(0), CoreCommand::Rest);
}

#[test]
fn a_downed_companion_stays_down_while_a_hostile_sees_the_party() {
    let mut m = party_module();
    m.file("ranges.2da", perception_common::ranges());
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(1));
    m.set("syn_c.utc", "Tag", Value::ExoString("SU_HOSTILE".into()));
    // The companion falls at 1 s; the hostile is killed at 20 s. The
    // leader stands idle and is never in combat.
    delayed(
        &mut m,
        vec![(1.0, kill_b()), (20.0, damage(500, tag("SU_HOSTILE")))],
    );
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    let hostile = by_tag(&w, "SU_HOSTILE");
    // Up to 15 s: down, the hostile sees the idle leader, no revival.
    let ev = events(&mut w, 15 * 50);
    assert!(died(&ev).iter().any(|(_, e)| *e == b), "the companion fell");
    assert!(!w.in_combat(player()), "the leader is idle");
    assert!(w.party_sees_hostile(), "the hostile sees the party");
    assert!(w.is_dead(b), "so the companion stays down");
    assert!(revived(&ev).is_empty(), "{:?}", revived(&ev));
    // The hostile dies at 20 s: the companion gets up after that.
    let ev = events(&mut w, 10 * 50);
    assert!(w.is_dead(hostile));
    let r = revived(&ev);
    assert_eq!(r.len(), 1, "{r:?}");
    assert_eq!((r[0].1, r[0].2), (b, REVIVE_HIT_POINTS));
    assert!(!w.is_dead(b));
}

// ---- base Force-point recovery ------------------------------

fn force_module(max: i16, current: i16) -> TestModule {
    let mut m = party_module();
    if max > 0 {
        force_class(&mut m, "syn_b.utc");
    }
    m.set("syn_b.utc", "ForcePoints", Value::Short(max));
    m.set("syn_b.utc", "CurrentForce", Value::Short(current));
    m
}

fn force_of(w: &World, id: EntityId) -> i32 {
    w.sheet(id).unwrap().force_points
}

#[test]
fn a_party_member_recovers_one_percent_of_its_maximum_a_second_out_of_combat() {
    // Maximum 100: a point every 60 ticks.
    let mut w = load(&force_module(100, 10));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 59);
    assert_eq!(force_of(&w, b), 10);
    events(&mut w, 1);
    assert_eq!(force_of(&w, b), 11);
    events(&mut w, 600);
    assert_eq!(force_of(&w, b), 21);
    // Maximum 200: two points a second.
    let mut w = load(&force_module(200, 0));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 60);
    assert_eq!(force_of(&w, b), 2);
    // Hit points do not return.
    assert_eq!(combat_common::hp(&w, b), 20);
}

#[test]
fn fractional_progress_carries_across_ticks_and_the_maximum_caps_it() {
    // Maximum 10: a tenth of a point a second, one point per 600 ticks.
    let mut w = load(&force_module(10, 4));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 599);
    assert_eq!(force_of(&w, b), 4);
    events(&mut w, 1);
    assert_eq!(force_of(&w, b), 5);
    events(&mut w, 1_199);
    assert_eq!(force_of(&w, b), 6);
    events(&mut w, 1);
    assert_eq!(force_of(&w, b), 7);
    events(&mut w, 10_000);
    assert_eq!(force_of(&w, b), 10, "never past the maximum");
}

#[test]
fn temporary_force_points_raise_the_rate_and_the_cap() {
    // Maximum 100 and 100 temporary points: 1 % of 200 a second, two points,
    // up to 200 in all (the sheet's current points hold both).
    let mut w = load(&force_module(100, 10));
    let b = by_tag(&w, COMPANION);
    w.test_apply_effect(
        b,
        cotoroid_core::EffectKind::TemporaryForcePoints {
            amount: 100,
            remaining: 0,
        },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    )
    .expect("kept");
    assert_eq!(force_of(&w, b), 110);
    events(&mut w, 59);
    assert_eq!(force_of(&w, b), 111, "a point every 30 ticks");
    events(&mut w, 1);
    assert_eq!(force_of(&w, b), 112);
    events(&mut w, 60 * 60);
    assert_eq!(
        force_of(&w, b),
        200,
        "the maximum plus the temporary points"
    );
}

#[test]
fn no_force_points_return_in_combat_or_to_the_dead_or_to_a_member_with_no_maximum() {
    let mut w = load(&force_module(100, 10));
    let b = by_tag(&w, COMPANION);
    w.force_in_combat(b);
    events(&mut w, 600);
    assert_eq!(force_of(&w, b), 10, "in combat");
    // A member with no Force points at all.
    let mut w = load(&force_module(0, 0));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 600);
    assert_eq!(force_of(&w, b), 0);
    // The dead.
    let mut m = force_module(100, 10);
    delayed(&mut m, vec![(0.1, kill_b())]);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    w.force_in_combat(player()); // keeps the downed member from getting up
    events(&mut w, 600);
    assert!(w.is_dead(b));
    assert_eq!(force_of(&w, b), 10, "dead");
}

#[test]
fn the_recovery_progress_is_saved_and_the_restored_run_is_the_same() {
    let m = force_module(10, 4);
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    events(&mut w, 300);
    assert_eq!(force_of(&w, b), 4, "half a point so far");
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
    let a = events(&mut w, 300);
    let c = events(&mut restored, 300);
    assert_eq!(force_of(&w, b), 5);
    assert_eq!(force_of(&restored, b), 5, "the carried half point survived");
    assert_eq!(a, c);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&c, &restored.snapshot()).unwrap()
    );
}

/// Gives the template one level of the synthetic Force class (row 1, Force
/// die 6), so the creature is a Force user and its Force points are kept
/// when the module settles them.
fn force_class(m: &mut TestModule, file: &str) {
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    m.set(file, "ClassList", Value::List(vec![class]));
}

// ---- the second table shape: timed hit points (provisional) ----------------------

/// KotOR II's table shape: a `value` column keyed by row label.
fn k2_regeneration(base_out: &str, base_in: &str, con: &str, skill: &str) -> Vec<u8> {
    let mut t = TwoDa::new(vec!["value".into()]);
    for (label, v) in [
        ("timeperhp", "6.0"),
        ("outofcombathpbase", base_out),
        ("incombathpbase", base_in),
        ("conmodbonus", con),
        ("skillrankbonus", skill),
        ("fpregentime", "90.0"),
        ("outofcombatfpbase", "1.0"),
        ("incombatfpbase", "0.1"),
        ("wismodbonus", "0.00"),
        ("roomforcebonus", "0.075"),
    ] {
        t.rows.push(cotoroid_formats::twoda::TwoDaRow {
            label: label.into(),
            cells: vec![Some(v.into())],
        });
    }
    t.to_binary().expect("2da")
}

/// The party module with the K2-shape table and the companion at 5 of 20
/// hit points (Constitution 10: modifier 0).
fn timed_module(table: Vec<u8>) -> TestModule {
    let mut m = party_module();
    m.file("regeneration.2da", table);
    m.set("syn_b.utc", "CurrentHitPoints", Value::Short(5));
    m
}

fn hp_of(w: &World, id: EntityId) -> i32 {
    combat_common::hp(w, id)
}

#[test]
fn the_second_table_shape_gives_hit_points_every_interval_out_of_combat() {
    let w0 = load(&timed_module(k2_regeneration("1.0", "0.0", "0.3", "0.1")));
    let rates = w0.regen_rates().expect("table read");
    assert_eq!(rates.out_of_combat, (0, 0), "no whole-point rows");
    let t = rates.timed_health.expect("timed rule");
    assert_eq!(t.interval_ticks, 360);
    assert_eq!(
        (
            t.out_of_combat_milli,
            t.in_combat_milli,
            t.con_modifier_milli,
        ),
        (1000, 0, 300)
    );
    let mut w = load(&timed_module(k2_regeneration("1.0", "0.0", "0.3", "0.1")));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 359);
    assert_eq!(hp_of(&w, b), 5);
    events(&mut w, 1);
    assert_eq!(hp_of(&w, b), 6);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 8);
}

#[test]
fn a_fraction_per_step_is_carried_and_saved() {
    let m = timed_module(k2_regeneration("0.4", "0.0", "0.0", "0.0"));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    events(&mut w, 1_079);
    assert_eq!(hp_of(&w, b), 5, "0.4, 0.8 so far");
    events(&mut w, 1);
    assert_eq!(hp_of(&w, b), 6, "1.2 at the third step");
    events(&mut w, 360);
    assert_eq!(hp_of(&w, b), 6, "1.6");
    // Save with 0.6 carried; the restored run matches.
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
    let a = events(&mut w, 360);
    let c = events(&mut restored, 360);
    assert_eq!(hp_of(&w, b), 7, "2.0");
    assert_eq!(hp_of(&restored, b), 7, "the carried fraction survived");
    assert_eq!(a, c);
}

#[test]
fn constitution_adds_to_the_base_and_treat_injury_adds_nothing() {
    let mut m = timed_module(k2_regeneration("1.0", "0.0", "0.5", "0.25"));
    m.set("syn_b.utc", "Con", Value::Byte(14));
    let ranks: Vec<Struct> = (0..8)
        .map(|i| rank_entry(if i == 7 { 4 } else { 0 }))
        .collect();
    m.set("syn_b.utc", "SkillList", Value::List(ranks));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    // 1.0 + 0.5 x 2 = 2.0 a step; four Treat Injury ranks add nothing
    // (so not 3.0).
    events(&mut w, 360);
    assert_eq!(hp_of(&w, b), 7);
}

fn rank_entry(n: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("Rank", Value::Byte(n));
    s
}

#[test]
fn the_row_of_the_combat_state_is_read_and_a_zero_base_gives_nothing() {
    // Out of combat the base is 0 (and the bonuses are 0 at Constitution 10
    // with no ranks): nothing returns, though the in-combat base is 5.
    let mut w = load(&timed_module(k2_regeneration("0.0", "5.0", "0.0", "0.0")));
    let b = by_tag(&w, COMPANION);
    w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events(&mut w, 720);
    assert!(!w.in_combat(b), "the companion is not in the fight");
    assert_eq!(hp_of(&w, b), 5);
    // The leader is in the fight at the step, so the in-combat row serves
    // it: it is at full health, so only the cap is exercised.
    assert!(
        w.regen_rates()
            .unwrap()
            .timed_health
            .unwrap()
            .in_combat_milli
            == 5000
    );
}

#[test]
fn the_constitution_term_returns_hit_points_with_a_zero_base() {
    // Out of combat the base is 0 here; Constitution 14 (+2) x 0.5 still
    // returns 1.0 a step (the term is added in both states).
    let mut m = timed_module(k2_regeneration("0.0", "0.0", "0.5", "0.0"));
    m.set("syn_b.utc", "Con", Value::Byte(14));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 7);
}

#[test]
fn only_the_party_recovers_by_the_second_table_shape() {
    let mut m = timed_module(k2_regeneration("1.0", "0.0", "0.0", "0.0"));
    for label in ["HitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, Value::Short(20));
    }
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(5));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    let c = creature();
    let before = hp_of(&w, c);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 7, "the companion recovers");
    assert_eq!(hp_of(&w, c), before, "an area creature does not");
}

/// The timed module with the companion a Force user (30 points, none left)
/// at `good_evil`, standing in room 0, which the ARE rates `rating`.
fn rated_room_module(rating: i32, good_evil: u8) -> TestModule {
    let mut m = timed_module(k2_regeneration("1.0", "0.0", "0.0", "0.0"));
    force_class(&mut m, "syn_b.utc");
    m.set("syn_b.utc", "ForcePoints", Value::Short(30));
    m.set("syn_b.utc", "CurrentForce", Value::Short(0));
    m.set("syn_b.utc", "GoodEvil", Value::Byte(good_evil));
    let mut room = Struct::new(0);
    // The ARE names rooms as it likes; the match folds case.
    room.push("RoomName", Value::ExoString("SYN_R0".into()));
    room.push("ForceRating", Value::Int(rating));
    m.set("syn_area.are", "Rooms", Value::List(vec![room]));
    m
}

#[test]
fn the_room_force_rating_scales_force_recovery_by_alignment() {
    let force = |w: &World| w.sheet(by_tag(w, COMPANION)).unwrap().force_points;
    // Light side in a +50 room: 30 x 1.5 / 90 = 0.5 a second, a point
    // every 120 ticks.
    let m = rated_room_module(50, 100);
    let mut w = load(&m);
    assert_eq!(w.room_force_rating(by_tag(&w, COMPANION)), 50);
    events(&mut w, 119);
    assert_eq!(force(&w), 0);
    events(&mut w, 1);
    assert_eq!(force(&w), 1);
    // The rating is content: a restored world reads it again.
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
    assert_eq!(restored.room_force_rating(by_tag(&restored, COMPANION)), 50);
    let a = events(&mut w, 240);
    let r = events(&mut restored, 240);
    assert_eq!((force(&w), force(&restored)), (3, 3));
    assert_eq!(a, r);
    // Dark side there: 30 x 0.5 / 90, a point every 360 ticks.
    let mut w = load(&rated_room_module(50, 0));
    events(&mut w, 359);
    assert_eq!(force(&w), 0);
    events(&mut w, 1);
    assert_eq!(force(&w), 1);
    // Neutral: kept at 30 / 90, a point every 180 ticks.
    let mut w = load(&rated_room_module(50, 50));
    events(&mut w, 180);
    assert_eq!(force(&w), 1);
}

#[test]
fn the_maximum_caps_the_recovery() {
    let mut w = load(&timed_module(k2_regeneration("10.0", "0.0", "0.0", "0.0")));
    let b = by_tag(&w, COMPANION);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 20);
}

#[test]
fn a_k1_shape_table_is_unchanged_by_the_timed_rule() {
    let mut m = party_module();
    m.file(
        "regeneration.2da",
        regeneration([["0.0", "0.0"], ["2.0", "0.0"]]),
    );
    m.set("syn_b.utc", "CurrentHitPoints", Value::Short(5));
    let mut w = load(&m);
    assert_eq!(w.regen_rates().unwrap().timed_health, None);
    let b = by_tag(&w, COMPANION);
    events(&mut w, REGEN_INTERVAL_TICKS);
    assert_eq!(hp_of(&w, b), 7);
    // And the original's table (0.0) still gives no hit points.
    let mut m = party_module();
    m.file("regeneration.2da", original_table());
    m.set("syn_b.utc", "CurrentHitPoints", Value::Short(5));
    let mut w = load(&m);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, by_tag(&w, COMPANION)), 5);
}

#[test]
fn disabling_health_regeneration_stops_the_recovery() {
    let m = timed_module(k2_regeneration("1.0", "0.0", "0.0", "0.0"));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    w.set_health_regen_disabled(true);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 5);
    w.set_health_regen_disabled(false);
    events(&mut w, 360);
    assert_eq!(hp_of(&w, b), 6);
}

// ---- the second table shape: timed Force points -------------------

#[test]
fn the_second_table_shape_reads_the_force_rows() {
    let w = load(&timed_module(k2_regeneration("1.0", "0.0", "0.3", "0.1")));
    let f = w
        .regen_rates()
        .and_then(|r| r.timed_force)
        .expect("force rule");
    assert_eq!(
        (f.period_milli, f.out_of_combat_milli, f.in_combat_milli),
        (90_000, 1000, 100)
    );
}

#[test]
fn force_points_return_at_the_maximum_over_fpregentime_and_ignore_the_disable_flag() {
    let mut m = timed_module(k2_regeneration("1.0", "0.0", "0.3", "0.1"));
    force_class(&mut m, "syn_b.utc");
    m.set("syn_b.utc", "ForcePoints", Value::Short(30));
    m.set("syn_b.utc", "CurrentForce", Value::Short(0));
    let mut w = load(&m);
    let b = by_tag(&w, COMPANION);
    // DisableHealthRegen stops hit points, not Force points.
    w.set_health_regen_disabled(true);
    let force = |w: &World| w.sheet(b).unwrap().force_points;
    // 30 x 1.0 / 90 = 1/3 point a second: a point every 180 ticks, the
    // fraction carried between ticks.
    events(&mut w, 179);
    assert_eq!(force(&w), 0);
    events(&mut w, 1);
    assert_eq!(force(&w), 1);
    events(&mut w, 360);
    assert_eq!(force(&w), 3);
    assert_eq!(hp_of(&w, b), 5, "no hit points while disabled");
    // Capped at the maximum.
    events(&mut w, 180 * 40);
    assert_eq!(force(&w), 30);
}

#[test]
fn the_regenerate_force_points_feat_adds_a_quarter_to_the_recovery() {
    let force = |w: &World| w.sheet(by_tag(w, COMPANION)).unwrap().force_points;
    // 30 x 1.0 / 90 is a point every 180 ticks; with the feat 30 x 1.25 / 90
    // is one every 144.
    for (feat, ticks) in [(false, 180), (true, 144)] {
        let mut w = load(&rated_room_module(0, 50));
        let b = by_tag(&w, COMPANION);
        if feat {
            w.grant_test_feats(b, &[143]);
        }
        events(&mut w, ticks - 1);
        assert_eq!(force(&w), 0, "feat {feat}");
        events(&mut w, 1);
        assert_eq!(force(&w), 1, "feat {feat}");
    }
}

#[test]
fn the_room_force_rating_moves_the_saves_of_kotor_two_by_alignment() {
    use cotoroid_protocol::SaveKind;
    use cotoroid_resources::GameId::{K1, K2};
    for (good_evil, k2) in [(100, 5), (60, 5), (59, 0), (41, 0), (40, -5), (0, -5)] {
        let mut w = load(&rated_room_module(5, good_evil));
        let b = by_tag(&w, COMPANION);
        for save in [SaveKind::Fortitude, SaveKind::Reflex, SaveKind::Will] {
            let mut total = |game| -> i32 {
                w.set_game_for_test(game);
                let parts = w.save_modifiers(b, save, 0).unwrap();
                parts.iter().map(|m| m.value).sum()
            };
            assert_eq!(total(K2) - total(K1), k2, "{save:?} at {good_evil}");
        }
    }
}

#[test]
fn a_strong_room_gives_a_save_sixty_at_most_but_takes_off_all_of_its_rating() {
    use cotoroid_protocol::SaveKind;
    use cotoroid_resources::GameId::{K1, K2};
    for (good_evil, k2) in [(0, 60), (50, 0), (100, -100)] {
        let mut w = load(&rated_room_module(-100, good_evil));
        let b = by_tag(&w, COMPANION);
        let mut total = |game| -> i32 {
            w.set_game_for_test(game);
            let parts = w.save_modifiers(b, SaveKind::Will, 0).unwrap();
            parts.iter().map(|m| m.value).sum()
        };
        assert_eq!(total(K2) - total(K1), k2, "at {good_evil}");
    }
}

#[test]
fn the_regenerate_vitality_points_feat_adds_half_a_point_a_step() {
    let mut w = load(&timed_module(k2_regeneration("1.0", "0.0", "0.0", "0.0")));
    let b = by_tag(&w, COMPANION);
    w.grant_test_feats(b, &[196]);
    events(&mut w, 720);
    assert_eq!(hp_of(&w, b), 8, "1.5 a step");
}
