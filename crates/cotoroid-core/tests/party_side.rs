// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0027 amendment 2: a creature that joins the party joins the
//! **player's faction**, so the content's combat AI (a perception hook that
//! asks `GetNearestCreature` for the nearest enemy it sees and attacks it)
//! offers it the creatures the player is hostile to, and only those.
//! Synthetic content only: the template of the member is neutral
//! (faction 3 of the synthetic `repute.2da`, 50 towards everybody), as the
//! companions' templates of the real game are.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::script::ScriptMode;
use cotoroid_core::{Hostility, World, hostility};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, EntityId};

use combat_common::{add_rules_tables, combat_model};
use perception_common::{add_creature, by_tag, notice_runs, obj, set_creature, trace};
use scripts_common::{E, St, TestModule, act, call, d};

const REPUTATION: i32 = 3;
const ENEMY: i32 = 1;
const PERCEPTION: i32 = 7;
const SEEN: i32 = 7;
const PERIOD: u64 = cotoroid_core::PERCEPTION_PERIOD_TICKS;

fn player() -> EntityId {
    EntityId::new(0, 0)
}

/// The content-like perception hook of a party member: on a sighting, ask
/// for the nearest enemy seen and attack it (the shape of `k_ai_master`'s
/// party branch; no name of the game appears).
fn party_ai(m: &mut TestModule, template: &str) {
    let nearest = call(
        "GetNearestCreature",
        vec![
            E::I(REPUTATION),
            E::I(ENEMY),
            E::SelfObj,
            E::I(1),
            E::I(PERCEPTION),
            E::I(SEEN),
            E::I(-1),
            E::I(-1),
        ],
    );
    m.script(
        "syn_party_ai",
        vec![
            St::Local(nearest),
            St::If(
                call("GetLastPerceptionSeen", vec![]),
                vec![St::If(
                    call("GetIsObjectValid", vec![E::Var(0)]),
                    vec![d("ActionAttack", vec![E::Var(0), E::I(0)])],
                    vec![],
                )],
                vec![],
            ),
        ],
    );
    m.hook(template, "ScriptOnNotice", "syn_party_ai");
}

/// The synthetic module with combat tables, the member `SYN_M` (template
/// faction 3: neutral to the player and to faction 1) with the AI hook, a
/// hostile `SYN_H` (faction 1), and a neutral `SYN_N` (faction 3); all are
/// in view of one another in room 0, west of the wall. `join_at`: the
/// seconds into the run at which a module-load script joins `SYN_M` as NPC 2
/// (`None`: never).
fn module(join_at: Option<f32>) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 3, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    add_creature(&mut m, "syn_n", "SYN_N", (2.5, 3.5, 0.0), 3, Some(3));
    for t in ["syn_m", "syn_h", "syn_n"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(60));
        }
    }
    party_ai(&mut m, "syn_m.utc");
    let add = d("AddPartyMember", vec![E::I(2), obj("SYN_M")]);
    let body = match join_at {
        Some(sec) if sec > 0.0 => vec![d("DelayCommand", vec![E::F(sec), act(vec![add])])],
        Some(_) => vec![add],
        None => vec![],
    };
    m.script("syn_join", body);
    m.on_module_load("syn_join");
    m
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

/// The targets `attacker` swung at, in event order.
fn attacks_by(events: &[CoreEvent], attacker: EntityId) -> Vec<EntityId> {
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

#[test]
fn a_member_attacks_the_hostile_and_leaves_the_neutrals_alone() {
    let mut w = load(&module(Some(0.0)));
    perception_common::engage_hostiles(&mut w);
    let (m, h, n) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_H"),
        by_tag(&w, "SYN_N"),
    );
    let events = run(&mut w, 8 * PERIOD);
    let targets = attacks_by(&events, m);
    assert!(!targets.is_empty(), "the member fought");
    assert!(
        targets.iter().all(|t| *t == h),
        "only the hostile: {targets:?}"
    );
    assert!(!targets.contains(&n) && !targets.contains(&player()));
    assert!(
        attacks_by(&events, n).is_empty(),
        "the neutral stays out of it"
    );
}

/// The content's condition for a member's perception hook: a seen enemy is attacked only
/// while the **leader** has an attack target.
fn leader_led_ai(m: &mut TestModule) {
    let perceived = || call("GetLastPerceived", vec![]);
    let leader_target = call(
        "GetAttackTarget",
        vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
    );
    m.script(
        "syn_party_ai",
        vec![St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                vec![St::If(
                    call("GetIsObjectValid", vec![leader_target]),
                    vec![d("ActionAttack", vec![perceived(), E::I(0)])],
                    vec![],
                )],
                vec![],
            )],
            vec![],
        )],
    );
}

#[test]
fn a_member_attacks_what_the_leader_is_fighting() {
    // The leader attacks the hostile by command, a little after the member
    // joined; both swing at it. The member's hook has the content's
    // condition (the leader's attack target), so it stands by until the
    // leader attacks and is then told again (ADR-0027 amendment 6): it saw
    // the hostile long before.
    let mut m = module(Some(0.0));
    leader_led_ai(&mut m);
    let mut w = load(&m);
    let (mem, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    let mut events = run(&mut w, 2 * PERIOD + 10);
    assert!(attacks_by(&events, mem).is_empty(), "not before the leader");
    let (more, _) = w.step(&[combat_common::cmd(
        1,
        combat_common::attack(h, cotoroid_protocol::QueueMode::Replace),
    )]);
    events.extend(more);
    events.extend(run(&mut w, 8 * PERIOD));
    assert!(attacks_by(&events, player()).contains(&h), "the leader hit");
    let targets = attacks_by(&events, mem);
    assert!(!targets.is_empty(), "the member joined in");
    assert!(targets.iter().all(|t| *t == h), "{targets:?}");
}

#[test]
fn without_joining_the_neutral_template_never_engages() {
    // The fault this part fixes: a creature that keeps the neutral template
    // faction is offered no enemy.
    let mut w = load(&module(None));
    let (mem, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    let events = run(&mut w, 8 * PERIOD);
    assert!(attacks_by(&events, mem).is_empty());
    assert_eq!(hostility(&w, mem, h), Hostility::Neutral);
}

#[test]
fn joining_puts_the_member_in_the_player_faction() {
    let mut w = load(&module(None));
    let (mem, h, n) = (
        by_tag(&w, "SYN_M"),
        by_tag(&w, "SYN_H"),
        by_tag(&w, "SYN_N"),
    );
    let player_faction = w.sheet(player()).expect("sheet").faction;
    assert_eq!(w.sheet(mem).expect("sheet").faction, 3, "the template");
    assert_eq!(hostility(&w, h, mem), Hostility::Neutral);
    w.party_add_member(2, mem).expect("joins");
    assert_eq!(w.sheet(mem).expect("sheet").faction, player_faction);
    assert_eq!(hostility(&w, mem, h), Hostility::Hostile);
    assert_eq!(hostility(&w, h, mem), Hostility::Hostile, "and back");
    assert_eq!(hostility(&w, mem, n), Hostility::Neutral);
    assert_eq!(hostility(&w, mem, player()), Hostility::Friendly);
    // The other creatures keep theirs, and the player is not touched.
    assert_eq!(w.sheet(h).expect("sheet").faction, 1);
    assert_eq!(w.sheet(n).expect("sheet").faction, 3);
    assert_eq!(w.sheet(player()).expect("sheet").faction, player_faction);
}

/// (ADR-0027 amendment 51) A script
/// makes a member hostile and orders it at the player: the faction changes,
/// but inside the party nobody is an enemy and no attack starts.
#[test]
fn a_member_a_script_makes_hostile_stays_a_friend_of_the_party() {
    let mut m = module(None);
    m.script(
        "syn_join",
        vec![
            d("AddPartyMember", vec![E::I(2), obj("SYN_M")]),
            d("ChangeToStandardFaction", vec![obj("SYN_M"), E::I(1)]),
            d(
                "AssignCommand",
                vec![
                    obj("SYN_M"),
                    act(vec![d(
                        "ActionAttack",
                        vec![call("GetFirstPC", vec![]), E::I(0)],
                    )]),
                ],
            ),
        ],
    );
    let mut w = load(&m);
    let (mem, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    let events = run(&mut w, 8 * PERIOD);
    assert_eq!(w.sheet(mem).expect("sheet").faction, 1, "the script's");
    assert_eq!(hostility(&w, mem, player()), Hostility::Friendly);
    assert_eq!(hostility(&w, player(), mem), Hostility::Friendly);
    assert_eq!(hostility(&w, mem, h), Hostility::Hostile, "still our foe");
    assert_eq!(hostility(&w, h, mem), Hostility::Hostile);
    assert!(!attacks_by(&events, mem).contains(&player()));
    // Out of the party the faction counts.
    w.party_remove_member(2).expect("leaves");
    assert_eq!(hostility(&w, mem, player()), Hostility::Hostile);
}

#[test]
fn leaving_the_party_keeps_the_faction() {
    let mut w = load(&module(None));
    let mem = by_tag(&w, "SYN_M");
    let player_faction = w.sheet(player()).expect("sheet").faction;
    w.party_add_member(2, mem).expect("joins");
    assert_eq!(w.party_remove_member(2), Ok(mem));
    assert!(!w.control().in_party(mem));
    assert_eq!(
        w.sheet(mem).expect("sheet").faction,
        player_faction,
        "the saves show members that left still in the player's faction"
    );
}

#[test]
fn an_available_npc_that_never_joined_keeps_its_template_faction() {
    let mut w = load(&module(None));
    let mem = by_tag(&w, "SYN_M");
    assert!(w.party_add_available(2, None, Some(mem)));
    assert_eq!(w.sheet(mem).expect("sheet").faction, 3);
}

#[test]
fn a_refused_join_changes_no_faction() {
    let mut w = load(&module(None));
    let mem = by_tag(&w, "SYN_M");
    assert!(w.party_add_member(99, mem).is_err());
    assert_eq!(w.sheet(mem).expect("sheet").faction, 3);
    assert!(w.party_add_member(1, player()).is_err());
}

#[test]
fn a_member_that_already_sees_the_hostile_is_told_again_when_it_joins() {
    // It saw the hostile at the first pass (tick 12) as a neutral; it joins at
    // tick 120 (2 s). The perception sets do not change, so without the
    // re-announcement it would stand there. The announcement comes
    // `RENOTICE_DELAY_TICKS` (2 s = 120 ticks) after the join, not a pass
    // period: the waits below are in seconds (60 ticks).
    const SECOND: u64 = 60;
    let mut w = load(&module(Some(2.0)));
    perception_common::engage_hostiles(&mut w);
    let (mem, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    let events = run(&mut w, 8 * SECOND);
    let seen_h: Vec<u64> = trace(&w)
        .into_iter()
        .filter(|(_, o, x, k)| *o == mem && *x == h && *k == "seen")
        .map(|(t, ..)| t)
        .collect();
    assert!(
        seen_h.iter().any(|t| *t <= PERIOD),
        "first sight at the first pass: {seen_h:?}"
    );
    assert!(
        seen_h
            .iter()
            .any(|t| *t >= 4 * SECOND && *t <= 4 * SECOND + 2),
        "told again two seconds after the join: {seen_h:?}"
    );
    let runs_after_join = notice_runs(&events)
        .into_iter()
        .filter(|(t, c)| *c == mem && *t >= 2 * SECOND)
        .count();
    assert!(runs_after_join >= 1, "its hook ran at the join");
    let targets = attacks_by(&events, mem);
    assert!(!targets.is_empty() && targets.iter().all(|t| *t == h));
}

// (ADR-0022 amendment 7) `GetAttackTarget` for a companion that
// is hit before it has attacked anyone.

/// `OnAttacked` of `template`: local 40 = the hook ran, local 41 =
/// `GetAttackTarget(OBJECT_SELF)` is a valid object.
fn attacked_probe(m: &mut TestModule, template: &str, script: &'static str) {
    let me = E::SelfObj;
    m.script(
        script,
        vec![
            d("SetLocalBoolean", vec![me.clone(), E::I(40), E::I(1)]),
            d(
                "SetLocalBoolean",
                vec![
                    me.clone(),
                    E::I(41),
                    call("GetIsObjectValid", vec![call("GetAttackTarget", vec![me])]),
                ],
            ),
        ],
    );
    m.hook(template, "ScriptAttacked", script);
}

#[test]
fn a_companion_that_is_hit_while_idle_has_no_attack_target_adr22_a7() {
    // SYN_M is a companion (not the leader) with no perception AI of its
    // own; the hostile SYN_H is ordered at it one second in. The companion's
    // `OnAttacked` runs while it is in combat but has attacked nobody: its
    // attack target is invalid (the content's party AI then answers the
    // attack); the hostile that hit it is still its last attacker.
    let mut m = module(None);
    // No perception AI: the companion must not start a fight by itself.
    m.script("syn_party_ai", vec![]);
    attacked_probe(&mut m, "syn_m.utc", "syn_att_m");
    let join = d("AddPartyMember", vec![E::I(2), obj("SYN_M")]);
    let hit = d(
        "AssignCommand",
        vec![
            obj("SYN_H"),
            act(vec![d("ActionAttack", vec![obj("SYN_M"), E::I(0)])]),
        ],
    );
    m.script(
        "syn_both",
        vec![join, d("DelayCommand", vec![E::F(1.0), act(vec![hit])])],
    );
    m.on_module_load("syn_both");
    let mut w = load(&m);
    let (mem, h) = (by_tag(&w, "SYN_M"), by_tag(&w, "SYN_H"));
    run(&mut w, 12 * PERIOD);
    assert!(
        perception_common::local_flag(&w, mem, 40),
        "the companion was hit and its hook ran"
    );
    assert!(
        !perception_common::local_flag(&w, mem, 41),
        "hit but idle: no attack target of its own"
    );
    assert_eq!(
        w.combatant(mem).and_then(|c| c.last_attacker),
        Some(h),
        "it knows who hit it"
    );
}

#[test]
fn a_creature_that_is_not_a_companion_still_answers_with_its_attacker_adr22_a7() {
    // The same hit on the hostile SYN_H, by the player: the answer stays
    // the last attacker for every creature that is not a companion.
    let mut m = module(None);
    attacked_probe(&mut m, "syn_h.utc", "syn_att_h");
    let mut w = load(&m);
    let h = by_tag(&w, "SYN_H");
    let mut events = run(&mut w, 2 * PERIOD);
    let (more, _) = w.step(&[combat_common::cmd(
        1,
        combat_common::attack(h, cotoroid_protocol::QueueMode::Replace),
    )]);
    events.extend(more);
    run(&mut w, 4 * PERIOD);
    assert!(perception_common::local_flag(&w, h, 40), "the hook ran");
    assert!(
        perception_common::local_flag(&w, h, 41),
        "a non-companion in combat answers with its last attacker"
    );
}

#[test]
fn a_creature_on_the_players_side_outside_the_party_is_hit_like_a_companion_adr22_a25() {
    // SYN_N is neutral to the player and never joins the party (the staged
    // fight of a would-be companion). The hostile SYN_H is ordered at it; its
    // `OnAttacked` runs while it is in combat but has attacked nobody: its
    // attack target is invalid, so the content's companion AI answers the
    // attack. A creature the player is hostile to (SYN_H, above) still
    // answers with its attacker.
    let mut m = module(None);
    attacked_probe(&mut m, "syn_n.utc", "syn_att_n");
    let hit = d(
        "AssignCommand",
        vec![
            obj("SYN_H"),
            act(vec![d("ActionAttack", vec![obj("SYN_N"), E::I(0)])]),
        ],
    );
    m.script(
        "syn_hit",
        vec![d("DelayCommand", vec![E::F(1.0), act(vec![hit])])],
    );
    m.on_module_load("syn_hit");
    let mut w = load(&m);
    let (n, h) = (by_tag(&w, "SYN_N"), by_tag(&w, "SYN_H"));
    run(&mut w, 12 * PERIOD);
    assert!(
        perception_common::local_flag(&w, n, 40),
        "it was hit and its hook ran"
    );
    assert!(
        !perception_common::local_flag(&w, n, 41),
        "hit but idle: no attack target of its own, though it is not in the party"
    );
    assert_eq!(w.combatant(n).and_then(|c| c.last_attacker), Some(h));
}
