// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The party puppets of KotOR II (`party/puppets.rs`,
//! `script/puppet_routines.rs`, `script/follow_owner.rs`):
//! each test pins one requirement
//! (`specs/party.md` section 18). Synthetic module only; no game
//! content.

use crate::k2_common::K2Module;
use crate::party_common::*;
use crate::scripts_common::{E, St, TestModule, act, call, d, s};
use crate::transition_common::{self, MOD_B, WP_B_IN};

use cotoroid_core::script::Action;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{MAX_PUP_ID, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, Facing, Position};
use cotoroid_save::native::NativeSave;

/// The template puppets are made from (a copy of the synthetic creature).
const TMPL: &str = "pa_t";
const TMPL_TAG: &str = "PA_T";

fn base() -> TestModule {
    let mut m = module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    m.with_k2_nss();
    m
}

fn on_load(m: &mut TestModule, body: Vec<St>) -> World {
    m.k2_script("pa_load", body);
    m.on_module_load("pa_load");
    let mut w = load(m);
    run(&mut w, 2);
    w
}

fn here() -> E {
    call("GetLocation", vec![call("GetFirstPC", vec![])])
}

fn valid(e: E) -> E {
    call("GetIsObjectValid", vec![e])
}

/// Slot 0 made from the template, the companion `D` in party slot 2, the
/// slot assigned to it, the creature spawned where the player stands and
/// added.
fn owned_body() -> Vec<St> {
    vec![
        d("AddAvailablePUPByTemplate", vec![E::I(0), s(TMPL)]),
        d("AddPartyMember", vec![E::I(2), obj(D.0)]),
        d("AssignPUP", vec![E::I(0), E::I(2)]),
        d("SpawnAvailablePUP", vec![E::I(0), here()]),
        d("AddPartyPuppet", vec![E::I(0), obj(TMPL_TAG)]),
    ]
}

fn count_tag(w: &World, tag: &str) -> usize {
    w.scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .map_or(0, Vec::len)
}

fn queue_of(w: &World, e: EntityId) -> Vec<Action> {
    w.scripts()
        .and_then(|s| s.objects.get(&e))
        .map(|o| o.actions.iter().map(|q| q.action.clone()).collect())
        .unwrap_or_default()
}

fn is_follow(a: &Action) -> bool {
    matches!(a, Action::FollowOwner(_))
}

/// A world with creature `c`'s snapshot in slot 0 and `d` an available NPC
/// (slot 2) the slot is assigned to, not yet in the party.
fn world_with_snapshot_slot() -> (World, EntityId, EntityId) {
    let mut w = load(&base());
    let c = by_tag(&w, C.0);
    let dd = by_tag(&w, D.0);
    assert!(w.puppet_add_available(0, None, Some(c)));
    assert!(w.party_add_available(2, None, Some(dd)));
    assert!(w.puppet_assign(0, 2));
    (w, c, dd)
}

// ---- the routines -------------------------------------------------

#[test]
fn routines_make_assign_spawn_and_answer_to() {
    let mut m = base();
    let mut w = on_load(
        &mut m,
        vec![
            record(1, call("AddAvailablePUPByTemplate", vec![E::I(0), s(TMPL)])),
            // Already available; out of range.
            record(2, call("AddAvailablePUPByTemplate", vec![E::I(0), s(TMPL)])),
            record(3, call("AddAvailablePUPByTemplate", vec![E::I(3), s(TMPL)])),
            // No companion creature in slot 2 yet; then it is there; slot 1
            // is not available; 12 is past the last companion slot.
            record(4, call("AssignPUP", vec![E::I(0), E::I(2)])),
            record(5, call("AddPartyMember", vec![E::I(2), obj(D.0)])),
            record(6, call("AssignPUP", vec![E::I(0), E::I(2)])),
            record(7, call("AssignPUP", vec![E::I(1), E::I(2)])),
            record(8, call("AssignPUP", vec![E::I(0), E::I(12)])),
            record(9, valid(call("SpawnAvailablePUP", vec![E::I(0), here()]))),
            record(10, valid(call("SpawnAvailablePUP", vec![E::I(1), here()]))),
            // Spawned, not added: no flag; the owner is in the party.
            record(11, call("GetIsPuppet", vec![obj(TMPL_TAG)])),
            record(
                12,
                call(
                    "GetIsObjectValid",
                    vec![call("GetPUPOwner", vec![obj(TMPL_TAG)])],
                ),
            ),
            record(13, call("AddPartyPuppet", vec![E::I(0), obj(TMPL_TAG)])),
            record(14, call("GetIsPuppet", vec![obj(TMPL_TAG)])),
            // Already active; not available.
            record(15, call("AddPartyPuppet", vec![E::I(0), obj(TMPL_TAG)])),
            record(16, call("AddPartyPuppet", vec![E::I(1), obj(B.0)])),
        ],
    );
    let got: Vec<_> = (1..=16).map(|i| pa(&w, i).expect("recorded")).collect();
    assert_eq!(got, [1, 0, 0, 0, 1, 1, 0, 0, 1, 0, 0, 1, 1, 1, 0, 0]);
    // The player is no owner here, nor is any slot below 0.
    assert!(!w.puppet_assign(0, -1));
    assert!(!w.puppet_add_available(-1, Some(TMPL.to_owned()), None));
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    for r in [
        "AddAvailablePUPByTemplate",
        "AssignPUP",
        "SpawnAvailablePUP",
        "AddPartyPuppet",
        "GetIsPuppet",
        "GetPUPOwner",
    ] {
        assert!(
            stats.implemented_by_routine.get(r).copied().unwrap_or(0) >= 1,
            "{r}: {:?}",
            stats.fallback_by_routine
        );
    }
    let t = by_tag(&w, TMPL_TAG);
    assert_eq!(w.puppet_id_of(t), Some(0));
    assert!(w.is_puppet(t));
    assert_eq!(w.puppet(0).unwrap().owner(), Some(2));
    // Only one creature of the template exists: the temporary instance of
    // the by-template route leaves nothing in the world.
    assert_eq!(count_tag(&w, TMPL_TAG), 1);
    let defaults = &w.party().stats().routine_defaults;
    assert_eq!(defaults.get("AddAvailablePUPByTemplate"), Some(&2));
    assert_eq!(defaults.get("AssignPUP"), Some(&3));
    assert_eq!(defaults.get("SpawnAvailablePUP"), Some(&1));
    assert_eq!(defaults.get("AddPartyPuppet"), Some(&2));
    assert_eq!(MAX_PUP_ID, 2);
}

#[test]
fn add_party_puppet_preconditions_and_the_roster_cap() {
    let mut w = load(&base());
    let (b, c, dd) = (by_tag(&w, B.0), by_tag(&w, C.0), by_tag(&w, D.0));
    for pup in 0..=2 {
        assert!(w.puppet_add_available(pup, None, Some(b)), "slot {pup}");
    }
    // Slot out of range, creature not a creature.
    assert!(!w.puppet_add_party(3, b));
    assert!(!w.puppet_add_party(-1, b));
    assert!(!w.puppet_add_party(0, w.player().unwrap()), "the player");
    assert!(w.puppet_add_party(0, b));
    assert_eq!(w.active_puppet_count(), 1);
    // Already active; the creature is bound to another slot.
    assert!(!w.puppet_add_party(0, c));
    assert!(!w.puppet_add_party(1, b));
    assert!(w.puppet_add_party(1, c));
    // Two are active: the roster is full whatever the slot.
    assert!(!w.puppet_add_party(2, dd));
    assert_eq!(w.active_puppet_count(), 2);
    assert!(!w.puppet_add_party(2, dd));
    assert!(w.is_puppet(b) && w.is_puppet(c) && !w.is_puppet(dd));
    // A slot nobody made available takes nothing even with room.
    let mut w2 = load(&base());
    let b2 = by_tag(&w2, B.0);
    assert!(!w2.puppet_add_party(0, b2));
    assert_eq!(w2.active_puppet_count(), 0);
}

#[test]
fn by_object_keeps_a_snapshot_and_leaves_the_creature() {
    let mut w = load(&base());
    let c = by_tag(&w, C.0);
    assert!(w.puppet_add_available(1, None, Some(c)));
    let entry = w.puppet(1).unwrap();
    assert!(entry.is_available() && entry.has_snapshot());
    assert_eq!(entry.entity(), None, "not bound to the slot");
    assert!(!w.is_puppet(c));
    assert_eq!(w.puppet_id_of(c), None);
    assert!(
        !w.puppet_add_available(1, None, Some(c)),
        "already available"
    );
    assert!(!w.puppet_add_available(5, None, Some(c)), "out of range");
    // The player cannot be made a puppet.
    assert!(!w.puppet_add_available(0, None, w.player()));
    // Spawning makes a second creature from the snapshot; the first stays.
    let before = count_tag(&w, C.0);
    let at = Position::new(1_000, 1_000, 0);
    let made = w.puppet_spawn(1, at, Facing(0)).expect("spawns");
    assert_ne!(made, c);
    assert_eq!(count_tag(&w, C.0), before + 1);
    assert_eq!(w.puppet_id_of(made), Some(1));
    assert!(!w.is_puppet(made), "spawned, not added");
    // Spawning again answers the creature that stands.
    assert_eq!(w.puppet_spawn(1, at, Facing(0)), Some(made));
    // No snapshot and no template: nothing to make.
    assert_eq!(w.puppet_spawn(2, at, Facing(0)), None);
}

#[test]
fn save_refreshes_the_snapshot_and_checks_only_slot_and_creature() {
    let mut w = load(&base());
    let (b, c) = (by_tag(&w, B.0), by_tag(&w, C.0));
    assert!(!w.puppet_save(3, b));
    assert!(!w.puppet_save(0, EntityId::new(9999, 0)), "not a creature");
    // A slot nobody made available takes a snapshot but is not available.
    assert!(w.puppet_save(2, b));
    let e = w.puppet(2).unwrap();
    assert!(e.has_snapshot() && !e.is_available());
    assert!(!w.puppet_add_party(2, c), "not available");
    // Making it available afterwards is allowed and writes its own snapshot.
    assert!(w.puppet_add_available(2, None, Some(c)));
    assert!(w.puppet(2).unwrap().is_available());
    // A refresh from another creature keeps the slot's flags.
    assert!(w.puppet_save(2, b));
    assert!(w.puppet(2).unwrap().is_available());
}

#[test]
fn a_puppet_is_no_party_member() {
    let mut m = base();
    let w = on_load(&mut m, owned_body());
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.is_puppet(t));
    assert!(!w.control().in_party(t));
    // The player and the owner only.
    assert_eq!(w.control().party().len(), 2);
    assert_eq!(w.party_member_by_index(2), None);
    assert_eq!(w.party().npc_of(t), None, "no NPC slot either");
    assert_eq!(w.party().slots().count(), 1);
}

#[test]
fn spawning_announces_the_creature() {
    let mut m = base();
    m.k2_script("pa_load", owned_body());
    m.on_module_load("pa_load");
    let mut w = load(&m);
    let events = run(&mut w, 2);
    let t = by_tag(&w, TMPL_TAG);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::ObjectCreated { descriptor, creator, .. }
            if descriptor.id == t && *creator == Some(by_tag(&w, D.0))
    )));
}

// ---- the owner ---------------------------------------------------

#[test]
fn get_puppet_owner_needs_the_owner_in_the_active_party() {
    let (mut w, _c, dd) = world_with_snapshot_slot();
    let made = w
        .puppet_spawn(0, Position::new(1_000, 1_000, 0), Facing(0))
        .expect("spawns");
    assert_eq!(w.puppet_owner(made), None, "the owner is not in the party");
    // The owner joins: the creature that already stands is the one made
    // active (no second one).
    let before = count_tag(&w, C.0);
    w.party_add_member(2, dd).unwrap();
    assert_eq!(count_tag(&w, C.0), before);
    assert!(w.is_puppet(made));
    assert_eq!(w.puppet_owner(made), Some(dd));
    // A creature in no slot has no owner.
    assert_eq!(w.puppet_owner(dd), None);
    // One puppet per companion: assigning another slot lets the first go.
    assert!(w.puppet_add_available(1, None, Some(by_tag(&w, B.0))));
    assert!(w.puppet_assign(1, 2));
    assert_eq!(w.puppet(0).unwrap().owner(), None);
    assert_eq!(w.puppet_owner(made), None);
}

#[test]
fn an_owner_joining_brings_the_puppet_and_leaving_takes_it() {
    let (mut w, c, dd) = world_with_snapshot_slot();
    let before = count_tag(&w, C.0);
    w.party_add_member(2, dd).unwrap();
    let made = w.puppet(0).unwrap().entity().expect("spawned beside it");
    assert_ne!(made, c);
    assert!(w.is_puppet(made) && !w.control().in_party(made));
    assert_eq!(count_tag(&w, C.0), before + 1);
    assert!(ground(at(&w, made), at(&w, dd)) <= 4_000);
    assert_eq!(w.puppet_owner(made), Some(dd));
    // The owner leaves: snapshot kept, flag cleared, creature gone.
    w.party_remove_member(2).unwrap();
    let e = w.puppet(0).unwrap();
    assert!(!e.is_active() && e.has_snapshot() && e.entity().is_none());
    assert!(!w.is_puppet(made));
    assert_eq!(count_tag(&w, C.0), before);
    assert_eq!(w.active_puppet_count(), 0);
    // It joins again: the puppet is made again from the snapshot.
    w.party_add_member(2, dd).unwrap();
    let again = w.puppet(0).unwrap().entity().expect("back");
    assert!(w.is_puppet(again));
    assert_eq!(count_tag(&w, C.0), before + 1);
}

/// The synthetic creature with hit points, so that it can fall.
fn mortal() -> TestModule {
    let mut m = base();
    m.set(&format!("{TMPL}.utc"), "MaxHitPoints", Value::Short(20));
    m
}

/// (ADR-0027 amendment 47) A puppet that falls gets up with the party when
/// nothing is fighting.
#[test]
fn a_fallen_puppet_gets_up_after_the_fight() {
    let mut w = on_load(&mut mortal(), owned_body());
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.set_test_hit_points(t, 0));
    assert!(w.is_dead(t));
    run(&mut w, 600);
    assert!(w.is_puppet(t), "the same body");
    assert!(!w.is_dead(t));
}

/// (ADR-0027 amendment 47) Its owner leaves while it lies fallen: it comes
/// back on its feet.
#[test]
fn a_puppet_stored_while_fallen_comes_back_standing() {
    let mut w = on_load(&mut mortal(), owned_body());
    let t = by_tag(&w, TMPL_TAG);
    let owner = by_tag(&w, D.0);
    assert!(w.set_test_hit_points(t, 0));
    w.party_remove_member(2).unwrap();
    assert!(!w.contains(t) && w.puppet(0).unwrap().has_snapshot());
    w.party_add_member(2, owner).unwrap();
    let back = w.puppet(0).unwrap().entity().expect("made again");
    assert!(!w.is_dead(back));
}

#[test]
fn a_destroyed_owner_takes_its_puppet() {
    let (mut w, _c, dd) = world_with_snapshot_slot();
    w.party_add_member(2, dd).unwrap();
    let made = w.puppet(0).unwrap().entity().unwrap();
    w.destroy_entity(dd);
    assert!(!w.is_puppet(made));
    assert!(!w.puppet(0).unwrap().is_active());
    assert!(w.puppet(0).unwrap().has_snapshot());
    assert_eq!(w.puppet(0).unwrap().entity(), None);
}

#[test]
fn a_full_roster_is_not_joined_by_another_owner() {
    let (mut w, _c, dd) = world_with_snapshot_slot();
    let b = by_tag(&w, B.0);
    // Two puppets already active (made by hand), a third slot assigned.
    assert!(w.puppet_add_available(1, None, Some(b)));
    assert!(w.puppet_add_available(2, None, Some(b)));
    let p1 = w
        .puppet_spawn(1, Position::new(1_000, 1_000, 0), Facing(0))
        .unwrap();
    let p2 = w
        .puppet_spawn(2, Position::new(2_000, 1_000, 0), Facing(0))
        .unwrap();
    assert!(w.puppet_add_party(1, p1) && w.puppet_add_party(2, p2));
    w.party_add_member(2, dd).unwrap();
    assert!(!w.puppet(0).unwrap().is_active(), "no room on the roster");
    assert_eq!(w.active_puppet_count(), 2);
}

#[test]
fn an_active_puppet_follows_its_owner_through_a_module_change() {
    let a = {
        let mut a = transition_common::module_a();
        for (tag, at) in [B, C, D] {
            add_creature(&mut a, tag, at);
        }
        catalogue(&mut a);
        a
    };
    let b = transition_common::module_b();
    let mut w = transition_common::world(&a, &b);
    let (bee, dee) = (by_tag(&w, B.0), by_tag(&w, D.0));
    assert!(w.puppet_add_available(0, None, Some(bee)));
    w.party_add_member(2, dee).unwrap();
    assert!(
        w.puppet_assign(0, 2),
        "no puppet yet: assigned after the join"
    );
    let made = w.puppet_spawn(0, at(&w, dee), Facing(0)).expect("spawns");
    assert!(w.puppet_add_party(0, made));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    // The creature stayed with module A; the entry is active and has been
    // made again beside the owner that arrived.
    assert_eq!(w.party().stats().puppets_parked, 1);
    let entry = w.puppet(0).unwrap();
    assert!(entry.is_active());
    let back = entry.entity().expect("made again");
    assert_ne!(back, made);
    assert!(w.is_puppet(back));
    assert!(!w.control().in_party(back));
    let owner = w.puppet_owner(back).expect("owner in the party");
    assert!(w.control().in_party(owner) && owner != player());
    assert!(ground(at(&w, back), at(&w, owner)) <= 4_000);
    assert!(
        !entry.has_snapshot(),
        "the snapshot is used up, the next park writes it again"
    );
}

#[test]
fn a_puppet_whose_owner_is_not_in_the_party_stays_at_its_snapshot() {
    let a = {
        let mut a = transition_common::module_a();
        for (tag, at) in [B, C, D] {
            add_creature(&mut a, tag, at);
        }
        catalogue(&mut a);
        a
    };
    let b = transition_common::module_b();
    let mut w = transition_common::world(&a, &b);
    let (bee, cee, dee) = (by_tag(&w, B.0), by_tag(&w, C.0), by_tag(&w, D.0));
    assert!(w.puppet_add_available(0, None, Some(bee)));
    assert!(w.party_add_available(4, None, Some(dee)));
    assert!(w.puppet_assign(0, 4));
    let made = w.puppet_spawn(0, at(&w, cee), Facing(0)).unwrap();
    assert!(w.puppet_add_party(0, made));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let back = w.puppet(0).unwrap().entity().expect("made again");
    assert!(w.is_puppet(back));
    assert_eq!(w.puppet_owner(back), None);
}

#[test]
fn stealth_mirrors_from_the_owner_to_its_puppet() {
    let (mut w, _c, dd) = world_with_snapshot_slot();
    w.party_add_member(2, dd).unwrap();
    let made = w.puppet(0).unwrap().entity().unwrap();
    assert!(!w.is_stealthed(made));
    assert!(w.test_set_stealth(dd, true));
    assert!(w.is_stealthed(dd) && w.is_stealthed(made));
    assert!(w.test_set_stealth(dd, false));
    assert!(!w.is_stealthed(dd) && !w.is_stealthed(made));
    // A creature with no active puppet mirrors nothing.
    let bee = by_tag(&w, B.0);
    assert!(w.test_set_stealth(bee, true));
    assert!(!w.is_stealthed(made));
}

// ---- ActionFollowOwner -------------------------------------------------

/// The owned puppet follows the owner once the owner has walked away: the
/// puppet stands at the start, the call is delayed until the owner has
/// arrived somewhere else.
fn follow_after_delay(range: f32) -> World {
    let mut m = base();
    let mut body = owned_body();
    body.push(d(
        "DelayCommand",
        vec![
            E::F(8.0),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj(TMPL_TAG),
                    act(vec![d("ActionFollowOwner", vec![E::F(range)])]),
                ],
            )]),
        ],
    ));
    let mut w = on_load(&mut m, body);
    w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_500, 3_500, 0),
        },
    )]);
    w
}

#[test]
fn follow_owner_runs_to_the_owner_and_completes() {
    let mut w = follow_after_delay(2.0);
    let t = by_tag(&w, TMPL_TAG);
    let owner = by_tag(&w, D.0);
    run(&mut w, 400);
    let start = at(&w, t);
    assert!(queue_of(&w, t).is_empty(), "nothing queued before the call");
    let mut queued = false;
    for _ in 0..200 {
        run(&mut w, 1);
        if queue_of(&w, t).iter().any(is_follow) {
            queued = true;
            break;
        }
    }
    assert!(queued, "queued after the delay");
    run(&mut w, 900);
    assert_ne!(at(&w, t), start, "it set out");
    // Within the range (2 m) plus the stopping slack of a move.
    let gap = ground(at(&w, t), at(&w, owner));
    assert!(gap <= 3_000, "{gap} mm from its owner");
    assert!(
        queue_of(&w, t).is_empty(),
        "completed: {:?}",
        queue_of(&w, t)
    );
    assert!(w.party().stats().puppet_follow_plans >= 1);
}

#[test]
fn nothing_makes_a_puppet_follow_without_the_action() {
    let mut m = base();
    let mut w = on_load(&mut m, owned_body());
    let t = by_tag(&w, TMPL_TAG);
    let start = at(&w, t);
    w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(5_500, 3_500, 0),
        },
    )]);
    run(&mut w, 600);
    assert_eq!(at(&w, t), start);
    assert_eq!(w.party().stats().puppet_follow_plans, 0);
}

#[test]
fn follow_owner_within_range_completes_without_moving() {
    let mut m = base();
    let mut body = owned_body();
    body.push(d(
        "AssignCommand",
        vec![
            obj(TMPL_TAG),
            act(vec![d("ActionFollowOwner", vec![E::F(60.0)])]),
        ],
    ));
    let mut w = on_load(&mut m, body);
    let t = by_tag(&w, TMPL_TAG);
    let start = at(&w, t);
    run(&mut w, 5);
    assert!(queue_of(&w, t).is_empty());
    assert_eq!(at(&w, t), start);
    assert_eq!(w.party().stats().puppet_follow_plans, 0);
}

#[test]
fn follow_owner_completes_at_once_without_an_owner_and_is_refused_unless_active() {
    let mut m = base();
    let body = vec![
        d("AddAvailablePUPByTemplate", vec![E::I(0), s(TMPL)]),
        d("SpawnAvailablePUP", vec![E::I(0), here()]),
        // Spawned, not added: not a puppet yet, so refused and counted.
        d(
            "AssignCommand",
            vec![
                obj(TMPL_TAG),
                act(vec![d("ActionFollowOwner", vec![E::F(0.1)])]),
            ],
        ),
    ];
    let mut w = on_load(&mut m, body);
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    assert!(queue_of(&w, t).is_empty());
    assert_eq!(
        w.party().stats().routine_defaults.get("ActionFollowOwner"),
        Some(&1)
    );
    // Active but owned by nobody: the action completes at once, no move.
    let mut m2 = base();
    let mut body2 = vec![
        d("AddAvailablePUPByTemplate", vec![E::I(0), s(TMPL)]),
        d("SpawnAvailablePUP", vec![E::I(0), here()]),
        d("AddPartyPuppet", vec![E::I(0), obj(TMPL_TAG)]),
    ];
    body2.push(d(
        "AssignCommand",
        vec![
            obj(TMPL_TAG),
            act(vec![d("ActionFollowOwner", vec![E::F(0.1)])]),
        ],
    ));
    let mut w2 = on_load(&mut m2, body2);
    let t2 = by_tag(&w2, TMPL_TAG);
    let start = at(&w2, t2);
    run(&mut w2, 5);
    assert!(queue_of(&w2, t2).is_empty(), "{:?}", queue_of(&w2, t2));
    assert_eq!(at(&w2, t2), start);
    assert_eq!(w2.party().stats().puppet_follow_plans, 0);
}

/// A puppet whose owner stands where no path leads: the owner is set far off
/// the walkmesh, and the puppet is told to follow it a second later.
fn follow_unreachable_owner() -> (World, TestModule) {
    let mut m = base();
    let mut body = owned_body();
    body.push(d(
        "DelayCommand",
        vec![
            E::F(1.0),
            act(vec![d(
                "AssignCommand",
                vec![
                    obj(TMPL_TAG),
                    act(vec![d("ActionFollowOwner", vec![E::F(1.0)])]),
                ],
            )]),
        ],
    ));
    let mut w = on_load(&mut m, body);
    let owner = by_tag(&w, D.0);
    assert!(w.test_set_position(owner, Position::new(300_000, 300_000, 0)));
    (w, m)
}

#[test]
fn a_blocked_path_pauses_two_to_four_seconds_and_never_teleports() {
    let (mut w, _m) = follow_unreachable_owner();
    let t = by_tag(&w, TMPL_TAG);
    let start = at(&w, t);
    run(&mut w, 100);
    // The first attempt (a second in) found no path; the pause is 120 to 238
    // ticks, so no second attempt has failed yet.
    assert_eq!(w.party().stats().puppet_follow_unreachable, 1);
    assert!(queue_of(&w, t).iter().any(is_follow), "still following");
    run(&mut w, 400);
    let n = w.party().stats().puppet_follow_unreachable;
    assert!((2..=4).contains(&n), "{n} attempts in 500 ticks");
    assert_eq!(at(&w, t), start, "never teleported or moved");
    assert_eq!(w.party().stats().puppet_follow_plans, 0);
}

#[test]
fn the_pause_is_drawn_from_the_seeded_stream() {
    let ((mut a, _ma), (mut b, _mb)) = (follow_unreachable_owner(), follow_unreachable_owner());
    run(&mut a, 1_500);
    run(&mut b, 1_500);
    assert_eq!(
        a.party().stats().puppet_follow_unreachable,
        b.party().stats().puppet_follow_unreachable
    );
    // 1500 ticks hold 6 to 12 attempts (a pause is 120..=238 ticks).
    let n = a.party().stats().puppet_follow_unreachable;
    assert!((6..=14).contains(&n), "{n}");
    let (ta, tb) = (by_tag(&a, TMPL_TAG), by_tag(&b, TMPL_TAG));
    assert_eq!(at(&a, ta), at(&b, tb));
    assert_eq!(
        serde_json::to_string(a.party()).unwrap(),
        serde_json::to_string(b.party()).unwrap()
    );
}

// ---- saving ------------------------------------------------------------

fn round_trip(w: &World, m: &TestModule) -> World {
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

#[test]
fn the_table_is_left_out_of_a_party_while_empty() {
    let w = load(&base());
    let json = serde_json::to_value(w.party()).unwrap();
    assert!(json.get("puppets").is_none(), "{json}");
    assert!(json.get("swoop_equipped").is_none(), "{json}");
}

#[test]
fn puppets_survive_a_save_and_restore() {
    let mut m = base();
    let mut body = owned_body();
    body.push(d("SavePUPByObject", vec![E::I(1), obj(B.0)]));
    let mut w = on_load(&mut m, body);
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.puppet(1).unwrap().has_snapshot());
    assert!(!w.puppet(1).unwrap().is_available());
    let restored = round_trip(&w, &m);
    let p0 = restored.puppet(0).expect("entry 0");
    assert_eq!(p0.owner(), Some(2));
    assert_eq!(p0.entity(), Some(t));
    assert!(p0.is_available() && p0.is_active());
    assert_eq!(p0.template(), Some(TMPL));
    let p1 = restored.puppet(1).expect("entry 1");
    assert!(p1.has_snapshot() && !p1.is_available() && !p1.is_active());
    assert!(restored.is_puppet(t));
    assert_eq!(restored.puppet_owner(t), Some(by_tag(&restored, D.0)));
}

#[test]
fn a_waiting_follow_is_saved_with_the_queue() {
    let (mut w, m) = follow_unreachable_owner();
    run(&mut w, 100);
    let t = by_tag(&w, TMPL_TAG);
    assert!(queue_of(&w, t).iter().any(is_follow));
    let restored = round_trip(&w, &m);
    assert!(queue_of(&restored, t).iter().any(is_follow));
}

#[test]
fn a_destroyed_puppet_body_is_forgotten_and_leaves_the_roster() {
    let mut m = base();
    let mut w = on_load(&mut m, owned_body());
    let t = by_tag(&w, TMPL_TAG);
    assert_eq!(w.active_puppet_count(), 1);
    w.destroy_entity(t);
    assert!(!w.is_puppet(t));
    assert_eq!(w.puppet(0).unwrap().entity(), None);
    assert_eq!(w.active_puppet_count(), 0);
    assert!(w.puppet(0).unwrap().is_available());
}
