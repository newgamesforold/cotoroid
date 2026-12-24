// SPDX-License-Identifier: GPL-3.0-or-later

//! The thrown lightsaber's effect (ADR-0028
//! amendment 7). Every number is **provisional**.
//!
//! * **Chaining.** `EffectLightsaberThrow(oTarget1, oTarget2, oTarget3, ...)`
//!   names its targets: the content's impact script picks them. The first is
//!   the primary; the engine keeps at most two more of them, each a living
//!   creature other than the thrower and the primary, not hostile to the
//!   primary, within [`CHAIN_RANGE_MM`] of it. Any other is dropped from the
//!   cue (the saved list of the event holds the survivors in order, the
//!   empty places last). Nothing names a power, script or creature.
//! * **The marker.** A saber throw puts a timed marker effect on its caster,
//!   [`MARKER_MS`] long ([`World::apply_throw_marker`]), kept like any
//!   timed effect. The marker names no target.
//!
//! The thrown saber's damage stays the script's own effects.

use cotoroid_protocol::{EffectDuration, EntityId};

use super::{Effect, EffectKind};
use crate::faction::{Hostility, hostility};
use crate::world::World;

/// **Provisional**: the extra targets of a chained throw lie within
/// this of the primary target (5.0 m).
pub const CHAIN_RANGE_MM: i64 = 5_000;
/// The most extra targets of a chained throw.
pub const MAX_CHAINED: usize = 2;
/// How long the caster marker lasts (3.0 s).
pub const MARKER_MS: i64 = 3_000;

impl World {
    /// The targets of a thrown saber as the engine keeps them (see the
    /// module docs): the primary as given, then the extras that qualify, in
    /// order, at most [`MAX_CHAINED`].
    pub(crate) fn chained_throw_targets(
        &self,
        thrower: EntityId,
        targets: [Option<EntityId>; 3],
    ) -> [Option<EntityId>; 3] {
        let mut kept = [None; 3];
        kept[0] = targets[0];
        let Some(primary) = targets[0].filter(|p| self.entities.contains_key(p)) else {
            return kept;
        };
        let Some(origin) = self.entities.get(&primary).map(|e| e.position) else {
            return kept;
        };
        let mut n = 0;
        for extra in targets[1..].iter().flatten().copied() {
            if n >= MAX_CHAINED {
                break;
            }
            if extra == thrower
                || extra == primary
                || kept[1..].contains(&Some(extra))
                || self.sheet(extra).is_none()
                || self.is_dead(extra)
                || hostility(self, primary, extra) == Hostility::Hostile
            {
                continue;
            }
            let Some(at) = self.entities.get(&extra).map(|e| e.position) else {
                continue;
            };
            let (dx, dy, dz) = (
                i128::from(at.x_mm - origin.x_mm),
                i128::from(at.y_mm - origin.y_mm),
                i128::from(at.z_mm - origin.z_mm),
            );
            if dx * dx + dy * dy + dz * dz > i128::from(CHAIN_RANGE_MM) * i128::from(CHAIN_RANGE_MM)
            {
                continue;
            }
            n += 1;
            kept[n] = Some(extra);
        }
        kept
    }

    /// Puts the timed caster marker on `caster`, for the power
    /// `spell`. Returns its effect id, `None` for a caster without a sheet.
    pub(crate) fn apply_throw_marker(&mut self, caster: EntityId, spell: i32) -> Option<u64> {
        self.sheet(caster)?;
        let now = self.tick().0;
        let ticks = crate::powers::ms_to_ticks(MARKER_MS);
        let kind = EffectKind::LightsaberThrow {
            targets: [None; 3],
            advanced: 0,
        };
        let sub_type = self.script_constant("SUBTYPE_MAGICAL", 8);
        self.effects.next_id = self.effects.next_id.saturating_add(1);
        let id = self.effects.next_id;
        let expires = Some(now.saturating_add(ticks));
        self.effects.lists.entry(caster).or_default().push(Effect {
            id,
            kind,
            creator: Some(caster),
            spell_id: spell,
            duration: EffectDuration::Temporary,
            expires,
            sub_type,
            link: None,
            source: None,
            applied: now,
            icon: None,
        });
        self.note_applied(
            caster,
            id,
            kind,
            Some(caster),
            spell,
            EffectDuration::Temporary,
            expires,
        );
        Some(id)
    }
}
