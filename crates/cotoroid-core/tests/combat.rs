// SPDX-License-Identifier: GPL-3.0-or-later

//! Combat (ADR-0022, `specs/combat.md`) on the synthetic module: the
//! `Attack` command, rounds, rolls, damage, death, the committed round,
//! the combat hooks and routines, the paused-command
//! table. Tests that pin a provisional choice say so in their doc comment.

use crate::combat_common;
use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::world_save::without_debug;
use cotoroid_core::{
    DEFAULT_HIT_TICK, DUEL_PHASE_TICKS, Locomotion, MELEE_RANGE_MM, ROUND_TICKS, WeaponProfile,
    World,
};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    AttackEndReason, AttackRefusal, CancelCause, CommandClass, CoreCommand, CoreEvent, DamageCause,
    DamagePrevented, DeathCause, DefaultAction, Facing, Gait, LockKind, ModifierSource, Position,
    Query, QueryResult, QueueMode, RejectReason, ScriptHook, ScriptSource, SteerStopReason, Tick,
    Unavailable, WeaponSource,
};

use combat_common::*;
use interact_common::move_object;
use scripts_common::{E, St, act, call, d, s, tag};

fn steer(heading: u16, gait: Gait) -> CoreCommand {
    CoreCommand::Steer {
        actor: player(),
        heading: Facing(heading),
        gait,
    }
}

/// The end of the first round's clip: a round from tick 1, a 90-tick swing.
const CLIP_END: u64 = 91;

/// Attacks the creature at tick 1 (in reach at once) with forced faces.
pub(crate) fn first_round(
    world: &mut World,
    faces: &[u32],
) -> (cotoroid_protocol::ActionId, Vec<CoreEvent>) {
    world.force_combat_rolls(faces);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).unwrap_or_else(|| panic!("accepted: {events:?}"));
    (action, events)
}

fn hook_ran(events: &[CoreEvent], hook: ScriptHook) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                source: ScriptSource::Hook(h),
                ..
            } if *h == hook => Some(tick.0),
            _ => None,
        })
        .collect()
}

#[test]
fn an_unarmed_hit_is_d20_plus_bonus_against_defence_and_lands_at_the_hit_event() {
    let mut world = load(&module(), 0);
    // The default player is the first player class of the synthetic table
    // at level 1: base attack bonus 1, Strength 16 (+3), Dexterity 14.
    let (action, mut events) = first_round(&mut world, &[15, 3]);
    let r = resolved(&events);
    assert_eq!(r.len(), 1, "the round starts in the command's tick");
    let (tick, roll, bonus, defence, hit, critical, damage, hit_tick, end) = r[0];
    assert_eq!((tick, roll, bonus, defence), (1, 15, 4, 10));
    assert!(hit && !critical);
    // 1d4 (3) + Strength 3.
    assert_eq!(damage, Some(6));
    assert_eq!(hit_tick, 1 + HIT_TICKS, "from the model's hit event");
    assert_eq!(end, ROUND_TICKS);
    let breakdown = events.iter().find_map(|e| match e {
        CoreEvent::AttackResolved {
            bonus_modifiers,
            defence_modifiers,
            weapon,
            damage,
            ..
        } => Some((
            bonus_modifiers.clone(),
            defence_modifiers.clone(),
            *weapon,
            damage.clone(),
        )),
        _ => None,
    });
    let (bm, dm, weapon, dmg) = breakdown.expect("resolved");
    assert_eq!(
        bm.iter().map(|m| (m.source, m.value)).collect::<Vec<_>>(),
        vec![
            (ModifierSource::BaseAttackBonus, 1),
            (ModifierSource::Strength, 3)
        ]
    );
    assert_eq!(
        dm.iter().map(|m| (m.source, m.value)).collect::<Vec<_>>(),
        vec![
            (ModifierSource::DefenceBase, 10),
            (ModifierSource::Dexterity, 0),
            (ModifierSource::ClassDefence, 0)
        ]
    );
    assert_eq!(weapon, WeaponSource::Unarmed);
    let dmg = dmg.expect("damage");
    assert_eq!(
        (dmg.dice, dmg.sides, dmg.multiplier, dmg.damage_type),
        (vec![3], 4, 1, 1)
    );
    // The attack animation of the model starts with the round.
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { entity, animation, ticks: Some(90), .. }
            if *entity == player() && animation == "g8a1")));
    assert_eq!(
        world.combat_draws(),
        2,
        "a hit without a threat: d20 and d4"
    );
    // Nothing lands before the hit tick.
    events.extend(idle(&mut world, HIT_TICKS - 1));
    assert!(damaged(&events).is_empty());
    assert_eq!(hp(&world, creature()), 20);
    let landed = idle(&mut world, 1);
    assert_eq!(
        damaged(&landed),
        vec![(1 + HIT_TICKS, creature(), 6, 6, 14)]
    );
    assert!(landed.iter().any(|e| matches!(e,
        CoreEvent::Damaged { source: Some(s), cause: DamageCause::Attack(a), prevented: None, .. }
            if *s == player() && *a == action)));
    assert_eq!(hp(&world, creature()), 14);
}

#[test]
fn a_miss_draws_one_die_and_deals_nothing() {
    let mut world = load(&module(), 0);
    let (_, events) = first_round(&mut world, &[1]);
    let r = resolved(&events);
    assert!(!r[0].4, "a natural 1 misses");
    assert_eq!(r[0].6, None);
    assert_eq!(world.combat_draws(), 1);
    let rest = idle(&mut world, ROUND_TICKS);
    assert!(damaged(&rest).is_empty());
    assert_eq!(hp(&world, creature()), 20);
    // 5 + 4 = 9 < 10 misses; 6 + 4 = 10 hits (at least the defence).
    let mut w = load(&module(), 0);
    assert!(!resolved(&first_round(&mut w, &[5]).1)[0].4);
    let mut w = load(&module(), 0);
    assert!(resolved(&first_round(&mut w, &[6, 1]).1)[0].4);
}

#[test]
fn a_confirmed_critical_with_a_synthetic_weapon_multiplies_the_damage() {
    let mut world = load(&module(), 0);
    world.set_test_weapon(
        player(),
        WeaponProfile {
            source: WeaponSource::Test,
            dice: 2,
            sides: 6,
            damage_type: 4,
            threat: 2,
            multiplier: 3,
            ranged: false,
            range_mm: MELEE_RANGE_MM,
            gap_mm: None,
            base_factor: 1,
        },
    );
    // 19 threatens; the confirmation 6 + 4 >= 10 confirms; 2d6 = 4 + 5,
    // plus Strength 3, times 3.
    let (_, events) = first_round(&mut world, &[19, 6, 4, 5]);
    let crit = events.iter().find_map(|e| match e {
        CoreEvent::AttackResolved {
            threat,
            confirm_roll,
            critical,
            damage,
            weapon,
            ..
        } => Some((*threat, *confirm_roll, *critical, damage.clone(), *weapon)),
        _ => None,
    });
    let (threat, confirm, critical, damage, weapon) = crit.expect("resolved");
    assert!(threat && critical);
    assert_eq!(confirm, Some(6));
    assert_eq!(weapon, WeaponSource::Test);
    let damage = damage.expect("damage");
    assert_eq!(
        (damage.multiplier, damage.total, damage.damage_type),
        (3, 36, 4)
    );
    assert_eq!(world.combat_draws(), 4);
    // Unconfirmed (5 + 4 < 10): normal damage.
    let mut w = load(&module(), 0);
    w.set_test_weapon(player(), w.weapon_profile(player()));
    let (_, e) = first_round(&mut w, &[20, 5, 2]);
    let r = resolved(&e);
    assert!(
        r[0].4 && !r[0].5,
        "a natural 20 hits; the threat is not confirmed"
    );
    assert_eq!(r[0].6, Some(5));
}

#[test]
fn rounds_follow_every_180_ticks() {
    let mut m = module();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(100));
    m.set("syn_c.utc", "HitPoints", Value::Short(100));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(100));
    let mut world = load(&m, 3);
    let (action, mut events) = first_round(&mut world, &[]);
    events.extend(idle(&mut world, 3 * ROUND_TICKS));
    let starts: Vec<u64> = resolved(&events).iter().map(|r| r.0).collect();
    assert_eq!(starts, vec![1, 181, 361, 541]);
    let ends: Vec<(u64, u32)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CombatRoundEnded {
                tick,
                action: a,
                round,
                ..
            } if *a == action => Some((tick.0, *round)),
            _ => None,
        })
        .collect();
    assert_eq!(ends, vec![(180, 1), (360, 2), (540, 3)]);
    // Damage lands at each round's hit event.
    for r in resolved(&events) {
        assert_eq!(r.7, r.0 + HIT_TICKS);
        assert_eq!(r.8, r.0 + ROUND_TICKS - 1);
    }
    assert!(world.in_combat(player()) && world.in_combat(creature()));
}

#[test]
fn without_a_hit_event_the_damage_lands_at_half_a_round() {
    let mut m = module();
    m.remove("syn_mc.mdl");
    let mut world = load(&m, 0);
    let (_, events) = first_round(&mut world, &[15, 2]);
    let r = resolved(&events);
    assert_eq!(r[0].7, 1 + DEFAULT_HIT_TICK);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { animation, ticks: Some(60), .. } if animation == "g8a1")));
    assert_eq!(world.combat_stats().animation_unavailable, 1);
}

#[test]
fn death_at_zero_fires_on_death_with_the_killer_and_ends_the_attack() {
    let mut m = module();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(5));
    m.set("syn_c.utc", "HitPoints", Value::Short(5));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(5));
    // OnDeath records whether the killer and the last attacker are the PC.
    m.script(
        "syn_death",
        vec![
            St::If(
                E::EqI(
                    Box::new(call("GetIsPC", vec![call("GetLastKiller", vec![])])),
                    Box::new(E::I(1)),
                ),
                vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(42)])],
                vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
            ),
            d(
                "SetGlobalBoolean",
                vec![
                    s("syn_flag"),
                    call("GetIsPC", vec![call("GetLastAttacker", vec![E::SelfObj])]),
                ],
            ),
        ],
    );
    m.script(
        "syn_dmg",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    m.hook("syn_c.utc", "ScriptDeath", "syn_death");
    m.hook("syn_c.utc", "ScriptDamaged", "syn_dmg");
    let mut world = load(&m, 0);
    let (action, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(until_end(&mut world, action, 400));
    assert_eq!(damaged(&events), vec![(1 + HIT_TICKS, creature(), 7, 5, 0)]);
    let died: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Died {
                tick,
                entity,
                killer,
                cause,
            } => Some((tick.0, *entity, *killer, *cause)),
            _ => None,
        })
        .collect();
    assert_eq!(
        died,
        vec![(
            1 + HIT_TICKS,
            creature(),
            Some(player()),
            DeathCause::Damage
        )]
    );
    // The killing blow fires OnDeath, not OnDamaged (KotOR.js).
    assert_eq!(hook_ran(&events, ScriptHook::Death), vec![1 + HIT_TICKS]);
    assert!(hook_ran(&events, ScriptHook::Damaged).is_empty());
    assert_eq!(num(&world, "syn_num"), Some(42));
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert!(world.is_dead(creature()));
    // ADR-0047: the kill frees the player's attacker at the last hit.
    assert_eq!(
        ended(&events, action),
        Some((1 + HIT_TICKS, AttackEndReason::TargetDead, 1))
    );
    // A dead creature is no longer attacked or talked to.
    let (e, _) = world.step(&[cmd(2, attack(creature(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&e, 2),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::CannotAttack(AttackRefusal::Dead)
        ))
    );
    let (e, _) = world.step(&[cmd(
        3,
        CoreCommand::Interact {
            actor: player(),
            target: creature(),
            queue: QueueMode::Replace,
        },
    )]);
    assert_eq!(
        outcome(&e, 3),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::CannotInteract(Unavailable::Dead)
        ))
    );
}

#[test]
fn min_one_hp_stops_at_one_and_plot_takes_nothing() {
    let mut m = module();
    m.set("syn_c.utc", "Min1HP", Value::Byte(1));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(3));
    m.set("syn_c.utc", "HitPoints", Value::Short(3));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(3));
    let mut world = load(&m, 0);
    let (_, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(idle(&mut world, HIT_TICKS));
    assert_eq!(damaged(&events), vec![(1 + HIT_TICKS, creature(), 7, 2, 1)]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::Damaged {
            prevented: Some(DamagePrevented::MinOneHp),
            ..
        }
    )));
    assert!(!world.is_dead(creature()));
    assert!(!events.iter().any(|e| matches!(e, CoreEvent::Died { .. })));

    let mut m = module();
    m.set("syn_c.utc", "Plot", Value::Byte(1));
    let mut world = load(&m, 0);
    let (_, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(idle(&mut world, HIT_TICKS));
    assert_eq!(
        damaged(&events),
        vec![(1 + HIT_TICKS, creature(), 7, 0, 20)]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::Damaged {
            prevented: Some(DamagePrevented::Plot),
            ..
        }
    )));
}

#[test]
fn a_steer_during_a_round_waits_for_its_end() {
    let mut world = load(&module(), 0);
    let (action, _) = first_round(&mut world, &[15, 4]);
    idle(&mut world, 9);
    let before = world.placement(player()).expect("player").0;
    let (events, _) = world.step(&[cmd(2, steer(0, Gait::Run))]);
    assert!(matches!(
        outcome(&events, 2),
        Some(cotoroid_protocol::CommandOutcome::Accepted { .. })
    ));
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::SteerSuppressed { actor, until, .. }
            if *actor == player() && *until == Tick(CLIP_END))));
    // The swing goes on, its damage lands, the player does not move.
    let mut rest = Vec::new();
    for _ in 0..(CLIP_END - 12) {
        let (e, _) = world.step(&[]);
        assert_eq!(world.placement(player()).expect("player").0, before);
        rest.extend(e);
    }
    assert_eq!(
        damaged(&rest).len(),
        1,
        "the started attack deals its damage"
    );
    // At the clip's end the attack ends and the steer takes effect (ADR-0047).
    let (e, _) = world.step(&[]);
    assert_eq!(
        ended(&e, action),
        Some((CLIP_END, AttackEndReason::Cancelled(CancelCause::Steer), 1))
    );
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer {
            gait: Gait::Run,
            ..
        })
    ));
    world.step(&[]);
    assert_ne!(world.placement(player()).expect("player").0, before);
    assert!(
        resolved(&idle(&mut world, ROUND_TICKS)).is_empty(),
        "no new round"
    );
}

#[test]
fn a_stop_withdraws_a_waiting_steer_and_the_attack_goes_on() {
    let mut world = load(&module(), 0);
    let (action, _) = first_round(&mut world, &[15, 4]);
    world.step(&[cmd(2, steer(0, Gait::Run))]);
    world.step(&[cmd(3, steer(0, Gait::Stop))]);
    let events = idle(&mut world, ROUND_TICKS + 5);
    assert_eq!(ended(&events, action), None);
    assert_eq!(resolved(&events).len(), 1, "the second round started");
}

/// The player's path corners of `events`, one list per plan.
fn player_plans(events: &[CoreEvent]) -> Vec<Vec<Position>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PathPlanned {
                entity, corners, ..
            } if *entity == player() => Some(corners.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_attacker_turns_after_a_target_that_moved_and_a_still_one_gets_one_plan() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);

    let mut still = load(&m, 0);
    let (e, _) = still.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let mut seen = e;
    seen.extend(idle(&mut still, 20));
    assert_eq!(player_plans(&seen).len(), 1, "the target stood still");

    m.script(
        "syn_go",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d(
                    "ActionForceMoveToLocation",
                    vec![
                        call("Location", vec![E::V(5.5, 0.5, 0.0), E::F(0.0)]),
                        E::I(1),
                        E::F(30.0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_go");
    let mut world = load(&m, 0);
    let (e, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&e, 1).expect("accepted");
    let mut seen = e;
    let start = world.placement(creature()).expect("c").0;
    for _ in 0..40 {
        seen.extend(world.step(&[]).0);
    }
    let there = world.placement(creature()).expect("c").0;
    assert!(
        there.y_mm < start.y_mm - 1_500,
        "the target walked: {there:?}"
    );
    assert_eq!(ended(&seen, action), None, "the attack is still going");
    let plans = player_plans(&seen);
    assert!(plans.len() >= 2, "plans: {}", plans.len());
    // The last plan leads to about where the target is, not where it was.
    let end = *plans.last().and_then(|p| p.last()).expect("a corner");
    assert!(
        (end.y_mm - there.y_mm).abs() <= MELEE_RANGE_MM && end.y_mm < 2_500,
        "the old point was at y 3,500: end {end:?}, target {there:?}"
    );
}

#[test]
fn a_steer_during_the_approach_cancels_the_attack_at_once() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    let mut world = load(&m, 0);
    let (e, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&e, 1).expect("accepted");
    let mut walk = e;
    walk.extend(idle(&mut world, 5));
    assert!(
        walk.iter()
            .any(|e| matches!(e, CoreEvent::PathPlanned { entity, .. } if *entity == player()))
    );
    assert!(resolved(&walk).is_empty());
    let (e, _) = world.step(&[cmd(2, steer(0, Gait::Run))]);
    assert!(
        !e.iter()
            .any(|e| matches!(e, CoreEvent::SteerSuppressed { .. }))
    );
    assert_eq!(
        ended(&e, action),
        Some((7, AttackEndReason::Cancelled(CancelCause::Steer), 0))
    );
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
}

#[test]
fn an_approach_walks_into_reach_then_the_round_starts() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    let mut world = load(&m, 0);
    let (e, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&e, 1).expect("accepted");
    let mut events = e;
    for _ in 0..600 {
        let (e, _) = world.step(&[]);
        let started = !resolved(&e).is_empty();
        events.extend(e);
        if started {
            break;
        }
    }
    let r = resolved(&events);
    assert_eq!(r.len(), 1, "a round started after the approach");
    let here = world.placement(player()).expect("p").0;
    let there = world.placement(creature()).expect("c").0;
    let (dx, dy) = (here.x_mm - there.x_mm, here.y_mm - there.y_mm);
    assert!(dx * dx + dy * dy <= MELEE_RANGE_MM * MELEE_RANGE_MM);
    assert!(ended(&events, action).is_none());
}

#[test]
fn a_replace_during_a_round_switches_at_the_clip_end() {
    let mut world = load(&module(), 0);
    let (first, _) = first_round(&mut world, &[15, 4]);
    idle(&mut world, 10);
    let (e, _) = world.step(&[cmd(2, attack(creature(), QueueMode::Replace))]);
    let second = queued(&e, 2).expect("accepted");
    assert_eq!(ended(&e, first), None, "kept to the end of its round");
    let events = idle(&mut world, ROUND_TICKS);
    // ADR-0047: released at the end of the clip; in reach, the next round
    // still waits for the old round's end.
    assert_eq!(
        ended(&events, first),
        Some((
            CLIP_END,
            AttackEndReason::Cancelled(CancelCause::Replaced),
            1
        ))
    );
    let starts: Vec<u64> = resolved(&events).iter().map(|r| r.0).collect();
    assert_eq!(
        starts,
        vec![ROUND_TICKS + 1],
        "the new attack's first round"
    );
    assert!(ended(&events, second).is_none());
    assert_eq!(world.combat_stats().replaces_deferred, 1);
}

#[test]
fn clear_all_actions_ends_a_committed_round_at_once() {
    let mut m = module();
    // At tick 30 a delayed command clears the player's actions.
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("ClearAllActions", vec![])]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    let (action, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(idle(&mut world, 60));
    let (tick, reason, _) = ended(&events, action).expect("ended");
    assert_eq!(
        reason,
        AttackEndReason::Cancelled(CancelCause::ClearAllActions)
    );
    assert!(tick < 1 + HIT_TICKS, "before the hit landed");
    assert!(damaged(&events).is_empty());
}

/// At tick 30 of the creature's fight a delayed command runs `stop` and then
/// orders the attack on the player again: the starts of its rounds.
fn rounds_of_a_creature_that_attacks_again(stop: scripts_common::St) -> (Vec<u64>, World) {
    let strike = || d("ActionAttack", vec![call("GetFirstPC", vec![]), E::I(0)]);
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                scripts_common::tag("SYN_CREATURE"),
                act(vec![
                    strike(),
                    d("DelayCommand", vec![E::F(0.5), act(vec![stop, strike()])]),
                ]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    let events = idle(&mut world, 2 * ROUND_TICKS - 10);
    let starts = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved { tick, attacker, .. } if *attacker == creature() => {
                Some(tick.0)
            }
            _ => None,
        })
        .collect();
    (starts, world)
}

/// (ADR-0022 amendment 33) The round clock is the creature's: a script that
/// clears its actions in a round and attacks again gains no round by it.
#[test]
fn an_attack_ordered_again_after_a_clear_waits_for_the_cut_rounds_end() {
    let (starts, world) = rounds_of_a_creature_that_attacks_again(d("ClearAllActions", vec![]));
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1] - starts[0], ROUND_TICKS, "{starts:?}");
    assert!(world.combat_stats().round_gate_waits > 0);
}

/// `CancelCombat` resets the creature's round timer, so the
/// next attack starts at once.
#[test]
fn cancel_combat_resets_the_round_clock() {
    let (starts, _) = rounds_of_a_creature_that_attacks_again(d(
        "CancelCombat",
        vec![scripts_common::tag("SYN_CREATURE")],
    ));
    assert!(starts.len() >= 2, "{starts:?}");
    assert!(starts[1] - starts[0] < ROUND_TICKS / 2, "{starts:?}");
}

#[test]
fn on_damaged_fires_with_the_attacker_as_last_attacker_and_last_damager() {
    let mut m = module();
    m.script(
        "syn_dmg",
        vec![
            d(
                "SetGlobalBoolean",
                vec![
                    s("syn_flag"),
                    call("GetIsPC", vec![call("GetLastDamager", vec![])]),
                ],
            ),
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetTotalDamageDealt", vec![])],
            ),
        ],
    );
    m.hook("syn_c.utc", "ScriptDamaged", "syn_dmg");
    let mut world = load(&m, 0);
    let (_, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(idle(&mut world, HIT_TICKS));
    assert_eq!(hook_ran(&events, ScriptHook::Damaged), vec![1 + HIT_TICKS]);
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert_eq!(num(&world, "syn_num"), Some(7));
    let c = world.combatant(creature()).expect("combatant");
    assert_eq!(
        (c.last_attacker, c.last_damager),
        (Some(player()), Some(player()))
    );
}

/// The player and a second creature strike the creature on the same tick.
/// Its hook runs twice. Where `own` (ADR-0022 amendment 34, the attacker
/// routines) each run reads its own attacker: one the player, one the other.
/// Otherwise (amendment 36, `GetLastDamager`) both read the later blow's.
fn two_strikers_on_one_tick(label: &str, hook: ScriptHook, routine: &'static str, own: bool) {
    let args = if routine == "GetLastDamager" {
        vec![]
    } else {
        vec![E::SelfObj]
    };
    let mut m = module();
    crate::party_common::add_creature(&mut m, "syn_second", [3.0, 0.5, 0.0]);
    m.script(
        "syn_who",
        vec![St::If(
            call("GetIsPC", vec![call(routine, args)]),
            vec![d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])],
            vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
        )],
    );
    m.hook("syn_c.utc", label, "syn_who");
    let strike = || {
        act(vec![d(
            "ActionAttack",
            vec![scripts_common::tag("SYN_CREATURE"), E::I(0)],
        )])
    };
    m.script(
        "syn_load",
        vec![
            d("AssignCommand", vec![call("GetFirstPC", vec![]), strike()]),
            d("ChangeToStandardFaction", vec![tag("syn_second"), E::I(2)]),
            d("AssignCommand", vec![tag("syn_second"), strike()]),
        ],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    world.force_combat_rolls(&[15, 1, 15, 1]);
    let events = idle(&mut world, HIT_TICKS + 5);
    let ran = hook_ran(&events, hook);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(ran[0], ran[1], "both on one tick");
    assert_eq!(num(&world, "syn_num"), Some(1), "the other's blow");
    if own {
        assert_eq!(flag(&world, "syn_flag"), Some(true), "the player's blow");
    } else {
        assert_ne!(flag(&world, "syn_flag"), Some(true), "the later blow only");
    }
}

#[test]
fn two_attackers_on_one_tick_are_each_the_last_attacker_of_their_own_run() {
    two_strikers_on_one_tick(
        "ScriptAttacked",
        ScriptHook::Attacked,
        "GetLastAttacker",
        true,
    );
    two_strikers_on_one_tick(
        "ScriptAttacked",
        ScriptHook::Attacked,
        "GetLastHostileActor",
        true,
    );
}

#[test]
fn two_blows_on_one_tick_leave_the_later_attacker_as_the_last_damager_of_both_runs() {
    two_strikers_on_one_tick(
        "ScriptDamaged",
        ScriptHook::Damaged,
        "GetLastDamager",
        false,
    );
}

#[test]
fn on_physical_attacked_lets_content_fight_back_with_action_attack() {
    let mut m = module();
    // The creature answers an attack by attacking its last attacker.
    m.script(
        "syn_att",
        vec![d(
            "ActionAttack",
            vec![call("GetLastAttacker", vec![E::SelfObj]), E::I(0)],
        )],
    );
    m.script(
        "syn_endr",
        vec![d(
            "SetGlobalBoolean",
            vec![
                s("syn_flag"),
                call("GetIsPC", vec![call("GetAttackTarget", vec![E::SelfObj])]),
            ],
        )],
    );
    m.hook("syn_c.utc", "ScriptAttacked", "syn_att");
    m.hook("syn_c.utc", "ScriptEndRound", "syn_endr");
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(200));
    m.set("syn_c.utc", "HitPoints", Value::Short(200));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(200));
    let mut world = load(&m, 11);
    let player_hp = hp(&world, player());
    assert!(player_hp > 0, "the synthetic player has hit points");
    world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let events = idle(&mut world, 4 * ROUND_TICKS);
    assert!(!hook_ran(&events, ScriptHook::Attacked).is_empty());
    let attackers: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved { attacker, .. } => Some(*attacker),
            _ => None,
        })
        .collect();
    assert!(attackers.contains(&creature()), "the creature fought back");
    assert!(!hook_ran(&events, ScriptHook::EndRound).is_empty());
    assert_eq!(flag(&world, "syn_flag"), Some(true));
    assert!(world.combatant(player()).and_then(|c| c.last_attacker) == Some(creature()));
}

#[test]
fn effect_damage_and_effect_death_apply_from_scripts() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDamage", vec![E::I(4), E::I(2)]),
                    tag("SYN_CREATURE"),
                ],
            ),
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call("GetCurrentHitPoints", vec![tag("SYN_CREATURE")]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    let events = idle(&mut world, 2);
    assert_eq!(num(&world, "syn_num"), Some(16));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::Damaged {
            cause: DamageCause::Effect,
            amount: 4,
            damage_type: 2,
            ..
        }
    )));

    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), tag("SYN_CREATURE")],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    let events = idle(&mut world, 2);
    assert!(world.is_dead(creature()));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::Died {
            cause: DeathCause::Effect,
            ..
        }
    )));
}

#[test]
fn death_clears_the_queue_and_stops_the_steer_of_the_dead() {
    let mut m = module();
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.25),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(0),
                        call("EffectDeath", vec![]),
                        call("GetFirstPC", vec![]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    world.step(&[cmd(1, steer(0, Gait::Run))]);
    let events = idle(&mut world, 20);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::SteerStopped { actor, reason: SteerStopReason::Death, .. } if *actor == player())));
    assert!(world.is_dead(player()));
    let (e, _) = world.step(&[cmd(2, steer(0, Gait::Run))]);
    assert_eq!(
        outcome(&e, 2),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::ActorDead
        ))
    );
}

#[test]
fn a_move_queued_on_a_body_after_its_death_does_not_move_it() {
    // A script that sends a dead creature walking (an alarm or a shout
    // answered by a guard that has just died) leaves the body where it lies,
    // and a forced move that times out does not place it at the goal
    // (ADR-0022 amendment 30; without it, bodies slid).
    let to = |x: f32, y: f32| call("Location", vec![E::V(x, y, 0.0), E::F(0.0)]);
    let mut m = module();
    m.script(
        "syn_load",
        vec![
            d(
                "ApplyEffectToObject",
                vec![E::I(0), call("EffectDeath", vec![]), tag("SYN_CREATURE")],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            tag("SYN_CREATURE"),
                            act(vec![d("ActionMoveToLocation", vec![to(5.5, 0.5), E::I(1)])]),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            tag("SYN_CREATURE"),
                            act(vec![d(
                                "ActionForceMoveToLocation",
                                vec![to(5.5, 0.5), E::I(1), E::F(1.0)],
                            )]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    idle(&mut world, 2);
    assert!(world.is_dead(creature()));
    let lies = world.placement(creature()).expect("the body").0;
    // Past the forced move's timeout, before the removal (180 ticks).
    let events = idle(&mut world, 160);
    assert_eq!(world.placement(creature()).expect("the body").0, lies);
    assert!(
        !events.iter().any(|e| matches!(e,
            CoreEvent::PathPlanned { entity, .. } if *entity == creature())),
        "no path is planned for the body"
    );
}

#[test]
fn attacks_are_refused_for_a_non_leader_and_under_a_lock_and_both_forms_are_taken_while_paused() {
    let m = module();
    // A non-leader party member (the party system does not exist yet).
    let mut world = load(&m, 0);
    world.set_test_party(player(), vec![player(), creature()]);
    let (e, _) = world.step(&[cmd(
        1,
        CoreCommand::Attack {
            actor: creature(),
            target: player(),
            queue: QueueMode::Replace,
        },
    )]);
    assert_eq!(
        outcome(&e, 1),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::NotLeader
        ))
    );
    // Under a lock whose scope contains Interaction.
    let mut world = load(&m, 0);
    world.take_test_lock(LockKind::NoClicks, &[CommandClass::Interaction], None);
    let (e, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    assert_eq!(
        outcome(&e, 1),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::InputLocked(LockKind::NoClicks)
        ))
    );
    // While paused: `Replace` and `Append` are both queued
    // (ADR-0013 decision 6 amendment 2) and no time passes.
    let mut world = load(&m, 0);
    let (e, snap) = world.apply(&[
        cmd(1, attack(creature(), QueueMode::Replace)),
        cmd(2, attack(creature(), QueueMode::Append)),
    ]);
    assert_eq!(snap.tick, Tick(0));
    assert!(queued(&e, 1).is_some());
    assert!(queued(&e, 2).is_some());
    assert!(resolved(&e).is_empty(), "no round while paused");
    let order: Vec<u64> = e
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CommandResult { id, .. } => Some(id.0),
            _ => None,
        })
        .collect();
    assert_eq!(order, vec![1, 2], "results in submission order");
    let (e, _) = world.apply(&[cmd(3, steer(0, Gait::Run))]);
    assert_eq!(
        outcome(&e, 3),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::NotWhilePaused
        ))
    );
}

#[test]
fn every_attack_refusal_changes_nothing() {
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(5));
    let base = load(&m, 0);
    let cases: Vec<(CoreCommand, RejectReason)> = vec![
        (
            attack(creature(), QueueMode::Replace),
            RejectReason::CannotAttack(AttackRefusal::NotHostile),
        ),
        (
            attack(player(), QueueMode::Replace),
            RejectReason::CannotAttack(AttackRefusal::SelfTarget),
        ),
        (
            attack(door(), QueueMode::Replace),
            RejectReason::CannotAttack(AttackRefusal::NotACreature),
        ),
        (
            attack(ent(99), QueueMode::Replace),
            RejectReason::UnknownTarget,
        ),
        (
            CoreCommand::Attack {
                actor: ent(98),
                target: creature(),
                queue: QueueMode::Append,
            },
            RejectReason::UnknownEntity,
        ),
    ];
    for (command, reason) in cases {
        let mut a = base.clone();
        let mut b = base.clone();
        let (ea, sa) = a.step(&[cmd(1, command.clone())]);
        let (_, sb) = b.step(&[]);
        assert_eq!(
            outcome(&ea, 1),
            Some(cotoroid_protocol::CommandOutcome::Rejected(reason)),
            "{command:?}"
        );
        assert_eq!(sa, sb, "{command:?}");
        assert_eq!(a.combat_draws(), b.combat_draws());
        assert_eq!(a.last_action_id(), b.last_action_id());
        assert_eq!(
            a.scripts().map(|s| s.objects.clone()),
            b.scripts().map(|s| s.objects.clone())
        );
    }
}

#[test]
fn affordances_offer_attack_for_a_hostile_and_interact_refuses_it() {
    let mut world = load(&module(), 0);
    let list = world
        .query(&[Query::Affordances { actor: player() }])
        .into_iter()
        .find_map(|r| match r {
            QueryResult::Affordances(l) => Some(l),
            _ => None,
        })
        .expect("affordances");
    let c = list
        .iter()
        .find(|a| a.target == creature())
        .expect("creature");
    assert_eq!(c.action, Some(DefaultAction::Attack));
    assert_eq!(c.hostile, Some(true));
    assert!(c.in_range);
    assert_eq!(c.unavailable, None);
    let (e, _) = world.step(&[cmd(
        1,
        CoreCommand::Interact {
            actor: player(),
            target: creature(),
            queue: QueueMode::Replace,
        },
    )]);
    assert_eq!(
        outcome(&e, 1),
        Some(cotoroid_protocol::CommandOutcome::Rejected(
            RejectReason::CannotInteract(Unavailable::Hostile)
        ))
    );
    // A neutral creature without a conversation has no default action.
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(5));
    let world = load(&m, 0);
    let list = match world
        .query(&[Query::Affordances { actor: player() }])
        .remove(0)
    {
        QueryResult::Affordances(l) => l,
        _ => Vec::new(),
    };
    let c = list
        .iter()
        .find(|a| a.target == creature())
        .expect("creature");
    assert_eq!((c.action, c.hostile), (None, Some(false)));
}

/// ADR-0013 decision 6: `apply(a)` then `step(b)` leaves the state
/// `step(a ++ b)` leaves; only the tick stamps of `a`'s results differ.
#[test]
fn paused_apply_then_step_equals_one_step() {
    let m = module();
    for seed in [0, 1, 7] {
        let mut paused = load(&m, seed);
        let mut stepped = paused.clone();
        let a = [cmd(1, attack(creature(), QueueMode::Append))];
        let (ea, _) = paused.apply(&a);
        let (eb, sb) = paused.step(&[]);
        let (es, ss) = stepped.step(&a);
        assert_eq!(sb, ss);
        let mut joined = ea.clone();
        joined.extend(eb);
        let strip = |events: &[CoreEvent]| -> Vec<CoreEvent> {
            events
                .iter()
                .map(|e| match e {
                    CoreEvent::CommandResult { id, outcome, .. } => CoreEvent::CommandResult {
                        tick: Tick(0),
                        id: *id,
                        outcome: *outcome,
                    },
                    other => other.clone(),
                })
                .collect()
        };
        assert_eq!(strip(&joined), strip(&es), "seed {seed}");
        for _ in 0..400 {
            assert_eq!(paused.step(&[]), stepped.step(&[]));
        }
    }
}

#[test]
fn a_replace_given_while_paused_in_a_round_is_deferred_like_an_unpaused_one() {
    // ADR-0013 decision 6 amendment 2: the `Replace` form is
    // admissible through `apply`, and it does what the same command does on
    // the first unpaused tick: the committed round is kept and the old
    // attack ends with it.
    let mut paused = load(&module(), 0);
    let (first, _) = first_round(&mut paused, &[15, 4]);
    idle(&mut paused, 10);
    let mut stepped = paused.clone();
    let a = [cmd(2, attack(creature(), QueueMode::Replace))];
    let tick = paused.snapshot().tick;
    let (e, snap) = paused.apply(&a);
    assert_eq!(snap.tick, tick, "no time passes");
    let second = queued(&e, 2).expect("accepted while paused");
    assert_eq!(ended(&e, first), None, "kept to the end of its round");
    assert_eq!(paused.combat_stats().replaces_deferred, 1);
    let (_, ss) = stepped.step(&a);
    let (_, sp) = paused.step(&[]);
    assert_eq!(sp, ss, "apply then step equals one step");
    for _ in 0..400 {
        assert_eq!(paused.step(&[]), stepped.step(&[]));
    }
    // The new attack's first round came right after the old one's end.
    let mut again = load(&module(), 0);
    let (first, _) = first_round(&mut again, &[15, 4]);
    idle(&mut again, 10);
    again.apply(&a);
    let events = idle(&mut again, ROUND_TICKS + 1);
    assert_eq!(
        ended(&events, first).map(|x| x.1),
        Some(AttackEndReason::Cancelled(CancelCause::Replaced))
    );
    assert!(ended(&events, second).is_none());
    assert_eq!(resolved(&events).len(), 1, "the new attack's first round");
}

/// The two copies of rules arithmetic of ADR-0019 decision 5 are calls
/// into `cotoroid-rules` now (ADR-0022 decision 1); the conformance test
/// that decision names: the core's player sheet and the rules tables agree
/// on the same synthetic tables.
#[test]
fn the_player_sheet_agrees_with_the_rules_tables() {
    let world = load(&module(), 0);
    let sheet = world.sheet(player()).expect("player sheet");
    let rules = world.rules().expect("rules handle");
    let levels: Vec<cotoroid_rules::ClassLevel> = sheet
        .classes
        .iter()
        .map(|e| {
            cotoroid_rules::ClassLevel::new(
                cotoroid_rules::ClassId(u32::try_from(e.class).unwrap()),
                u32::try_from(e.level).unwrap(),
            )
        })
        .collect();
    assert!(!levels.is_empty());
    let con = cotoroid_rules::ability_modifier(sheet.abilities.constitution);
    assert_eq!(sheet.abilities.constitution_modifier(), con);
    assert_eq!(
        sheet.max_hit_points,
        rules.hit_points(&levels, con).unwrap()
    );
    for score in -3..=40 {
        let mut a = sheet.abilities;
        a.constitution = score;
        assert_eq!(
            a.constitution_modifier(),
            cotoroid_rules::ability_modifier(score)
        );
    }
}

#[test]
fn the_same_seed_gives_the_same_rolls() {
    let run = |seed: u64| {
        let mut m = module();
        m.set("syn_c.utc", "MaxHitPoints", Value::Short(300));
        m.set("syn_c.utc", "HitPoints", Value::Short(300));
        m.set("syn_c.utc", "CurrentHitPoints", Value::Short(300));
        let mut world = load(&m, seed);
        world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
        resolved(&idle(&mut world, 10 * ROUND_TICKS))
    };
    assert_eq!(run(5), run(5));
    assert_ne!(
        run(5).iter().map(|r| r.1).collect::<Vec<_>>(),
        run(6).iter().map(|r| r.1).collect::<Vec<_>>()
    );
}

#[test]
fn an_equipped_weapon_gives_its_base_item_profile_and_unequipped_is_unarmed() {
    use cotoroid_core::items::slots::{CREATURE_RIGHT, RIGHT_WEAPON};
    use cotoroid_core::items::store::{Item, ItemLocation};
    let item = |slot| Item {
        template: None,
        tag: "syn_weapon".into(),
        // The synthetic `baseitems` row 0: 1d8, threatens 19-20, x2, melee.
        base_item: 0,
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
        location: ItemLocation::Equipped {
            owner: player(),
            slot,
        },
    };
    let mut world = load(&module(), 0);
    assert_eq!(world.weapon_profile(player()).source, WeaponSource::Unarmed);
    world
        .add_item(item(CREATURE_RIGHT))
        .expect("natural weapon");
    let natural = world.weapon_profile(player());
    assert_eq!(natural.source, WeaponSource::CreatureWeapon);
    world.add_item(item(RIGHT_WEAPON)).expect("main hand");
    let p = world.weapon_profile(player());
    assert_eq!(p.source, WeaponSource::Item { base_item: 0 });
    assert_eq!((p.dice, p.sides, p.multiplier), (1, 8, 2));
    assert!(p.threatens(19) && !p.threatens(18), "threat range 19-20");
    assert!(!p.ranged);
    assert_eq!(p.range_mm, MELEE_RANGE_MM);
}

fn twoda_bytes(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    use cotoroid_formats::twoda::TwoDa;
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for row in rows {
        t.push_row(
            row.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap_or_default()
}

/// The combat module with the player holding a blaster pistol (combat
/// wield 5) and a model whose `b5a1` has a `hit` event at 0.5 s or none,
/// seeded with `seed`.
fn pistol_world(b5a1_hit: bool, seed: u64) -> World {
    let m = pistol_module(b5a1_hit);
    pistol_world_of(&m, seed)
}

/// The module of [`pistol_world`].
fn pistol_module(b5a1_hit: bool) -> scripts_common::TestModule {
    let b5a1_events = if b5a1_hit {
        vec![(0.5, "hit".to_string())]
    } else {
        Vec::new()
    };
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let baseitems_2da = twoda_bytes(
        &[
            "label",
            "equipableslots",
            "itemclass",
            "weaponwield",
            "weapontype",
            "rangedweapon",
            "numdice",
            "dietoroll",
            "critthreat",
            "crithitmult",
        ],
        &[
            &[
                "Blade", "0x0010", "i_blade", "2", "3", "****", "1", "8", "2", "2",
            ],
            &[
                "Rifle", "0x0030", "i_rifle", "5", "1", "1", "2", "6", "1", "3",
            ],
            &[
                "BlasterPistol",
                "0x0030",
                "w_blstrpstl",
                "4",
                "1",
                "1",
                "1",
                "6",
                "1",
                "2",
            ],
        ],
    );
    m.file("baseitems.2da", baseitems_2da);

    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("b5a1", 1.5, b5a1_events),
        ("g8a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);
    m
}

/// [`pistol_module`] loaded, the player holding the pistol.
fn pistol_world_of(m: &scripts_common::TestModule, seed: u64) -> World {
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};
    let mut world = load(m, seed);

    world
        .add_item(Item {
            template: None,
            tag: "syn_pistol".into(),
            base_item: 2,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 2,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("equip pistol");
    world
}

#[test]
fn equipped_blaster_pistol_attacks_with_b5a1_and_reports_presentation_state() {
    let mut world = pistol_world(true, 0);

    let snap = world.snapshot();
    let player_view = snap
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("player view");
    assert_eq!(player_view.combat_wield, 5);
    assert_eq!(
        player_view.right_weapon_model.as_deref(),
        Some("w_blstrpstl_002")
    );
    assert_eq!(player_view.left_weapon_model, None);

    let (_, events) = first_round(&mut world, &[15, 4]);
    let started = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == player() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(started, Some("b5a1"));

    let r = resolved(&events);
    assert_eq!(r.len(), 1);
    let (tick, _, _, _, _, _, _, hit_tick, _) = r[0];
    assert_eq!(
        hit_tick,
        tick + 30,
        "hit tick matches b5a1's 0.5s hit event (30 ticks)"
    );
}

/// An ordinary pistol attack whose clip has no `hit` event fires the P1
/// discharge profile, two shots 28 and 58 ticks in; the
/// roll rides on one of them, drawn on the variant stream, and the
/// damage lands when that shot's bolt arrives.
#[test]
fn a_pistol_fires_two_shots_and_the_roll_rides_on_one() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..16 {
        let mut world = pistol_world(false, seed);
        let dice = world.combat_draws();
        let (_, events) = first_round(&mut world, &[15, 4]);
        let (tick, hit_tick, shots, roll) = events
            .iter()
            .find_map(|e| match e {
                CoreEvent::AttackResolved {
                    tick,
                    hit_tick,
                    shots,
                    roll_shot,
                    ..
                } => Some((tick.0, hit_tick.0, shots.clone(), *roll_shot)),
                _ => None,
            })
            .expect("a round");
        let shots: Vec<u64> = shots.iter().map(|t| t.0 - tick).collect();
        assert_eq!(shots, vec![28, 58]);
        let roll = roll.expect("the roll's shot") as usize;
        let from = world.placement(player()).expect("player").0;
        let to = world.placement(creature()).expect("creature").0;
        assert_eq!(
            hit_tick - tick,
            cotoroid_core::combat::ranged::shot_hit_offset(shots[roll], from, to)
        );
        // The draw is not on the dice: the round rolled its d20 and damage only.
        assert_eq!(world.combat_draws() - dice, 2);
        seen.insert(roll);
    }
    assert_eq!(seen.len(), 2, "both shots carry the roll on some seed");
}

/// The combat module with the player holding two blaster pistols (combat
/// wield 6) whose `weaponsize` is `size`, and a model with `b6a1` and
/// `b6a4` (no `hit` events), seeded with `seed`.
fn dual_pistol_world(size: &str, seed: u64) -> World {
    use cotoroid_core::items::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    use cotoroid_core::items::store::{Item, ItemLocation};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let baseitems_2da = twoda_bytes(
        &[
            "label",
            "equipableslots",
            "itemclass",
            "weaponwield",
            "weapontype",
            "rangedweapon",
            "numdice",
            "dietoroll",
            "critthreat",
            "crithitmult",
            "weaponsize",
        ],
        &[&[
            "BlasterPistol",
            "0x0030",
            "w_blstrpstl",
            "4",
            "1",
            "1",
            "1",
            "6",
            "1",
            "2",
            size,
        ]],
    );
    m.file("baseitems.2da", baseitems_2da);

    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length) in [("b6a1", 1.5), ("b6a4", 1.5), ("die", 2.0)] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    let mut world = load(&m, seed);
    for (tag, slot) in [
        ("syn_pistol_r", RIGHT_WEAPON),
        ("syn_pistol_l", LEFT_WEAPON),
    ] {
        world
            .add_item(Item {
                template: None,
                tag: tag.into(),
                base_item: 0,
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
                location: ItemLocation::Equipped {
                    owner: player(),
                    slot,
                },
            })
            .expect("equip pistol");
    }
    world
}

/// The `(off_hand, two-weapon modifier)` of each roll `events` resolved for
/// the player.
fn two_weapon_rolls(events: &[CoreEvent]) -> Vec<(bool, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker,
                off_hand,
                bonus_modifiers,
                ..
            } if *attacker == player() => Some((
                *off_hand,
                bonus_modifiers
                    .iter()
                    .filter(|m| m.source == cotoroid_protocol::ModifierSource::TwoWeapon)
                    .map(|m| m.value)
                    .sum(),
            )),
            _ => None,
        })
        .collect()
}

/// The item screens ask whether a weapon would be light in a member's off
/// hand, by the same size rule the round uses.
#[test]
fn the_item_screens_see_the_light_off_hand_rule() {
    use cotoroid_core::items::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    for (size, light) in [("2", true), ("3", false), ("4", false)] {
        let world = dual_pistol_world(size, 0);
        for slot in [RIGHT_WEAPON, LEFT_WEAPON] {
            let item = world.item_in_slot(player(), slot).expect("a pistol");
            assert_eq!(
                world.item_light_off_hand(player(), item),
                Some(light),
                "weaponsize {size}"
            );
        }
    }
    let world = dual_pistol_world("2", 0);
    assert_eq!(
        world.item_light_off_hand(player(), cotoroid_core::items::ItemId(999_999)),
        None,
        "no such item"
    );
}

/// Two pistols fire (four shots) for the ordinary
/// attack, both hands rolling; Power Blast fires one shot, so only the
/// main hand rolls and the off hand's attack draws no dice. A
/// pistol one size below the (medium) wielder eases the main hand by 2,
/// a medium one does not, and nothing eases the off hand.
#[test]
fn two_pistols_roll_once_per_shot_and_ease_by_size() {
    // The player has basic two-weapon fighting (its class grants row 3).
    // Small pistols (weaponsize 2): light, main -6 + 2, off -6.
    let mut world = dual_pistol_world("2", 0);
    assert_eq!(world.combat_wield(player()), 6);
    let (_, events) = first_round(&mut world, &[15, 4, 15, 4]);
    assert_eq!(two_weapon_rolls(&events), vec![(false, -4), (true, -6)]);
    assert_eq!(world.combat_stats().uncarried_attacks, 0);

    // Medium pistols: not light, main -6.
    let mut world = dual_pistol_world("3", 0);
    let (_, events) = first_round(&mut world, &[15, 4, 15, 4]);
    assert_eq!(two_weapon_rolls(&events), vec![(false, -6), (true, -6)]);

    // Power Blast (feat 29): b6a4, one shot, one main-hand roll.
    let mut world = dual_pistol_world("2", 0);
    world.grant_test_feats(player(), &[29]);
    world.force_combat_rolls(&[15, 4]);
    let dice = world.combat_draws();
    let (events, _) = world.step(&[cmd(
        1,
        CoreCommand::ModeAttack {
            actor: player(),
            target: creature(),
            mode: cotoroid_protocol::AttackMode::PowerBlast,
            queue: QueueMode::Replace,
        },
    )]);
    let started = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == player() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(started, Some("b6a4"));
    assert_eq!(two_weapon_rolls(&events), vec![(false, -4)]);
    assert_eq!(world.combat_stats().uncarried_attacks, 1);
    // One roll's d20 and damage die, nothing for the uncarried off hand.
    assert_eq!(world.combat_draws() - dice, 2);
}

#[test]
fn equipped_dual_swords_attacks_with_m4a1_and_reports_presentation_state() {
    use cotoroid_core::items::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    use cotoroid_core::items::store::{Item, ItemLocation};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let baseitems_2da = twoda_bytes(
        &[
            "label",
            "equipableslots",
            "itemclass",
            "weaponwield",
            "weapontype",
            "rangedweapon",
            "numdice",
            "dietoroll",
            "critthreat",
            "crithitmult",
        ],
        &[
            &[
                "Blade",
                "0x0030",
                "w_lghtsbr",
                "2",
                "3",
                "****",
                "1",
                "8",
                "2",
                "2",
            ],
            &[
                "Rifle", "0x0030", "i_rifle", "5", "1", "1", "2", "6", "1", "3",
            ],
            &[
                "ShortSword",
                "0x0030",
                "w_shortsbr",
                "2",
                "3",
                "****",
                "1",
                "6",
                "2",
                "2",
            ],
        ],
    );
    m.file("baseitems.2da", baseitems_2da);

    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("m4a1", 1.5, vec![(0.6, "hit".to_string())]),
        ("g8a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    let mut world = load(&m, 0);

    world
        .add_item(Item {
            template: None,
            tag: "syn_sbr_r".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("right sword");
    world
        .add_item(Item {
            template: None,
            tag: "syn_sbr_l".into(),
            base_item: 2,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: 3,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: player(),
                slot: LEFT_WEAPON,
            },
        })
        .expect("left sword");

    let snap = world.snapshot();
    let player_view = snap
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("player view");
    assert_eq!(player_view.combat_wield, 4);
    assert_eq!(
        player_view.right_weapon_model.as_deref(),
        Some("w_lghtsbr_001")
    );
    assert_eq!(
        player_view.left_weapon_model.as_deref(),
        Some("w_shortsbr_003")
    );

    let (_, events) = first_round(&mut world, &[15, 4]);
    let started = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == player() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(started, Some("m4a1"));
}

#[test]
fn simple_creature_attacks_with_m0a1_and_has_combat_wield_zero() {
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("m0a1", 1.5, vec![(0.6, "hit".to_string())]),
        ("creadyr", 1.0, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    let mut world = load(&m, 0);
    assert!(world.is_simple_creature(player()));
    assert_eq!(world.combat_wield(player()), 0);

    let snap = world.snapshot();
    let player_view = snap
        .entities
        .iter()
        .find(|e| e.id == player())
        .expect("player view");
    assert_eq!(player_view.combat_wield, 0);

    let (_, events) = first_round(&mut world, &[15, 3]);
    let started = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == player() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(started, Some("m0a1"));
}

#[test]
fn combat_animation_catalog_from_twodas_resolves_reactions() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_formats::twoda::TwoDa;
    use cotoroid_protocol::ReactionKind;

    // Synthetic animations.2da
    let mut anim_2da = TwoDa::new(vec!["name".into()]);
    // Row 0: c2a1 (attacker clip)
    anim_2da.push_row(vec![Some("c2a1".into())]);
    // Row 1: c2d1 (damage reaction for wield 2)
    anim_2da.push_row(vec![Some("c2d1".into())]);
    // Row 2: c2g1 (dodge reaction for wield 2)
    anim_2da.push_row(vec![Some("c2g1".into())]);
    // Row 3: c2p1 (parry reaction for wield 2)
    anim_2da.push_row(vec![Some("c2p1".into())]);

    // Synthetic combatanimations.2da
    let mut cols = vec!["hits".into()];
    for w in 0..=9 {
        cols.push(format!("damage{w}"));
        cols.push(format!("dodge{w}"));
        cols.push(format!("parry{w}"));
    }
    let mut combat_2da = TwoDa::new(cols);
    let mut cells = vec![Some("1".into())]; // hits = 1
    for w in 0..=9 {
        if w == 2 {
            cells.push(Some("1".into())); // damage2 -> row 1 (c2d1)
            cells.push(Some("2".into())); // dodge2 -> row 2 (c2g1)
            cells.push(Some("3".into())); // parry2 -> row 3 (c2p1)
        } else {
            cells.push(None);
            cells.push(None);
            cells.push(None);
        }
    }
    combat_2da.push_row(cells);

    let catalog = CombatAnimationCatalog::from_twodas(&anim_2da, &combat_2da);
    assert!(catalog.has_reaction_mapping("c2a1", 2));
    assert!(!catalog.has_reaction_mapping("c2a1", 5));

    // Hit with defender wield 2 resolves to authored c2d1
    let hit_res = catalog
        .select_reaction("c2a1", 2, true, None, false)
        .unwrap();
    assert_eq!(hit_res.0, "c2d1");
    assert_eq!(hit_res.1, ReactionKind::Damage);

    // Miss with defender wield 2 (hits == 1) resolves to authored parry c2p1
    let miss_res = catalog
        .select_reaction("c2a1", 2, false, None, false)
        .unwrap();
    assert_eq!(miss_res.0, "c2p1");
    assert_eq!(miss_res.1, ReactionKind::Parry);

    // Defender wield 8 (unarmed, unmapped) hits -> generic fallback g8d1
    let fb_res = catalog
        .select_reaction("c2a1", 8, true, None, false)
        .unwrap();
    assert_eq!(fb_res.0, "g8d1");
    assert_eq!(fb_res.1, ReactionKind::Damage);

    // Simple creature hits -> generic fallback cdamages
    let sc_res = catalog
        .select_reaction("c2a1", 0, true, None, true)
        .unwrap();
    assert_eq!(sc_res.0, "cdamages");
    assert_eq!(sc_res.1, ReactionKind::Damage);
}

#[test]
fn defender_reaction_scheduled_and_emitted_in_combat_round() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_protocol::ReactionKind;

    let m = module();
    let mut world = load(&m, 0);

    // Set up catalog with fallback reactions
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());

    // Force a hit roll (20 = auto hit)
    let (_, events) = first_round(&mut world, &[20, 5]);

    // CombatRoundVisual event should record scheduled reaction and diagnostics
    let visual = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            reaction,
            skipped_reaction_reason,
            ..
        } if *attacker == player() && *target == creature() => {
            Some((reaction.clone(), *skipped_reaction_reason))
        }
        _ => None,
    });
    let (rx, skipped) = visual.expect("visual event");
    assert_eq!(skipped, None);
    let rx = rx.expect("reaction visual scheduled");
    assert_eq!(rx.clip, "g8d1");
    assert_eq!(rx.kind, ReactionKind::Damage);
    assert_eq!(rx.start_tick, cotoroid_protocol::Tick(49));

    // Defender generic reaction starts at impact tick (49), NOT immediately at swing start (tick 1)
    let defender_anim_start = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == creature() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(defender_anim_start, None);

    // Step forward until hit_tick (tick 49): defender emits AnimationStarted at impact
    let mut hit_events = Vec::new();
    for _ in 1..49 {
        hit_events.extend(world.step(&[]).0);
    }
    let defender_anim_at_hit = hit_events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity,
            animation,
            tick,
            ..
        } if *entity == creature() => Some((animation.as_str(), *tick)),
        _ => None,
    });
    assert_eq!(
        defender_anim_at_hit,
        Some(("g8d1", cotoroid_protocol::Tick(49)))
    );
}

#[test]
fn defender_reaction_arbitration_skips_when_busy() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_protocol::ReactionSkippedReason;

    let m = module();
    let mut world = load(&m, 0);
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());

    // Make defender busy moving
    world.set_locomotion_for_test(
        creature(),
        Locomotion::Steer {
            heading: Facing(0),
            gait: Gait::Run,
        },
    );

    let (_, events) = first_round(&mut world, &[20, 5]);

    // Defender should NOT receive an AnimationStarted event because it is busy moving
    let defender_anim = events.iter().find_map(|e| match e {
        CoreEvent::AnimationStarted {
            entity, animation, ..
        } if *entity == creature() => Some(animation.as_str()),
        _ => None,
    });
    assert_eq!(defender_anim, None);

    // CombatRoundVisual should record skipped reason BusyMoving
    let visual = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            reaction,
            skipped_reaction_reason,
            ..
        } if *attacker == player() && *target == creature() => {
            Some((reaction.clone(), *skipped_reaction_reason))
        }
        _ => None,
    });
    let (reaction, skipped) = visual.expect("CombatRoundVisual event");
    assert!(reaction.is_none());
    assert_eq!(skipped, Some(ReactionSkippedReason::BusyMoving));
}

#[test]
fn paired_melee_selection_is_random_and_never_repeats_the_last_variant() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("c2a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("c2a2", 1.5, vec![(0.4, "hit".to_string())]),
        // A third clip of the family with no reaction mapped: not usable, but
        // it makes the family three clips, so the prior-index exclusion holds
        // (a family of two may repeat).
        ("c2a3", 1.5, vec![(0.4, "hit".to_string())]),
        ("c2d1", 1.0, Vec::new()),
        ("c2d2", 1.0, Vec::new()),
        ("g2d1", 1.0, Vec::new()),
        ("g2g1", 1.0, Vec::new()),
        ("g8a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    let mut world = load(&m, 0);

    // Set up authored catalog with paired reaction mappings (c2a1 -> c2d1, c2a2 -> c2d2)
    let mut catalog = CombatAnimationCatalog::default();
    let mut entry1 = cotoroid_core::combat::animation::CombatAnimationEntry::default();
    entry1.damage[2] = Some("c2d1".to_string());
    catalog.insert_entry("c2a1", entry1);

    let mut entry2 = cotoroid_core::combat::animation::CombatAnimationEntry::default();
    entry2.damage[2] = Some("c2d2".to_string());
    catalog.insert_entry("c2a2", entry2);

    world.set_combat_animation_catalog(catalog);

    // Equip 1H melee weapon on player (base_item 0 has weaponwield 2)
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_p".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("player sword");

    // Equip 1H melee weapon on creature
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_c".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: creature(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("creature sword");

    // A real reciprocal attack starts first and enters visual recovery while
    // its committed gameplay round continues. No blocking wait hides the attack.
    world.queue_reciprocal_attack_for_test(creature(), player());
    world.force_combat_rolls(&[1]);
    world.step(&[]);
    idle(&mut world, 99);

    // A 60-tick paired reaction must fit before the defender's next round.
    let mut late = world.clone();
    idle(&mut late, 69);
    let (_, late_events) = first_round(&mut late, &[15, 3]);
    assert!(late_events.iter().any(|e| matches!(e,
        CoreEvent::CombatRoundVisual { attacker, paired: false, attack_clip, .. }
            if *attacker == player() && attack_clip == "g8a1"
    )));

    // Round 1: one of the two usable variants, drawn on the variant stream
    let (_, events1) = first_round(&mut world, &[15, 3]);
    let visual1 = events1.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            attack_clip,
            paired,
            round,
            ..
        } if *attacker == player() && *target == creature() => {
            Some((attack_clip.clone(), *paired, *round))
        }
        _ => None,
    });
    let (clip1, paired1, round1) = visual1.expect("round 1 visual");
    assert!(paired1, "round 1 should be paired");
    assert!(clip1 == "c2a1" || clip1 == "c2a2", "got {clip1}");
    assert_eq!(round1, 1);
    let (hit1, reaction1) = if clip1 == "c2a1" {
        (48, "c2d1")
    } else {
        (24, "c2d2")
    };
    assert!(events1.iter().any(|e| matches!(e,
        CoreEvent::AttackResolved { attacker, hit_tick, tick, .. }
            if *attacker == player() && hit_tick.0 == tick.0 + hit1
    )));
    assert!(events1.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { entity, animation, .. }
            if *entity == creature() && animation == reaction1
    )));

    // The defender starts its next ordinary round first, still on its own
    // original cadence. It misses, then the player's second round hits.
    world.force_combat_rolls(&[1, 15, 3]);
    let mut events2 = Vec::new();
    for _ in 0..180 {
        events2.extend(world.step(&[]).0);
    }
    let visual2 = events2.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            attack_clip,
            paired,
            round,
            ..
        } if *attacker == player() && *target == creature() => {
            Some((attack_clip.clone(), *paired, *round))
        }
        _ => None,
    });
    let (clip2, paired2, round2) = visual2.expect("round 2 visual");
    assert!(paired2, "round 2 should be paired");
    // Never the variant it played last (a family of three): with two usable,
    // the other one.
    assert_eq!(clip2, if clip1 == "c2a1" { "c2a2" } else { "c2a1" });
    assert_eq!(round2, 2);
    let hit2 = if clip2 == "c2a1" { 48 } else { 24 };
    assert!(events2.iter().any(|e| matches!(e,
        CoreEvent::AttackResolved { attacker, hit_tick, tick, .. }
            if *attacker == player() && hit_tick.0 == tick.0 + hit2
    )));
    // Its next round would start at 181, but the player's round started
    // fewer than half a round before: it waits for the duel phase
    // (ADR-0036 amendment 3).
    let player_round1 = events1
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved { attacker, tick, .. } if *attacker == player() => {
                Some(tick.0)
            }
            _ => None,
        })
        .expect("player round 1");
    assert!(player_round1 + DUEL_PHASE_TICKS > 181);
    assert!(events2.iter().any(|e| matches!(e,
        CoreEvent::AttackResolved { attacker, tick, .. }
            if *attacker == creature() && tick.0 == player_round1 + DUEL_PHASE_TICKS
    )));
}

/// Two sword fighters with 84-tick paired clips (`c2a1`, `c2a2`) and their
/// authored hit and parry reactions; the creature has `hp` hit points and
/// the minimum-one-hit-point flag if `min1hp`.
fn duel_world(hp: i16, min1hp: bool) -> World {
    use cotoroid_core::combat::animation::{CombatAnimationCatalog, CombatAnimationEntry};
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(hp));
    m.set("syn_c.utc", "HitPoints", Value::Short(hp));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(hp));
    m.set("syn_c.utc", "Min1HP", Value::Byte(u8::from(min1hp)));
    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("c2a1", 1.4, vec![(0.8, "hit".to_string())]),
        ("c2a2", 1.4, vec![(0.6, "hit".to_string())]),
        ("c2d1", 1.4, Vec::new()),
        ("c2d2", 1.4, Vec::new()),
        ("c2p1", 1.4, Vec::new()),
        ("c2p2", 1.4, Vec::new()),
        ("g2d1", 1.0, Vec::new()),
        ("g2g1", 1.0, Vec::new()),
        ("m2a1", 1.4, vec![(0.8, "hit".to_string())]),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);
    let mut world = load(&m, 0);
    let mut catalog = CombatAnimationCatalog::default();
    for k in 1..=2 {
        let mut entry = CombatAnimationEntry {
            hits: 1,
            ..CombatAnimationEntry::default()
        };
        entry.damage[2] = Some(format!("c2d{k}"));
        entry.parry[2] = Some(format!("c2p{k}"));
        catalog.insert_entry(&format!("c2a{k}"), entry);
    }
    world.set_combat_animation_catalog(catalog);
    for (owner, tag) in [(player(), "syn_swd_p"), (creature(), "syn_swd_c")] {
        world
            .add_item(Item {
                template: None,
                tag: tag.into(),
                base_item: 0,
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
                location: ItemLocation::Equipped {
                    owner,
                    slot: RIGHT_WEAPON,
                },
            })
            .expect("sword");
    }
    world
}

/// Every round in `events`: its tick, attacker and whether it was paired.
fn rounds(events: &[CoreEvent]) -> Vec<(u64, cotoroid_protocol::EntityId, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CombatRoundVisual {
                tick,
                attacker,
                paired,
                ..
            } => Some((tick.0, *attacker, *paired)),
            _ => None,
        })
        .collect()
}

#[test]
fn two_sword_fighters_settle_half_a_round_apart_and_trade_paired_clips() {
    // Both attack each other from the first tick; every swing misses.
    let mut world = duel_world(20, false);
    world.force_combat_rolls(&[1; 64]);
    world.queue_reciprocal_attack_for_test(creature(), player());
    let (mut events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    events.extend(idle(&mut world, ROUND_TICKS * 6));
    let rounds = rounds(&events);
    assert!(rounds.len() >= 10, "{rounds:?}");
    // The one who started second waited for the duel phase; from then on
    // the two alternate exactly half a round apart.
    for pair in rounds.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, DUEL_PHASE_TICKS, "{rounds:?}");
        assert_ne!(pair[0].1, pair[1].1, "{rounds:?}");
    }
    // The opening swing has no partner yet; every later one is a paired
    // exchange answered by the other fighter's parry.
    assert!(!rounds[0].2);
    assert!(rounds[1..].iter().all(|r| r.2), "{rounds:?}");
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { animation, .. } if animation.starts_with("c2p")
    )));
}

#[test]
fn a_hit_on_a_creature_that_cannot_die_is_not_lethal_for_pairing() {
    // The creature, with 1 hit point, swings first and misses; the player's
    // answer, half a round later, hits for 3.
    let paired_answer = |min1hp: bool| {
        let mut world = duel_world(1, min1hp);
        world.queue_reciprocal_attack_for_test(creature(), player());
        world.force_combat_rolls(&[1]);
        world.step(&[]);
        world.force_combat_rolls(&[15, 3]);
        let (mut events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
        events.extend(idle(&mut world, ROUND_TICKS));
        rounds(&events)
            .into_iter()
            .find(|r| r.1 == player())
            .expect("the player's round")
            .2
    };
    assert!(paired_answer(true), "a 1-HP creature that cannot die");
    assert!(!paired_answer(false), "a blow that kills is never paired");
}

#[test]
fn paired_melee_requires_authored_reactions_and_rejects_generic() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("c2a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("g2d1", 1.0, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};

    let mut world = load(&m, 0);
    // Catalog is EMPTY -> only generic fallback g2d1 exists
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());

    // Equip 1H swords on player and creature
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_p".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("player sword");
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_c".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: creature(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("creature sword");

    world.queue_reciprocal_attack_for_test(creature(), player());

    // Check the real defender's recovery, not merely a busy pending attack.
    world.force_combat_rolls(&[1]);
    world.step(&[]);
    idle(&mut world, 100);

    let (_, events) = first_round(&mut world, &[15, 3]);
    let visual = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            paired,
            ..
        } if *attacker == player() && *target == creature() => Some(*paired),
        _ => None,
    });
    assert_eq!(
        visual,
        Some(false),
        "generic fallback reactions must not qualify for paired choreography"
    );
}

#[test]
fn historical_last_target_alone_does_not_qualify_for_paired_melee() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = module();
    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("c2a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("c2d1", 1.0, Vec::new()),
        ("g2d1", 1.0, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", syn_model.build().0);

    let mut world = load(&m, 0);
    let mut catalog = CombatAnimationCatalog::default();
    let mut entry = cotoroid_core::combat::animation::CombatAnimationEntry::default();
    entry.damage[2] = Some("c2d1".to_string());
    catalog.insert_entry("c2a1", entry);
    world.set_combat_animation_catalog(catalog);

    // Equip swords
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_p".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("player sword");
    world
        .add_item(Item {
            template: None,
            tag: "syn_swd_c".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: creature(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("creature sword");

    // Only set historical last_target, WITHOUT an actual attack queued
    world.set_combatant_last_target_for_test(creature(), player());

    let (_, events) = first_round(&mut world, &[15, 3]);
    let visual = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            attacker,
            target,
            paired,
            ..
        } if *attacker == player() && *target == creature() => Some(*paired),
        _ => None,
    });
    assert_eq!(
        visual,
        Some(false),
        "historical last_target alone must not qualify without current reciprocal action"
    );
}

#[test]
fn reaction_reservation_persists_across_adjacent_ticks() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;

    let m = module();
    let mut world = load(&m, 0);
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());

    // Tick 1: Player attacks creature -> scheduled reaction reservations are installed
    let (_, events1) = first_round(&mut world, &[20, 5]);
    let visual1 = events1.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            reaction,
            skipped_reaction_reason,
            ..
        } => Some((reaction.clone(), *skipped_reaction_reason)),
        _ => None,
    });
    let (rx1, skipped1) = visual1.expect("round 1 visual");
    assert_eq!(skipped1, None);
    assert!(rx1.is_some());

    // Tick 2 is distinct from the scheduling tick; preserve the reservation
    // through both the pending interval and active animation, then expire it.
    world.step(&[]);
    assert!(world.is_reaction_slot_busy(creature()));
    idle(&mut world, 47);
    assert!(world.is_reaction_slot_busy(creature()));
    idle(&mut world, 60);
    assert!(!world.is_reaction_slot_busy(creature()));
}

#[test]
fn defender_action_priority_scripted_animate_and_impending_attacks() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_protocol::ReactionSkippedReason;

    let m = module();
    let mut world = load(&m, 0);
    world.set_combat_animation_catalog(CombatAnimationCatalog::default());

    // Give creature an active Action::Animate
    world.queue_animate_for_test(creature());

    let (_, events) = first_round(&mut world, &[20, 5]);
    let visual = events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual {
            skipped_reaction_reason,
            ..
        } => *skipped_reaction_reason,
        _ => None,
    });
    assert_eq!(
        visual,
        Some(ReactionSkippedReason::BusyAnimating),
        "defender playing scripted Action::Animate must be protected from combat reaction overwriting"
    );

    let mut world = load(&m, 0);
    world.queue_reciprocal_attack_for_test(creature(), player());
    world.set_test_initiative(player(), 20);
    world.set_test_initiative(creature(), 1);
    let (_, events) = first_round(&mut world, &[1, 1]);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::CombatRoundVisual { attacker, skipped_reaction_reason, paired, .. }
            if *attacker == player() && !paired
                && *skipped_reaction_reason == Some(ReactionSkippedReason::BusyAttacking)
    )));
}

// ---- attack variants and reactions at the hit (ADR-0022 a4, ADR-0036 a1) ----

/// The combat module with a model that has the attack clips `attacks`
/// (name, length in seconds, hit event in seconds), a generic damage and
/// dodge reaction, `extra` clips, and a creature with plenty of hit points.
fn variant_module(attacks: &[(&str, f32, f32)], extra: &[&str]) -> scripts_common::TestModule {
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
    let mut m = module();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(3000));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(3000));
    m.set("syn_c.utc", "HitPoints", Value::Short(3000));
    let mut model = SyntheticModel::new("syn_mc");
    type Clip = (String, f32, Vec<(f32, String)>);
    let mut clips: Vec<Clip> = attacks
        .iter()
        .map(|(n, l, h)| ((*n).to_owned(), *l, vec![(*h, "Hit".to_owned())]))
        .collect();
    for n in ["g8d1", "g8g1"].iter().chain(extra.iter()) {
        clips.push(((*n).to_owned(), 1.0, Vec::new()));
    }
    clips.push(("die".to_owned(), 2.0, Vec::new()));
    for (name, length, events) in clips {
        model.animations.push(SynAnimation {
            name,
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    m
}

/// The attack clips of `attacker` in `events`, in order.
fn attack_clips(events: &[CoreEvent], attacker: cotoroid_protocol::EntityId) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CombatRoundVisual {
                attacker: a,
                attack_clip,
                ..
            } if *a == attacker => Some(attack_clip.clone()),
            _ => None,
        })
        .collect()
}

/// The player's rolls and damage in `events`, for comparing two runs.
fn player_rolls(events: &[CoreEvent]) -> Vec<(u32, Option<u32>, bool, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker,
                roll,
                confirm_roll,
                hit,
                damage,
                ..
            } if *attacker == player() => Some((
                *roll,
                *confirm_roll,
                *hit,
                damage.as_ref().map_or(0, |d| d.total),
            )),
            _ => None,
        })
        .collect()
}

fn fight(world: &mut World, ticks: u64) -> Vec<CoreEvent> {
    let (mut events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    for _ in 1..ticks {
        events.extend(world.step(&[]).0);
    }
    events
}

#[test]
fn ordinary_attacks_pick_a_variant_the_model_has_and_never_the_last_one() {
    // Variants 1, 2 and 4 exist (a gap at 3, as some models have); a5 does not.
    let m = variant_module(
        &[("g8a1", 1.5, 0.8), ("g8a2", 1.0, 0.5), ("g8a4", 1.2, 0.6)],
        &[],
    );
    let mut world = load(&m, 7);
    let events = fight(&mut world, 180 * 24);
    let clips = attack_clips(&events, player());
    assert!(clips.len() >= 20, "{} rounds", clips.len());
    assert!(
        clips
            .iter()
            .all(|c| ["g8a1", "g8a2", "g8a4"].contains(&c.as_str()))
    );
    for pair in clips.windows(2) {
        assert_ne!(pair[0], pair[1], "a variant repeated: {clips:?}");
    }
    for want in ["g8a1", "g8a2", "g8a4"] {
        assert!(
            clips.iter().any(|c| c == want),
            "{want} never played: {clips:?}"
        );
    }
    // The damage follows the clip played: its hit event, not a1's.
    for e in &events {
        if let CoreEvent::CombatRoundVisual {
            attacker,
            attack_clip,
            tick,
            hit_tick,
            ..
        } = e
            && *attacker == player()
        {
            let want = match attack_clip.as_str() {
                "g8a1" => 48,
                "g8a2" => 30,
                _ => 36,
            };
            assert_eq!(hit_tick.0 - tick.0, want, "{attack_clip}");
        }
    }
    assert!(world.attack_variant_draws() > 0);
}

#[test]
fn the_variant_choice_never_moves_a_combat_roll() {
    let one = variant_module(&[("g8a1", 1.5, 0.8)], &[]);
    let many = variant_module(
        &[
            ("g8a1", 1.5, 0.8),
            ("g8a2", 1.5, 0.8),
            ("g8a3", 1.5, 0.8),
            ("g8a4", 1.5, 0.8),
            ("g8a5", 1.5, 0.8),
        ],
        &[],
    );
    let (mut a, mut b) = (load(&one, 99), load(&many, 99));
    let (ea, eb) = (fight(&mut a, 180 * 12), fight(&mut b, 180 * 12));
    let (ra, rb) = (player_rolls(&ea), player_rolls(&eb));
    assert!(ra.len() >= 10);
    assert_eq!(ra, rb, "the dice draw the same faces");
    assert_eq!(a.combat_draws(), b.combat_draws());
    assert_eq!(a.attack_variant_draws(), 0, "one clip draws nothing");
    assert!(b.attack_variant_draws() > 0);
    assert!(
        attack_clips(&ea, player()).iter().all(|c| c == "g8a1"),
        "a model with one variant plays it every round"
    );
}

#[test]
fn two_variants_may_repeat_a_swing() {
    // A family of two clips (the ordinary baton family of the original) chooses
    // with no prior exclusion: every round draws, and a swing can come twice
    // in a row. Three clips keep the exclusion (the test above).
    let pool = ["g8a1", "g8a2"];
    let mut repeated = false;
    for seed in 1..=8 {
        let m = variant_module(&[("g8a1", 1.5, 0.8), ("g8a2", 1.5, 0.8)], &[]);
        let mut world = load(&m, seed);
        let clips = attack_clips(&fight(&mut world, 180 * 8), player());
        assert!(clips.len() >= 6);
        assert!(clips.iter().all(|c| pool.contains(&c.as_str())));
        assert_eq!(
            world.attack_variant_draws(),
            clips.len() as u64,
            "every round draws among both clips"
        );
        repeated |= clips.windows(2).any(|p| p[0] == p[1]);
    }
    assert!(repeated, "no seed of eight repeated a swing");
}

#[test]
fn an_ordinary_blaster_attack_always_plays() {
    use cotoroid_core::items::slots::RIGHT_WEAPON;
    use cotoroid_core::items::store::{Item, ItemLocation};

    // b5a2..b5a4 are the Rapid Shot, Sniper Shot and Power Blast clips; an
    // ordinary shot never plays them, and choosing draws nothing.
    let mut m = variant_module(
        &[
            ("b5a1", 1.5, 0.5),
            ("b5a2", 1.5, 0.6),
            ("b5a3", 1.5, 0.7),
            ("b5a4", 1.5, 0.8),
            ("g8a1", 1.5, 0.8),
            ("g8a2", 1.5, 0.8),
        ],
        &[],
    );
    m.file(
        "baseitems.2da",
        twoda_bytes(
            &[
                "label",
                "equipableslots",
                "itemclass",
                "weaponwield",
                "weapontype",
                "rangedweapon",
                "numdice",
                "dietoroll",
                "critthreat",
                "crithitmult",
            ],
            &[&[
                "BlasterPistol",
                "0x0030",
                "w_blstrpstl",
                "4",
                "1",
                "1",
                "1",
                "6",
                "1",
                "2",
            ]],
        ),
    );
    let mut world = load(&m, 7);
    world
        .add_item(Item {
            template: None,
            tag: "syn_pistol".into(),
            base_item: 0,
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
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("equip pistol");
    let clips = attack_clips(&fight(&mut world, 180 * 12), player());
    assert!(clips.len() >= 10, "{} rounds", clips.len());
    assert!(clips.iter().all(|c| c == "b5a1"), "{clips:?}");
    assert_eq!(world.attack_variant_draws(), 0);
}

#[test]
fn an_authored_reaction_outside_a_pair_starts_at_the_hit_event() {
    use cotoroid_core::combat::animation::{CombatAnimationCatalog, CombatAnimationEntry};
    use cotoroid_protocol::ReactionKind;

    let m = variant_module(&[("g8a1", 1.5, 0.8)], &["g8d2"]);
    let mut world = load(&m, 0);
    let mut catalog = CombatAnimationCatalog::default();
    let mut entry = CombatAnimationEntry::default();
    entry.damage[8] = Some("g8d2".to_owned());
    catalog.insert_entry("g8a1", entry);
    world.set_combat_animation_catalog(catalog);

    let (_, events) = first_round(&mut world, &[20, 5]);
    let rx = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::CombatRoundVisual {
                reaction: Some(rx), ..
            } => Some(rx.clone()),
            _ => None,
        })
        .expect("a reaction is scheduled");
    // The authored clip, but at the hit (tick 49), not with the swing (tick 1).
    assert_eq!((rx.clip.as_str(), rx.kind), ("g8d2", ReactionKind::Damage));
    assert_eq!(rx.start_tick, Tick(49));
    let started = |events: &[CoreEvent]| {
        events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    entity,
                    animation,
                    tick,
                    ..
                } if *entity == creature() => Some((animation.clone(), tick.0)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(started(&events).is_empty(), "no flinch before the blow");
    let mut later = Vec::new();
    for _ in 1..49 {
        later.extend(world.step(&[]).0);
    }
    assert_eq!(started(&later), vec![("g8d2".to_owned(), 49)]);
}

#[test]
fn the_catalog_keeps_the_names_of_the_animations_rows() {
    use cotoroid_core::combat::animation::CombatAnimationCatalog;
    use cotoroid_formats::twoda::TwoDa;

    // `CutsceneAttack` takes a row of `animations.2da`.
    let mut anim_2da = TwoDa::new(vec!["name".into()]);
    anim_2da.push_row(vec![Some("B7A1".into())]);
    anim_2da.push_row(vec![None]);
    anim_2da.push_row(vec![Some("****".into())]);
    anim_2da.push_row(vec![Some("  g8a1 ".into())]);
    let combat_2da = TwoDa::new(vec!["hits".into()]);
    let catalog = CombatAnimationCatalog::from_twodas(&anim_2da, &combat_2da);
    assert!(catalog.has_row_names());
    assert_eq!(catalog.row_name(0), Some("b7a1"));
    assert_eq!(catalog.row_name(1), None, "an empty cell");
    assert_eq!(catalog.row_name(2), None, "****");
    assert_eq!(catalog.row_name(3), Some("g8a1"));
    assert_eq!(catalog.row_name(4), None, "past the last row");
    assert_eq!(catalog.row_name(-1), None);
    assert_eq!(catalog.row_name(i32::MAX), None);
    assert!(!CombatAnimationCatalog::default().has_row_names());
    assert_eq!(CombatAnimationCatalog::default().row_name(0), None);
}

/// A creature that answers an attack with `ActionAttack` and then queues
/// `ActionDoCommand` (a flag) behind it, as a cutscene does when it hands a
/// fighter a finishing blow with `AssignCommand(ActionDoCommand(..))`.
fn queued_command_module(finish: bool) -> scripts_common::TestModule {
    let mut m = module();
    let mut body = vec![d(
        "ActionAttack",
        vec![call("GetLastAttacker", vec![E::SelfObj]), E::I(0)],
    )];
    if finish {
        body.push(d(
            "ActionDoCommand",
            vec![act(vec![d(
                "SetGlobalBoolean",
                vec![s("syn_flag"), E::I(1)],
            )])],
        ));
    }
    m.script("syn_att", body);
    m.hook("syn_c.utc", "ScriptAttacked", "syn_att");
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(500));
    m.set("syn_c.utc", "HitPoints", Value::Short(500));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(500));
    m
}

#[test]
fn a_script_attack_yields_at_the_round_end_to_a_command_queued_behind_it() {
    let mut world = load(&queued_command_module(true), 11);
    world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let events = idle(&mut world, 3 * ROUND_TICKS);
    // ADR-0022 amendment 6: the creature's first attack lasts one round and
    // ends for the command behind it, which then runs.
    let ended: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackEnded {
                actor,
                rounds,
                reason,
                ..
            } if *actor == creature() => Some((*rounds, *reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ended.first(),
        Some(&(1, AttackEndReason::Cancelled(CancelCause::Replaced))),
        "one round, then the queued command runs"
    );
    assert_eq!(flag(&world, "syn_flag"), Some(true));
}

#[test]
fn a_script_attack_with_nothing_queued_behind_it_goes_on_until_the_target_is_gone() {
    let mut world = load(&queued_command_module(false), 11);
    world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let events = idle(&mut world, 4 * ROUND_TICKS);
    let ended_early = events.iter().any(|e| {
        matches!(
            e,
            CoreEvent::AttackEnded { actor, rounds, .. } if *actor == creature() && *rounds <= 1
        )
    });
    let rounds = events
        .iter()
        .filter(
            |e| matches!(e, CoreEvent::AttackResolved { attacker, .. } if *attacker == creature()),
        )
        .count();
    assert!(
        !ended_early,
        "nothing is queued, so the attack is not cut short"
    );
    assert!(
        rounds >= 3,
        "an unqueued script attack keeps its rounds, saw {rounds}"
    );
}

/// The creature's spawn script makes the player unable to fall (`hold`:
/// `SetPlotFlag`, or `SetMinOneHP` and a blow down to 1 hit point) and
/// attacks the player once, with nothing queued behind.
fn spawn_attack_module(hold: Vec<St>) -> scripts_common::TestModule {
    let mut m = module();
    let mut body = hold;
    body.push(d("ActionAttack", vec![call("GetFirstPC", vec![]), E::I(0)]));
    m.script("syn_spawn_att", body);
    m.hook("syn_c.utc", "ScriptSpawn", "syn_spawn_att");
    m
}

/// The creature's resolved rounds, by start tick.
fn creature_rounds(events: &[CoreEvent]) -> Vec<u64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved { attacker, tick, .. } if *attacker == creature() => {
                Some(tick.0)
            }
            _ => None,
        })
        .collect()
}

/// ADR-0022 amendment 20: a script's attack on a target that
/// cannot fall (the cantina's duellist, shot by his rival and then held at
/// 1 hit point and made plot by his own scripts) is one round, as in the
/// reference engines; before, it went on until the scene ended and every
/// hit made the fallen duellist flinch to his feet.
#[test]
fn a_script_attack_on_a_target_that_cannot_fall_is_one_round_pt8_3b() {
    let plot = vec![d("SetPlotFlag", vec![call("GetFirstPC", vec![]), E::I(1)])];
    let at_one = vec![
        d("SetMinOneHP", vec![call("GetFirstPC", vec![]), E::I(1)]),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(1000)]),
                call("GetFirstPC", vec![]),
            ],
        ),
    ];
    for (name, hold) in [("plot", plot), ("min-one-hp at 1", at_one)] {
        let mut world = load(&spawn_attack_module(hold), 11);
        world.force_combat_rolls(&[1; 8]);
        let events = idle(&mut world, 4 * ROUND_TICKS);
        assert_eq!(creature_rounds(&events).len(), 1, "{name}");
        let ended: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AttackEnded {
                    actor,
                    rounds,
                    reason,
                    ..
                } if *actor == creature() => Some((*rounds, *reason)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ended,
            vec![(1, AttackEndReason::Cancelled(CancelCause::Replaced))],
            "{name}"
        );
    }
}

/// The same attack on a target that can still fall goes on round after
/// round (unchanged).
#[test]
fn a_script_attack_on_a_target_that_can_fall_keeps_its_rounds() {
    let mut world = load(&spawn_attack_module(Vec::new()), 11);
    world.force_combat_rolls(&[1; 8]);
    let events = idle(&mut world, 4 * ROUND_TICKS);
    assert!(
        creature_rounds(&events).len() >= 3,
        "{:?}",
        creature_rounds(&events)
    );
}

// ---- shots in flight and the alternate timings ---------

/// The first round of a pistol attack at the player's start, stepped until
/// the discharge of the roll's shot has run: `(world, events, shot tick, hit
/// tick)`, absolute.
fn pistol_in_flight(
    world: &mut World,
    m: Option<&scripts_common::TestModule>,
) -> (Vec<CoreEvent>, u64, u64) {
    let _ = m;
    let (_, mut events) = first_round(world, &[15, 4]);
    let (shot, hit) = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AttackResolved {
                hit_tick,
                shots,
                roll_shot,
                ..
            } => Some((
                shots[roll_shot.expect("the roll's shot") as usize].0,
                hit_tick.0,
            )),
            _ => None,
        })
        .expect("a round");
    let now = world.tick().0;
    assert!(shot > now && hit > shot, "{now} {shot} {hit}");
    events.extend(idle(world, shot - now));
    assert_eq!(world.tick().0, shot);
    (events, shot, hit)
}

/// The damage of attacks that landed on the creature, as `(tick, amount)`.
fn attack_damage(events: &[CoreEvent]) -> Vec<(u64, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                tick,
                target,
                applied,
                cause: DamageCause::Attack(_),
                ..
            } if *target == creature() => Some((tick.0, *applied)),
            _ => None,
        })
        .collect()
}

pub(crate) fn kill(world: &mut World, who: cotoroid_protocol::EntityId) {
    world.test_apply_effect(
        who,
        cotoroid_core::effects::EffectKind::Death,
        cotoroid_protocol::EffectDuration::Instant,
        0,
        None,
    );
    assert!(world.is_dead(who), "{who:?} died");
}

/// A shooter killed after the discharge does not take the shot back;
/// before the discharge it does, as ever.
#[test]
fn a_shooter_killed_after_the_discharge_still_hits() {
    for seed in 0..4 {
        let mut world = pistol_world(false, seed);
        let (mut events, shot, hit) = pistol_in_flight(&mut world, None);
        kill(&mut world, player());
        events.extend(idle(&mut world, hit - shot + 2));
        let landed = attack_damage(&events);
        assert_eq!(landed.len(), 1, "seed {seed}: {landed:?}");
        assert_eq!(landed[0].0, hit, "on its tick");
        assert!(landed[0].1 > 0);
    }
    // Before the discharge: nothing leaves the barrel.
    let mut world = pistol_world(false, 0);
    let (_, mut events) = first_round(&mut world, &[15, 4]);
    events.extend(idle(&mut world, 5));
    kill(&mut world, player());
    events.extend(idle(&mut world, 120));
    assert!(attack_damage(&events).is_empty(), "{events:?}");
}

/// An order that replaces the attack after the discharge leaves the
/// shot in the air; it lands on its tick.
#[test]
fn an_interrupted_attack_after_the_discharge_still_hits() {
    let mut world = pistol_world(false, 1);
    let (mut events, shot, hit) = pistol_in_flight(&mut world, None);
    events.extend(world.step(&[cmd(99, steer(0, Gait::Run))]).0);
    events.extend(idle(&mut world, hit - shot + 2));
    let landed = attack_damage(&events);
    assert_eq!(landed.len(), 1, "{landed:?}");
    assert_eq!(landed[0].0, hit);
}

/// A target already dead when the shot arrives takes nothing from it.
#[test]
fn a_target_dead_before_the_shot_arrives_takes_no_damage() {
    let mut world = pistol_world(false, 2);
    let (mut events, shot, hit) = pistol_in_flight(&mut world, None);
    kill(&mut world, creature());
    events.extend(idle(&mut world, hit - shot + 2));
    assert!(attack_damage(&events).is_empty(), "{events:?}");
    assert_eq!(world.combat_stats().hits_dropped, 1);
}

/// A save between the discharge and the arrival keeps the shot, and
/// the restored world lands it on the same tick as the original.
#[test]
fn a_save_between_discharge_and_arrival_keeps_the_hit() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let m = pistol_module(false);
    let mut world = pistol_world_of(&m, 3);
    let (_, shot, hit) = pistol_in_flight(&mut world, Some(&m));
    assert!(hit > shot + 1, "a tick to spare: {shot} {hit}");
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&world, &info)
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
    let again = save_world(&restored, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    assert_eq!(
        without_debug(&bytes),
        without_debug(&again),
        "the save restores byte for byte"
    );
    let tail = idle(&mut world, hit - shot + 2);
    let tail_restored = idle(&mut restored, hit - shot + 2);
    assert_eq!(tail, tail_restored);
    assert_eq!(attack_damage(&tail), vec![(hit, attack_damage(&tail)[0].1)]);
}

/// An actor of appearance category 3 (the HK-47 archetype,
/// appearance rows 1 and 3) fires 3-P1 at 167 and 567 ms and 3-Q1 at 167,
/// 233, 600 and 633 ms (10, 34 and 10, 14, 36, 38 ticks); any other
/// appearance, and any racial type, fires the ordinary offsets.
#[test]
fn appearance_category_three_uses_the_alternate_offsets() {
    use cotoroid_core::combat::ranged::ALTERNATE_APPEARANCES;
    assert_eq!(ALTERNATE_APPEARANCES, &[1, 3]);
    let shots_of = |world: &mut World| -> Vec<u64> {
        let (_, events) = first_round(world, &[15, 4]);
        events
            .iter()
            .find_map(|e| match e {
                CoreEvent::AttackResolved { tick, shots, .. } => {
                    Some(shots.iter().map(|t| t.0 - tick.0).collect())
                }
                _ => None,
            })
            .expect("a round")
    };
    for (appearance, race, p1, q1) in [
        (3, 6, vec![10, 34], vec![10, 14, 36, 38]),
        (1, 6, vec![10, 34], vec![10, 14, 36, 38]),
        // The racial type no longer selects the branch.
        (0, 3, vec![28, 58], vec![14, 24, 50, 60]),
        (4, 6, vec![28, 58], vec![14, 24, 50, 60]),
        (0, 6, vec![28, 58], vec![14, 24, 50, 60]),
    ] {
        let mut pistol = pistol_world(false, 0);
        pistol.test_edit_sheet(player(), |s| {
            s.appearance = appearance;
            s.race = race;
        });
        assert_eq!(
            shots_of(&mut pistol),
            p1,
            "P1, appearance {appearance}, race {race}"
        );
        let mut dual = dual_pistol_world("1", 0);
        dual.test_edit_sheet(player(), |s| {
            s.appearance = appearance;
            s.race = race;
        });
        assert_eq!(
            shots_of(&mut dual),
            q1,
            "appearance {appearance}, race {race}"
        );
    }
}

/// A dual-pistol round saves each roll's shot hand (the mask of its
/// profile); a single pistol, whose profile has no mask, saves none, so a
/// save without them is byte for byte what it was.
#[test]
fn a_masked_profile_saves_the_shot_hand() {
    use cotoroid_core::world_save::{SaveInfo, save_world};
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes_of = |world: &World| save_world(world, &info).expect("saves").payload;
    let has = |bytes: &[u8]| String::from_utf8_lossy(bytes).contains("shot_off_hand");
    let mut dual = dual_pistol_world("1", 0);
    first_round(&mut dual, &[15, 4]);
    assert!(has(&bytes_of(&dual)), "the dual-pistol save has a mask");
    let mut pistol = pistol_world(false, 0);
    first_round(&mut pistol, &[15, 4]);
    assert!(!has(&bytes_of(&pistol)), "P1 has none");
}

/// The attack event tells a frontend each shot's hand, parallel to
/// `shots` and from the mask the damage side reads; a profile with no mask
/// (a single pistol) leaves the list out. The roll's shot has the hand the
/// mask gives that index.
#[test]
fn the_attack_event_carries_each_shots_hand() {
    let hands_of = |world: &mut World| -> (Vec<bool>, usize, Option<u32>) {
        let (_, events) = first_round(world, &[15, 4]);
        events
            .iter()
            .find_map(|e| match e {
                CoreEvent::AttackResolved {
                    shots,
                    shot_hands,
                    roll_shot,
                    ..
                } => Some((shot_hands.clone(), shots.len(), *roll_shot)),
                _ => None,
            })
            .expect("a round")
    };
    let mut dual = dual_pistol_world("1", 0);
    let (hands, shots, roll) = hands_of(&mut dual);
    assert_eq!(hands, vec![true, false, true, false]);
    assert_eq!(hands.len(), shots, "parallel to the shots");
    let roll = roll.expect("the roll's shot") as usize;
    assert_eq!(
        hands[roll],
        roll.is_multiple_of(2),
        "the mask's hand for the roll"
    );
    let mut pistol = pistol_world(false, 0);
    let (hands, shots, roll) = hands_of(&mut pistol);
    assert!(hands.is_empty(), "a maskless profile names no hands");
    assert!(shots > 0 && roll.is_some());
}

// ---- the defender's deflection pose leads the bolt -----------------

/// The module of [`deflecting_world`].
pub(crate) fn deflecting_module(b5a1_hit: bool) -> scripts_common::TestModule {
    use cotoroid_formats::gff::{Struct, Value};
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};

    let mut m = pistol_module(b5a1_hit);
    let mut rows: Vec<Vec<&str>> = vec![
        vec![
            "Blade", "0x0010", "i_blade", "2", "3", "****", "1", "8", "2", "2",
        ],
        vec![
            "Rifle", "0x0030", "i_rifle", "5", "1", "1", "2", "6", "1", "3",
        ],
        vec![
            "BlasterPistol",
            "0x0030",
            "w_blstrpstl",
            "4",
            "1",
            "1",
            "1",
            "6",
            "1",
            "2",
        ],
    ];
    for _ in 3..8 {
        rows.push(vec![
            "Pad", "0x0010", "i_pad", "2", "3", "****", "1", "8", "2", "2",
        ]);
    }
    rows.push(vec![
        "Saber", "0x0010", "i_saber", "2", "3", "****", "1", "8", "2", "2",
    ]);
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file(
        "baseitems.2da",
        twoda_bytes(
            &[
                "label",
                "equipableslots",
                "itemclass",
                "weaponwield",
                "weapontype",
                "rangedweapon",
                "numdice",
                "dietoroll",
                "critthreat",
                "crithitmult",
            ],
            &refs,
        ),
    );
    let mut model = SyntheticModel::new("syn_mc");
    let b5a1_events = if b5a1_hit {
        vec![(0.5, "hit".to_string())]
    } else {
        Vec::new()
    };
    for (name, length, events) in [
        ("b5a1", 1.5, b5a1_events),
        ("g8a1", 1.5, vec![(0.8, "hit".to_string())]),
        ("g2g1", 0.5, Vec::new()),
        ("g1g1", 0.5, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events,
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }
    m.file("syn_mc.mdl", model.build().0);
    let mut feat = Struct::new(0);
    feat.push("Feat", Value::Word(55));
    m.set("syn_c.utc", "FeatList", Value::List(vec![feat]));
    m
}

/// Puts a lightsaber (`baseitems` row 8) in `slot` of `owner`.
pub(crate) fn give_saber(world: &mut World, owner: cotoroid_protocol::EntityId, slot: u8) {
    use cotoroid_core::items::store::{Item, ItemLocation};
    let saber = Item {
        template: None,
        tag: "syn_saber".into(),
        base_item: 8,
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
        location: ItemLocation::Equipped { owner, slot },
    };
    world.add_item(saber).expect("equip saber");
}

/// The pistol module, the creature a Jedi: it holds a lightsaber (`baseitems`
/// row 8), has Jedi Defense and the dodge clip `g2g1`, and `deflected` makes
/// every bolt it faces parried.
fn deflecting_world(b5a1_hit: bool, deflecting: bool) -> World {
    deflecting_world_of(&deflecting_module(b5a1_hit), deflecting.then_some(0))
}

/// [`deflecting_world`] on `m`, with the assured deflection's parameter: 0
/// parries every bolt, any other sends it back.
pub(crate) fn deflecting_world_of(m: &scripts_common::TestModule, returns: Option<i32>) -> World {
    let mut world = pistol_world_of(m, 0);
    give_saber(
        &mut world,
        creature(),
        cotoroid_core::items::slots::RIGHT_WEAPON,
    );
    world.test_set_facing(creature(), Facing(0));
    world.test_set_facing(player(), Facing(32_768));
    if let Some(returns) = returns {
        world.test_apply_effect(
            creature(),
            cotoroid_core::EffectKind::AssuredDeflection { returns },
            cotoroid_protocol::EffectDuration::Permanent,
            0,
            None,
        );
    }
    world
}

/// The creature's reactions: `(clip, start tick)`.
fn creature_reactions(events: &[CoreEvent]) -> Vec<(String, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                animation,
                tick,
                ..
            } if *entity == creature() => Some((animation.clone(), tick.0)),
            _ => None,
        })
        .collect()
}

fn round_reaction(events: &[CoreEvent]) -> Option<cotoroid_protocol::CombatReactionVisual> {
    events.iter().find_map(|e| match e {
        CoreEvent::CombatRoundVisual { reaction, .. } => reaction.clone(),
        _ => None,
    })
}

#[test]
fn a_deflected_bolt_starts_a_parry_pose_six_ticks_before_it_arrives() {
    for hit_event in [true, false] {
        let mut world = deflecting_world(hit_event, true);
        let (_, mut events) = first_round(&mut world, &[15, 4]);
        let r = resolved(&events);
        let (_, _, _, _, hit, _, _, hit_tick, _) = r[0];
        assert!(!hit, "the bolt is deflected");
        let rx = round_reaction(&events).expect("a reaction");
        assert_eq!(rx.kind, cotoroid_protocol::ReactionKind::Parry);
        assert_eq!(rx.clip, "g2g1");
        // Never before the shot leaves: a pistol at this range flies 3 ticks, so the
        // pose then starts with the shot, still within the 110 ms window.
        let launch = events
            .iter()
            .find_map(|e| match e {
                CoreEvent::AttackResolved { shots, .. } => shots.first().map(|t| t.0),
                _ => None,
            })
            .unwrap_or(0);
        let want = (hit_tick - 6).max(launch);
        assert_eq!(rx.start_tick.0, want, "hit event {hit_event}");
        assert!(hit_tick - rx.start_tick.0 <= 6);
        events.extend(idle(&mut world, 80));
        let poses = creature_reactions(&events);
        assert_eq!(poses, vec![("g2g1".to_owned(), want)], "once");
    }
}

#[test]
fn an_ordinary_miss_keeps_its_dodge_at_the_hit_tick() {
    // Not deflecting: the same bolt, the same natural roll too low to hit.
    let mut world = deflecting_world(true, false);
    let (_, events) = first_round(&mut world, &[1, 1]);
    let (_, _, _, _, hit, _, _, hit_tick, _) = resolved(&events)[0];
    assert!(!hit);
    let rx = round_reaction(&events).expect("a reaction");
    assert_eq!(rx.start_tick.0, hit_tick, "no lead without a deflection");
}

/// (ADR-0022 amendment 36) `last_weapon` after a round of two pistols, on
/// the game `game`.
fn last_weapon_after_a_two_pistol_round(
    game: cotoroid_resources::GameId,
) -> (
    Option<cotoroid_core::items::ItemId>,
    Option<cotoroid_core::items::ItemId>,
    Option<cotoroid_core::items::ItemId>,
) {
    use cotoroid_core::items::slots::{LEFT_WEAPON, RIGHT_WEAPON};
    let mut world = dual_pistol_world("2", 0);
    world.set_game_for_test(game);
    let _ = first_round(&mut world, &[15, 4, 15, 4]);
    let _ = idle(&mut world, ROUND_TICKS);
    (
        world.combatant(player()).and_then(|c| c.last_weapon),
        world.item_in_slot(player(), RIGHT_WEAPON),
        world.item_in_slot(player(), LEFT_WEAPON),
    )
}

#[test]
fn in_kotor_ii_the_last_weapon_after_a_two_weapon_round_is_the_off_hand_weapon() {
    let (last, right, left) = last_weapon_after_a_two_pistol_round(cotoroid_resources::GameId::K2);
    assert!(left.is_some() && right.is_some() && left != right);
    assert_eq!(last, left);
}

#[test]
fn in_kotor_i_the_last_weapon_after_a_two_weapon_round_stays_the_main_hand_weapon() {
    let (last, right, left) = last_weapon_after_a_two_pistol_round(cotoroid_resources::GameId::K1);
    assert!(left.is_some() && right.is_some() && left != right);
    assert_eq!(last, right);
}
