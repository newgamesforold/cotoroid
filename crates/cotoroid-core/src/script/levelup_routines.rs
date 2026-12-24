// SPDX-License-Identifier: GPL-3.0-or-later

//! The level-up routines (ADR-0026 amendment 1, `specs/creature.md` section
//! 8), bound by name and signature with the core's other world routines
//! (registered from `routines.rs`).
//!
//! `ShowLevelUpGUI` (1 K1CP call site) brings up the level-up screen for
//! the player when it has gained enough experience. The core has no screen:
//! it answers TRUE exactly when the player has a pending level (the screen
//! "was brought up"), counts the call, and leaves the level to the frontend's
//! `LevelUp` command or the run's automatic policy. A script does
//! not wait for the screen in the original either.
//!
//! `AddMultiClass` (4 K1CP call sites) is the class change to
//! Jedi: it names the class the next level-up is taken in.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};
use cotoroid_protocol::ScriptObject;

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the routines (K1
/// `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("ShowLevelUpGUI", I, &[], show_level_up_gui),
    ("AddMultiClass", Void, &[I, O], add_multi_class),
];

/// `ShowLevelUpGUI()`: TRUE when the player has a pending level.
fn show_level_up_gui(w: &mut World, _c: ActionCall<'_>) -> R {
    let pending = w.player().is_some_and(|p| w.pending_level(p).is_some());
    let stats = &mut w.levelup.stats;
    stats.gui_calls += 1;
    stats.gui_pending += u64::from(pending);
    Ok(HostValue::Int(i32::from(pending)))
}

/// `AddMultiClass(nClassType, oSource)` (the declaration says only "add a new
/// class to any creature object"): the class joins the creature's list at
/// class level 0, with the experience for a level (`World::add_multi_class`).
/// A call that cannot apply (not a
/// creature, not a class a character can take, a fourth class) changes
/// nothing and is counted.
fn add_multi_class(w: &mut World, c: ActionCall<'_>) -> R {
    let class = match c.args.first() {
        Some(HostValue::Int(v)) => *v,
        _ => return Ok(HostValue::Void),
    };
    let target = match c.args.get(1) {
        Some(HostValue::Object(o)) => objects::decode(*o).filter(|o| w.object_exists(*o)),
        _ => None,
    };
    match target {
        Some(ScriptObject::Entity(id)) => {
            // Counted by the call; an ignored call changes nothing.
            let _ = w.add_multi_class(id, class);
        }
        _ => {
            *w.levelup
                .stats
                .class_changes
                .entry("ignored:not_a_creature".to_owned())
                .or_insert(0) += 1;
        }
    }
    Ok(HostValue::Void)
}
