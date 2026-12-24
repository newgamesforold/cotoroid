// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines and effect types K1CP used that had no model
//! (ADR-0026 amendment 8, `specs/effects.md` section 13,
//! `specs/engine-actions.md` section 10). Synthetic
//! module and tables; every script is compiled by `Ncs::assemble`. No game
//! content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::effects::StateKind;
use cotoroid_core::effects::remaining::{ShieldRow, ShieldTable};
use cotoroid_core::{EffectKind, SavedEffects, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag, EntityId, Position, ScriptObject,
};

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d, s, tag};

const INSTANT: i32 = 0;
const TEMPORARY: i32 = 1;
const PERMANENT: i32 = 2;
const BLASTER: i32 = 4096;
const UNIVERSAL: i32 = 8;

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

/// Scripts a test runs by name on a chosen caller (`force_script`): they are
/// loaded because a door hook that never fires names them.
fn with_scripts(mut m: TestModule, scripts: Vec<(&str, &str, Vec<St>)>) -> TestModule {
    for (label, name, body) in scripts {
        m.script(name, body);
        m.hook("syn_d.utd", label, name);
    }
    m
}

fn run_as(world: &mut World, name: &str, who: EntityId) {
    let at = world.tick().0 + 1;
    assert!(
        world.force_script(at, name, ScriptObject::Entity(who)),
        "{name} is loaded"
    );
    idle(world, 3);
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn creature_obj() -> E {
    tag("SYN_CREATURE")
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn eff(name: &'static str, args: Vec<i32>) -> E {
    call(name, args.into_iter().map(E::I).collect())
}

fn kinds(world: &World, id: EntityId) -> Vec<Tag> {
    world.effects_of(id).iter().map(|e| e.kind.tag()).collect()
}

fn give(world: &mut World, id: EntityId, kind: EffectKind) -> Option<u64> {
    world.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None)
}

fn pos(world: &World, id: EntityId) -> Position {
    world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == id)
        .expect("entity")
        .position
}

fn dist_mm(a: Position, b: Position) -> i64 {
    let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
    i64::try_from(u64::try_from(dx * dx + dy * dy).unwrap_or(0).isqrt()).unwrap_or(0)
}

fn remaining(world: &World, key: &str) -> u64 {
    world
        .objects_stats()
        .remaining
        .get(key)
        .copied()
        .unwrap_or(0)
}

fn effect_count(world: &World, key: &str) -> u64 {
    world
        .effect_stats()
        .remaining
        .get(key)
        .copied()
        .unwrap_or(0)
}

fn shield_table() -> ShieldTable {
    ShieldTable::from_rows(vec![
        ShieldRow {
            damage_flags: BLASTER | 128,
            amount: 20,
            permanent: false,
            visual: None,
        },
        ShieldRow {
            damage_flags: BLASTER,
            amount: 5,
            permanent: true,
            visual: None,
        },
    ])
}

fn hit(world: &mut World, id: EntityId, amount: i32, damage_type: i32) {
    world.test_apply_effect(
        id,
        EffectKind::Damage {
            amount,
            damage_type,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
}

// ---- the routines -----------------------------------------------------------

#[test]
fn the_flag_and_default_routines_answer_and_count() {
    let body = vec![
        set(0, call("GetButtonMashCheck", vec![])),
        d("SetButtonMashCheck", vec![E::I(3)]),
        set(1, call("GetButtonMashCheck", vec![])),
        d("PauseGame", vec![E::I(1)]),
        set(2, call("IsCreditSequenceInProgress", vec![])),
        d("StartCreditSequence", vec![E::I(1)]),
        set(3, call("GetCheatCode", vec![E::I(7)])),
        // 2 hours is 7,200 seconds (provisional).
        set(
            4,
            E::EqI(
                Box::new(call(
                    "FloatToInt",
                    vec![call("HoursToSeconds", vec![E::I(2)])],
                )),
                Box::new(E::I(7_200)),
            ),
        ),
        // No caller object: -1.
        set(5, call("GetMetaMagicFeat", vec![])),
        d("DoSinglePlayerAutoSave", vec![]),
        d(
            "PlayVisualAreaEffect",
            vec![E::I(5), call("GetLocation", vec![pc()])],
        ),
        d("DuplicateHeadAppearance", vec![pc(), creature_obj()]),
        d("DuplicateHeadAppearance", vec![pc(), E::Invalid]),
        d("PauseGame", vec![E::I(0)]),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(0));
    assert_eq!(num(&world, "n1"), Some(3));
    assert_eq!(
        num(&world, "n2"),
        Some(0),
        "the credits are never in progress"
    );
    assert_eq!(num(&world, "n3"), Some(0));
    assert_eq!(num(&world, "n4"), Some(1));
    assert_eq!(num(&world, "n5"), Some(-1));
    for (key, n) in [
        ("StartCreditSequence:excluded", 1),
        ("IsCreditSequenceInProgress:excluded", 1),
        ("PauseGame:on", 1),
        ("PauseGame:off", 1),
        ("SetButtonMashCheck", 1),
        ("GetCheatCode", 1),
        ("HoursToSeconds", 1),
        ("GetMetaMagicFeat", 1),
        ("DoSinglePlayerAutoSave", 1),
        ("PlayVisualAreaEffect:counted", 1),
        ("DuplicateHeadAppearance:counted", 1),
        ("DuplicateHeadAppearance:invalid", 1),
    ] {
        assert_eq!(remaining(&world, key), n, "{key}");
    }
    assert_eq!(world.presentation_stats().count("visual_area_effect"), 1);
    let stats = world.script_stats().expect("scripts");
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
}

#[test]
fn yavin_hack_close_door_closes_an_open_door_with_its_hook() {
    let m = with_scripts(
        base(),
        vec![
            (
                "OnUnlock",
                "t_close",
                vec![d("YavinHackCloseDoor", vec![tag("SYN_DOOR")])],
            ),
            ("OnClosed", "t_closed", vec![set(0, E::I(1))]),
            (
                "OnDisarm",
                "t_not_door",
                vec![d("YavinHackCloseDoor", vec![creature_obj()])],
            ),
        ],
    );
    let mut world = load(&m, 0);
    idle(&mut world, 2);
    // Closed already: nothing.
    run_as(&mut world, "t_close", player());
    assert_eq!(remaining(&world, "YavinHackCloseDoor:not_open_door"), 1);
    assert_eq!(num(&world, "n0"), Some(0), "no hook ran");

    world.test_set_open(door(), true);
    assert!(world.interactable(door()).expect("door").open);
    let events = {
        let at = world.tick().0 + 1;
        assert!(world.force_script(at, "t_close", ScriptObject::Entity(player())));
        idle(&mut world, 5)
    };
    assert!(!world.interactable(door()).expect("door").open);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::OpenStateChanged { entity, open: false, by: Some(by), .. }
            if *entity == door() && *by == player()
    )));
    assert_eq!(num(&world, "n0"), Some(1), "OnClosed ran");
    assert_eq!(remaining(&world, "YavinHackCloseDoor:closed"), 1);

    run_as(&mut world, "t_not_door", player());
    assert_eq!(remaining(&world, "YavinHackCloseDoor:not_open_door"), 2);
}

#[test]
fn set_max_hit_points_sets_the_derived_maximum_and_the_current_points() {
    let body = vec![
        d("SetMaxHitPoints", vec![creature_obj(), E::I(35)]),
        d("SetMaxHitPoints", vec![creature_obj(), E::I(0)]),
        d("SetMaxHitPoints", vec![E::Invalid, E::I(9)]),
        d("SetMaxHitPoints", vec![tag("SYN_DOOR"), E::I(9)]),
        set(
            0,
            E::EqI(
                Box::new(call("GetMaxHitPoints", vec![creature_obj()])),
                Box::new(E::I(35)),
            ),
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(1));
    assert_eq!(hp(&world, creature()), 35);
    assert_eq!(
        world.derived(creature()).expect("derived").max_hit_points,
        35
    );
    assert_eq!(remaining(&world, "SetMaxHitPoints:set"), 1);
    assert_eq!(remaining(&world, "SetMaxHitPoints:bad_value"), 1);
    assert_eq!(remaining(&world, "SetMaxHitPoints:no_sheet"), 2);
    // A Constitution effect moves the derived maximum off the number the
    // script set, by its own adjustment: the sheet is set so the number holds.
    give(
        &mut world,
        creature(),
        EffectKind::AbilityIncrease {
            ability: 2,
            amount: 4,
        },
    );
    let with_con = world.derived(creature()).expect("derived").max_hit_points;
    assert!(with_con >= 35);
}

#[test]
fn the_battle_track_is_the_one_a_script_set() {
    let body = vec![
        set(
            0,
            call(
                "MusicBackgroundGetBattleTrack",
                vec![call("GetArea", vec![pc()])],
            ),
        ),
        d(
            "MusicBattleChange",
            vec![call("GetArea", vec![pc()]), E::I(7)],
        ),
        set(
            1,
            call(
                "MusicBackgroundGetBattleTrack",
                vec![call("GetArea", vec![pc()])],
            ),
        ),
        set(2, call("MusicBackgroundGetBattleTrack", vec![pc()])),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(num(&world, "n0"), Some(-1), "the synthetic area has none");
    assert_eq!(num(&world, "n1"), Some(7));
    assert_eq!(num(&world, "n2"), Some(-1), "not an area");
    assert_eq!(
        remaining(&world, "MusicBackgroundGetBattleTrack:not_area"),
        1
    );
}

#[test]
fn the_last_player_died_is_the_dead_player_character() {
    let m = with_scripts(
        base(),
        vec![(
            "OnUnlock",
            "t_lpd",
            vec![
                set(
                    0,
                    call("GetIsObjectValid", vec![call("GetLastPlayerDied", vec![])]),
                ),
                set(1, call("GetIsPC", vec![call("GetLastPlayerDied", vec![])])),
            ],
        )],
    );
    let mut world = load(&m, 0);
    idle(&mut world, 2);
    run_as(&mut world, "t_lpd", creature());
    assert_eq!(num(&world, "n0"), Some(0), "nobody has died");
    hit(&mut world, player(), 1_000, UNIVERSAL);
    idle(&mut world, 2);
    run_as(&mut world, "t_lpd", creature());
    assert_eq!(num(&world, "n0"), Some(1));
    assert_eq!(num(&world, "n1"), Some(1));
    // Two calls a run.
    assert_eq!(remaining(&world, "GetLastPlayerDied:found"), 2);
    assert_eq!(remaining(&world, "GetLastPlayerDied:none"), 2);
}

#[test]
fn the_movement_type_follows_the_state() {
    let m = with_scripts(
        base(),
        vec![(
            "OnUnlock",
            "t_move",
            vec![
                set(0, call("GetCreatureMovmentType", vec![pc()])),
                set(1, call("GetCreatureMovmentType", vec![creature_obj()])),
                set(2, call("GetCreatureMovmentType", vec![tag("SYN_DOOR")])),
                set(3, call("GetMetaMagicFeat", vec![])),
            ],
        )],
    );
    let mut world = load(&m, 0);
    idle(&mut world, 2);
    run_as(&mut world, "t_move", player());
    assert_eq!(num(&world, "n0"), Some(0), "MOVEMENT_SPEED_PC");
    assert_eq!(num(&world, "n1"), Some(4), "MOVEMENT_SPEED_NORMAL");
    assert_eq!(num(&world, "n2"), Some(1), "not a creature: immobile");
    assert_eq!(num(&world, "n3"), Some(0), "a caller object: no metamagic");
    give(&mut world, creature(), EffectKind::Entangle);
    run_as(&mut world, "t_move", player());
    assert_eq!(num(&world, "n1"), Some(1), "entangled: immobile");
}

// ---- force push ------------------------------------------------

#[test]
fn a_force_push_throws_its_target_away_and_holds_it_while_it_lasts() {
    let mut world = load(&base(), 0);
    let (a, b) = (pos(&world, player()), pos(&world, creature()));
    let before = dist_mm(a, b);
    let id = world
        .test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Temporary,
            120,
            Some(player()),
        )
        .expect("kept");
    let events = world.test_take_events();
    let after = dist_mm(pos(&world, player()), pos(&world, creature()));
    assert!(after > before, "thrown back: {before} -> {after}");
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EntityMoved { entity, .. } if *entity == creature()
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EffectApplied { kind: Tag::ForcePushed, effect, .. } if *effect == id
    )));
    assert_eq!(effect_count(&world, "push:moved"), 1);
    // Knocked down: held, with the knockdown pose.
    assert!(world.is_debilitated(creature()));
    // It gets up when the effect ends.
    idle(&mut world, 125);
    assert!(!world.is_debilitated(creature()));
    assert!(world.effects_of(creature()).is_empty());
}

#[test]
fn a_push_applied_as_instant_moves_its_target_and_is_not_kept() {
    let mut world = load(&base(), 0);
    let before = dist_mm(pos(&world, player()), pos(&world, creature()));
    let kept = world.test_apply_effect(
        creature(),
        EffectKind::State(StateKind::Pushed),
        EffectDuration::Instant,
        0,
        Some(player()),
    );
    assert_eq!(kept, None);
    assert!(world.effects_of(creature()).is_empty());
    assert!(dist_mm(pos(&world, player()), pos(&world, creature())) > before);
    assert!(!world.is_debilitated(creature()));
    // No creator: nothing to push from; the knockdown still holds.
    let mut world = load(&base(), 0);
    let here = pos(&world, creature());
    give(&mut world, creature(), EffectKind::State(StateKind::Pushed));
    assert_eq!(pos(&world, creature()), here);
    assert_eq!(effect_count(&world, "push:no_origin"), 1);
    assert!(world.is_debilitated(creature()));
}

#[test]
fn a_targeted_push_comes_from_the_location_in_the_script() {
    let body = vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(TEMPORARY),
            call(
                "EffectForcePushTargeted",
                vec![call("GetLocation", vec![pc()])],
            ),
            creature_obj(),
            E::F(2.0),
        ],
    )];
    let plain = load(&base(), 0);
    let before = dist_mm(pos(&plain, player()), pos(&plain, creature()));
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(kinds(&world, creature()), vec![Tag::ForcePushTargeted]);
    let after = dist_mm(pos(&world, player()), pos(&world, creature()));
    assert!(after > before, "{before} -> {after}");
    assert!(world.is_debilitated(creature()));
    assert_eq!(effect_count(&world, "EffectForcePushTargeted"), 1);
    // The ignore-the-line flag reaches the effect.
    let body = vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(TEMPORARY),
            call(
                "EffectForcePushTargeted",
                vec![call("GetLocation", vec![pc()]), E::I(1)],
            ),
            creature_obj(),
            E::F(2.0),
        ],
    )];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    let kind = world.effects_of(creature())[0].kind;
    assert!(matches!(
        kind,
        EffectKind::ForcePushTargeted {
            centre: Some(_),
            ignore_line: true
        }
    ));
}

#[test]
fn an_immunity_to_knockdown_stops_a_push() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::Immunity { immunity: 28 },
    )
    .expect("kept");
    let here = pos(&world, creature());
    assert!(
        world
            .test_apply_effect(
                creature(),
                EffectKind::State(StateKind::Pushed),
                EffectDuration::Temporary,
                60,
                Some(player()),
            )
            .is_none()
    );
    assert_eq!(pos(&world, creature()), here);
    assert!(!world.is_debilitated(creature()));
    assert_eq!(
        world
            .effect_stats()
            .not_applied
            .get("EffectForcePushed:immune"),
        Some(&1)
    );
}

#[test]
fn pushed_and_whirlwind_effects_save_and_restore() {
    let mut world = load(&base(), 0);
    world.test_apply_effect(
        creature(),
        EffectKind::State(StateKind::Pushed),
        EffectDuration::Temporary,
        600,
        Some(player()),
    );
    give(
        &mut world,
        player(),
        EffectKind::State(StateKind::Whirlwind),
    );
    give(
        &mut world,
        player(),
        EffectKind::ForcePushTargeted {
            centre: Some([100, -200]),
            ignore_line: true,
        },
    );
    let saved = world.saved_effects();
    let json = serde_json::to_string(&saved).expect("encodes");
    let back: SavedEffects = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, saved);
    let mut fresh = load(&base(), 0);
    assert_eq!(fresh.restore_effects(back), 0);
    assert_eq!(fresh.saved_effects(), saved);
    assert!(fresh.is_debilitated(creature()));
    assert!(fresh.is_debilitated(player()));
    for _ in 0..200 {
        world.step(&[]);
        fresh.step(&[]);
    }
    assert_eq!(world.saved_effects(), fresh.saved_effects());
    assert!(fresh.is_debilitated(creature()), "600 ticks outlast 200");
}

// ---- cues --------------------------------------------------------

#[test]
fn fizzle_resisted_and_lightsaber_throw_are_cues_that_are_never_kept() {
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(INSTANT),
                eff("EffectForceFizzle", vec![]),
                pc(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(INSTANT),
                call("EffectForceResisted", vec![creature_obj()]),
                pc(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(TEMPORARY),
                call("EffectLightsaberThrow", vec![creature_obj()]),
                pc(),
                E::F(3.0),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert!(world.effects_of(player()).is_empty(), "none is kept");
    assert_eq!(effect_count(&world, "EffectForceFizzle"), 1);
    assert_eq!(effect_count(&world, "EffectForceResisted"), 1);
    assert_eq!(effect_count(&world, "EffectLightsaberThrow"), 1);
    let applied = world.effect_stats().applied.clone();
    assert_eq!(applied.get("EffectForceFizzle"), Some(&1));
    assert_eq!(applied.get("EffectLightsaberThrow"), Some(&1));
    // The event carries what the frontend draws from.
    let mut w = load(&base(), 0);
    w.test_apply_effect(
        player(),
        EffectKind::LightsaberThrow {
            targets: [Some(creature()), None, None],
            advanced: 1,
        },
        EffectDuration::Instant,
        0,
        None,
    );
    let events = w.test_take_events();
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EffectApplied { kind: Tag::LightsaberThrow, values, .. }
            if values == &vec![i32::try_from(creature().index).unwrap(), -1, -1, 1]
    )));
    // Nothing of the game's own changed.
    assert_eq!(hp(&w, player()), hp(&load(&base(), 0), player()));
}

// ---- force shield --------------------------------------------------------

#[test]
fn a_force_shield_absorbs_the_types_of_its_row_up_to_its_points() {
    let mut world = load(&base(), 0);
    world.set_shield_table(shield_table());
    give(
        &mut world,
        creature(),
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    )
    .expect("kept");
    assert_eq!(
        world.effects_of(creature())[0].kind,
        EffectKind::ForceShield {
            shield: 0,
            mask: BLASTER | 128,
            remaining: 20,
            permanent: false
        },
        "the row is read when it is applied"
    );
    // Another damage type passes.
    hit(&mut world, creature(), 3, 1);
    assert_eq!(hp(&world, creature()), 17);
    // 12 of blaster is absorbed whole; 8 points are left.
    hit(&mut world, creature(), 12, BLASTER);
    assert_eq!(hp(&world, creature()), 17);
    assert!(matches!(
        world.effects_of(creature())[0].kind,
        EffectKind::ForceShield { remaining: 8, .. }
    ));
    // 12 more: 8 absorbed, 4 through, and the spent shield ends.
    hit(&mut world, creature(), 12, BLASTER);
    assert_eq!(hp(&world, creature()), 13);
    assert!(world.effects_of(creature()).is_empty());
    let events = world.test_take_events();
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EffectRemoved {
            reason: EffectEnd::Depleted,
            kind: Tag::ForceShield,
            ..
        }
    )));
    assert_eq!(world.effect_stats().damage_mitigated, 20);
}

#[test]
fn a_permanent_shield_row_never_runs_out_and_a_missing_row_is_refused() {
    let mut world = load(&base(), 0);
    give(
        &mut world,
        creature(),
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    );
    assert!(world.effects_of(creature()).is_empty(), "no table: refused");
    assert_eq!(
        world
            .effect_stats()
            .not_applied
            .get("EffectForceShield:no_row"),
        Some(&1)
    );
    world.set_shield_table(shield_table());
    assert!(
        give(
            &mut world,
            creature(),
            EffectKind::ForceShield {
                shield: 9,
                mask: 0,
                remaining: 0,
                permanent: false,
            },
        )
        .is_none(),
        "no such row"
    );
    give(
        &mut world,
        creature(),
        EffectKind::ForceShield {
            shield: 1,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    )
    .expect("kept");
    for _ in 0..4 {
        hit(&mut world, creature(), 30, BLASTER);
    }
    assert_eq!(hp(&world, creature()), 20);
    assert_eq!(world.effects_of(creature()).len(), 1);
    hit(&mut world, creature(), 4, 1);
    assert_eq!(hp(&world, creature()), 16);
}

#[test]
fn a_force_shield_comes_from_the_script_and_survives_a_save() {
    let body = vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(PERMANENT),
            eff("EffectForceShield", vec![0]),
            creature_obj(),
            E::F(0.0),
        ],
    )];
    let mut world = load(&with_load(base(), body), 0);
    world.set_shield_table(shield_table());
    // The load script ran before the table was set here: apply again.
    let _ = world.test_apply_effect(
        creature(),
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
        EffectDuration::Permanent,
        0,
        None,
    );
    hit(&mut world, creature(), 6, BLASTER);
    let saved = world.saved_effects();
    let json = serde_json::to_string(&saved).expect("encodes");
    let back: SavedEffects = serde_json::from_str(&json).expect("parses");
    let mut fresh = load(&base(), 0);
    fresh.set_shield_table(shield_table());
    assert_eq!(fresh.restore_effects(back), 0);
    assert!(matches!(
        fresh.effects_of(creature())[0].kind,
        EffectKind::ForceShield { remaining: 14, .. }
    ));
    hit(&mut fresh, creature(), 14, BLASTER);
    assert_eq!(hp(&fresh, creature()), 20);
    assert!(fresh.effects_of(creature()).is_empty());
}

// ---- body fuel, psychic static, deflection, confusion ----------------------------

#[test]
fn body_fuel_refills_the_force_points_at_each_round_reset_while_it_lasts() {
    let round = cotoroid_core::combat::ROUND_TICKS;
    let mut world = load(&base(), 0);
    let who = creature();
    world.test_set_points(who, 20, 4, 10);
    let fp = |w: &World| w.sheet(who).expect("sheet").force_points;
    // Applied as instant it is no lasting effect, so it does nothing.
    assert!(
        world
            .test_apply_effect(who, EffectKind::BodyFuel, EffectDuration::Instant, 0, None)
            .is_none()
    );
    assert_eq!((hp(&world, who), fp(&world)), (20, 4));
    assert_eq!(
        world
            .effect_stats()
            .not_applied
            .get("EffectBodyFuel:lasting_as_instant"),
        Some(&1)
    );
    // Lasting: nothing at once; at the round reset the ordinary points are
    // refilled to the maximum, and no hit points are taken.
    world
        .test_apply_effect(
            who,
            EffectKind::BodyFuel,
            EffectDuration::Temporary,
            400,
            None,
        )
        .expect("kept");
    assert_eq!(fp(&world), 4);
    idle(&mut world, round - 1);
    assert_eq!(fp(&world), 4, "not before the round reset");
    idle(&mut world, 1);
    assert_eq!((hp(&world, who), fp(&world)), (20, 10));
    assert_eq!(effect_count(&world, "body_fuel:refilled"), 1);
    // Temporary points stay on top of the refilled ordinary points.
    world
        .test_apply_effect(
            who,
            EffectKind::TemporaryForcePoints {
                amount: 5,
                remaining: 0,
            },
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    assert_eq!(fp(&world), 15);
    world.test_set_points(who, 20, 7, 10);
    idle(&mut world, round);
    assert_eq!(
        fp(&world),
        15,
        "ordinary 2 refilled to 10, plus 5 temporary"
    );
    // Gone (at 400 ticks), it refills nothing more.
    idle(&mut world, round);
    world.test_set_points(who, 20, 6, 10);
    idle(&mut world, 2 * round);
    assert!(fp(&world) < 15, "{}", fp(&world));
    assert_eq!(effect_count(&world, "body_fuel:refilled"), 2);
}

#[test]
fn a_new_force_shield_replaces_the_one_held() {
    let mut world = load(&base(), 0);
    world.set_shield_table(shield_table());
    let shield = |row: i32| EffectKind::ForceShield {
        shield: row,
        mask: 0,
        remaining: 0,
        permanent: false,
    };
    let first = give(&mut world, creature(), shield(0)).expect("kept");
    let second = give(&mut world, creature(), shield(1)).expect("kept");
    let held: Vec<(u64, EffectKind)> = world
        .effects_of(creature())
        .iter()
        .map(|e| (e.id, e.kind))
        .collect();
    assert_eq!(
        held,
        vec![(
            second,
            EffectKind::ForceShield {
                shield: 1,
                mask: BLASTER,
                remaining: 5,
                permanent: true
            }
        )]
    );
    let events = world.test_take_events();
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::EffectRemoved { effect, reason: EffectEnd::Removed, kind: Tag::ForceShield, .. }
            if *effect == first
    )));
    assert_eq!(effect_count(&world, "force_shield:replaced"), 1);
    // Another kind of effect is untouched by a new shield.
    give(&mut world, creature(), EffectKind::Confused).expect("kept");
    give(&mut world, creature(), shield(0)).expect("kept");
    assert_eq!(world.effects_of(creature()).len(), 2);
}

#[test]
fn a_confusion_is_kept_and_an_immunity_stops_it() {
    let mut world = load(&base(), 0);
    give(&mut world, player(), EffectKind::Confused);
    assert!(world.is_confused(player()));

    let mut world = load(&base(), 0);
    give(&mut world, player(), EffectKind::Immunity { immunity: 16 });
    assert!(give(&mut world, player(), EffectKind::Confused).is_none());
    assert!(!world.is_confused(player()));
}

#[test]
fn a_whirlwind_holds_like_a_state_effect() {
    let body = vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(TEMPORARY),
            eff("EffectWhirlWind", vec![]),
            creature_obj(),
            E::F(1.0),
        ],
    )];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(kinds(&world, creature()), vec![Tag::WhirlWind]);
    assert!(world.is_debilitated(creature()));
    // It ranks over a plain paralysis.
    give(
        &mut world,
        creature(),
        EffectKind::State(StateKind::Paralyze),
    );
    assert!(world.is_debilitated(creature()));
    idle(&mut world, 70);
    assert_eq!(kinds(&world, creature()), vec![Tag::Paralyze]);
}

#[test]
fn the_constructors_come_from_scripts_without_an_unmodelled_count() {
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(PERMANENT),
                eff("EffectPsychicStatic", vec![]),
                creature_obj(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                E::I(PERMANENT),
                eff("EffectBlasterDeflectionIncrease", vec![30]),
                creature_obj(),
                E::F(0.0),
            ],
        ),
        d(
            "ApplyEffectToObject",
            vec![
                // A lasting effect.
                E::I(TEMPORARY),
                eff("EffectBodyFuel", vec![]),
                creature_obj(),
                E::F(6.0),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 2);
    assert_eq!(
        kinds(&world, creature()),
        vec![
            Tag::PsychicStatic,
            Tag::BlasterDeflectionIncrease,
            Tag::BodyFuel
        ]
    );
    assert!(world.is_silenced(creature()));
    assert!(
        world.effect_stats().not_applied.is_empty(),
        "{:?}",
        world.effect_stats().not_applied
    );
}

#[test]
fn the_types_are_answered_by_get_effect_type_and_unmodelled_ones_are_the_rest() {
    use cotoroid_core::effects::kind::UNMODELLED_TYPES;
    let names: Vec<&str> = UNMODELLED_TYPES.iter().map(|(n, _)| *n).collect();
    // What content constructs is modelled, except the presentation types.
    for built in [
        "EffectForcePushed",
        "EffectForcePushTargeted",
        "EffectForceFizzle",
        "EffectForceResisted",
        "EffectForceShield",
        "EffectLightsaberThrow",
        "EffectWhirlWind",
        "EffectBodyFuel",
        "EffectPsychicStatic",
        "EffectBlasterDeflectionIncrease",
        "EffectConfused",
        // Kept on a creature when lasting.
        "EffectVisualEffect",
    ] {
        assert!(!names.contains(&built), "{built} is modelled");
    }
    // The rest: the beam (presentation), and the types no K1CP script
    // constructs (`ncs frequency --profile k1-patched` finds 0 sites).
    assert_eq!(
        names,
        vec![
            "EffectBeam",
            "EffectTimeStop",
            "EffectAreaOfEffect",
            "EffectForceJump",
            "EffectSpellLevelAbsorption",
            "EffectDispelMagicAll",
            "EffectDispelMagicBest",
        ]
    );
    let _ = Struct::new(0);
    let _ = Value::Byte(0);
}

#[test]
fn a_run_with_the_new_effects_is_deterministic() {
    let run = || {
        let mut w = load(&base(), 11);
        w.set_shield_table(shield_table());
        w.test_apply_effect(
            creature(),
            EffectKind::State(StateKind::Pushed),
            EffectDuration::Temporary,
            60,
            Some(player()),
        );
        give(
            &mut w,
            creature(),
            EffectKind::BlasterDeflectionIncrease { percent: 30 },
        );
        give(&mut w, player(), EffectKind::Confused);
        let mut events = Vec::new();
        events.extend(
            w.step(&[cmd(
                1,
                attack(creature(), cotoroid_protocol::QueueMode::Replace),
            )])
            .0,
        );
        events.extend(idle(&mut w, 600));
        (events, w.saved_effects(), hp(&w, creature()))
    };
    assert_eq!(run(), run());
}

#[test]
fn the_new_states_have_a_pose_a_rank_and_a_clip_the_frontend_keeps() {
    use cotoroid_core::effects::pose::{is_pose_clip, pose_candidates, pose_rank};
    assert_eq!(
        pose_candidates(StateKind::Pushed),
        ["knockdown", "dead", "paralyzed"]
    );
    assert_eq!(
        pose_candidates(StateKind::Whirlwind),
        ["whirlwind", "paralyzed"]
    );
    assert!(is_pose_clip("knockdown") && is_pose_clip("whirlwind"));
    for older in [
        StateKind::Choked,
        StateKind::Paralyze,
        StateKind::Stunned,
        StateKind::DroidStun,
        StateKind::Sleep,
        StateKind::Horrified,
    ] {
        assert!(pose_rank(StateKind::Pushed) > pose_rank(older));
        assert!(pose_rank(StateKind::Whirlwind) > pose_rank(StateKind::Pushed));
    }
}

#[test]
fn a_scripted_push_lands_at_once_and_its_delayed_damage_after_half_a_second() {
    // The thermal detonator's shape: an instant push now, 500 ms later the
    // damage (a synthetic script, nothing from the content).
    let body = vec![
        d(
            "ApplyEffectToObject",
            vec![
                E::I(INSTANT),
                call(
                    "EffectForcePushTargeted",
                    vec![call("GetLocation", vec![pc()])],
                ),
                creature_obj(),
                E::F(0.0),
            ],
        ),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                scripts_common::act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(INSTANT),
                        call("EffectDamage", vec![E::I(4), E::I(BLASTER)]),
                        creature_obj(),
                        E::F(0.0),
                    ],
                )]),
            ],
        ),
    ];
    let plain = load(&base(), 0);
    let before = dist_mm(pos(&plain, player()), pos(&plain, creature()));
    let mut world = load(&with_load(base(), body), 0);
    let hp0 = hp(&world, creature());
    idle(&mut world, 3);
    let pushed = dist_mm(pos(&world, player()), pos(&world, creature()));
    assert!(pushed > before, "pushed at once: {before} -> {pushed}");
    assert_eq!(hp(&world, creature()), hp0, "no damage yet");
    idle(&mut world, 22);
    assert_eq!(hp(&world, creature()), hp0, "still none at about 0.4 s");
    idle(&mut world, 15);
    assert_eq!(hp(&world, creature()), hp0 - 4, "the damage after 0.5 s");
}

/// `DoSinglePlayerAutoSave` asks the host to autosave (ADR-0058): one
/// `AutoSaveRequested` per call, and none without a call.
#[test]
fn do_single_player_auto_save_emits_an_event_per_call() {
    let body = vec![
        d("DoSinglePlayerAutoSave", vec![]),
        d("DoSinglePlayerAutoSave", vec![]),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let events = idle(&mut world, 3);
    let n = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::AutoSaveRequested { .. }))
        .count();
    assert_eq!(n, 2, "{events:?}");
    assert_eq!(remaining(&world, "DoSinglePlayerAutoSave"), 2);

    let mut quiet = load(&with_load(base(), vec![]), 0);
    assert!(
        !idle(&mut quiet, 3)
            .iter()
            .any(|e| matches!(e, CoreEvent::AutoSaveRequested { .. }))
    );
}
