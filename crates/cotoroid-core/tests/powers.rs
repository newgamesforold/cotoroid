// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Force powers (ADR-0028, `specs/powers.md`) on the synthetic combat
//! module: a synthetic `spells.2da` with the cost, range, time, animation
//! and impact-script columns, a synthetic impact script assembled through
//! `Ncs::assemble` that records what the spell routines answer and applies
//! effects, the cast at an object and at a location, the cost, a refusal
//! without points, the committed cast, the talent
//! path, the `OnSpellCastAt` hook, and determinism. Tests that pin a
//! provisional choice say so.

use crate::combat_common;
use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::powers::{CastAction, CastFlags, CastTarget, PowerSnapshot};
use cotoroid_core::script::{Action, ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    LoadOptions, Locomotion, PlayerForce, PlayerSpec, ROUND_TICKS, World, load_module_with_player,
};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{
    ActionId, CancelCause, CastFailure, CoreEvent, EffectEnd, EntityId, Facing, Gait,
    PresentationChange, ScriptHook, ScriptSource, Tick,
};

use combat_common::{cmd, creature, idle, player};
use cotoroid_core::items::slots;
use cotoroid_formats::gff::Value as GffValue;
use interact_common::move_object;
use items_common::{baseitems_table, flagged_entry, set_itemtypes, tag_of, uti};
use scripts_common::{E, St, TestModule, act, call, d, tag};

// ---- the synthetic powers ---------------------------------------------------------

/// Spell 0: hostile, 5 points, medium range, conjures 170 ms and casts
/// 1,330 ms (90 ticks).
const ZAP: i32 = 0;
/// Spell 1: friendly, 3 points, personal, 500 + 500 ms (60 ticks), `up`.
const MEND: i32 = 1;
/// Spell 2: hostile, 2 points, touch, 560 + 1,940 ms and a 500 ms catch
/// (150 ticks to the effect, 180 in all), `throw`.
const THROW: i32 = 2;
/// Spell 3: 1 point, short range, 3,000 + 1,000 ms (240 ticks: longer than a
/// round).
const SLOW: i32 = 3;
/// Spell 4: free, personal, no impact script.
const SILENT: i32 = 4;
/// Spell 5: a thrown grenade, free, short range, 170 + 1,330
/// ms (90 ticks), `throw` without a `catchanim`.
const GRENADE: i32 = 5;
/// An attack-power category (a hex mask, like the profile's).
const POWER_CATEGORY: i32 = 0x1101;

/// The synthetic `spells.2da` (the columns the cast reads, as both local
/// profiles name them).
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
            "catchanim",
            "castanim",
            "conjanim",
            "hostilesetting",
            "inate",
        ],
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_imp", "170", "1330",
                "0", "****", "up", "hand", "1", "3",
            ],
            &[
                "Mend", "51", "3", "****", "1", "ip1", "0x1808", "6", "P", "syn_imp", "500", "500",
                "0", "****", "up", "up", "0", "1",
            ],
            &[
                "Throw", "52", "2", "****", "1", "ip2", "0x1101", "2", "T", "syn_imp", "560",
                "1940", "500", "CATCH", "throw", "throw", "1", "2",
            ],
            &[
                "Slow", "53", "1", "****", "1", "ip3", "****", "1", "S", "syn_imp", "3000", "1000",
                "0", "****", "****", "****", "0", "1",
            ],
            &[
                "Silent", "54", "0", "****", "1", "ip4", "****", "1", "P", "****", "0", "0", "0",
                "****", "****", "****", "0", "****",
            ],
            &[
                "Grenade", "55", "0", "****", "1", "ip5", "****", "1", "S", "syn_imp", "170",
                "1330", "0", "****", "throw", "throw", "1", "1",
            ],
            &[
                "Persuade", "56", "0", "****", "1", "ip6", "****", "1", "****", "syn_imp", "500",
                "500", "0", "****", "up", "up", "0", "1",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

fn module_obj() -> E {
    call("GetModule", vec![])
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn syn_creature() -> E {
    tag("SYN_CREATURE")
}

/// `SetLocalNumber(GetModule(), slot, e)`.
fn put(slot: i32, e: E) -> St {
    d("SetLocalNumber", vec![module_obj(), E::I(slot), e])
}

/// The impact script `syn_imp`: records in the module's local numbers
/// what the spell routines answer (0 `GetSpellId`, 1 a valid target object,
/// 2 the caster's Force points, 3 the caster is the player, 4
/// `GetSpellSaveDC`, 5 a Will save against it, 6
/// `GetWasForcePowerSuccessful`), then damages the target by 3, lowers its
/// attack by 1 for 6 s and signals `EventSpellCastAt` to it.
fn impact_script() -> Vec<St> {
    let target = || call("GetSpellTargetObject", vec![]);
    vec![
        put(0, call("GetSpellId", vec![])),
        put(1, call("GetIsObjectValid", vec![target()])),
        put(2, call("GetCurrentForcePoints", vec![E::SelfObj])),
        put(3, call("GetIsPC", vec![E::SelfObj])),
        put(4, call("GetSpellSaveDC", vec![])),
        put(
            5,
            call(
                "WillSave",
                vec![
                    target(),
                    call("GetSpellSaveDC", vec![]),
                    E::I(0),
                    E::SelfObj,
                ],
            ),
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(3)]),
                target(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(1),
                call("EffectAttackDecrease", vec![E::I(1), E::I(0)]),
                target(),
                E::F(6.0),
            ],
        ),
        d(
            "SignalEvent",
            vec![
                target(),
                call(
                    "EventSpellCastAt",
                    vec![E::SelfObj, call("GetSpellId", vec![]), E::I(1)],
                ),
            ],
        ),
        put(6, call("GetWasForcePowerSuccessful", vec![E::SelfObj])),
        // On the target: 5 ResistForce, 6 GetIsLinkImmune, and 4,
        // from a DelayCommand continuation, GetSpellId (the
        // creature's current spell, which is the power its hook received).
        d(
            "SetLocalNumber",
            vec![
                target(),
                E::I(5),
                call("ResistForce", vec![E::SelfObj, target()]),
            ],
        ),
        d(
            "SetLocalNumber",
            vec![
                target(),
                E::I(6),
                call(
                    "GetIsLinkImmune",
                    vec![target(), call("EffectDamage", vec![E::I(1)])],
                ),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(0.1),
                act(vec![d(
                    "SetLocalNumber",
                    vec![target(), E::I(4), call("GetSpellId", vec![])],
                )]),
            ],
        ),
    ]
}

/// The creature's `OnSpellCastAt` hook `syn_at`: records in the creature's
/// local numbers 0 `GetLastSpell`, 1 the caster is the player, 2
/// `GetLastSpellHarmful`, 3 `GetSpellId` (the event's power).
fn cast_at_script() -> Vec<St> {
    let mine = |slot: i32, e: E| d("SetLocalNumber", vec![E::SelfObj, E::I(slot), e]);
    vec![
        mine(0, call("GetLastSpell", vec![])),
        mine(1, call("GetIsPC", vec![call("GetLastSpellCaster", vec![])])),
        mine(2, call("GetLastSpellHarmful", vec![])),
        mine(3, call("GetSpellId", vec![])),
    ]
}

/// The combat module (a hostile creature 1.5 m east of the player) with the
/// synthetic powers, the impact script and the creature's `OnSpellCastAt`
/// hook.
fn module() -> TestModule {
    let mut m = combat_common::module();
    m.file("spells.2da", spells_2da());
    // A synthetic lightsaber (base item row 8) for the player to hold: the
    // saber-throw row needs one.
    let mut items = baseitems_table();
    for label in ["syn_a", "syn_b", "syn_saber"] {
        let cells = [label, "0x10", "1", "0", "1", "8", "2", "2", "1"];
        items.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
    }
    set_itemtypes(&mut items, &[(8, 41)]);
    m.file("baseitems.2da", items.to_binary().expect("2da"));
    // The hostile creature carries it so the template is catalogued; the
    // player takes it at load (`load_with`).
    m.set(
        "syn_c.utc",
        "ItemList",
        GffValue::List(vec![flagged_entry("syn_saber")]),
    );
    m.file(
        "syn_saber.uti",
        uti(
            "syn_saber",
            vec![("BaseItem", GffValue::Int(8)), ("Tag", tag_of("syn_saber"))],
        ),
    );
    m.script("syn_imp", impact_script());
    m.script("syn_at", cast_at_script());
    m.hook("syn_c.utc", "ScriptSpellAt", "syn_at");
    m
}

/// The player of these tests: class `Beta` (a `spellcaster` class) at level
/// 2, every synthetic power and `points` Force points.
fn spec(points: i32) -> PlayerSpec {
    PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
    .with_force(vec![ZAP, MEND, THROW, SLOW, SILENT], points)
}

fn load_with(m: &TestModule, spec: &PlayerSpec, seed: u64) -> World {
    let mut world = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        seed,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        spec,
    )
    .expect("loads")
    .world;
    let held = *world.inventory_of(creature()).first().expect("saber");
    let saber = world.transfer_item(held, player()).expect("saber");
    world
        .equip_item(player(), saber, slots::RIGHT_WEAPON)
        .expect("equipped");
    world
}

/// A module-load script.
fn on_load(m: &mut TestModule, body: Vec<St>) {
    m.script("syn_pw_load", body);
    m.on_module_load("syn_pw_load");
}

/// `AssignCommand(oWho, ActionCastSpellAtObject(spell, target, 0, cheat, 0,
/// 0, instant))`.
fn cast_at(who: E, spell: i32, target: E, cheat: bool, instant: bool) -> St {
    d(
        "AssignCommand",
        vec![
            who,
            act(vec![d(
                "ActionCastSpellAtObject",
                vec![
                    E::I(spell),
                    target,
                    E::I(0),
                    E::I(i32::from(cheat)),
                    E::I(0),
                    E::I(0),
                    E::I(i32::from(instant)),
                ],
            )]),
        ],
    )
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = idle(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// A module local number.
fn slot(world: &World, i: u8) -> Option<i8> {
    world
        .scripts()?
        .module
        .locals
        .numbers
        .get(&i)
        .copied()
        .or(Some(0))
}

/// A local number of the creature.
fn creature_slot(world: &World, i: u8) -> i8 {
    world
        .scripts()
        .and_then(|s| s.objects.get(&creature()))
        .and_then(|o| o.locals.numbers.get(&i).copied())
        .unwrap_or(0)
}

/// Whether a cast is at the front of `id`'s queue.
fn casting(world: &World, id: EntityId) -> bool {
    world
        .scripts()
        .and_then(|s| s.objects.get(&id))
        .and_then(|o| o.actions.front())
        .is_some_and(|q| matches!(q.action, Action::Cast(_)))
}

fn fp(world: &World, id: EntityId) -> i32 {
    world.sheet(id).map_or(-1, |s| s.force_points)
}

/// `(tick, action, caster, spell, target, cost, impact, end)` of every
/// `CastStarted`.
type Started = (
    u64,
    ActionId,
    EntityId,
    i32,
    Option<EntityId>,
    i32,
    u64,
    u64,
);

fn started(events: &[CoreEvent]) -> Vec<Started> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                tick,
                action,
                caster,
                spell,
                target,
                cost,
                impact_tick,
                end_tick,
                ..
            } => Some((
                tick.0,
                *action,
                *caster,
                *spell,
                *target,
                *cost,
                impact_tick.0,
                end_tick.0,
            )),
            _ => None,
        })
        .collect()
}

/// `(tick, spell, spent, points left, impact ran)` of every `CastCompleted`.
fn completed(events: &[CoreEvent]) -> Vec<(u64, i32, i32, i32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastCompleted {
                tick,
                spell,
                spent,
                force_points,
                impact_ran,
                ..
            } => Some((tick.0, *spell, *spent, *force_points, *impact_ran)),
            _ => None,
        })
        .collect()
}

/// `(tick, spell, reason)` of every `CastFailed`.
fn failed(events: &[CoreEvent]) -> Vec<(u64, i32, CastFailure)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastFailed {
                tick,
                spell,
                reason,
                ..
            } => Some((tick.0, *spell, *reason)),
            _ => None,
        })
        .collect()
}

/// Ticks at which an impact script ran, with its power.
fn impacts(events: &[CoreEvent]) -> Vec<(u64, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                source: ScriptSource::Spell(spell),
                ..
            } => Some((tick.0, *spell)),
            _ => None,
        })
        .collect()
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

fn steer(heading: u16, gait: Gait) -> cotoroid_protocol::CoreCommand {
    cotoroid_protocol::CoreCommand::Steer {
        actor: player(),
        heading: Facing(heading),
        gait,
    }
}

/// Steps until the first `CastStarted`; its events and the cast.
fn until_started(world: &mut World, limit: u64) -> (Vec<CoreEvent>, Started) {
    let mut events = Vec::new();
    for _ in 0..limit {
        let (e, _) = world.step(&[]);
        events.extend(e);
        if let Some(s) = started(&events).first() {
            let s = *s;
            return (events, s);
        }
    }
    panic!("no cast started: {:?}", failed(&events));
}

// ---- a cast at an object ------------------------------------------------------------

#[test]
fn a_cast_at_an_object_is_paid_at_conjuration_and_takes_effect_the_tick_after() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    assert_eq!(fp(&world, player()), 12, "the spec's points");
    assert_eq!(world.known_powers(player()), vec![0, 1, 2, 3, 4]);
    let (mut events, s) = until_started(&mut world, 5);
    let (t0, action, caster, spell, target, cost, impact, end) = s;
    assert_eq!(
        (caster, spell, target, cost),
        (player(), ZAP, Some(creature()), 5)
    );
    // 170 ms of conjuration (10 ticks), 1,330 ms of cast (80): paid as the
    // conjuration completes, the effect on the next tick, the action
    // over after 1,500 ms.
    assert_eq!((impact, end), (t0 + 11, t0 + 89));
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { entity, animation, .. }
            if *entity == player() && animation == "castout1")));
    // Committed from its start, but nothing is paid until conjuration
    // completes.
    assert_eq!(fp(&world, player()), 12);
    events.extend(run(&mut world, 9));
    assert_eq!(fp(&world, player()), 12, "not yet paid at t0 + 9");
    events.extend(run(&mut world, 1));
    assert_eq!(fp(&world, player()), 7, "paid at t0 + 10");
    assert!(completed(&events).is_empty());
    events.extend(run(&mut world, 1));
    assert_eq!(completed(&events), vec![(t0 + 11, ZAP, 5, 7, true)]);
    assert_eq!(impacts(&events), vec![(t0 + 11, ZAP)]);
    assert_eq!(fp(&world, player()), 7);
    // What the impact script saw: its power and target, the points already
    // spent, the caster as OBJECT_SELF, the save DC 5 + 2 levels + a Wisdom
    // modifier of 2 + a Charisma modifier of 0, and a
    // successful power.
    for (i, v) in [(0, 0), (1, 1), (2, 7), (3, 1), (4, 9), (6, 1)] {
        assert_eq!(slot(&world, i), Some(v), "slot {i}");
    }
    // Its effects carry the spell id (ADR-0026 decision 1); the saving
    // throw is the content's.
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::EffectApplied { target, spell: 0, creator: Some(c), .. }
            if *target == creature() && *c == player())));
    assert!(events.iter().any(
        |e| matches!(e, CoreEvent::SavingThrowRolled { creature: c, dc: 9, .. } if *c == creature())
    ));
    assert!(
        world
            .effects_of(creature())
            .iter()
            .all(|e| e.spell_id == ZAP)
    );
    // The target's OnSpellCastAt hook ran nested in the impact script.
    assert_eq!(hook_ran(&events, ScriptHook::SpellCastAt), vec![t0 + 11]);
    assert_eq!(
        (0..4).map(|i| creature_slot(&world, i)).collect::<Vec<_>>(),
        vec![0, 1, 1, 0]
    );
    // Never resisted (no Force resistance, so no roll), never immune.
    assert_eq!((creature_slot(&world, 5), creature_slot(&world, 6)), (0, 0));
    assert_eq!(
        (
            world.power_stats().resist_checks,
            world.power_stats().immunity_checks
        ),
        (1, 1)
    );
    // A continuation the impact script delays runs outside it: GetSpellId
    // keeps answering the current spell.
    events.extend(run(&mut world, 6));
    assert_eq!(i32::from(creature_slot(&world, 4)), ZAP);
    // The cast holds the queue while its animation runs on, to t0 + 89,
    // then ends.
    events.extend(run(&mut world, 88 - 17));
    assert!(casting(&world, player()), "still casting at t0 + 88");
    events.extend(run(&mut world, 1));
    assert!(failed(&events).is_empty());
    assert!(!casting(&world, player()));
    let record = world.caster_record(player()).expect("record");
    assert_eq!(
        (record.last_power, record.last_target, record.successful),
        (Some(ZAP), Some(creature()), Some(true))
    );
    let _ = action;
}

#[test]
fn a_cast_at_a_location_aims_at_the_place() {
    let mut m = module();
    on_load(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![
                pc(),
                act(vec![d(
                    "ActionCastSpellAtLocation",
                    vec![E::I(ZAP), call("GetLocation", vec![syn_creature()])],
                )]),
            ],
        )],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let there = world.placement(creature()).expect("creature").0;
    let (mut events, s) = until_started(&mut world, 5);
    assert_eq!(s.4, None, "no target object");
    let location = events.iter().find_map(|e| match e {
        CoreEvent::CastStarted { location, .. } => *location,
        _ => None,
    });
    assert_eq!(location, Some(there));
    events.extend(run(&mut world, 100));
    assert_eq!(completed(&events).len(), 1);
    // In the impact script: the power, and no target object.
    assert_eq!((slot(&world, 0), slot(&world, 1)), (Some(0), Some(0)));
}

// ---- the cost ----------------------------------------------------------------------

#[test]
fn a_cast_without_enough_points_is_refused_at_admission_and_spends_nothing() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(4), 0);
    let events = run(&mut world, 200);
    assert!(started(&events).is_empty());
    assert_eq!(
        failed(&events).iter().map(|f| f.2).collect::<Vec<_>>(),
        vec![CastFailure::NotEnoughForcePoints { needed: 5, had: 4 }]
    );
    assert!(impacts(&events).is_empty());
    assert_eq!(fp(&world, player()), 4);
    assert_eq!(
        world.caster_record(player()).and_then(|r| r.successful),
        Some(false)
    );
}

#[test]
fn points_drained_after_payment_do_not_cancel_the_cast_or_undo_it() {
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), ZAP, syn_creature(), false, false),
            // Half a second in, the player loses 3 of its 5 points.
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "ApplyEffectToObject",
                        vec![
                            E::I(0),
                            call("EffectDamageForcePoints", vec![E::I(3)]),
                            pc(),
                            E::F(0.0),
                        ],
                    )]),
                ],
            ),
        ],
    );
    let mut world = load_with(&m, &spec(8), 0);
    let (mut events, s) = until_started(&mut world, 5);
    events.extend(run(&mut world, ROUND_TICKS + 5));
    // 8 points, 5 paid at the start, 3 drained half a second in: the cast
    // still takes effect, and the payment is not undone.
    let _ = s;
    assert!(failed(&events).is_empty(), "{:?}", failed(&events));
    assert_eq!(completed(&events).len(), 1);
    assert_eq!(impacts(&events).len(), 1);
    assert_eq!(fp(&world, player()), 0);
}

#[test]
fn temporary_force_points_are_spent_first_at_conjuration() {
    let mut m = module();
    on_load(
        &mut m,
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectTemporaryForcePoints", vec![E::I(4)]),
                    pc(),
                    E::F(60.0),
                ],
            ),
            cast_at(pc(), ZAP, syn_creature(), false, false),
        ],
    );
    let mut world = load_with(&m, &spec(10), 0);
    let (mut events, _) = until_started(&mut world, 5);
    assert_eq!(fp(&world, player()), 14, "nothing paid at the start");
    events.extend(run(&mut world, 10));
    // 10 ordinary + 4 temporary, 5 paid as conjuration completes: the 4
    // temporary go first, then 1 ordinary.
    assert_eq!(fp(&world, player()), 9);
    events.extend(run(&mut world, 100));
    assert_eq!(fp(&world, player()), 9);
    // The 4 temporary points went first: the effect is depleted, and its
    // expiry takes nothing more.
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::EffectRemoved { target, reason: EffectEnd::Depleted, .. } if *target == player())));
    run(&mut world, 3_700);
    // (The base recovery may have refilled it toward the maximum by now.)
    assert!(fp(&world, player()) >= 9);
}

#[test]
fn spent_temporary_force_points_leave_the_rest_of_their_link() {
    // A permanent link of +4 Strength, +4 Dexterity and 4 or 5 temporary
    // points; the cast costs 5, so the temporary points are spent either way.
    for temporary in [4, 5] {
        let mut m = module();
        on_load(
            &mut m,
            vec![
                d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(2),
                        call(
                            "EffectLinkEffects",
                            vec![
                                call(
                                    "EffectLinkEffects",
                                    vec![
                                        call("EffectAbilityIncrease", vec![E::I(0), E::I(4)]),
                                        call("EffectAbilityIncrease", vec![E::I(1), E::I(4)]),
                                    ],
                                ),
                                call("EffectTemporaryForcePoints", vec![E::I(temporary)]),
                            ],
                        ),
                        pc(),
                        E::F(0.0),
                    ],
                ),
                cast_at(pc(), ZAP, syn_creature(), false, false),
            ],
        );
        let mut world = load_with(&m, &spec(10), 0);
        let (mut events, _) = until_started(&mut world, 5);
        events.extend(run(&mut world, 10));
        assert_eq!(fp(&world, player()), 10 + temporary - 5);
        let abilities = |w: &World| {
            let a = w.derived(player()).expect("sheet").values.abilities;
            (a.str, a.dex)
        };
        let boosted = abilities(&world);
        events.extend(run(&mut world, 900));
        assert!(events.iter().any(|e| matches!(e,
            CoreEvent::EffectRemoved { target, reason: EffectEnd::Depleted, .. } if *target == player())));
        // The points effect left alone: both increases stay, 7.5 s later too.
        assert_eq!(abilities(&world), boosted, "temporary {temporary}");
        assert_eq!(world.effects_of(player()).len(), 2, "temporary {temporary}");
    }
}

#[test]
fn a_cast_costing_exactly_the_pool_is_admitted_and_paid_in_full() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(5), 0);
    let (mut events, _) = until_started(&mut world, 5);
    assert_eq!(fp(&world, player()), 5, "admitted, not yet paid");
    events.extend(run(&mut world, 10));
    assert_eq!(fp(&world, player()), 0, "paid as conjuration completes");
    events.extend(run(&mut world, 90));
    assert!(failed(&events).is_empty());
    assert_eq!(completed(&events).len(), 1);
    assert_eq!(fp(&world, player()), 0);
}

#[test]
fn an_unrestricted_cast_skips_the_check_and_the_payment() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), true, false)],
    );
    let mut world = load_with(&m, &spec(0), 0);
    let events = run(&mut world, 200);
    assert!(failed(&events).is_empty(), "{:?}", failed(&events));
    assert_eq!(completed(&events).len(), 1);
    assert_eq!(fp(&world, player()), 0);
    assert_eq!(world.power_stats().points_spent, 0);
}

#[test]
fn get_has_spell_needs_the_power_and_the_points_for_it() {
    for (points, expected) in [(4, 0), (5, 1), (9, 1)] {
        let mut m = module();
        on_load(
            &mut m,
            vec![
                put(0, call("GetHasSpell", vec![E::I(ZAP), pc()])),
                // Not known: unavailable at any pool.
                put(1, call("GetHasSpell", vec![E::I(99), pc()])),
            ],
        );
        let mut world = load_with(&m, &spec(points), 0);
        run(&mut world, 3);
        assert_eq!(slot(&world, 0), Some(expected), "{points} points");
        assert_eq!(slot(&world, 1), Some(0), "{points} points, unknown power");
    }
}

// ---- the committed cast --------------------------------------------------------------

#[test]
fn a_steer_during_a_cast_waits_for_its_end() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (_, s) = until_started(&mut world, 5);
    let end = s.7;
    let before = world.placement(player()).expect("player").0;
    let (events, _) = world.step(&[cmd(1, steer(0, Gait::Run))]);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::SteerSuppressed { actor, until, .. } if *actor == player() && *until == Tick(end))));
    let mut rest = events;
    while world.tick().0 + 1 < end {
        let (e, _) = world.step(&[]);
        assert_eq!(world.placement(player()).expect("player").0, before);
        rest.extend(e);
    }
    // The power took effect and was paid for before the player moves; at
    // the cast's last tick the cast ends and the steer starts.
    let (e, _) = world.step(&[]);
    rest.extend(e);
    assert_eq!(world.tick().0, end);
    assert_eq!(completed(&rest).len(), 1);
    assert_eq!(fp(&world, player()), 7);
    assert!(failed(&rest).is_empty());
    assert!(matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer {
            gait: Gait::Run,
            ..
        })
    ));
    assert_ne!(world.placement(player()).expect("player").0, before);
    assert_eq!(world.power_stats().steers_suppressed, 1);
}

#[test]
fn a_stop_withdraws_the_waiting_steer_and_the_cast_finishes() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    until_started(&mut world, 5);
    world.step(&[cmd(1, steer(0, Gait::Run))]);
    world.step(&[cmd(2, steer(0, Gait::Stop))]);
    let events = run(&mut world, ROUND_TICKS);
    assert_eq!(completed(&events).len(), 1);
    assert!(!matches!(
        world.locomotion(player()),
        Some(Locomotion::Steer { .. })
    ));
}

#[test]
fn a_replace_attack_during_a_cast_starts_after_it() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (_, s) = until_started(&mut world, 5);
    let (events, _) = world.step(&[cmd(
        1,
        combat_common::attack(creature(), cotoroid_protocol::QueueMode::Replace),
    )]);
    assert!(combat_common::queued(&events, 1).is_some(), "accepted");
    let rest = run(&mut world, ROUND_TICKS);
    assert_eq!(completed(&rest).len(), 1, "the cast takes effect");
    let first_round = combat_common::resolved(&rest)
        .first()
        .map(|r| r.0)
        .expect("the attack starts");
    assert!(first_round > s.7, "after the cast's last tick");
    assert!(failed(&rest).is_empty());
}

#[test]
fn a_steer_during_the_approach_cancels_the_cast() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    on_load(
        &mut m,
        vec![cast_at(pc(), THROW, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let walk = run(&mut world, 6);
    assert!(
        walk.iter()
            .any(|e| matches!(e, CoreEvent::PathPlanned { entity, .. } if *entity == player())),
        "out of touch range: the caster walks"
    );
    assert!(started(&walk).is_empty());
    let (e, _) = world.step(&[cmd(1, steer(0, Gait::Run))]);
    assert!(
        !e.iter()
            .any(|e| matches!(e, CoreEvent::SteerSuppressed { .. }))
    );
    assert_eq!(
        failed(&e).iter().map(|f| f.2).collect::<Vec<_>>(),
        vec![CastFailure::Cancelled(CancelCause::Steer)]
    );
    assert_eq!(fp(&world, player()), 12);
}

#[test]
fn an_approach_walks_into_the_power_s_range_then_the_cast_starts() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    on_load(
        &mut m,
        vec![cast_at(pc(), THROW, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (_, s) = until_started(&mut world, 600);
    let here = world.placement(player()).expect("p").0;
    let there = world.placement(creature()).expect("c").0;
    let (dx, dy) = (here.x_mm - there.x_mm, here.y_mm - there.y_mm);
    // Touch plus each body's radius less 0.1 m.
    let part = |id| world.body_radius_mm(id).map_or(0, |r| r - 100);
    let reach = 2_250 + part(player()) + part(creature());
    assert!(dx * dx + dy * dy <= reach * reach, "within touch");
    // 560 ms of conjuration (34 ticks): paid at 34, the effect at 35; the
    // 1,940 ms cast and 500 ms catch end the action at 180.
    assert_eq!((s.6 - s.0, s.7 - s.0), (35, ROUND_TICKS - 1));
}

/// `ClearAllActions` on `pc()` after `delay` seconds.
fn clear_after(delay: f32) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(delay),
            act(vec![d(
                "AssignCommand",
                vec![pc(), act(vec![d("ClearAllActions", vec![])])],
            )]),
        ],
    )
}

#[test]
fn clear_all_actions_ends_a_started_cast_at_once_and_costs_nothing_before_conjuration() {
    // Slow conjures for 3,000 ms: cleared half a second in, it has paid
    // nothing and is refunded nothing.
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), SLOW, syn_creature(), false, false),
            clear_after(0.5),
        ],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, 2 * ROUND_TICKS);
    assert_eq!(started(&events).len(), 1);
    assert_eq!(
        failed(&events).iter().map(|f| f.2).collect::<Vec<_>>(),
        vec![CastFailure::Cancelled(CancelCause::ClearAllActions)]
    );
    assert!(completed(&events).is_empty());
    assert_eq!(fp(&world, player()), 12, "nothing paid");
    assert_eq!(world.power_stats().points_spent, 0);
    // Zap conjures for 170 ms: cleared half a second in, it has paid and
    // taken effect; the clear ends the rest of its animation, and the
    // payment stays.
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), ZAP, syn_creature(), false, false),
            clear_after(0.5),
        ],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    assert_eq!(completed(&events).len(), 1);
    assert!(failed(&events).is_empty(), "{:?}", failed(&events));
    assert_eq!(fp(&world, player()), 7);
}

#[test]
fn a_cast_short_of_points_at_conjuration_fails_and_spends_nothing() {
    // Admitted with 8 points; a drain of 6 at a tenth of a second leaves 2
    // when the 3,000 ms conjuration of Slow (1 point) completes, so it is
    // paid. Zap (5) admitted with 8 and drained to 2 fails at its second
    // check and spends nothing.
    let drain = |amount: i32, delay: f32| {
        d(
            "DelayCommand",
            vec![
                E::F(delay),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(0),
                        call("EffectDamageForcePoints", vec![E::I(amount)]),
                        pc(),
                        E::F(0.0),
                    ],
                )]),
            ],
        )
    };
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), ZAP, syn_creature(), false, false),
            drain(6, 0.05),
        ],
    );
    let mut world = load_with(&m, &spec(8), 0);
    let (mut events, s) = until_started(&mut world, 5);
    events.extend(run(&mut world, 20));
    assert_eq!(
        failed(&events),
        vec![(
            s.0 + 10,
            ZAP,
            CastFailure::NotEnoughForcePoints { needed: 5, had: 2 }
        )]
    );
    assert!(completed(&events).is_empty() && impacts(&events).is_empty());
    assert!(!casting(&world, player()), "the cast is over");
    assert_eq!(fp(&world, player()), 2);
    assert_eq!(world.power_stats().points_spent, 0);
    assert_eq!(
        world.caster_record(player()).and_then(|r| r.successful),
        Some(false)
    );
}

#[test]
fn a_dead_or_destroyed_target_fails_before_the_cast_starts() {
    for (kill, reason) in [
        (
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDeath", vec![]),
                    syn_creature(),
                    E::F(0.0),
                ],
            ),
            CastFailure::TargetDead,
        ),
        (
            d("DestroyObject", vec![syn_creature(), E::F(0.0)]),
            CastFailure::TargetGone,
        ),
    ] {
        let mut m = module();
        on_load(
            &mut m,
            vec![cast_at(pc(), ZAP, syn_creature(), false, false), kill],
        );
        let mut world = load_with(&m, &spec(12), 0);
        let events = run(&mut world, 10);
        assert!(started(&events).is_empty());
        assert_eq!(
            failed(&events).iter().map(|f| f.2).collect::<Vec<_>>(),
            vec![reason]
        );
        assert_eq!(fp(&world, player()), 12);
    }
}

// ---- timing ------------------------------------------------------------------------

#[test]
fn a_cast_longer_than_a_round_takes_its_times() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), SLOW, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (mut events, s) = until_started(&mut world, 5);
    // 3,000 ms of conjuration (180 ticks) and 1,000 ms of cast (60): paid at
    // 180, the effect at 181, the action over at 240 ticks.
    assert_eq!((s.6 - s.0, s.7 - s.0), (181, 239));
    events.extend(run(&mut world, 240));
    assert_eq!(completed(&events).len(), 1);
}

#[test]
fn an_instant_cast_takes_effect_at_once_pays_nothing_and_holds_its_caster_1500_ms() {
    // The target stands out of touch range: an instant cast checks no range
    // and does not walk.
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    on_load(
        &mut m,
        vec![cast_at(pc(), THROW, syn_creature(), false, true)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (mut events, s) = until_started(&mut world, 5);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::PathPlanned { entity, .. } if *entity == player())),
        "no approach"
    );
    assert_eq!((s.5, s.6, s.7), (0, s.0, s.0 + 89));
    assert_eq!(completed(&events), vec![(s.0, THROW, 0, 12, true)]);
    assert_eq!(impacts(&events), vec![(s.0, THROW)]);
    assert_eq!(fp(&world, player()), 12, "nothing paid");
    // The 1,500 ms action round holds the queue.
    events.extend(run(&mut world, 88));
    assert!(casting(&world, player()), "held to s + 88");
    events.extend(run(&mut world, 1));
    assert!(!casting(&world, player()));
    assert!(failed(&events).is_empty());
    assert_eq!(world.power_stats().points_spent, 0);
}

#[test]
fn an_instant_cast_still_needs_the_points_at_admission() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, true)],
    );
    let mut world = load_with(&m, &spec(4), 0);
    let events = run(&mut world, 20);
    assert!(started(&events).is_empty());
    assert_eq!(
        failed(&events).iter().map(|f| f.2).collect::<Vec<_>>(),
        vec![CastFailure::NotEnoughForcePoints { needed: 5, had: 4 }]
    );
    assert_eq!(fp(&world, player()), 4);
}

#[test]
fn a_personal_power_starts_where_the_caster_stands_and_a_power_without_a_script_still_costs() {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 5.5, 3.5);
    on_load(
        &mut m,
        vec![
            cast_at(pc(), MEND, pc(), false, false),
            cast_at(pc(), SILENT, syn_creature(), false, false),
        ],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, 2 * ROUND_TICKS + 5);
    let s = started(&events);
    assert_eq!(s.len(), 2, "no approach for a personal power");
    assert_eq!(
        s[0].6 - s[0].0,
        31,
        "500 ms of conjuration, then the effect"
    );
    assert_eq!(s[0].7 - s[0].0, 59, "500 + 500 ms in all");
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::AnimationStarted { entity, animation, .. }
            if *entity == player() && animation == "castout3")));
    let c = completed(&events);
    assert_eq!(c.len(), 2);
    assert_eq!((c[1].1, c[1].2, c[1].4), (SILENT, 0, false));
    assert_eq!(world.power_stats().impact_missing.get(&SILENT), Some(&1));
    assert_eq!(fp(&world, player()), 9);
}

// ---- who may cast what ---------------------------------------------------------------

#[test]
fn an_unknown_row_and_an_unknown_power_are_refused_and_cheat_casts_for_free() {
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), 9, syn_creature(), false, false),
            cast_at(pc(), ZAP, syn_creature(), false, false),
            cast_at(pc(), ZAP, syn_creature(), true, false),
        ],
    );
    let no_powers = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    let mut world = load_with(&m, &no_powers, 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    let refused = &world.power_stats().refused;
    assert_eq!(refused.get("unknown_power"), Some(&1));
    assert_eq!(refused.get("not_known"), Some(&1));
    let s = started(&events);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].5, 0, "a cheat cast costs nothing");
    assert_eq!(completed(&events).len(), 1);
}

#[test]
fn a_power_that_costs_no_force_points_is_innate_and_needs_no_learning() {
    // A cutscene makes a creature throw a grenade: the throw is an item
    // ability (0 Force points), not something learned. A power with a cost
    // is still refused for a caster who does not know it.
    let mut m = module();
    on_load(
        &mut m,
        vec![
            cast_at(pc(), GRENADE, syn_creature(), false, false),
            cast_at(pc(), ZAP, syn_creature(), false, false),
        ],
    );
    let no_powers = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    let mut world = load_with(&m, &no_powers, 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    let stats = world.power_stats();
    assert_eq!(stats.refused.get("not_known"), Some(&1), "only the Zap");
    let started = started(&events);
    assert_eq!(started.len(), 1, "the grenade throw started");
    assert_eq!(started[0].5, 0, "and cost nothing");
}

#[test]
fn a_fake_cast_is_shown_and_nothing_else_happens() {
    let mut m = module();
    on_load(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![
                pc(),
                act(vec![d(
                    "ActionCastFakeSpellAtObject",
                    vec![E::I(ZAP), syn_creature()],
                )]),
            ],
        )],
    );
    let no_powers = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    let mut world = load_with(&m, &no_powers, 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    let s = started(&events);
    assert_eq!(s.len(), 1);
    // A fake cast lasts its own times (90 ticks), not a round; its effect
    // moment follows the conjuration as a real cast's does.
    assert_eq!((s[0].5, s[0].6 - s[0].0, s[0].7 - s[0].0), (0, 11, 89));
    assert_eq!(completed(&events), vec![(s[0].6, ZAP, 0, 0, false)]);
    assert!(impacts(&events).is_empty());
    assert_eq!(world.power_stats().fake, 1);
    assert_eq!(world.caster_record(player()), None, "no last power");
    // `CastStarted` says it is fake, so a frontend draws no designed look of
    // the power for it (ADR-0028).
    assert_eq!(fake_flags(&events), vec![true]);
}

/// The `fake` flag of every `CastStarted`, in order.
fn fake_flags(events: &[CoreEvent]) -> Vec<bool> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { fake, .. } => Some(*fake),
            _ => None,
        })
        .collect()
}

#[test]
fn known_powers_come_from_the_class_lists_and_level_up_can_add_one() {
    let mut m = module();
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(2));
    let entry = |sp: u16| {
        let mut e = Struct::new(0);
        e.push("Spell", Value::Word(sp));
        e
    };
    class.push("KnownList0", Value::List(vec![entry(2), entry(0)]));
    class.push("KnownList1", Value::List(vec![entry(0), entry(3)]));
    m.set("syn_c.utc", "ClassList", Value::List(vec![class]));
    let mut world = load_with(&m, &spec(0), 0);
    assert_eq!(world.known_powers(creature()), vec![0, 2, 3]);
    assert!(world.knows_power(creature(), 3) && !world.knows_power(creature(), 1));
    assert!(
        world.knows_spell(creature(), 2),
        "the talent API reads the same store"
    );
    assert!(world.learn_power(creature(), 1));
    assert!(!world.learn_power(creature(), 1), "already known");
    assert_eq!(world.known_powers(creature()), vec![0, 1, 2, 3]);
    // The spec's powers, and the header line keeps the old shape without.
    assert_eq!(world.known_powers(player()), vec![0, 1, 2, 3, 4]);
    assert!(spec(0).header().contains("\"force\""));
    assert!(!PlayerSpec::default().header().contains("force"));
}

// ---- the talent path ------------------------------------------------------------------

/// The creature as a caster: it knows `ZAP` (an attack power of the
/// category), has `points` Force points, and its end-of-round hook records
/// in the module's slot 7 that it ran.
fn caster_module(points: i16) -> TestModule {
    let mut m = module();
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    let mut e = Struct::new(0);
    e.push("Spell", Value::Word(0));
    class.push("KnownList0", Value::List(vec![e]));
    m.set("syn_c.utc", "ClassList", Value::List(vec![class]));
    m.set("syn_c.utc", "ForcePoints", Value::Short(points));
    m.set("syn_c.utc", "CurrentForce", Value::Short(points));
    m.script("syn_er", vec![put(7, E::I(1))]);
    m.hook("syn_c.utc", "ScriptEndRound", "syn_er");
    m
}

fn best_power() -> E {
    call(
        "GetCreatureTalentBest",
        vec![
            E::I(POWER_CATEGORY),
            E::I(20),
            E::SelfObj,
            E::I(0),
            E::I(-1),
            E::I(-1),
        ],
    )
}

#[test]
fn a_power_talent_picked_by_the_ai_is_cast_and_ends_its_round() {
    let mut m = caster_module(10);
    on_load(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![
                syn_creature(),
                act(vec![d("ActionUseTalentOnObject", vec![best_power(), pc()])]),
            ],
        )],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (mut events, s) = until_started(&mut world, 5);
    assert_eq!((s.2, s.3, s.4), (creature(), ZAP, Some(player())));
    assert!(
        world.in_combat(creature()) && world.in_combat(player()),
        "a hostile cast"
    );
    events.extend(run(&mut world, 90));
    assert_eq!(completed(&events).len(), 1);
    assert_eq!(fp(&world, creature()), 5);
    // The impact script ran with the creature as OBJECT_SELF.
    assert_eq!(slot(&world, 3), Some(0));
    // A cast in combat ends its round: the content's end-of-round hook.
    assert_eq!(hook_ran(&events, ScriptHook::EndRound), vec![s.7]);
    assert_eq!(slot(&world, 7), Some(1));
    assert_eq!(world.ai_stats().talent_uses.get("spell:cast"), Some(&1));
}

#[test]
fn a_talent_search_skips_a_power_the_creature_cannot_pay_for() {
    let mut m = caster_module(4);
    on_load(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![
                syn_creature(),
                act(vec![put(0, call("GetIsTalentValid", vec![best_power()]))]),
            ],
        )],
    );
    let mut world = load_with(&m, &spec(12), 0);
    run(&mut world, 3);
    assert_eq!(slot(&world, 0), Some(0), "nothing affordable is found");
    assert_eq!(world.power_stats().unaffordable_skipped, 1);
    assert!(
        world.knows_spell(creature(), ZAP),
        "it still knows the power"
    );
}

#[test]
fn the_ai_routines_see_a_cast_in_progress() {
    let mut m = caster_module(10);
    on_load(
        &mut m,
        vec![
            cast_at(syn_creature(), ZAP, pc(), false, false),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            syn_creature(),
                            act(vec![
                                put(
                                    1,
                                    call("GetIsPC", vec![call("GetAttemptedSpellTarget", vec![])]),
                                ),
                                put(2, call("GetCurrentAction", vec![E::SelfObj])),
                                put(5, call("GetLastForcePowerUsed", vec![E::SelfObj])),
                                put(
                                    6,
                                    call("GetIsPC", vec![call("GetSpellTarget", vec![E::SelfObj])]),
                                ),
                            ]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    let mut world = load_with(&m, &spec(12), 0);
    run(&mut world, 40);
    assert_eq!(slot(&world, 1), Some(1), "GetAttemptedSpellTarget");
    assert_eq!(slot(&world, 2), Some(4), "ACTION_CASTSPELL");
    assert_eq!(slot(&world, 5), Some(0), "GetLastForcePowerUsed");
    assert_eq!(slot(&world, 6), Some(1), "GetSpellTarget");
}

/// Reads `GetLastAttackAction(creature)` into `slot` after `delay` seconds.
fn last_attack_action_after(slot_index: i32, delay: f32) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(delay),
            act(vec![put(
                slot_index,
                call("GetLastAttackAction", vec![syn_creature()]),
            )]),
        ],
    )
}

#[test]
fn the_last_attack_action_is_a_cast_after_a_power_and_an_attack_after_a_swing() {
    let mut m = caster_module(10);
    on_load(
        &mut m,
        vec![
            put(6, call("GetLastAttackAction", vec![syn_creature()])),
            cast_at(syn_creature(), ZAP, pc(), false, false),
            last_attack_action_after(7, 0.5),
            d(
                "DelayCommand",
                vec![
                    E::F(4.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![syn_creature(), act(vec![d("ActionAttack", vec![pc()])])],
                    )]),
                ],
            ),
            // Into the creature's local 5 (the module's 7 is the end-round hook's).
            d(
                "DelayCommand",
                vec![
                    E::F(12.0),
                    act(vec![d(
                        "SetLocalNumber",
                        vec![
                            syn_creature(),
                            E::I(5),
                            call("GetLastAttackAction", vec![syn_creature()]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    // Slot 6 before the cast is queued (read at once, at load); slot 7 (the
    // impact script records into 0 to 6, its slot 6 only when it runs, after
    // the cast lands) at 0.5 s and 12 s.
    let mut world = load_with(&m, &spec(12), 0);
    run(&mut world, 1);
    assert_eq!(slot(&world, 6), Some(-1), "nothing yet");
    run(&mut world, 44);
    assert_eq!(
        slot(&world, 7),
        Some(4),
        "ACTION_CASTSPELL after the cast starts"
    );
    run(&mut world, 855);
    assert_eq!(
        creature_slot(&world, 5),
        3,
        "ACTION_ATTACKOBJECT after a resolved attack"
    );
}

#[test]
fn a_caster_record_without_the_cast_flag_loads_and_saves_the_same() {
    let old = r#"{"last_power":7,"last_target":null,"last_location":null,"successful":true}"#;
    let rec: cotoroid_core::powers::CasterRecord = serde_json::from_str(old).expect("old record");
    assert!(!rec.last_action_cast);
    assert_eq!(serde_json::to_string(&rec).expect("json"), old);
}

// ---- state and determinism ---------------------------------------------------------------

#[test]
fn a_cast_in_progress_and_the_power_state_round_trip_through_serde() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    until_started(&mut world, 5);
    let queue = &world.scripts().expect("scripts").objects[&player()].actions;
    let front = queue.front().expect("the cast").clone();
    assert!(matches!(&front.action, Action::Cast(c) if c.round.is_some()));
    assert!(front.started && front.action.is_committed());
    let json = serde_json::to_string(&front).expect("json");
    let back: cotoroid_core::script::QueuedAction = serde_json::from_str(&json).expect("back");
    assert_eq!(back, front);
    run(&mut world, ROUND_TICKS);
    let snapshot = world.power_snapshot();
    let json = serde_json::to_string(&snapshot).expect("json");
    let back: PowerSnapshot = serde_json::from_str(&json).expect("back");
    assert_eq!(back, snapshot);
    let mut other = load_with(&m, &spec(12), 0);
    assert_eq!(other.restore_powers(&back), 0);
    assert_eq!(other.power_snapshot(), snapshot);
    // A queued cast is not committed until it starts.
    let queued = CastAction::new(ZAP, CastTarget::Object(creature()), CastFlags::default());
    assert!(!Action::Cast(queued).is_committed());
    // The sheet carries the Force points and the powers.
    let sheet = world.sheet(player()).expect("sheet");
    assert_eq!((sheet.force_points, sheet.max_force_points), (7, 12));
    let json = serde_json::to_string(sheet).expect("json");
    let back: cotoroid_core::CreatureSheet = serde_json::from_str(&json).expect("back");
    assert_eq!(back.progression.powers, vec![0, 1, 2, 3, 4]);
    assert_eq!(
        spec(12).force,
        Some(PlayerForce {
            powers: vec![0, 1, 2, 3, 4],
            points: 12
        })
    );
}

#[test]
fn the_same_casts_replay_identically() {
    let run_once = || {
        let mut m = caster_module(10);
        on_load(
            &mut m,
            vec![
                cast_at(pc(), ZAP, syn_creature(), false, false),
                cast_at(syn_creature(), ZAP, pc(), false, false),
                cast_at(pc(), MEND, pc(), false, false),
            ],
        );
        let mut world = load_with(&m, &spec(12), 7);
        let events = run(&mut world, 3 * ROUND_TICKS);
        let hash = cotoroid_core::determinism_hash(&events, &world.snapshot()).expect("hash");
        (events, hash, world.power_snapshot())
    };
    let (a, ha, sa) = run_once();
    let (b, hb, sb) = run_once();
    assert_eq!(a, b);
    assert_eq!(ha, hb);
    assert_eq!(sa, sb);
    assert_eq!(completed(&a).len(), 3);
}

// ---- property: random casts ---------------------------------------------------------------

mod props {
    use std::collections::BTreeMap;

    use super::*;
    use cotoroid_protocol::Command;
    use proptest::prelude::*;

    /// What a random cast aims at.
    #[derive(Debug, Clone, Copy)]
    enum Aim {
        Player,
        Creature,
        CreatureLocation,
    }

    #[derive(Debug, Clone)]
    struct Casts {
        points: i32,
        creature: (f32, f32),
        casts: Vec<(i32, Aim, bool)>,
        steers: Vec<(u64, Option<u16>)>,
        seed: u64,
    }

    fn casts() -> impl Strategy<Value = Casts> {
        let aim = prop_oneof![
            Just(Aim::Player),
            Just(Aim::Creature),
            Just(Aim::CreatureLocation)
        ];
        (
            0_i32..20,
            (0_i32..24, 0_i32..10).prop_map(|(x, y)| (x as f32 * 0.5, y as f32 * 0.5)),
            prop::collection::vec((0_i32..6, aim, any::<bool>()), 0..5),
            prop::collection::vec((1_u64..800, prop::option::of(any::<u16>())), 0..4),
            any::<u64>(),
        )
            .prop_map(|(points, creature, casts, steers, seed)| Casts {
                points,
                creature,
                casts,
                steers,
                seed,
            })
    }

    fn run_casts(c: &Casts) -> (Vec<CoreEvent>, Vec<i32>) {
        let mut m = module();
        move_object(&mut m, "Creature List", 0, c.creature.0, c.creature.1);
        let body = c
            .casts
            .iter()
            .map(|(spell, aim, cheat)| match aim {
                Aim::Player => cast_at(pc(), *spell, pc(), *cheat, false),
                Aim::Creature => cast_at(pc(), *spell, syn_creature(), *cheat, false),
                Aim::CreatureLocation => d(
                    "AssignCommand",
                    vec![
                        pc(),
                        act(vec![d(
                            "ActionCastSpellAtLocation",
                            vec![
                                E::I(*spell),
                                call("GetLocation", vec![syn_creature()]),
                                E::I(0),
                                E::I(i32::from(*cheat)),
                            ],
                        )]),
                    ],
                ),
            })
            .collect();
        on_load(&mut m, body);
        let mut world = load_with(&m, &spec(c.points), c.seed);
        let mut events = Vec::new();
        let mut points = Vec::new();
        for tick in 1..=900_u64 {
            let batch: Vec<Command> = c
                .steers
                .iter()
                .enumerate()
                .filter(|(_, (t, _))| *t == tick)
                .map(|(i, (_, heading))| {
                    cmd(
                        i as u64 + 1,
                        match heading {
                            Some(h) => steer(*h, Gait::Run),
                            None => steer(0, Gait::Stop),
                        },
                    )
                })
                .collect();
            let (e, _) = world.step(&batch);
            events.extend(e);
            points.push(fp(&world, player()));
        }
        (events, points)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

        #[test]
        fn random_casts_are_paid_once_and_replay(c in casts()) {
            let (events, points) = run_casts(&c);
            // Never negative, and what was spent is what the casts that took
            // effect cost.
            prop_assert!(points.iter().all(|p| *p >= 0));
            // The cost is paid at the start; the base Force-point recovery of a
            // party member may return some out of combat, never past the maximum.
            let spent: i32 = started(&events).iter().map(|x| x.5).sum();
            let last = *points.last().expect("ticks");
            prop_assert!(last >= c.points - spent && last <= c.points, "{last} {spent}");
            // A cast starts at most once, takes effect at its impact tick for
            // its cost, and a started cast ends at most one way.
            let mut by_action: BTreeMap<ActionId, (u32, u32, u32)> = BTreeMap::new();
            let starts = started(&events);
            for e in &events {
                match e {
                    CoreEvent::CastStarted { action, .. } => by_action.entry(*action).or_default().0 += 1,
                    CoreEvent::CastCompleted { action, tick, spent, .. } => {
                        by_action.entry(*action).or_default().1 += 1;
                        let s = starts.iter().find(|s| s.1 == *action).expect("started");
                        prop_assert_eq!(tick.0, s.6);
                        prop_assert_eq!(*spent, s.5);
                    }
                    CoreEvent::CastFailed { action, .. } => by_action.entry(*action).or_default().2 += 1,
                    _ => {}
                }
            }
            for (action, (s, done, fail)) in &by_action {
                prop_assert!(*s <= 1, "{:?} started twice", action);
                prop_assert!(done + fail <= 1, "{:?} ended twice", action);
                prop_assert!(*done == 0 || *s == 1, "{:?} took effect unstarted", action);
            }
            // The same inputs give the same run.
            let (again, _) = run_casts(&c);
            prop_assert_eq!(events, again);
        }
    }
}

// ---- the victim reacts at the impact (ADR-0036 amendment 1) --------------

/// The `AnimationStarted` events of `entity`: (clip, tick).
fn animations_of(events: &[CoreEvent], entity: EntityId) -> Vec<(String, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity: who,
                animation,
                tick,
                ..
            } if *who == entity => Some((animation.clone(), tick.0)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_victim_the_impact_damages_plays_its_damage_reaction_at_the_impact() {
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let (mut events, s) = until_started(&mut world, 5);
    let impact = s.6;
    events.extend(run(&mut world, 95));
    // The impact script damaged the creature by 3 at the impact tick; it
    // flinches in the same tick (the generic clip of the synthetic model),
    // and not before.
    assert_eq!(
        animations_of(&events, creature()),
        vec![("g8d1".to_owned(), impact)]
    );
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::Damaged { target, tick, cause: cotoroid_protocol::DamageCause::Effect, .. }
            if *target == creature() && tick.0 == impact)));
    assert_eq!(
        world.combat_stats().reactions.get("power:started"),
        Some(&1)
    );
}

#[test]
fn the_caster_and_a_fake_cast_make_no_one_react() {
    // A power aimed at its own caster: the caster takes the damage and does not flinch.
    let mut m = module();
    on_load(&mut m, vec![cast_at(pc(), ZAP, pc(), false, false)]);
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, 120);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Damaged { target, .. } if *target == player())),
        "the impact damaged the caster"
    );
    assert!(
        animations_of(&events, player())
            .iter()
            .all(|(clip, _)| clip == "castout1")
    );
    assert_eq!(world.combat_stats().reactions.get("power:started"), None);
    assert_eq!(fake_flags(&events), vec![false], "a real cast is not fake");

    // A fake cast has no impact script and no victim.
    let mut m = module();
    on_load(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![
                pc(),
                act(vec![d(
                    "ActionCastFakeSpellAtObject",
                    vec![E::I(ZAP), syn_creature()],
                )]),
            ],
        )],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    assert!(animations_of(&events, creature()).is_empty());
}

// ---- the caster's sequence (ADR-0028 amendment 1) ------

/// A cue as the caster's `AnimationStarted` carries it: (tick, clip, looping,
/// ticks).
type Cue = (u64, String, bool, Option<u64>);

fn cues_of(events: &[CoreEvent], entity: EntityId) -> Vec<Cue> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity: who,
                animation,
                tick,
                looping,
                ticks,
                ..
            } if *who == entity => Some((tick.0, animation.clone(), *looping, *ticks)),
            _ => None,
        })
        .collect()
}

fn cue(tick: u64, clip: &str, looping: bool, ticks: u64) -> Cue {
    (tick, clip.to_owned(), looping, Some(ticks))
}

/// A creature model with the cast clips: `castout1` 60 ticks, `castoutlp1`
/// 30, `castout3` 30, `castoutlp3` 30, `throwsab` 60, `throwsablp` 30,
/// `catchsab` 24, `throwgren` 45.
fn sequence_model() -> Vec<u8> {
    let mut m = SyntheticModel::new("syn_mc");
    for (name, length) in [
        ("g8a1", 1.5),
        ("g8d1", 1.0),
        ("g8g1", 1.0),
        ("die", 2.0),
        ("castout1", 1.0),
        ("castoutlp1", 0.5),
        ("castout3", 0.5),
        ("castoutlp3", 0.5),
        ("throwsab", 1.0),
        ("throwsablp", 0.5),
        ("catchsab", 0.4),
        ("throwgren", 0.75),
    ] {
        m.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

fn sequence_module() -> TestModule {
    let mut m = module();
    m.file("syn_mc.mdl", sequence_model());
    m
}

/// Steps `n` ticks; while the player's cast is under way, `cast_cue_now` must
/// name the cue the event stream says is playing (a restored world
/// derives the same pose from the saved round).
fn run_checked(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut all = Vec::new();
    for _ in 0..n {
        all.extend(world.step(&[]).0);
        if !casting(world, player()) {
            continue;
        }
        let now = world.tick().0;
        let expected = cues_of(&all, player())
            .into_iter()
            .filter(|(t, _, _, ticks)| *t <= now && now < t + ticks.unwrap_or(0))
            .max_by_key(|c| c.0);
        let derived = world
            .cast_cue_now(player())
            .map(|c| (c.tick, c.clip.to_owned(), c.looping, Some(c.ticks)));
        assert_eq!(derived, expected, "tick {now}");
    }
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty());
    all
}

/// Loads the sequence module with `body` on module load, runs `n` ticks and
/// returns the events, the cast's (start, impact, end) ticks and the world.
fn sequence_run(body: Vec<St>, n: u64) -> (Vec<CoreEvent>, (u64, u64, u64), World) {
    let mut m = sequence_module();
    on_load(&mut m, body);
    let mut world = load_with(&m, &spec(12), 0);
    let events = run_checked(&mut world, n);
    let s = started(&events);
    assert_eq!(s.len(), 1, "one cast");
    (events, (s[0].0, s[0].6, s[0].7), world)
}

#[test]
fn a_hand_power_conjures_holds_and_releases_at_the_impact() {
    let (events, (s, impact, end), world) = sequence_run(
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
        ROUND_TICKS + 20,
    );
    assert_eq!((impact - s, end - s), (11, 89));
    // castout1 for its 60 ticks, then castoutlp1 until the cast phase ends
    // (conjuration + cast, 90 ticks; the power took effect at 11); no
    // cue after it (the caster returns to its ready pose). The row's
    // `castanim` (`up`) is not read: the family follows `conjanim`.
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "castout1", false, 60),
            cue(s + 60, "castoutlp1", true, 29)
        ]
    );
    assert_eq!(s + 60 + 29, end, "the loop ends with the action");
    assert!(!casting(&world, player()));
    assert_eq!(world.cast_cue_now(player()), None);
}

#[test]
fn an_up_power_uses_the_castout3_family() {
    let (events, (s, impact, _), _) = sequence_run(
        vec![cast_at(pc(), MEND, pc(), false, false)],
        ROUND_TICKS + 20,
    );
    assert_eq!(impact - s, 31);
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "castout3", false, 30),
            cue(s + 30, "castoutlp3", true, 29)
        ]
    );
}

#[test]
fn a_thrown_power_with_a_catchanim_is_a_saber_throw_with_a_catch() {
    let (events, (s, impact, end), _) = sequence_run(
        vec![cast_at(pc(), THROW, syn_creature(), false, false)],
        ROUND_TICKS + 40,
    );
    assert_eq!((impact - s, end - s), (35, 179));
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "throwsab", false, 60),
            cue(s + 60, "throwsablp", true, 90),
            // The catch starts as the cast phase ends (34 + 116 ticks) and
            // plays once.
            cue(s + 150, "catchsab", false, 24),
        ]
    );
    assert!(s + 150 + 24 <= end + 1);
}

#[test]
fn a_thrown_power_without_a_catchanim_is_a_grenade_with_no_loop() {
    let (events, (s, impact, _), _) = sequence_run(
        vec![cast_at(pc(), GRENADE, syn_creature(), true, false)],
        ROUND_TICKS + 20,
    );
    // A script's cast (no item): the Force-power phases.
    assert_eq!(impact - s, 11);
    assert_eq!(
        cues_of(&events, player()),
        vec![cue(s, "throwgren", false, 45)]
    );
}

#[test]
fn an_instant_cast_shows_only_its_conjure() {
    let (events, (s, impact, end), _) =
        sequence_run(vec![cast_at(pc(), ZAP, syn_creature(), false, true)], 20);
    assert_eq!((impact, end), (s, s + 89));
    assert_eq!(
        cues_of(&events, player()),
        vec![cue(s, "castout1", false, 60)]
    );
}

#[test]
fn a_cancelled_cast_emits_no_later_cue_and_reports_the_failure() {
    // ClearAllActions two seconds in: after the hold began (tick s + 60) and
    // the effect (s + 35), before the catch (s + 150), which never comes.
    let (events, (s, impact, _), world) = sequence_run(
        vec![
            cast_at(pc(), THROW, syn_creature(), false, false),
            d(
                "DelayCommand",
                vec![
                    E::F(2.0),
                    act(vec![d(
                        "AssignCommand",
                        vec![pc(), act(vec![d("ClearAllActions", vec![])])],
                    )]),
                ],
            ),
        ],
        ROUND_TICKS + 40,
    );
    // The power took effect before the clear, so no failure is reported for
    // it; the clear still ends the caster's sequence.
    assert!(failed(&events).is_empty(), "{:?}", failed(&events));
    assert_eq!(completed(&events).len(), 1);
    assert_eq!(impact, s + 35);
    // The hold cue was emitted; nothing came after the clear (the frontend
    // ends the hold on the CastFailed of a cast that had not taken effect:
    // the stepper test `fp17`).
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "throwsab", false, 60),
            cue(s + 60, "throwsablp", true, 90)
        ]
    );
    assert!(!casting(&world, player()));
    assert_eq!(world.cast_cue_now(player()), None);
    // (ADR-0028 amendment 6) The clear cut a cast that had taken effect: the
    // core says so with `CastCut`, after the completion, so the frontend can
    // drop the pose.
    let cuts: Vec<(u64, CastFailure)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastCut {
                tick,
                caster,
                reason,
                ..
            } if *caster == player() => Some((tick.0, *reason)),
            _ => None,
        })
        .collect();
    assert_eq!(
        cuts,
        vec![(
            cuts.first().map_or(0, |c| c.0),
            CastFailure::Cancelled(CancelCause::ClearAllActions)
        )]
    );
    assert!(cuts[0].0 > impact && cuts[0].0 < s + 150, "{cuts:?}");
}

#[test]
fn a_cast_cut_before_it_took_effect_is_a_failure_not_a_cut() {
    // Cleared a tenth of a second in: before the effect (s + 35).
    let (events, _, _) = sequence_run(
        vec![
            cast_at(pc(), THROW, syn_creature(), false, false),
            d(
                "DelayCommand",
                vec![
                    E::F(0.1),
                    act(vec![d(
                        "AssignCommand",
                        vec![pc(), act(vec![d("ClearAllActions", vec![])])],
                    )]),
                ],
            ),
        ],
        ROUND_TICKS + 40,
    );
    assert!(completed(&events).is_empty());
    assert_eq!(failed(&events).len(), 1, "{:?}", failed(&events));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::CastCut { .. }))
    );
}

#[test]
fn a_fake_cast_plays_the_same_sequence_over_its_own_times() {
    let fake = |spell: i32| {
        vec![d(
            "AssignCommand",
            vec![
                pc(),
                act(vec![d(
                    "ActionCastFakeSpellAtObject",
                    vec![E::I(spell), syn_creature()],
                )]),
            ],
        )]
    };
    // A thrown saber: the full span is 180 ticks, the effect moment is 35,
    // the catch at 150.
    let (events, (s, impact, end), _) = sequence_run(fake(THROW), ROUND_TICKS + 40);
    assert_eq!((impact - s, end - s), (35, 179));
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "throwsab", false, 60),
            cue(s + 60, "throwsablp", true, 90),
            cue(s + 150, "catchsab", false, 24),
        ]
    );
    // A hand power: 90 ticks, the effect moment at 11.
    let (events, (s, impact, end), _) = sequence_run(fake(ZAP), ROUND_TICKS + 40);
    assert_eq!((impact - s, end - s), (11, 89));
    assert_eq!(
        cues_of(&events, player()),
        vec![
            cue(s, "castout1", false, 60),
            cue(s + 60, "castoutlp1", true, 29)
        ]
    );
}

#[test]
fn a_model_without_the_loop_shows_only_the_conjure() {
    // The plain combat model has no cast clips: the conjure cue is as it
    // was (one second when the length is unavailable) and no hold follows.
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, ROUND_TICKS + 20);
    let s = started(&events)[0].0;
    assert_eq!(
        cues_of(&events, player()),
        vec![cue(s, "castout1", false, 60)]
    );
}

#[test]
fn the_sequence_does_not_change_the_casts_gameplay() {
    // The same cast on the plain model and on the model with the clips:
    // identical casts, costs and impacts, only the cues differ.
    let body = || vec![cast_at(pc(), ZAP, syn_creature(), false, false)];
    let (with, (s, impact, end), world_with) = sequence_run(body(), ROUND_TICKS + 20);
    let mut m = module();
    on_load(&mut m, body());
    let mut world_without = load_with(&m, &spec(12), 0);
    let without = run(&mut world_without, ROUND_TICKS + 20);
    assert_eq!(started(&without)[0].0, s);
    assert_eq!(
        (started(&without)[0].6, started(&without)[0].7),
        (impact, end)
    );
    assert_eq!(completed(&with), completed(&without));
    assert_eq!(impacts(&with), impacts(&without));
    assert_eq!(fp(&world_with, player()), fp(&world_without, player()));
}

// ---- Force resistance ----------------------------------------------

#[test]
fn the_resistance_caster_level_is_the_sum_of_all_class_levels_or_twice_the_innate_level_less_one() {
    let world = load_with(&module(), &spec(12), 0);
    // The player: Beta, a `spellcaster` class, at level 2.
    assert_eq!(world.force_caster_level(Some(player()), ZAP), 2);
    // A non-Force class counts as well: Alpha 3 and Beta 2 make 5, whatever
    // the power's innate level.
    let mut mixed = spec(12);
    mixed.classes = vec![
        "alpha:3".parse().expect("class"),
        "beta:2".parse().expect("class"),
    ];
    let world_mixed = load_with(&module(), &mixed, 0);
    assert_eq!(world_mixed.force_caster_level(Some(player()), MEND), 5);
    // The creature holds no class level: twice the row's `inate`
    // less one (Zap 3, Mend 1); a blank cell is 0.
    assert_eq!(world.force_caster_level(Some(creature()), ZAP), 5);
    assert_eq!(world.force_caster_level(Some(creature()), MEND), 1);
    assert_eq!(world.force_caster_level(Some(creature()), SILENT), -1);
    assert_eq!(world.force_caster_level(None, THROW), 3);
}

#[test]
fn a_resistance_check_below_the_resistance_resists_and_a_tie_penetrates() {
    // `force_resist_percent` counts the d20 faces the check resists on:
    // `d20 + level < resistance`.
    let mut m = module();
    on_load(
        &mut m,
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(2),
                call("EffectForceResistanceIncrease", vec![E::I(12)]),
                pc(),
                E::F(0.0),
            ],
        )],
    );
    let mut world = load_with(&m, &spec(12), 0);
    run(&mut world, 2);
    // Level 5 (2 x 3 - 1) against 12: faces 1 to 6 resist (6 + 5 = 11), 7
    // ties (12) and penetrates.
    assert_eq!(world.force_resist_percent(creature(), player(), ZAP), 30);
    // Level 1 (Mend): faces 1 to 10.
    assert_eq!(world.force_resist_percent(creature(), player(), MEND), 50);
}

// ---- psychic static --------------------------------------------

#[test]
fn a_creature_under_psychic_static_cannot_cast_a_force_power() {
    let mut m = module();
    on_load(
        &mut m,
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(2),
                    call("EffectPsychicStatic", vec![]),
                    pc(),
                    E::F(0.0),
                ],
            ),
            cast_at(pc(), ZAP, syn_creature(), false, false),
        ],
    );
    let mut world = load_with(&m, &spec(20), 0);
    let events = run(&mut world, 200);
    assert!(started(&events).is_empty());
    assert_eq!(
        failed(&events).iter().map(|f| f.2).collect::<Vec<_>>(),
        vec![CastFailure::Silenced]
    );
    assert!(impacts(&events).is_empty());
    assert_eq!(fp(&world, player()), 20, "nothing is spent");
    assert_eq!(
        world.caster_record(player()).and_then(|r| r.successful),
        Some(false)
    );
}

/// `AssignCommand` of the creature, `seconds` after the load.
fn creature_after(seconds: f32, body: Vec<St>) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(seconds),
            act(vec![d(
                "AssignCommand",
                vec![tag("SYN_CREATURE"), act(body)],
            )]),
        ],
    )
}

#[test]
fn a_spell_event_sets_the_current_spell_and_stamps_its_script() {
    let mine = |slot: i32, e: E| d("SetLocalNumber", vec![E::SelfObj, E::I(slot), e]);
    let mut m = module();
    m.script(
        "syn_at",
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call("EffectAttackDecrease", vec![E::I(1), E::I(0)]),
                    E::SelfObj,
                    E::F(60.0),
                ],
            ),
            mine(0, call("GetHasSpellEffect", vec![E::I(SILENT), E::SelfObj])),
            mine(1, call("GetSpellId", vec![])),
        ],
    );
    on_load(
        &mut m,
        vec![
            creature_after(0.1, vec![mine(2, call("GetSpellId", vec![]))]),
            d(
                "DelayCommand",
                vec![
                    E::F(0.2),
                    act(vec![d(
                        "SignalEvent",
                        vec![
                            tag("SYN_CREATURE"),
                            call(
                                "EventSpellCastAt",
                                vec![call("GetFirstPC", vec![]), E::I(SILENT), E::I(0)],
                            ),
                        ],
                    )]),
                ],
            ),
            creature_after(0.3, vec![mine(3, call("GetSpellId", vec![]))]),
        ],
    );
    let mut world = load_with(&m, &spec(20), 1);
    run(&mut world, 60);
    assert_eq!(creature_slot(&world, 2), -1, "a creature that never cast");
    assert_eq!(creature_slot(&world, 0), 1, "the hook's effect is stamped");
    assert_eq!(i32::from(creature_slot(&world, 1)), SILENT);
    assert_eq!(
        i32::from(creature_slot(&world, 3)),
        SILENT,
        "stale after the event"
    );
    let record = world.caster_record(creature()).expect("record");
    assert_eq!(record.current_spell, Some(SILENT));
    assert_eq!(record.last_power, None, "receiving is not casting");
}

#[test]
fn an_effect_keeps_the_power_it_was_made_under_when_a_delay_applies_it() {
    // The impact script makes an effect and applies it from a DelayCommand
    // (as the content's Burst of Speed does); the continuation also makes and
    // applies one of its own, made with no power in hand.
    let mut m = module();
    m.script(
        "syn_imp",
        vec![
            St::Local(call("EffectAttackDecrease", vec![E::I(1), E::I(0)])),
            d(
                "DelayCommand",
                vec![
                    E::F(0.1),
                    act(vec![
                        d(
                            "ApplyEffectToObject",
                            vec![E::I(1), E::Var(0), syn_creature(), E::F(60.0)],
                        ),
                        d(
                            "ApplyEffectToObject",
                            vec![
                                E::I(1),
                                call("EffectACDecrease", vec![E::I(1), E::I(0), E::I(0)]),
                                syn_creature(),
                                E::F(60.0),
                            ],
                        ),
                    ]),
                ],
            ),
        ],
    );
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    run(&mut world, 3 * ROUND_TICKS);
    let mut stamps: Vec<(&str, i32)> = world
        .effects_of(creature())
        .iter()
        .map(|e| (e.kind.constructor(), e.spell_id))
        .collect();
    stamps.sort_unstable();
    assert_eq!(
        stamps,
        vec![("EffectACDecrease", -1), ("EffectAttackDecrease", ZAP)],
        "made in the impact run: the power; made in the continuation: none"
    );
}

#[test]
fn an_empty_current_spell_is_not_written() {
    let text =
        serde_json::to_string(&cotoroid_core::powers::CasterRecord::default()).expect("json");
    assert!(!text.contains("current_spell"), "{text}");
}

// ---- the cause of a script visual (ADR-0062 V1) --------------------------------------

/// Every script visual and beam the events show, as (effect, spell, creator).
fn visual_causes(events: &[CoreEvent]) -> Vec<(i32, Option<i32>, Option<EntityId>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change:
                    PresentationChange::VisualEffectOnObject {
                        effect,
                        spell,
                        creator,
                        ..
                    }
                    | PresentationChange::VisualEffectAtLocation {
                        effect,
                        spell,
                        creator,
                        ..
                    }
                    | PresentationChange::Beam {
                        effect,
                        spell,
                        creator,
                        ..
                    },
                ..
            } => Some((*effect, *spell, *creator)),
            _ => None,
        })
        .collect()
}

/// `ApplyEffectToObject(nDuration, EffectVisualEffect(vfx), oTarget, fSeconds)`.
fn show_visual(duration: i32, vfx: i32, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![
            E::I(duration),
            call("EffectVisualEffect", vec![E::I(vfx), E::I(0)]),
            target,
            E::F(seconds),
        ],
    )
}

#[test]
fn a_powers_visuals_carry_the_power_and_its_caster_adr0062() {
    let mut m = module();
    let target = || call("GetSpellTargetObject", vec![]);
    m.script(
        "syn_imp",
        vec![
            // An instant visual on the target (shown, not kept), a lasting one
            // (kept: shown after its `EffectApplied`), a beam from the caster
            // and a visual at the target's place.
            show_visual(0, 1019, target(), 0.0),
            show_visual(1, 1020, target(), 6.0),
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectBeam", vec![E::I(2038), E::SelfObj, E::I(0), E::I(0)]),
                    target(),
                    E::F(0.0),
                ],
            ),
            d(
                "ApplyEffectAtLocation",
                vec![
                    E::I(0),
                    call("EffectVisualEffect", vec![E::I(1021), E::I(0)]),
                    call("GetLocation", vec![target()]),
                    E::F(0.0),
                ],
            ),
        ],
    );
    on_load(
        &mut m,
        vec![cast_at(pc(), ZAP, syn_creature(), false, false)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    let me = Some(player());
    let mut seen = visual_causes(&events);
    seen.sort_by_key(|v| v.0);
    assert_eq!(
        seen,
        vec![
            (1019, Some(ZAP), me),
            (1020, Some(ZAP), me),
            (1021, Some(ZAP), me),
            (2038, Some(ZAP), me),
        ]
    );
}

#[test]
fn a_visual_from_another_script_has_no_power_adr0062() {
    // The module's own script (no object), and a creature's command (the
    // creature, no power): a fake cast's gesture is not a cause either.
    let mut m = module();
    on_load(
        &mut m,
        vec![
            show_visual(0, 1019, syn_creature(), 0.0),
            d(
                "AssignCommand",
                vec![
                    pc(),
                    act(vec![
                        d(
                            "ActionCastFakeSpellAtObject",
                            vec![E::I(ZAP), syn_creature()],
                        ),
                        show_visual(0, 1005, syn_creature(), 0.0),
                    ]),
                ],
            ),
        ],
    );
    let mut world = load_with(&m, &spec(12), 0);
    let events = run(&mut world, ROUND_TICKS + 5);
    let mut seen = visual_causes(&events);
    seen.sort_by_key(|v| v.0);
    assert_eq!(seen, vec![(1005, None, Some(player())), (1019, None, None)]);
}

#[test]
fn an_instant_cast_resets_a_running_round_clock_to_1500_ms() {
    // The caster's round has 170 ticks left; the instant cast re-initiates it
    // with the instant cast's own 90 (the first game).
    let mut m = module();
    on_load(
        &mut m,
        vec![cast_at(pc(), THROW, syn_creature(), false, true)],
    );
    let mut world = load_with(&m, &spec(12), 0);
    world.test_set_round_clock(player(), 171);
    let (_, s) = until_started(&mut world, 5);
    assert_eq!(world.test_round_clock(player()), Some(s.0 + 90));
}

#[test]
fn a_power_without_a_range_is_marked_for_conversations() {
    // ADR-0047 amendment 8: it is listed, and a frontend can tell it from one to cast.
    const PERSUADE: i32 = 6;
    let mut world = load_with(&module(), &spec(20), 0);
    world.learn_power(player(), PERSUADE);
    world.learn_power(player(), MEND);
    let marked = |spell: i32| {
        let mut list = world.power_views(player()).into_iter();
        list.find(|p| p.spell == spell)
            .map(|p| (p.conversation, p.hostile))
    };
    assert_eq!(marked(PERSUADE), Some((true, false)));
    assert_eq!(marked(MEND), Some((false, false)));
}
