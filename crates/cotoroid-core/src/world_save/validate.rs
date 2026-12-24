// SPDX-License-Identifier: GPL-3.0-or-later

//! Semantic checks on a decoded save payload (audit B4).
//!
//! The container checks (digest, header, CSB decoding, the snapshot hash and
//! the re-encoding comparison) are all things the author of a save controls:
//! a hand-made save can carry a valid digest and a matching hash around a
//! world no run can produce. These checks refuse such a world with a clean
//! error before anything is rebuilt or run.
//!
//! Only what cannot occur in a world a run produced is refused. Entity
//! handles are deliberately not checked against the entity table: a record
//! may name an entity that has since been destroyed (a corpse that faded, a
//! creator whose effect outlived it), and the world reads every such handle
//! through a lookup that tolerates a missing entity (the sweep in
//! `tests/save_restore_malformed.rs` retargets every handle in a mid-fight
//! world without a panic).

use super::RestoreError;
use crate::world::World;

/// The largest tick a save may hold. A run would need 2^48 ticks (thousands
/// of years at any tick rate the protocol uses) to reach it; a tick near the
/// top of `u64` overflows the arithmetic on due ticks.
pub(crate) const MAX_SAVED_TICK: u64 = 1 << 48;

/// Refuses a decoded world (and every kept module in it) that no run can
/// produce.
pub(super) fn check(world: &World) -> Result<(), RestoreError> {
    let mut stack: Vec<(&World, String)> = vec![(world, String::from("the current world"))];
    while let Some((w, name)) = stack.pop() {
        check_one(w, &name)?;
        for (module, kept) in &w.transit.kept {
            stack.push((kept, format!("the kept module `{module}`")));
        }
    }
    Ok(())
}

fn check_one(world: &World, name: &str) -> Result<(), RestoreError> {
    if world.tick().0 > MAX_SAVED_TICK {
        return Err(RestoreError::Invalid(format!(
            "{name} is at a tick no run reaches"
        )));
    }
    if let Some(module) = &world.module
        && !module.walkmesh.is_consistent()
    {
        return Err(RestoreError::Invalid(format!(
            "the walkmesh of {name} names vertices, faces or cells that do not exist"
        )));
    }
    // (ADR-0031 amendment 29) The geometry is built from the recorded
    // placements of doors and placeables: each must be in the bounds every
    // position is held to.
    if let Some(module) = &world.module
        && module
            .blockers
            .iter()
            .filter_map(|b| b.placement.as_ref())
            .any(|(at, _)| !crate::world::in_bounds(at))
    {
        return Err(RestoreError::Invalid(format!(
            "a door or placeable of {name} is placed out of bounds"
        )));
    }
    Ok(())
}
