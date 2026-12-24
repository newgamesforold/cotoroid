// SPDX-License-Identifier: GPL-3.0-or-later

//! Companion influence and the alignment drift it drives (KotOR II; `specs/party.md` section 17).
//!
//! * **Storage**: twelve slots, 0 to 11, each -1 (never set)
//!   or 0 to 100. The map in [`PartyState`] holds only the slots that were
//!   set, so an absent slot is -1 and a party that never used influence is
//!   saved as it was.
//! * **Feedback** (v46, ADR-0066): a change due "Influence gained" or
//!   "Influence lost" is counted in [`PartyStats`](super::PartyStats) and sent
//!   as [`CoreEvent::InfluenceChanged`], unless the suppression counter
//!   (`SuppressStatusSummaryEntry`, a saved party field) holds it back: each
//!   suppressed notice uses one up and counts `influence_suppressed`. Only
//!   influence consumes the counter.
//! * **Drift** (gated by `GameTraits::influence_alignment_drift`):
//!   a companion's active alignment (`good_evil`) is recomputed from its
//!   base alignment (`base_good_evil`), its influence and the player's
//!   alignment.
//!
//! Nothing here names a companion: the one tag that does not drift is a
//! field of `GameTraits`.

use std::collections::BTreeMap;

use cotoroid_protocol::{CoreEvent, EntityId, ScriptObject};

use crate::creature::MAX_GOOD_EVIL;
use crate::world::World;

/// How many companion influence slots there are (0 to 11).
/// Not `MAX_NPC_ID`: the party table is looser than the influence table.
pub const INFLUENCE_SLOTS: i32 = 12;
/// What a slot that was never set holds.
pub const INFLUENCE_UNSET: i32 = -1;
/// What `ModifyInfluence` starts an unset slot from.
const MODIFY_START: i32 = 50;
/// The range a stored value is clamped to.
pub const INFLUENCE_RANGE: std::ops::RangeInclusive<i32> = 0..=100;

/// Feat "Dark Side Corruption" (`feat.2da` row 149).
const FEAT_DARK_SIDE_CORRUPTION: i32 = 149;
/// Feat "Light Side Enlightenment" (`feat.2da` row 167).
const FEAT_LIGHT_SIDE_ENLIGHTENMENT: i32 = 167;
/// Class "Sith Lord" (`classes.2da` row 15).
const CLASS_SITH_LORD: i32 = 15;
/// Class "Jedi Master" (`classes.2da` row 12).
const CLASS_JEDI_MASTER: i32 = 12;
/// The prestige multiplier needs the player at or below this
/// alignment (dark) or at or above [`PRESTIGE_LIGHT_FROM`] (light).
const PRESTIGE_DARK_UP_TO: i32 = 40;
/// See [`PRESTIGE_DARK_UP_TO`].
const PRESTIGE_LIGHT_FROM: i32 = 60;
/// Each point of the player's Charisma modifier moves the effective
/// influence by this much.
const CHARISMA_WEIGHT: i32 = 3;

/// The drift tier of a prestige class level: 1 for levels 1 to 6, 2
/// for 7 to 10, 3 for 11 to 14, 4 for 15 to 18, 5 from 19; 0 below level 1.
#[must_use]
pub fn prestige_tier(level: i32) -> i32 {
    match level {
        i32::MIN..=0 => 0,
        1..=6 => 1,
        7..=10 => 2,
        11..=14 => 3,
        15..=18 => 4,
        _ => 5,
    }
}

/// The alignment a companion drifts to: `base` (0 to 100)
/// moved by `influence`, the player's Charisma modifier, the player's
/// alignment and the prestige `tier`. Pure; the result is truncated towards
/// zero and kept between 0 and 100.
#[must_use]
pub fn drifted_alignment(
    base: i32,
    influence: i32,
    charisma_modifier: i32,
    player_alignment: i32,
    tier: i32,
) -> i32 {
    let effective = influence
        .saturating_add(CHARISMA_WEIGHT.saturating_mul(charisma_modifier))
        .clamp(*INFLUENCE_RANGE.start(), *INFLUENCE_RANGE.end());
    let multiplier = 1.0 + 0.2 * f64::from(tier);
    let drift = (f64::from(player_alignment - 50) / 50.0)
        * ((f64::from(effective - 50) * multiplier) / 50.0);
    let base = f64::from(base);
    let target = if drift >= 0.0 {
        base + (100.0 - base) * drift
    } else {
        base * (1.0 + drift)
    };
    // `as` truncates towards zero.
    (target as i32).clamp(0, MAX_GOOD_EVIL)
}

impl World {
    /// The influence of an NPC id: -1 while never set, else 0 to 100;
    /// `None` for an id outside `0..INFLUENCE_SLOTS` (the routine answers 0).
    #[must_use]
    pub fn influence(&self, npc: i32) -> Option<i32> {
        if !(0..INFLUENCE_SLOTS).contains(&npc) {
            return None;
        }
        Some(
            self.party
                .influence
                .get(&npc)
                .copied()
                .unwrap_or(INFLUENCE_UNSET),
        )
    }

    /// `SetInfluence`: the value clamped to 0 to 100 and
    /// stored, whether or not the NPC is available. `false` (nothing
    /// changed) for an id outside `0..INFLUENCE_SLOTS`.
    pub fn set_influence(&mut self, npc: i32, value: i32) -> bool {
        let Some(old) = self.influence(npc) else {
            return false;
        };
        let new = value.clamp(*INFLUENCE_RANGE.start(), *INFLUENCE_RANGE.end());
        self.party.influence.insert(npc, new);
        if new == 0 {
            self.party.stats.influence_zeroed += 1;
        }
        self.influence_notice(npc, old, new);
        self.influence_drift(npc);
        true
    }

    /// A save start: stores `value` (already 0 to 100) as slot `npc`'s
    /// influence. It is state, not an event: no notice, no counter, no drift.
    pub(crate) fn influence_restore(&mut self, npc: i32, value: i32) {
        if (0..INFLUENCE_SLOTS).contains(&npc) {
            self.party.influence.insert(npc, value);
        }
    }

    /// `ModifyInfluence`: an unset slot becomes 50, then
    /// `delta` is added and the sum clamped to 0 to 100. `false` for an id
    /// outside `0..INFLUENCE_SLOTS`.
    pub fn modify_influence(&mut self, npc: i32, delta: i32) -> bool {
        let Some(now) = self.influence(npc) else {
            return false;
        };
        let old = if now == INFLUENCE_UNSET {
            MODIFY_START
        } else {
            now
        };
        let new = old
            .saturating_add(delta)
            .clamp(*INFLUENCE_RANGE.start(), *INFLUENCE_RANGE.end());
        self.party.influence.insert(npc, new);
        self.influence_notice(npc, old, new);
        self.influence_drift(npc);
        true
    }

    /// Counts the notice a change from `old` to `new` is due; none
    /// when nothing changed. Which notice follows the change, as the
    /// research has it for both routines: gained when the value rose.
    fn influence_notice(&mut self, npc: i32, old: i32, new: i32) {
        let change = new.saturating_sub(old);
        match new.cmp(&old) {
            std::cmp::Ordering::Greater => self.party.stats.influence_gained += 1,
            std::cmp::Ordering::Less => self.party.stats.influence_lost += 1,
            std::cmp::Ordering::Equal => return,
        }
        // (v46, ADR-0066) A script held the next notices back
        // (`SuppressStatusSummaryEntry`): one is used up, nothing is sent.
        if self.party.status_summary_suppressed > 0 {
            self.party.status_summary_suppressed -= 1;
            self.party.stats.influence_suppressed += 1;
            return;
        }
        let creature = self
            .party
            .slots
            .get(&npc)
            .and_then(|s| s.entity)
            .filter(|e| self.contains(*e));
        let tick = self.tick;
        self.out.push(CoreEvent::InfluenceChanged {
            tick,
            npc,
            creature,
            influence: new,
            change,
        });
    }

    /// (v46, ADR-0066) `SuppressStatusSummaryEntry(nNumEntries)`: the
    /// next `count` influence notices are not sent. A count of 0 or less
    /// changes nothing.
    pub fn suppress_status_summary(&mut self, count: i32) {
        if count > 0 {
            self.party.status_summary_suppressed =
                self.party.status_summary_suppressed.saturating_add(count);
        }
    }

    /// (v46) How many notices a script still holds back.
    #[must_use]
    pub fn status_summary_suppressed(&self) -> i32 {
        self.party.status_summary_suppressed
    }

    /// Installs a `baseinfluence` table by lowercase tag (tests and tools
    /// only).
    #[doc(hidden)]
    pub fn test_set_influence_base(&mut self, table: BTreeMap<String, i32>) {
        self.set_influence_base(table);
    }

    /// Installs the `baseinfluence` table read at module load.
    pub(crate) fn set_influence_base(&mut self, table: BTreeMap<String, i32>) {
        if let Some(m) = self.module.as_mut() {
            std::sync::Arc::make_mut(m).influence_base = table;
        }
    }

    /// The NPC id whose slot holds `entity`, if any.
    fn influence_npc_of(&self, entity: EntityId) -> Option<i32> {
        self.party
            .slots
            .iter()
            .find(|(n, s)| (0..INFLUENCE_SLOTS).contains(*n) && s.entity == Some(entity))
            .map(|(n, _)| *n)
    }

    /// The prestige tier of the player: a prestige feat, its class
    /// and the matching side of the scale, with the class level.
    fn player_drift_tier(&self, player: EntityId, alignment: i32) -> i32 {
        let Some(sheet) = self.sheet(player) else {
            return 0;
        };
        let level_of = |class: i32| {
            sheet
                .classes
                .iter()
                .find(|c| c.class == class)
                .map_or(0, |c| i32::from(c.level))
        };
        let dark = alignment <= PRESTIGE_DARK_UP_TO
            && self.has_feat(player, FEAT_DARK_SIDE_CORRUPTION)
            && level_of(CLASS_SITH_LORD) > 0;
        if dark {
            return prestige_tier(level_of(CLASS_SITH_LORD));
        }
        let light = alignment >= PRESTIGE_LIGHT_FROM
            && self.has_feat(player, FEAT_LIGHT_SIDE_ENLIGHTENMENT)
            && level_of(CLASS_JEDI_MASTER) > 0;
        if light {
            return prestige_tier(level_of(CLASS_JEDI_MASTER));
        }
        0
    }

    /// Recalculates the alignment of the companion in slot
    /// `npc`, if the game drifts, the companion's creature is in the loaded
    /// module and it is not the character the player controls.
    pub(crate) fn influence_drift(&mut self, npc: i32) {
        let traits = self.game.traits();
        if !traits.influence_alignment_drift || !(0..INFLUENCE_SLOTS).contains(&npc) {
            return;
        }
        let Some(entity) = self.party.slots.get(&npc).and_then(|s| s.entity) else {
            return;
        };
        let Some(player) = self.player() else {
            return;
        };
        if entity == player {
            return;
        }
        let Some(sheet) = self.sheet(entity) else {
            return;
        };
        let current = sheet.good_evil;
        let base = sheet.base_good_evil.unwrap_or(current);
        let tag = self
            .script
            .as_ref()
            .and_then(|s| s.obj(ScriptObject::Entity(entity)))
            .map(|o| o.tag.to_ascii_lowercase())
            .unwrap_or_default();
        if let Some(s) = self.sheet_mut(entity) {
            s.base_good_evil = Some(base);
        }
        // The exempt tag is held at its base alignment.
        if traits
            .influence_drift_exempt_tags
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&tag))
        {
            self.influence_write(entity, base.clamp(0, MAX_GOOD_EVIL));
            return;
        }
        // An unset influence starts from the table's `baseinfluence`.
        if self.influence(npc) == Some(INFLUENCE_UNSET) {
            let start = self
                .module
                .as_ref()
                .and_then(|m| m.influence_base.get(&tag).copied());
            if let Some(v) = start {
                self.party.influence.insert(
                    npc,
                    v.clamp(*INFLUENCE_RANGE.start(), *INFLUENCE_RANGE.end()),
                );
            }
        }
        // No table row and nothing set: there is no influence to drift by.
        let Some(influence) = self
            .party
            .influence
            .get(&npc)
            .copied()
            .filter(|v| *v != INFLUENCE_UNSET)
        else {
            return;
        };
        // The player's Charisma modifier (effective, with effects);
        // The player's alignment stands for `G_PC_Align_Val`, which
        // the core does not keep as a global.
        let charisma = self.derived(player).map_or(0, |d| d.values.modifiers.cha);
        let alignment = self.sheet(player).map_or(50, |s| s.good_evil);
        let tier = self.player_drift_tier(player, alignment);
        let to = drifted_alignment(base, influence, charisma, alignment, tier);
        self.influence_write(entity, to);
    }

    /// Writes a drifted alignment and counts it.
    fn influence_write(&mut self, entity: EntityId, to: i32) {
        self.party.stats.influence_drifts += 1;
        self.set_alignment(entity, to);
    }

    /// Recalculates every companion slot with a live creature.
    pub(crate) fn influence_drift_all(&mut self) {
        if !self.game.traits().influence_alignment_drift {
            return;
        }
        for npc in 0..INFLUENCE_SLOTS {
            self.influence_drift(npc);
        }
    }

    /// A creature gained a level: the player's does, because the
    /// prestige tier reads it.
    pub(crate) fn influence_level_gained(&mut self, creature: EntityId) {
        if self.player() == Some(creature) {
            self.influence_drift_all();
        }
    }

    /// A script wrote the alignment of `entity` to `to`
    /// (`AdjustAlignment`, `SetGoodEvilValue`). The player's own shift
    /// recalculates every companion when `modify_npcs` (the call's
    /// `bDontModifyNPCs` was 0); a companion's write is its **base**
    /// alignment changing.
    pub(crate) fn influence_alignment_written(
        &mut self,
        entity: EntityId,
        to: i32,
        modify_npcs: bool,
    ) {
        if !self.game.traits().influence_alignment_drift {
            return;
        }
        if self.player() == Some(entity) {
            if modify_npcs {
                self.influence_drift_all();
            }
        } else if let Some(npc) = self.influence_npc_of(entity) {
            if let Some(s) = self.sheet_mut(entity) {
                s.base_good_evil = Some(to);
            }
            self.influence_drift(npc);
        }
    }
}
