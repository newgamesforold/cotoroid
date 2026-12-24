// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0027 amendment 6: the **engagement re-notice**. When a party
//! member newly enters a fight (the leader attacks a new target, or a member
//! is attacked by a new attacker), the other members that are not the
//! leader and already see the foe are told again that they see it.
//!
//! The companions here run hooks shaped like the content's party AI, not a hook that attacks on any
//! sighting: the perception hook engages only when the **leader** has an
//! attack target (`GetAttackTarget(GetPartyMemberByIndex(0))`), the attacked
//! hook shouts and answers its attacker, and the shout-heard hook answers a
//! call from a **party member** by attacking the caller's last hostile actor.
//! Synthetic content only; no name of the game appears.

use crate::combat_common;
use crate::dialogue_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, EntityId, QueueMode};

use combat_common::{add_rules_tables, combat_model};
use perception_common::{add_creature, by_tag, notice_runs, obj, set_creature};
use scripts_common::{E, St, TestModule, act, call, d, s};

/// One second of ticks. The tests below wait in seconds (script delays,
/// fights of several rounds); the perception pass itself runs every
/// `PERCEPTION_PERIOD_TICKS` = 12 ticks now.
const SECOND: u64 = 60;
const PERIOD: u64 = cotoroid_core::PERCEPTION_PERIOD_TICKS;
/// `TALKVOLUME_SILENT_SHOUT`.
const SILENT_SHOUT: i32 = 4;
/// The listen pattern number of the synthetic "I was attacked" shout.
const ATTACKED_PATTERN: i32 = 1;
const ATTACKED_SHOUT: &str = "SYN_I_WAS_ATTACKED";

fn player() -> EntityId {
    EntityId::new(0, 0)
}

/// `!GetIsObjectValid(e)`.
fn invalid(e: E) -> E {
    E::EqI(
        Box::new(call("GetIsObjectValid", vec![e])),
        Box::new(E::I(0)),
    )
}

/// `GetAttackTarget(OBJECT_SELF)` is not valid: the member is not engaged.
fn not_engaged() -> E {
    invalid(call("GetAttackTarget", vec![E::SelfObj]))
}

/// The party AI of the companion templates (the three entries of the
/// content's party AI, reduced to their conditions).
fn party_ai(m: &mut TestModule, templates: &[&str]) {
    party_ai_scripts(m, "syn_hen_notice", "syn_hen_attacked", "syn_hen_heard");
    for t in templates {
        m.hook(t, "ScriptOnNotice", "syn_hen_notice");
        m.hook(t, "ScriptAttacked", "syn_hen_attacked");
        m.hook(t, "ScriptDialogue", "syn_hen_heard");
    }
}

/// The three scripts of the party AI under the names given.
fn party_ai_scripts(m: &mut TestModule, notice: &str, attacked: &str, heard: &str) {
    let perceived = || call("GetLastPerceived", vec![]);
    let leader = call("GetPartyMemberByIndex", vec![E::I(0)]);
    // Perception: a seen enemy, not engaged, and the leader has an attack
    // target: attack the creature perceived.
    m.script(
        notice,
        vec![St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                vec![St::If(
                    not_engaged(),
                    vec![St::If(
                        call(
                            "GetIsObjectValid",
                            vec![call("GetAttackTarget", vec![leader])],
                        ),
                        vec![d("ActionAttack", vec![perceived(), E::I(0)])],
                        vec![],
                    )],
                    vec![],
                )],
                vec![],
            )],
            vec![],
        )],
    );
    // Attacked: call for help, and answer the attacker when not engaged.
    m.script(
        attacked,
        vec![
            d("SpeakString", vec![s(ATTACKED_SHOUT), E::I(SILENT_SHOUT)]),
            St::If(
                not_engaged(),
                vec![d(
                    "ActionAttack",
                    vec![call("GetLastAttacker", vec![E::SelfObj]), E::I(0)],
                )],
                vec![],
            ),
        ],
    );
    // Shout heard: a party member's call for help, when not engaged: attack
    // the caller's last hostile actor.
    let speaker = || call("GetLastSpeaker", vec![]);
    m.script(
        heard,
        vec![St::If(
            E::EqI(
                Box::new(call("GetListenPatternNumber", vec![])),
                Box::new(E::I(ATTACKED_PATTERN)),
            ),
            vec![St::If(
                call("IsObjectPartyMember", vec![speaker()]),
                vec![St::If(
                    not_engaged(),
                    vec![d(
                        "ActionAttack",
                        vec![call("GetLastHostileActor", vec![speaker()]), E::I(0)],
                    )],
                    vec![],
                )],
                vec![],
            )],
            vec![],
        )],
    );
}

/// The synthetic module: the companions `SYN_M` and `SYN_B` (neutral
/// templates, faction 3, with the party AI) join at load as NPCs 2 and 3
/// and listen for the shout; the hostile `SYN_H` (faction 1) and the
/// neutral `SYN_N` (faction 3) stand in the same room, all in view of one
/// another. `extra` is appended to the module-load script.
fn module(extra: Vec<St>) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 3, Some(3));
    add_creature(&mut m, "syn_b", "SYN_B", (2.5, 1.5, 0.0), 3, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    add_creature(&mut m, "syn_n", "SYN_N", (2.5, 3.5, 0.0), 3, Some(3));
    for t in ["syn_m", "syn_b", "syn_h", "syn_n"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(200));
        }
    }
    party_ai(&mut m, &["syn_m.utc", "syn_b.utc"]);
    let mut body = vec![
        d("AddPartyMember", vec![E::I(2), obj("SYN_M")]),
        d("AddPartyMember", vec![E::I(3), obj("SYN_B")]),
    ];
    for t in ["SYN_M", "SYN_B"] {
        body.push(d("SetListening", vec![obj(t), E::I(1)]));
        body.push(d(
            "SetListenPattern",
            vec![obj(t), s(ATTACKED_SHOUT), E::I(ATTACKED_PATTERN)],
        ));
    }
    body.extend(extra);
    m.script("syn_join", body);
    m.on_module_load("syn_join");
    m
}

/// `DelayCommand(sec, AssignCommand(SYN_H, ActionAttack(target)))`.
fn hostile_attacks_at(sec: f32, target: E) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(sec),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj("SYN_H"),
                    act(vec![d("ActionAttack", vec![target, E::I(0)])]),
                ],
            )]),
        ],
    )
}

fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// `(tick, target)` of every round `attacker` started, in event order.
fn rounds_by(events: &[CoreEvent], attacker: EntityId) -> Vec<(u64, EntityId)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                tick,
                attacker: a,
                target,
                ..
            } if *a == attacker => Some((tick.0, *target)),
            _ => None,
        })
        .collect()
}

fn targets(events: &[CoreEvent], attacker: EntityId) -> Vec<EntityId> {
    rounds_by(events, attacker)
        .into_iter()
        .map(|(_, t)| t)
        .collect()
}

/// Whether `id` saw `other` at the first perception pass (before anything
/// started), so the later fight brings no new sighting.
fn saw_early(world: &World, id: EntityId, other: EntityId) -> bool {
    perception_common::trace(world)
        .into_iter()
        .any(|(t, o, x, k)| o == id && x == other && k == "seen" && t <= PERIOD)
}

#[test]
fn the_leader_attacked_by_a_hostile_the_companion_sees_brings_the_companion_in() {
    // The hostile attacks the player-leader three seconds in. The companions
    // have seen it since the first pass; the leader has no hooks and so
    // shouts nothing. Without the re-notice no companion ever acts.
    let mut w = load(&module(vec![hostile_attacks_at(
        3.0,
        call("GetFirstPC", vec![]),
    )]));
    let (m, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let events = run(&mut w, 15 * SECOND);
    assert!(saw_early(&w, m, h) && saw_early(&w, b, h), "seen before");
    let first_on_leader = rounds_by(&events, h)
        .into_iter()
        .find(|(_, t)| *t == player())
        .map(|(tick, _)| tick)
        .expect("the hostile attacked the leader");
    for member in [m, b] {
        let rounds = rounds_by(&events, member);
        assert!(!rounds.is_empty(), "{member:?} joined the fight");
        assert!(rounds.iter().all(|(_, t)| *t == h), "{rounds:?}");
        assert!(rounds[0].0 >= first_on_leader, "only after the attack");
    }
    assert_eq!(
        w.perception_stats().engagement_renotices,
        2,
        "one per companion"
    );
}

#[test]
fn the_leader_attacking_a_hostile_the_companion_sees_brings_the_companion_in() {
    // Nobody attacks the party; the player attacks the hostile by command.
    // The companions saw it long before and stood still until then.
    let mut w = load(&module(vec![]));
    let (m, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let mut events = run(&mut w, 3 * SECOND);
    assert!(saw_early(&w, m, h) && saw_early(&w, b, h), "seen before");
    assert!(
        targets(&events, m).is_empty() && targets(&events, b).is_empty(),
        "no fight before the leader's"
    );
    let (more, _) = w.step(&[combat_common::cmd(
        1,
        combat_common::attack(h, QueueMode::Replace),
    )]);
    events.extend(more);
    events.extend(run(&mut w, 12 * SECOND));
    assert!(targets(&events, player()).contains(&h), "the leader hit");
    for member in [m, b] {
        let t = targets(&events, member);
        assert!(!t.is_empty(), "{member:?} joined the leader");
        assert!(t.iter().all(|x| *x == h), "{t:?}");
    }
}

#[test]
fn a_companion_attacked_brings_the_other_companion_in_by_its_shout() {
    // The hostile attacks SYN_M. Its attacked hook shouts and answers; SYN_B
    // hears a party member's call and attacks the caller's attacker. This is
    // the content's own path (it worked before the re-notice too); the
    // re-notice tells SYN_B again, but its perception hook does nothing while
    // the leader is idle. The leader is never drawn in by the core.
    let mut w = load(&module(vec![hostile_attacks_at(3.0, obj("SYN_M"))]));
    let (m, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let events = run(&mut w, 15 * SECOND);
    assert!(targets(&events, h).contains(&m), "the hostile hit SYN_M");
    for member in [m, b] {
        let t = targets(&events, member);
        assert!(!t.is_empty(), "{member:?} fought");
        assert!(t.iter().all(|x| *x == h), "{t:?}");
    }
    assert!(targets(&events, player()).is_empty(), "the player is idle");
    assert_eq!(
        w.perception_stats().engagement_renotices,
        1,
        "SYN_B, once; the leader never"
    );
}

#[test]
fn nobody_is_pulled_in_while_a_conversation_holds_the_party() {
    // The neutral starts a conversation with the player at load (it waits
    // for a reply, so it stays open); the hostile is told to attack the player
    // during it and stands down (ADR-0018 amendment 46). The companions are
    // not told, and stand still.
    let mut w = load(&conversation_module());
    let (mm, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let events = run(&mut w, 10 * SECOND);
    assert!(
        w.dialogue().is_some_and(|d| d.active.is_some()),
        "the conversation is still open"
    );
    assert!(
        targets(&events, h).is_empty(),
        "the hostile stands down while it runs"
    );
    assert_eq!(w.perception_stats().engagement_renotices, 0);
    assert!(targets(&events, mm).is_empty() && targets(&events, b).is_empty());
}

#[test]
fn a_member_that_is_not_commandable_is_not_told() {
    let mut w = load(&module(vec![
        d("SetCommandable", vec![E::I(0), obj("SYN_B")]),
        hostile_attacks_at(3.0, call("GetFirstPC", vec![])),
    ]));
    let (m, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let events = run(&mut w, 10 * SECOND);
    assert!(targets(&events, h).contains(&player()));
    assert!(!targets(&events, m).is_empty(), "the commandable one joins");
    assert!(targets(&events, b).is_empty());
    assert_eq!(w.perception_stats().engagement_renotices, 1, "SYN_M only");
}

#[test]
fn rounds_of_the_same_attack_re_notice_once() {
    // A companion whose perception hook never engages (it has no party AI)
    // is told once when the hostile starts on the leader, not at every one
    // of the hostile's rounds.
    let mut m = module(vec![hostile_attacks_at(3.0, call("GetFirstPC", vec![]))]);
    m.script("syn_hen_notice", vec![]);
    let mut w = load(&m);
    let (mm, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let events = run(&mut w, 20 * SECOND);
    let on_leader: Vec<u64> = rounds_by(&events, h)
        .into_iter()
        .filter(|(_, t)| *t == player())
        .map(|(tick, _)| tick)
        .collect();
    assert!(on_leader.len() >= 3, "several rounds: {on_leader:?}");
    assert_eq!(
        w.perception_stats().engagement_renotices,
        2,
        "once per companion"
    );
    for member in [mm, b] {
        let after: Vec<u64> = notice_runs(&events)
            .into_iter()
            .filter(|(t, c)| *c == member && *t >= on_leader[0])
            .map(|(t, _)| t)
            .collect();
        assert_eq!(
            after,
            vec![on_leader[0]],
            "{member:?}: one run, at the start"
        );
    }
}

#[test]
fn two_hostiles_that_requeue_their_attack_every_round_re_notice_once_each() {
    // The content's combat round clears the queue and attacks again at the
    // end of every round (`ClearAllActions`, `ActionAttack`), and two
    // hostiles take turns on the leader. Each attacker opens one engagement:
    // two companions, two attackers, four re-notices, however many rounds.
    let mut m = module(vec![
        hostile_attacks_at(3.0, call("GetFirstPC", vec![])),
        d(
            "DelayCommand",
            vec![
                E::F(3.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        obj("SYN_H2"),
                        act(vec![d(
                            "ActionAttack",
                            vec![call("GetFirstPC", vec![]), E::I(0)],
                        )]),
                    ],
                )]),
            ],
        ),
    ]);
    add_creature(&mut m, "syn_h2", "SYN_H2", (0.5, 3.5, 0.0), 1, Some(3));
    for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        set_creature(&mut m, "syn_h2", label, Value::Short(200));
    }
    m.script(
        "syn_requeue",
        vec![
            d("ClearAllActions", vec![]),
            d("ActionAttack", vec![call("GetFirstPC", vec![]), E::I(0)]),
        ],
    );
    for t in ["syn_h.utc", "syn_h2.utc"] {
        m.hook(t, "ScriptEndRound", "syn_requeue");
    }
    m.script("syn_hen_notice", vec![]);
    let mut w = load(&m);
    let (h, h2) = (by_tag(&w, "SYN_H"), by_tag(&w, "SYN_H2"));
    let events = run(&mut w, 25 * SECOND);
    for foe in [h, h2] {
        let on_leader = rounds_by(&events, foe)
            .into_iter()
            .filter(|(_, t)| *t == player())
            .count();
        assert!(on_leader >= 3, "{foe:?}: several rounds on the leader");
    }
    let ended_by_clear = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                CoreEvent::AttackEnded {
                    reason: cotoroid_protocol::AttackEndReason::Cancelled(_),
                    ..
                }
            )
        })
        .count();
    assert!(
        ended_by_clear >= 2,
        "the attacks were cleared and queued again"
    );
    assert_eq!(w.perception_stats().engagement_renotices, 4);
}

/// The neutral starts a conversation with the player at load (it waits for
/// a reply, so it stays open) and the hostile is told to attack the player
/// three seconds in, during it, and again twelve seconds in.
fn conversation_module() -> TestModule {
    let mut m = module(vec![
        d(
            "AssignCommand",
            vec![
                obj("SYN_N"),
                act(vec![d(
                    "ActionStartConversation",
                    vec![call("GetFirstPC", vec![]), s(dialogue_common::DLG)],
                )]),
            ],
        ),
        hostile_attacks_at(3.0, call("GetFirstPC", vec![])),
        hostile_attacks_at(12.0, call("GetFirstPC", vec![])),
    ]);
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    m
}

#[test]
fn the_hostile_fights_on_after_a_conversation_and_the_companions_join() {
    // ADR-0018 amendment 46: the attack ordered during the conversation is
    // dropped. The one after it is new, so both companions are told (ADR-0027
    // amendment 6).
    let mut w = load(&conversation_module());
    let (m, b, h) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_B"),
        by_tag(&w, "SYN_H"),
    );
    let mut events = run(&mut w, 10 * SECOND);
    assert!(
        w.dialogue().is_some_and(|d| d.active.is_some()),
        "still open"
    );
    assert!(targets(&events, h).is_empty(), "nothing lands during it");
    assert!(targets(&events, m).is_empty() && targets(&events, b).is_empty());
    assert_eq!(w.perception_stats().engagement_renotices, 0);
    let (more, _) = w.step(&[dialogue_common::cmd(
        1,
        cotoroid_protocol::CoreCommand::AbortConversation { actor: player() },
    )]);
    let ended_at = w.tick().0;
    events.extend(more);
    assert!(w.dialogue().is_none_or(|d| d.active.is_none()), "ended");
    events.extend(run(&mut w, 8 * SECOND));
    assert_eq!(w.perception_stats().engagement_renotices, 2, "once each");
    for member in [m, b] {
        let rounds = rounds_by(&events, member);
        assert!(!rounds.is_empty(), "{member:?} joined after the scene");
        assert!(
            rounds.iter().all(|(t, x)| *x == h && *t >= ended_at),
            "{rounds:?}"
        );
    }
}

#[test]
fn a_member_whose_last_target_died_is_free_to_answer_a_new_foe_adr22_a10() {
    // ADR-0022 amendment 10. SYN_M kills the hostile SYN_H (one hit point)
    // on its own order; the hostile's death sends SYN_H2, next to the
    // player, at the leader four seconds later (after SYN_M's committed
    // round has ended). SYN_M is still in combat (8 s after its last
    // round) with no attack queued: its last target is a corpse, so
    // `GetAttackTarget(SYN_M)` is invalid and its perception hook answers
    // the re-notice. With the corpse counted it stays "engaged" and idle.
    let mut m = module(vec![d(
        "DelayCommand",
        vec![
            E::F(1.0),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj("SYN_M"),
                    act(vec![d("ActionAttack", vec![obj("SYN_H"), E::I(0)])]),
                ],
            )]),
        ],
    )]);
    for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        set_creature(&mut m, "syn_h", label, Value::Short(1));
    }
    add_creature(&mut m, "syn_h2", "SYN_H2", (0.5, 1.5, 0.0), 1, Some(3));
    for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        set_creature(&mut m, "syn_h2", label, Value::Short(200));
    }
    m.script(
        "syn_h_death",
        // The delay runs on SYN_H2: a command delayed on the dead SYN_H goes
        // with it when it is removed, 3 s after its death (ADR-0025 am. 18).
        vec![d(
            "AssignCommand",
            vec![
                obj("SYN_H2"),
                act(vec![d(
                    "DelayCommand",
                    vec![
                        E::F(4.0),
                        act(vec![d(
                            "ActionAttack",
                            vec![call("GetFirstPC", vec![]), E::I(0)],
                        )]),
                    ],
                )]),
            ],
        )],
    );
    m.hook("syn_h.utc", "ScriptDeath", "syn_h_death");
    let mut w = load(&m);
    // The content AI aims at an idle creature otherwise; SYN_H is fighting.
    perception_common::engage_tags(&mut w, &["syn_h"]);
    let (mem, h, h2) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_H"),
        by_tag(&w, "SYN_H2"),
    );
    let events = run(&mut w, 40 * SECOND);
    let died = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::Died { tick, entity, .. } if *entity == h => Some(tick.0),
            _ => None,
        })
        .expect("SYN_M killed SYN_H");
    let first_on_leader = rounds_by(&events, h2)
        .into_iter()
        .find(|(_, t)| *t == player())
        .map(|(t, _)| t)
        .expect("SYN_H2 attacked the leader");
    let last_on_h = rounds_by(&events, mem)
        .into_iter()
        .filter(|(_, t)| *t == h)
        .map(|(t, _)| t)
        .max()
        .expect("SYN_M fought SYN_H");
    assert!(
        first_on_leader <= last_on_h + 179 + cotoroid_core::combat::IN_COMBAT_TICKS,
        "SYN_M is still in combat when the leader is attacked"
    );
    assert!(died <= first_on_leader);
    let on_h2: Vec<u64> = rounds_by(&events, mem)
        .into_iter()
        .filter(|(_, t)| *t == h2)
        .map(|(t, _)| t)
        .collect();
    assert!(!on_h2.is_empty(), "SYN_M answered the new foe");
    assert!(on_h2[0] >= first_on_leader);
}

// ADR-0027 amendment 9: the player's creature runs the
// party routines. The player gets the hook names the core gives every player;
// the bodies here are the synthetic party AI above under those names.

/// `module` with the player's party routines in the content.
fn module_with_player_ai(extra: Vec<St>) -> TestModule {
    let mut m = module(extra);
    party_ai_scripts(
        &mut m,
        "k_hen_percept01",
        "k_hen_attacked01",
        "k_hen_dialogue01",
    );
    m
}

fn set_leader(world: &mut World, id: u64, actor: EntityId) {
    // The companions join in the load script of tick 1.
    if id == 1 {
        run(world, 2);
    }
    world.step(&[combat_common::cmd(
        id,
        cotoroid_protocol::CoreCommand::SetLeader { actor },
    )]);
}

#[test]
fn a_player_who_does_not_lead_answers_an_attacker() {
    let mut w = load(&module_with_player_ai(vec![hostile_attacks_at(
        3.0,
        call("GetFirstPC", vec![]),
    )]));
    let (m, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    set_leader(&mut w, 1, m);
    let events = run(&mut w, 15 * SECOND);
    assert!(targets(&events, h).contains(&player()), "attacked");
    assert!(
        targets(&events, player()).contains(&h),
        "the player's attacked hook answers"
    );
}

#[test]
fn a_player_who_does_not_lead_joins_when_the_leader_is_attacked() {
    let mut w = load(&module_with_player_ai(vec![]));
    let (m, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    set_leader(&mut w, 1, m);
    run(&mut w, 2 * SECOND);
    w.step(&[combat_common::cmd(
        2,
        cotoroid_protocol::CoreCommand::Attack {
            actor: m,
            target: h,
            queue: QueueMode::Replace,
        },
    )]);
    let events = run(&mut w, 15 * SECOND);
    assert!(targets(&events, m).contains(&h));
    assert!(
        targets(&events, player()).contains(&h),
        "the re-notice reaches the player's perception hook"
    );
}

#[test]
fn a_dead_player_who_does_not_lead_does_not_fight() {
    let mut w = load(&module_with_player_ai(vec![
        hostile_attacks_at(3.0, obj("SYN_M")),
        d(
            "DelayCommand",
            vec![
                E::F(2.0),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(0),
                        call("EffectDeath", vec![]),
                        call("GetFirstPC", vec![]),
                    ],
                )]),
            ],
        ),
    ]));
    let m = by_tag(&w, "SYN_M");
    set_leader(&mut w, 1, m);
    let mut down = 0;
    for _ in 0..10 * SECOND {
        let dead_before = w.is_dead(player());
        let events = run(&mut w, 1);
        if dead_before && w.is_dead(player()) {
            down += 1;
            assert!(targets(&events, player()).is_empty(), "no swing while down");
        }
    }
    assert!(down > 0, "the player was down for a while");
}

#[test]
fn a_player_given_the_lead_back_takes_orders_again() {
    let mut w = load(&module_with_player_ai(vec![hostile_attacks_at(
        3.0,
        call("GetFirstPC", vec![]),
    )]));
    let (m, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    set_leader(&mut w, 1, m);
    run(&mut w, 8 * SECOND);
    set_leader(&mut w, 2, player());
    assert_eq!(w.control().leader(), Some(player()));
    let (events, _) = w.step(&[combat_common::cmd(
        3,
        cotoroid_protocol::CoreCommand::Attack {
            actor: player(),
            target: h,
            queue: QueueMode::Replace,
        },
    )]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: cotoroid_protocol::CommandOutcome::Accepted { .. },
                ..
            }
        )),
        "an order to the leader is taken"
    );
    let events = run(&mut w, 2 * SECOND);
    assert_eq!(targets(&events, player()).first(), Some(&h));
}

#[test]
fn a_content_without_the_routines_leaves_the_player_as_before() {
    let mut w = load(&module(vec![hostile_attacks_at(
        3.0,
        call("GetFirstPC", vec![]),
    )]));
    let (m, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    set_leader(&mut w, 1, m);
    let events = run(&mut w, 15 * SECOND);
    assert!(targets(&events, h).contains(&player()));
    assert!(targets(&events, player()).is_empty());
}
