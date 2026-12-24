// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic authored reaction content must survive save restoration and
//! participate in content identity, including with script execution disabled.

use crate::combat_common;
use crate::scripts_common;

use combat_common::{attack, cmd, creature, module, player};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{
    RestoreContext, RestoreError, SaveInfo, restore_world, save_world,
};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_protocol::{CoreEvent, QueueMode};
use scripts_common::TestModule;

fn authored_module() -> TestModule {
    let mut m = module();
    m.file(
        "animations.2da",
        b"2DA V2.0\n\n name\n0 g8a1\n1 g8g1\n2 g8d1\n".to_vec(),
    );
    // Deliberately choose a damage reaction different from the generic g8d1.
    m.file(
        "combatanimations.2da",
        b"2DA V2.0\n\n hits damage8 dodge8\n0 1 1 1\n".to_vec(),
    );
    m
}

fn world(m: &TestModule, mode: ScriptMode) -> World {
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("synthetic world loads")
    .world
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("authored reactions"),
        driver: None,
        mod_set: None,
    }
}

#[test]
fn restored_authored_catalog_reproduces_combat_with_and_without_scripts() {
    for mode in [ScriptMode::Strict, ScriptMode::Off] {
        let m = authored_module();
        let mut original = world(&m, mode);
        let mut saved = save_world(&original, &info()).expect("save");
        let mut manager = m.manager();
        let mut restored = restore_world(
            &saved,
            RestoreContext {
                manager: &mut manager,
                profile: "synthetic",
                talk: None,
                module_source: None,
            },
        )
        .expect("restore")
        .world;
        assert_eq!(
            without_debug(
                &save_world(&restored, &info())
                    .expect("resave")
                    .to_bytes()
                    .unwrap()
            ),
            without_debug(&saved.to_bytes().unwrap())
        );
        // Combat commands require the script action runtime; the Off case
        // still proves reattachment happened before the loader's early return.
        if mode == ScriptMode::Off {
            assert_eq!(original.step(&[]), restored.step(&[]));
            continue;
        }
        original.force_combat_rolls(&[20, 1]);
        restored.force_combat_rolls(&[20, 1]);
        let commands = [cmd(1, attack(creature(), QueueMode::Replace))];
        let first = original.step(&commands);
        assert_eq!(first, restored.step(&commands));
        assert!(
            first.0.iter().any(|event| matches!(event,
                CoreEvent::CombatRoundVisual { attacker, reaction: Some(reaction), .. }
                    if *attacker == player() && reaction.clip == "g8g1"
            )),
            "must exercise the authored mapping rather than the generic fallback: {:?}",
            first.0
        );
        for _ in 0..100 {
            assert_eq!(original.step(&[]), restored.step(&[]));
        }
    }
}

#[test]
fn restore_rejects_changed_or_removed_authored_catalog() {
    for replacement in [
        b"2DA V2.0\n\n hits damage8 dodge8\n0 1 2 1\n".as_slice(),
        b"2DA V2.0\n\n hits damage8 dodge8\n".as_slice(),
        b"malformed synthetic table".as_slice(),
    ] {
        let mut m = authored_module();
        let original = world(&m, ScriptMode::Strict);
        let saved = save_world(&original, &info()).expect("save");
        m.file("combatanimations.2da", replacement.to_vec());
        let mut manager = m.manager();
        let result = restore_world(
            &saved,
            RestoreContext {
                manager: &mut manager,
                profile: "synthetic",
                talk: None,
                module_source: None,
            },
        );
        assert!(
            matches!(
                result,
                Err(RestoreError::Content {
                    what: "combat animations",
                    ..
                })
            ),
            "changed or unavailable effective mappings must be rejected"
        );
    }
    let original = world(&authored_module(), ScriptMode::Strict);
    let saved = save_world(&original, &info()).expect("save");
    // The base synthetic module genuinely lacks both animation 2DAs.
    let mut manager = module().manager();
    let result = restore_world(
        &saved,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    );
    assert!(matches!(
        result,
        Err(RestoreError::Content {
            what: "combat animations",
            ..
        })
    ));
}
