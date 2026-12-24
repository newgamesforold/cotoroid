// SPDX-License-Identifier: GPL-3.0-or-later

//! Restoring a Cotoroid save whose payload is hand-made (audit B4).
//!
//! The container checks (digest, header, hash) are the author's to satisfy,
//! so this target does not fight them: it mutates the integers of a valid
//! synthetic payload, forges the header around the result
//! (`forge_save_for_tests`, which validates the payload as the production
//! restore does) and runs the production `restore_world` on it. A restored
//! world is then told to walk and stepped. Refusals are fine; a panic is not.

#![no_main]

#[path = "../../crates/cotoroid-core/tests/save_mutate_common/mod.rs"]
mod mutate;

use std::sync::OnceLock;

use cotoroid_core::load_module;
use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::world_save::{
    RestoreContext, SaveInfo, forge_save_for_tests, restore_world, save_world,
};
use cotoroid_protocol::{Command, CommandId, CoreCommand, Position};
use libfuzzer_sys::fuzz_target;

const PROFILE: &str = "synthetic";

fn base() -> &'static Vec<u8> {
    static BASE: OnceLock<Vec<u8>> = OnceLock::new();
    BASE.get_or_init(|| {
        let manager = synthetic::manager().expect("synthetic manager");
        let mut world = load_module(&manager, SYNTHETIC_MODULE, 1)
            .expect("loads")
            .world;
        for _ in 0..5 {
            let _ = world.step(&[]);
        }
        let info = SaveInfo {
            profile: PROFILE.into(),
            start: String::new(),
            driver: None,
        };
        save_world(&world, &info).expect("saves").payload
    })
}

/// Applies the edits the input describes: records of 2 bytes (which
/// integer, modulo the count), 1 byte (what to do) and 4 bytes (a value).
fn mutated(data: &[u8]) -> Vec<u8> {
    let mut payload = base().clone();
    for rec in data.chunks_exact(7).take(8) {
        let which = usize::from(u16::from_le_bytes([rec[0], rec[1]]));
        let value = u32::from_le_bytes([rec[3], rec[4], rec[5], rec[6]]);
        // Walked again after each edit: a rewritten varint moves the rest.
        let walked = mutate::walk_payload(&payload);
        payload = match rec[2] % 5 {
            0 if !walked.uints.is_empty() => mutate::set_uint(
                &payload,
                &walked.uints,
                which % walked.uints.len(),
                u64::from(value),
            ),
            1 if !walked.uints.is_empty() => mutate::set_uint(
                &payload,
                &walked.uints,
                which % walked.uints.len(),
                u64::from(value) << 32 | u64::from(value),
            ),
            2 if !walked.ints.is_empty() => mutate::set_int(
                &payload,
                &walked.ints,
                which % walked.ints.len(),
                i64::from(value as i32),
            ),
            3 if !walked.ids.is_empty() => {
                mutate::retarget(&payload, &walked.ids, which % walked.ids.len(), value, 0)
            }
            4 if !walked.uints.is_empty() => mutate::set_uint(
                &payload,
                &walked.uints,
                which % walked.uints.len(),
                u64::MAX,
            ),
            _ => payload,
        };
    }
    payload
}

fuzz_target!(|data: &[u8]| {
    let payload = mutated(data);
    let Ok(save) = forge_save_for_tests(&payload, PROFILE) else {
        return;
    };
    let mut manager = synthetic::manager().expect("synthetic manager");
    let Ok(restored) = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    ) else {
        return;
    };
    let mut world = restored.world;
    let walk: Vec<Command> = world
        .snapshot()
        .entities
        .iter()
        .zip(1u64..)
        .map(|(e, n)| {
            Command::new(
                CommandId(n),
                CoreCommand::MoveIntent {
                    entity: e.id,
                    target: Position::new(1_000, 2_500, 0),
                },
            )
        })
        .collect();
    let _ = world.step(&walk);
    for _ in 0..10 {
        let _ = world.step(&[]);
    }
});
