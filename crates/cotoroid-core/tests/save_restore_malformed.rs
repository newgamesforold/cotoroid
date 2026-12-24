// SPDX-License-Identifier: GPL-3.0-or-later

//! Restoring malformed Cotoroid saves (audit B4): a payload whose entity ids
//! name nothing must be refused with a clean error, never a panic, and a
//! restored world must run. The saves are built here from a synthetic world;
//! nothing comes from game content.

use crate::combat_common;
use crate::save_mutate_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{
    RestoreContext, RestoreError, SaveInfo, forge_save_for_tests, restore_world, save_world,
};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_protocol::{Command, CommandId, CoreCommand, Position, QueueMode};
use cotoroid_resources::ResourceManager;
use save_mutate_common::{entity_id_spans, retarget, set_uint, uint_value, walk_payload};
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

const PROFILE: &str = "synthetic";

// ---- scripts, continuations, a cast, a timed effect and combat rounds -------------

/// Spell 0 of the powers fixture: hostile, 5 points, 90 ticks.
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
        &[&[
            "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_imp", "170", "1330",
            "0", "hand", "1",
        ]],
    )
    .to_binary()
    .expect("2da")
}

/// The impact script: 3 damage, an attack penalty for 6 s, and a
/// `DelayCommand` continuation that writes a global.
fn impact_script() -> Vec<St> {
    let target = || call("GetSpellTargetObject", vec![]);
    vec![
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
            "DelayCommand",
            vec![
                E::F(2.5),
                act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])]),
            ],
        ),
    ]
}

/// The combat module with spell 0, a module-load script that makes the
/// player cast it at the creature and queues a 4 s continuation, and a
/// creature heartbeat.
fn powers_module() -> TestModule {
    let mut m = combat_common::module();
    m.file("spells.2da", spells_2da());
    m.script("syn_imp", impact_script());
    m.script(
        "syn_sv_load",
        vec![
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d(
                        "ActionCastSpellAtObject",
                        vec![
                            E::I(0),
                            tag("SYN_CREATURE"),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                            E::I(0),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(4.0),
                    act(vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(4)])]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_sv_load");
    m.script(
        "syn_sv_beat",
        vec![d(
            "SetGlobalBoolean",
            vec![s("syn_flag"), call("Random", vec![E::I(2)])],
        )],
    );
    m.hook("syn_c.utc", "ScriptHeartbeat", "syn_sv_beat");
    m
}

fn powers_world(m: &TestModule, seed: u64) -> World {
    let spec = PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
    .with_force(vec![0], 20);
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        seed,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world
}

fn manager_for_restore(m: &TestModule) -> ResourceManager {
    m.manager()
}

/// The payload of a mid-fight world: scripts, a cast, a timed effect, a
/// continuation and combat rounds are live.
fn fight_payload() -> (TestModule, Vec<u8>) {
    let m = powers_module();
    let mut world = powers_world(&m, 3);
    for t in 1..=260u64 {
        let _ = world.step(&fight_script(t));
    }
    let info = SaveInfo {
        profile: PROFILE.into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let save = save_world(&world, &info).expect("saves");
    (m, save.payload)
}

/// Forges a save around `payload`, restores it and steps the result.
/// `Ok(())` for a refusal or a world that runs; a panic is the caller's.
fn restore_and_run(m: &TestModule, payload: &[u8]) -> Result<(), RestoreError> {
    let save = forge_save_for_tests(payload, PROFILE)?;
    let mut manager = manager_for_restore(m);
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    )?
    .world;
    // Every entity is told to walk, so the walkmesh is queried.
    let ids: Vec<_> = restored.snapshot().entities.iter().map(|e| e.id).collect();
    let walk: Vec<Command> = ids
        .iter()
        .zip(1u64..)
        .map(|(&entity, n)| {
            Command::new(
                CommandId(n),
                CoreCommand::MoveIntent {
                    entity,
                    target: Position::new(1_000, 2_500, 0),
                },
            )
        })
        .collect();
    let _ = restored.step(&walk);
    for _ in 0..20 {
        let _ = restored.step(&[]);
    }
    let _ = restored.snapshot();
    Ok(())
}

fn assert_invalid(result: Result<(), RestoreError>, what: &str) {
    match result {
        Err(RestoreError::Invalid(_)) => {}
        other => panic!("{what}: expected a refusal as invalid, got {other:?}"),
    }
}

/// The payload of the plain synthetic module's world (a walkmesh, creatures,
/// doors and placeables), saved at tick 5.
fn module_payload() -> (TestModule, Vec<u8>) {
    let m = combat_common::module();
    let mut world = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        1,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec::default(),
    )
    .expect("loads")
    .world;
    for _ in 0..5 {
        let _ = world.step(&[]);
    }
    let info = SaveInfo {
        profile: PROFILE.into(),
        origin: cotoroid_core::world_save::RunOrigin::default(),
        driver: None,
        mod_set: None,
    };
    (m, save_world(&world, &info).expect("saves").payload)
}

/// The unsigned integers of the payload that sit in the named field.
fn uints_in(payload: &[u8], field: &str) -> Vec<usize> {
    let walked = walk_payload(payload);
    walked
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| f.as_str() == field)
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn an_unmutated_save_restores_and_runs() {
    let (m, payload) = module_payload();
    restore_and_run(&m, &payload).expect("the plain save restores");
    let (m, payload) = fight_payload();
    restore_and_run(&m, &payload).expect("the fight save restores");
}

#[test]
fn a_tick_no_run_reaches_is_refused() {
    // A mid-fight world at tick 260 whose tick is rewritten to the top of
    // u64: the first combat round adds to it and overflowed.
    let (m, payload) = fight_payload();
    let walked = walk_payload(&payload);
    let which = uints_in(&payload, "tick")
        .into_iter()
        .find(|&i| uint_value(&payload, walked.uints[i]) == 260)
        .expect("the world's tick");
    let mutated = set_uint(&payload, &walked.uints, which, u64::MAX);
    assert_invalid(restore_and_run(&m, &mutated), "a tick at the top of u64");
}

#[test]
fn the_payload_holds_no_walkmesh_to_corrupt() {
    // (ADR-0031 amendment 29) The geometry is built from the profile on
    // restore: no face, neighbour or grid cell is read from a save.
    let (_, payload) = module_payload();
    for field in ["neighbours", "cells", "tris"] {
        assert!(uints_in(&payload, field).is_empty(), "{field} is saved");
    }
}

#[test]
fn a_door_or_placeable_placed_out_of_bounds_is_refused() {
    use cotoroid_save::native::{CsbValue, csb};
    let (m, payload) = module_payload();
    let mut tree = csb::to_value(&payload).expect("decodes");
    let Some(CsbValue::Some(module)) = tree.path_mut(&["world", "module"]) else {
        panic!("a module");
    };
    let Some(CsbValue::Seq(blockers)) = module.field_mut("blockers") else {
        panic!("the module records its doors and placeables");
    };
    let placement = blockers
        .iter_mut()
        .find_map(|b| match b.field_mut("placement") {
            Some(CsbValue::Some(p)) => Some(p),
            _ => None,
        })
        .expect("a placed blocker");
    let CsbValue::Seq(pair) = placement.as_mut() else {
        panic!("(position, facing)");
    };
    pair[0].set_field("x_mm", CsbValue::I(i64::MAX / 2));
    let mutated = csb::from_value(&tree).expect("encodes");
    assert_invalid(restore_and_run(&m, &mutated), "a blocker out of bounds");
}

/// Dangling handles are not refused (a destroyed entity can stay named in a
/// record) but must never panic: every handle in a mid-fight world, pointed
/// at nothing, at the world's first entity and at a stale generation.
#[test]
fn a_handle_that_names_no_entity_never_panics() {
    let (m, payload) = fight_payload();
    let spans = entity_id_spans(&payload);
    assert!(spans.len() > 20, "{} handles", spans.len());
    for which in 0..spans.len() {
        for (i, g) in [(9_999u32, 0u32), (u32::MAX, u32::MAX), (1, 5), (0, 0)] {
            let mutated = retarget(&payload, &spans, which, i, g);
            // Refused or restored and run: both are clean.
            let _ = restore_and_run(&m, &mutated);
        }
    }
}

/// Reads (never writes) every `.cotsav` in the folder named by
/// `COTOROID_SAVES_DIR` and runs the restore's semantic checks on each.
/// Saves of another protocol version are refused by the restore before the
/// payload is read, so they are counted apart.
#[test]
#[ignore = "reads the private saves folder; set COTOROID_SAVES_DIR"]
fn every_cotoroid_save_passes_the_semantic_checks() {
    let Some(dir) = std::env::var_os("COTOROID_SAVES_DIR") else {
        panic!("set COTOROID_SAVES_DIR");
    };
    let (mut current, mut other_protocol, mut unreadable, mut refused) = (0, 0, 0, Vec::new());
    for entry in std::fs::read_dir(dir).expect("the folder reads") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("cotsav") {
            continue;
        }
        let Ok(save) = cotoroid_save::native::NativeSave::read(&path) else {
            unreadable += 1;
            continue;
        };
        if save.header.protocol_version != cotoroid_protocol::PROTOCOL_VERSION {
            other_protocol += 1;
            continue;
        }
        match cotoroid_core::world_save::check_payload(&save) {
            Ok(()) => current += 1,
            Err(e) => refused.push(format!("{}: {e}", path.display())),
        }
    }
    eprintln!(
        "passed {current}, other protocol {other_protocol}, unreadable {unreadable}, newly refused {}",
        refused.len()
    );
    assert!(refused.is_empty(), "{refused:#?}");
}

/// The player attacks the creature at tick 200.
fn fight_script(t: u64) -> Vec<Command> {
    match t {
        200 => vec![combat_common::cmd(
            1,
            combat_common::attack(combat_common::creature(), QueueMode::Replace),
        )],
        _ => Vec::new(),
    }
}
