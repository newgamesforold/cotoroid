// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056 decision 16 (amended): a companion starts no fight
//! with a creature that is not part of the fight the party is in. The rule is
//! always on; there is no setting. The content's script attacks (and hostile
//! powers) aimed at an idle creature are retargeted to a foe that is part of
//! the fight, or refused; a foe that attacks the leader or the companion
//! itself is still fought; the Smart tactician never picks an idle foe. The
//! fight is the foes engaged with the party plus the creatures in combat
//! within 10 m that are allies of one of them (one hop).
//!
//! The companions `SYN_M` and `SYN_B` join the party at load; the hostiles
//! `SYN_H` (nearer) and `SYN_G` stand across the room (factions 2 and 1 of
//! the synthetic `repute.2da`). Nothing here has an AI script of its own:
//! each test queues the attacks it wants as delayed commands. Synthetic
//! content only.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::ai::support::{
    FIGHT_GROUP_RADIUS_MM, choose_target, engaged_with_party, fallen_to_party, in_current_fight,
};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId, PartyTactics, Position};

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d};

/// Every creature's hit points.
const HP: i16 = 2000;
/// The synthetic hostile power's row.
const FRAG: i32 = 0;

fn spells_2da() -> Vec<u8> {
    let frag = [
        "Frag", "50", "0", "****", "1", "ip0", "0x1101", "3", "L", "syn_frag", "170", "1330", "0",
        "hand", "1", "0x00", "****",
    ];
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
            "itemtargeting",
        ],
        &[frag.as_slice()],
    )
    .to_binary()
    .expect("2da")
}

/// `DelayCommand(sec, AssignCommand(who, <what>))`.
fn later(sec: f32, who: &str, what: St) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(sec),
            act(vec![d("AssignCommand", vec![obj(who), act(vec![what])])]),
        ],
    )
}

fn attack(target: E) -> St {
    d("ActionAttack", vec![target, E::I(0)])
}

fn frag_at(target: E) -> St {
    d(
        "ActionUseTalentOnObject",
        vec![call("TalentSpell", vec![E::I(FRAG)]), target],
    )
}

/// The module: `extra` runs at module load, after the companions join.
fn module(extra: Vec<St>) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("spells.2da", spells_2da());
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_b", "SYN_B", (2.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    add_creature(&mut m, "syn_g", "SYN_G", (2.5, 3.5, 0.0), 1, Some(3));
    for t in ["syn_m", "syn_b", "syn_h", "syn_g"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(HP));
        }
    }
    m.script(
        "syn_frag",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(5)]),
                call("GetSpellTargetObject", vec![]),
                E::F(0.0),
            ],
        )],
    );
    let mut body = vec![
        d("AddPartyMember", vec![E::I(2), obj("SYN_M")]),
        d("AddPartyMember", vec![E::I(3), obj("SYN_B")]),
    ];
    body.extend(extra);
    m.script("syn_ce_join", body);
    m.on_module_load("syn_ce_join");
    m
}

fn load(m: &TestModule) -> World {
    m.load_seeded(
        ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
        0,
    )
    .world
}

struct Cast {
    player: EntityId,
    m: EntityId,
    b: EntityId,
    h: EntityId,
    g: EntityId,
}

fn cast_of(world: &World) -> Cast {
    Cast {
        player: world.control().leader().expect("a leader"),
        m: by_tag(world, "SYN_M"),
        b: by_tag(world, "SYN_B"),
        h: by_tag(world, "SYN_H"),
        g: by_tag(world, "SYN_G"),
    }
}

fn send(world: &mut World, command: CoreCommand) {
    let (events, _) = world.step(&[cmd(900, command)]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// The targets of the attacks `attacker` resolved, in order.
fn hits(events: &[CoreEvent], attacker: EntityId) -> Vec<EntityId> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker: a,
                target,
                ..
            } if *a == attacker => Some(*target),
            _ => None,
        })
        .collect()
}

// ---- the gate -----------------------------------------------------------------

#[test]
fn an_idle_foe_is_refused_adr0056() {
    let orders = vec![
        later(1.0, "SYN_M", attack(obj("SYN_H"))),
        later(1.0, "SYN_B", attack(obj("SYN_H"))),
    ];
    let mut world = load(&module(orders));
    let c = cast_of(&world);
    let events = run(&mut world, 900);
    assert!(hits(&events, c.m).is_empty() && hits(&events, c.b).is_empty());
    assert!(!engaged_with_party(&world, c.h));
    assert!(!in_current_fight(&world, c.h));
    let stats = world.ai_stats();
    assert_eq!((stats.engage_refused, stats.engage_retargets), (2, 0));
}

#[test]
fn a_foe_attacking_the_leader_is_fought_and_an_idle_one_is_retargeted_adr0056() {
    let extra = vec![
        later(1.0, "SYN_G", attack(call("GetFirstPC", vec![]))),
        later(4.0, "SYN_M", attack(obj("SYN_G"))),
        later(4.0, "SYN_B", attack(obj("SYN_H"))),
    ];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    let events = run(&mut world, 1200);
    assert!(
        hits(&events, c.g).contains(&c.player),
        "the leader is attacked"
    );
    assert!(hits(&events, c.m).contains(&c.g), "the attacker is fought");
    assert!(
        !hits(&events, c.m).contains(&c.h) && !hits(&events, c.b).contains(&c.h),
        "the idle one is left alone"
    );
    assert!(
        hits(&events, c.b).contains(&c.g),
        "the idle target was swapped for the foe fighting the party"
    );
    let stats = world.ai_stats();
    assert_eq!(stats.engage_retargets, 1, "{stats:?}");
    assert_eq!(stats.engage_refused, 0);
}

#[test]
fn a_foe_attacking_the_companion_itself_is_fought_back_adr0056() {
    let extra = vec![
        later(1.0, "SYN_G", attack(obj("SYN_M"))),
        later(4.0, "SYN_M", attack(obj("SYN_G"))),
    ];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    let events = run(&mut world, 900);
    assert!(hits(&events, c.m).contains(&c.g));
    assert_eq!(world.ai_stats().engage_refused, 0);
}

#[test]
fn a_hostile_power_at_an_idle_foe_is_refused_adr0056() {
    let extra = vec![later(1.0, "SYN_M", frag_at(obj("SYN_H")))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    let events = run(&mut world, 600);
    let casts = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::CastStarted { caster, .. } if *caster == c.m))
        .count();
    assert_eq!(casts, 0);
    assert!(world.ai_stats().engage_refused >= 1);
}

#[test]
fn the_leader_is_never_gated_adr0056() {
    let extra = vec![later(1.0, "SYN_M", attack(obj("SYN_H")))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    // The player orders an attack on the idle foe: the command path is
    // untouched.
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::Attack {
            actor: c.player,
            target: c.h,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
    )]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    let events = run(&mut world, 600);
    assert!(hits(&events, c.player).contains(&c.h));
    // Now the party is fighting it, so the companion's attack goes through.
    assert!(engaged_with_party(&world, c.h));
    assert!(in_current_fight(&world, c.h));
}

// ---- the group rule --------------------------------------------

#[test]
fn an_in_combat_ally_of_an_engaged_foe_within_10_m_is_part_of_the_fight_adr0056() {
    let extra = vec![later(1.0, "SYN_G", attack(call("GetFirstPC", vec![])))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    run(&mut world, 300);
    assert!(engaged_with_party(&world, c.g));
    assert!(!engaged_with_party(&world, c.h));
    // Idle: not in combat, so not part of the fight.
    assert!(!in_current_fight(&world, c.h));
    // In combat, 1 m from G (its ally, engaged with the party): part of it.
    world.force_in_combat(c.h);
    assert!(in_current_fight(&world, c.h));
    assert!(!engaged_with_party(&world, c.h), "not engaged itself");
}

#[test]
fn a_companion_may_attack_a_foe_of_the_current_group_that_has_not_attacked_yet_adr0056() {
    let extra = vec![
        later(1.0, "SYN_G", attack(call("GetFirstPC", vec![]))),
        // Long after H is put in combat below.
        later(20.0, "SYN_M", attack(obj("SYN_H"))),
    ];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    run(&mut world, 300);
    world.force_in_combat(c.h);
    let events = run(&mut world, 3000);
    assert!(
        hits(&events, c.m).contains(&c.h),
        "the in-combat group member is attacked"
    );
    assert_eq!(world.ai_stats().engage_refused, 0);
}

#[test]
fn a_foe_in_combat_beyond_10_m_of_any_engaged_foe_is_not_part_of_the_fight_adr0056() {
    let extra = vec![later(1.0, "SYN_G", attack(call("GetFirstPC", vec![])))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    run(&mut world, 300);
    assert!(engaged_with_party(&world, c.g));
    world.force_in_combat(c.h);
    assert!(in_current_fight(&world, c.h));
    let g_at = world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == c.g)
        .unwrap()
        .position;
    let far = |dx: i64| Position {
        x_mm: g_at.x_mm + dx,
        ..g_at
    };
    // Just inside, then just outside the radius.
    assert!(world.test_set_position(c.h, far(FIGHT_GROUP_RADIUS_MM)));
    assert!(in_current_fight(&world, c.h), "exactly 10 m is inside");
    assert!(world.test_set_position(c.h, far(FIGHT_GROUP_RADIUS_MM + 1)));
    assert!(!in_current_fight(&world, c.h), "beyond 10 m is outside");
}

#[test]
fn an_in_combat_foe_with_no_engaged_ally_is_not_part_of_the_fight_adr0056() {
    // Nobody attacks the party: H and G are in combat (with someone else),
    // neither is engaged, so neither counts; the hop is one, never a chain.
    let mut world = load(&module(vec![]));
    let c = cast_of(&world);
    run(&mut world, 30);
    world.force_in_combat(c.h);
    world.force_in_combat(c.g);
    assert!(!engaged_with_party(&world, c.g));
    assert!(!in_current_fight(&world, c.h));
    assert!(!in_current_fight(&world, c.g));
}

// ---- Smart targeting ----------------------------------------------------------

#[test]
fn smart_targeting_never_picks_an_idle_foe_adr0056() {
    let extra = vec![later(1.0, "SYN_G", attack(call("GetFirstPC", vec![])))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    send(
        &mut world,
        CoreCommand::SetPartyTactics {
            tactics: PartyTactics::Smart,
        },
    );
    run(&mut world, 300);
    // The hostile nearer to the companion is nearly dead: a finishing
    // blow that the tactician would take if it were a candidate.
    let (fp, max_fp) = {
        let s = world.sheet(c.h).unwrap();
        (s.force_points, s.max_force_points)
    };
    world.test_set_points(c.h, 1, fp, max_fp);
    assert!(engaged_with_party(&world, c.g));
    assert!(!in_current_fight(&world, c.h));
    assert_eq!(choose_target(&world, c.m, c.g), c.g, "never the idle foe");
}

// ---- the controlled character -------------------------------------

/// The leader's `Attack` on `target`, replacing what it does.
fn leader_attacks(world: &mut World, leader: EntityId, target: EntityId) {
    send(
        world,
        CoreCommand::Attack {
            actor: leader,
            target,
            queue: cotoroid_protocol::QueueMode::Replace,
        },
    );
}

fn died(events: &[CoreEvent], id: EntityId) -> bool {
    events
        .iter()
        .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == id))
}

fn one_hit_point(world: &mut World, id: EntityId) {
    let (fp, max_fp) = {
        let s = world.sheet(id).unwrap();
        (s.force_points, s.max_force_points)
    };
    world.test_set_points(id, 1, fp, max_fp);
}

#[test]
fn the_leader_takes_the_next_foe_of_the_current_fight_after_a_kill_adr0056() {
    let extra = vec![later(1.0, "SYN_G", attack(call("GetFirstPC", vec![])))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    run(&mut world, 300);
    assert!(engaged_with_party(&world, c.g));
    world.force_in_combat(c.h);
    one_hit_point(&mut world, c.g);
    leader_attacks(&mut world, c.player, c.g);
    // Up to the death: the body is removed 3 s later (ADR-0025 am. 18).
    let mut events = Vec::new();
    for _ in 0..600 {
        events.extend(run(&mut world, 1));
        if died(&events, c.g) {
            break;
        }
    }
    assert!(died(&events, c.g), "the first foe falls");
    // G's body holds its group together: H, in combat beside it, is still
    // part of the fight.
    assert!(fallen_to_party(&world, c.g));
    assert!(in_current_fight(&world, c.h));
    events.extend(run(&mut world, 1200));
    assert!(
        hits(&events, c.player).contains(&c.h),
        "after G the leader goes on to H"
    );
    assert_eq!(world.combat_stats().leader_next_foe, 1);
}

#[test]
fn the_leader_stops_when_no_foe_of_the_fight_is_left_adr0056() {
    // The leader kills an idle foe it chose; the other one stays idle (not
    // in combat), so it is not part of the fight and the leader stops.
    let mut world = load(&module(vec![]));
    let c = cast_of(&world);
    run(&mut world, 30);
    one_hit_point(&mut world, c.h);
    leader_attacks(&mut world, c.player, c.h);
    let events = run(&mut world, 3000);
    assert!(died(&events, c.h));
    assert!(!in_current_fight(&world, c.g));
    assert!(!hits(&events, c.player).contains(&c.g));
    assert_eq!(world.combat_stats().leader_next_foe, 0);
}

// ---- party combat propagation --------------------------------

#[test]
fn an_attack_on_a_companion_puts_the_party_nearby_in_combat() {
    let extra = vec![later(1.0, "SYN_G", attack(obj("SYN_M")))];
    let mut world = load(&module(extra));
    let c = cast_of(&world);
    run(&mut world, 30);
    assert!(!world.in_combat(c.player) && !world.in_combat(c.b));
    // B far beyond any sight range: it stays out of it.
    let b_at = world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == c.b)
        .unwrap()
        .position;
    assert!(world.test_set_position(
        c.b,
        Position {
            x_mm: b_at.x_mm + 400_000,
            ..b_at
        }
    ));
    let events = run(&mut world, 300);
    assert!(hits(&events, c.g).contains(&c.m), "M is attacked");
    assert!(world.in_combat(c.m));
    assert!(world.in_combat(c.player), "the leader nearby joins");
    assert!(!world.in_combat(c.b), "the member far away does not");
    assert!(world.combat_stats().party_combat_joined >= 1);
    // Only the flag: the leader was given no attack.
    assert!(hits(&events, c.player).is_empty());
}
