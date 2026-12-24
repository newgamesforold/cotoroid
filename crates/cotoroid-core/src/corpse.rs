// SPDX-License-Identifier: GPL-3.0-or-later

//! Bodies that fade (ADR-0025 amendment 6, `specs/items.md` section 13).
//!
//! # The rule
//!
//! A creature that dies in play is not a permanent object. A **fade** job
//! (`Job::Fade`) is queued at its death for [`CORPSE_REMOVAL_TICKS`] (60 s)
//! after it, or the end of its death animation if that is later (ADR-0025 amendment 20). The body is the real creature all that
//! time; from its removal on neither the area listing nor a tag query finds
//! it. The original removes an ordinary corpse about three game seconds after
//! death (observed in the original game); content that waited for that is fixed in content
//! (Cotoroid Fixes, ADR-0063: the Ebon Hawk ramp, FIX-001), never here. A
//! creature whose `appearance.2da` row sets `destroyobjectdelay` is no
//! exception (the original removes it after that many seconds, but Cotoroid
//! keeps 60 s for every body, ADR-0025 amendment 21).
//!
//! What is seen follows the core: at the removal a `FadeOut` presentation
//! change with no hold (`hold_ticks` 0) is announced and the frontend fades
//! the body out where it lay over a second and a half, as its bag appears.
//!
//! When the fade job falls due:
//!
//! * a creature that is no longer dead (raised), no longer exists, is the
//!   player, a party member or a companion of the party table (an
//!   available NPC, in the party or not) is left alone;
//! * a creature that a script marked not destroyable (`SetIsDestroyable`
//!   with `FALSE`, [`crate::script::CorpseFlags`]) stays, as does one whose
//!   body-bag row has the `corpse` flag (the rancor and krayt rows of
//!   `bodybag.2da`: the body itself is the remains);
//! * the owner or current speaker of a running conversation waits (the job
//!   is queued again [`CORPSE_RECHECK_TICKS`] later);
//! * otherwise the body fades: it is destroyed (`EntityDestroyed`), and a
//!   body that carried a pack leaves a **body bag** where it lay, a
//!   placeable container (the floor container of ADR-0025 amendment 5) that
//!   holds the pack and is destroyed once empty. What the creature wears goes
//!   with the body.
//!
//! The bag's look is content: the creature's `appearance.2da` row names a
//! row of `bodybag.2da` (`body_bag`), whose `appearance` is a row of
//! `placeables.2da`, whose `modelname` is the model. The tables are read at
//! module load ([`BodyBagTable`]); a profile without them still fades the
//! body and still makes the bag, with no model.
//!
//! # What a script finds (KotOR I, ADR-0025 amendment 32)
//!
//! The original removes an ordinary body `destroyobjectdelay` seconds after
//! the death (3 s when the cell is blank); Cotoroid keeps it for 60 s. Where
//! `GameTraits::script_queries_skip_removed_bodies` holds, the script
//! queries that look an object up or list objects (`GetObjectByTag`,
//! `GetNearestObjectByTag`, `GetNearestObject`, `GetNearestCreature`) skip a
//! body from the moment the original would have removed it
//! ([`World::body_is_gone_to_scripts`]), so a script that counts creatures
//! does not count bodies. Only those queries change: the body is still
//! lootable and usable, an object id a script holds stays valid, and the
//! real removal, fade and bag are as above. The moment comes from the death
//! (the fade job's due tick less the 60 s) and the appearance row, so nothing
//! new is saved.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EntityId, EntityKind, PlayContext, ScriptObject};

use crate::script::Job;
use crate::world::World;

/// Time from a death to the removal of the creature: 60 s (the
/// original's is about 3 s). Never before
/// the death animation ends, so the body the frontend fades is lying down.
pub const CORPSE_REMOVAL_TICKS: u64 = 3600;

/// From the start of a body's removal to the appearance of its bag: 500 ms
/// (ADR-0025 amendment 31).
pub const BODY_BAG_DELAY_TICKS: u64 = 30;

/// How long a body that must wait (its conversation is running) is left
/// before the fade is tried again: 1 s.
pub const CORPSE_RECHECK_TICKS: u64 = 60;

/// One row of `bodybag.2da`, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyBagRow {
    /// The model of the bag (`placeables.2da` `modelname` of the row's
    /// `appearance`, lowercase); `None` when the row names none.
    pub model: Option<String>,
    /// The `corpse` column: the body stays instead of fading.
    pub corpse: bool,
}

/// `bodybag.2da` joined to `appearance.2da` and `placeables.2da`: static
/// content, read at module load and not saved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyBagTable {
    /// `appearance.2da` row to `bodybag.2da` row (the `body_bag` column).
    by_appearance: BTreeMap<i64, i64>,
    /// `bodybag.2da` rows.
    rows: BTreeMap<i64, BodyBagRow>,
    /// `appearance.2da` row to its `destroyobjectdelay` in ticks (a blank
    /// cell is absent: [`REMOVAL_DELAY_DEFAULT_TICKS`]).
    destroy_delay: BTreeMap<i64, u64>,
}

/// The original's removal delay of a body whose appearance sets none: 3 s.
pub const REMOVAL_DELAY_DEFAULT_TICKS: u64 = 180;

fn seconds(raw: Option<&str>) -> Option<f64> {
    raw.map(str::trim)
        .filter(|v| !v.is_empty() && *v != "****")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
}

fn number(raw: Option<&str>) -> Option<i64> {
    raw.map(str::trim)
        .filter(|v| !v.is_empty() && *v != "****")
        .and_then(|v| v.parse::<i64>().ok())
}

impl BodyBagTable {
    /// Joins the three tables; any of them may be absent.
    #[must_use]
    pub fn from_twodas(
        appearance: Option<&TwoDa>,
        bodybag: Option<&TwoDa>,
        placeables: Option<&TwoDa>,
    ) -> Self {
        let mut table = Self::default();
        if let Some(t) = appearance {
            for row in 0..t.row_count() {
                if let Some(bag) = number(t.cell_by_name(row, "body_bag")) {
                    table.by_appearance.insert(row as i64, bag);
                }
                if let Some(s) = seconds(t.cell_by_name(row, "destroyobjectdelay")) {
                    table
                        .destroy_delay
                        .insert(row as i64, (s * 60.0).round().min(1.0e9) as u64);
                }
            }
        }
        if let Some(t) = bodybag {
            for row in 0..t.row_count() {
                let model = number(t.cell_by_name(row, "appearance"))
                    .and_then(|plc| usize::try_from(plc).ok())
                    .and_then(|plc| placeables?.cell_by_name(plc, "modelname"))
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty() && m != "****");
                let corpse = number(t.cell_by_name(row, "corpse")).is_some_and(|c| c != 0);
                table.rows.insert(row as i64, BodyBagRow { model, corpse });
            }
        }
        table
    }

    /// A table from explicit rows (tests): `(appearance row, bag row)` and
    /// `(bag row, model, corpse)`.
    #[must_use]
    pub fn from_rows(by_appearance: &[(i64, i64)], rows: &[(i64, Option<&str>, bool)]) -> Self {
        Self {
            by_appearance: by_appearance.iter().copied().collect(),
            destroy_delay: BTreeMap::new(),
            rows: rows
                .iter()
                .map(|(r, m, c)| {
                    (
                        *r,
                        BodyBagRow {
                            model: m.map(str::to_owned),
                            corpse: *c,
                        },
                    )
                })
                .collect(),
        }
    }

    /// A table with a `destroyobjectdelay` (in ticks) for appearance rows
    /// (tests).
    #[must_use]
    pub fn with_destroy_delays(mut self, delays: &[(i64, u64)]) -> Self {
        self.destroy_delay = delays.iter().copied().collect();
        self
    }

    /// Ticks after its death at which the original removes a body of this
    /// `appearance.2da` row.
    #[must_use]
    pub fn removal_delay_ticks(&self, appearance: i32) -> u64 {
        self.destroy_delay
            .get(&i64::from(appearance))
            .copied()
            .unwrap_or(REMOVAL_DELAY_DEFAULT_TICKS)
    }

    /// The bag row of a creature of this `appearance.2da` row: the row the
    /// appearance names, else none.
    #[must_use]
    pub fn rule(&self, appearance: i32) -> Option<&BodyBagRow> {
        let bag = self.by_appearance.get(&i64::from(appearance))?;
        self.rows.get(bag)
    }

    /// Appearance rows that name a bag.
    #[must_use]
    pub fn appearances(&self) -> usize {
        self.by_appearance.len()
    }

    /// Rows of `bodybag.2da`.
    #[must_use]
    pub fn bag_rows(&self) -> usize {
        self.rows.len()
    }
}

/// What the fade did (tooling; saved with the object counters).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CorpseStats {
    /// Fades queued at a death.
    pub queued: u64,
    /// Bodies destroyed by the fade.
    pub faded: u64,
    /// Of those, bodies that left a bag.
    pub bags_made: u64,
    /// Pack items moved into bags.
    pub bag_items: u64,
    /// Fades skipped: the creature was marked not destroyable.
    pub kept_flag: u64,
    /// Fades skipped: the body-bag row says the body stays.
    pub kept_corpse_row: u64,
    /// Fades skipped: the creature lives again.
    pub revived: u64,
    /// Fades skipped: the creature is gone, the player or a party member.
    pub skipped_other: u64,
    /// Fades that waited for a conversation.
    pub waited_for_conversation: u64,
}

impl World {
    /// Queues the fade of a creature that just died (see the module docs):
    /// not for the player or a party member. `after_ticks` is the length of
    /// its death animation.
    pub(crate) fn queue_corpse_fade(&mut self, entity: EntityId, after_ticks: u64) {
        if self.script.is_none()
            || self.player() == Some(entity)
            || self.control.in_party(entity)
            || self.party().npc_of(entity).is_some()
            || !self
                .entities
                .get(&entity)
                .is_some_and(|e| e.kind == EntityKind::Creature)
        {
            return;
        }
        let wait = after_ticks.max(CORPSE_REMOVAL_TICKS);
        let due = self.now().saturating_add(wait);
        self.queue_job(due, Job::Fade { entity });
        self.objects.corpses.queued += 1;
    }

    /// Whether a script's object queries no longer find `entity`: it is an
    /// ordinary dead creature (not the player, a party member or a companion,
    /// not marked indestructible, not plot, its body-bag row does not keep
    /// the body) and the original's removal delay has passed since its death
    /// (see the module docs). Always false where the game's traits do not
    /// ask for it. The body itself stays until the real fade.
    #[must_use]
    pub fn body_is_gone_to_scripts(&self, entity: EntityId) -> bool {
        if !self.game.traits().script_queries_skip_removed_bodies || !self.is_dead(entity) {
            return false;
        }
        let Some(script) = self.script.as_deref() else {
            return false;
        };
        if self.player() == Some(entity)
            || self.control.in_party(entity)
            || self.party().npc_of(entity).is_some()
            || self.sheet(entity).is_none_or(|s| s.plot)
            || script
                .objects
                .get(&entity)
                .and_then(|o| o.corpse)
                .is_some_and(|c| !c.destroyable)
        {
            return false;
        }
        let appearance = self.sheet(entity).map_or(0, |s| s.appearance);
        if self
            .objects
            .body_bags
            .rule(appearance)
            .is_some_and(|r| r.corpse)
        {
            return false;
        }
        // The fade job is due the death plus the body's 60 s (its death
        // animation is far shorter): the latest one is the last death's.
        let Some(due) = script
            .queue
            .iter()
            .filter(|(_, j)| matches!(j, Job::Fade { entity: e } if *e == entity))
            .map(|(k, _)| k.0)
            .max()
        else {
            return false;
        };
        let died = due.saturating_sub(CORPSE_REMOVAL_TICKS);
        let delay = self.objects.body_bags.removal_delay_ticks(appearance);
        self.now() >= died.saturating_add(delay)
    }

    /// The body fade falls due (see the module docs).
    pub(crate) fn fade_corpse(&mut self, entity: EntityId) {
        if !self.entities.contains_key(&entity)
            || self.player() == Some(entity)
            || self.control.in_party(entity)
            || self.party().npc_of(entity).is_some()
            || self.sheet(entity).is_none()
        {
            self.objects.corpses.skipped_other += 1;
            return;
        }
        if !self.is_dead(entity) {
            self.objects.bag_pending.remove(&entity);
            self.objects.corpses.revived += 1;
            return;
        }
        let stays = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&entity))
            .and_then(|o| o.corpse)
            .is_some_and(|c| !c.destroyable);
        if stays {
            self.objects.corpses.kept_flag += 1;
            return;
        }
        if let PlayContext::Conversation { owner, speaker } = self.control.context()
            && (owner == ScriptObject::Entity(entity) || speaker == Some(entity))
        {
            self.objects.corpses.waited_for_conversation += 1;
            let due = self.now().saturating_add(CORPSE_RECHECK_TICKS);
            self.queue_job(due, Job::Fade { entity });
            return;
        }
        let appearance = self.sheet(entity).map_or(0, |s| s.appearance);
        let rule = self.objects.body_bags.rule(appearance).cloned();
        if rule.as_ref().is_some_and(|r| r.corpse) {
            self.objects.corpses.kept_corpse_row += 1;
            return;
        }
        let begun = self.objects.bag_pending.remove(&entity);
        if !begun {
            self.release_remains(entity);
        }
        let pack: Vec<_> = self.items.store.inventory(entity).to_vec();
        // A body that leaves a bag is removed in two steps: the removal begins
        // (the frontend starts to fade it) and the bag appears
        // [`BODY_BAG_DELAY_TICKS`] later, as the body is destroyed.
        if !pack.is_empty() && self.objects.created.len() < crate::spawn::MAX_CREATED && !begun {
            self.objects.bag_pending.insert(entity);
            self.fade_out(entity, 0);
            let due = self.now().saturating_add(BODY_BAG_DELAY_TICKS);
            self.queue_job(due, Job::Fade { entity });
            return;
        }
        let (at, facing) = match self.entities.get(&entity) {
            Some(e) => (e.position, e.facing),
            None => return,
        };
        let bag = (!pack.is_empty() && self.objects.created.len() < crate::spawn::MAX_CREATED)
            .then(|| EntityId::new(entity.index, entity.generation.saturating_add(1)))
            .filter(|id| !self.entities.contains_key(id));
        if let Some(bag) = bag {
            // The pack goes to the bag's handle before the body is destroyed
            // (a destroyed owner takes its items with it).
            for item in &pack {
                self.add_to_inventory(*item, bag);
            }
        }
        self.objects.corpses.faded += 1;
        // The frontend fades the body where it lay (presentation only).
        if !begun {
            self.fade_out(entity, 0);
        }
        self.destroy_entity(entity);
        if let Some(bag) = bag {
            let model = rule.and_then(|r| r.model);
            self.spawn_container(at, facing, Some(bag));
            self.announce_container(bag, at, facing, Some(entity), model);
            self.objects.corpses.bags_made += 1;
            self.objects.corpses.bag_items += pack.len() as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bag_row_resolves_through_the_appearance() {
        let t = BodyBagTable::from_rows(
            &[(3, 1), (9, 2)],
            &[(1, Some("plc_backpack"), false), (2, None, true)],
        );
        assert_eq!(
            t.rule(3).map(|r| (r.model.as_deref(), r.corpse)),
            Some((Some("plc_backpack"), false))
        );
        assert_eq!(
            t.rule(9).map(|r| (r.model.as_deref(), r.corpse)),
            Some((None, true))
        );
        assert!(t.rule(4).is_none());
        assert_eq!((t.appearances(), t.bag_rows()), (2, 2));
    }
}
