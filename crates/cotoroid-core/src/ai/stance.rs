// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactician, phase 5 (ADR-0056 decision 13): per-member stances.
//!
//! A stance ([`PartyStance`]) changes the tactician's existing numbers for
//! one companion; it adds no behaviour. Every number is a named constant
//! below, gathered per stance in [`StanceKnobs`]; the Balanced knobs are the
//! constants of phases 1 to 4 exactly, so a world where nobody set a stance
//! decides as before, byte for byte.
//!
//! | Knob | Balanced | Aggressive | Support | Conserve |
//! |---|---|---|---|---|
//! | Heals a member below (per cent) | 50 | 25 | 70 | 50 |
//! | Force reserve (heals kept) | 1 | 0 | 2 | 1 |
//! | Buffs | anyone | itself only | others first | anyone, Force never |
//! | Finishing-blow weight (+ per cent) | 100 | 200 | 100 | 100 |
//! | Hold (control) worth (per cent) | 100 | 100 | 150 | 100 |
//! | Retreats below (per cent) | 20 | never | 30 | 20 |
//! | Packs and stims | yes | yes | yes | only on a member below 25 |
//! | Hostile Force powers | any | any | any | only those that hold |
//! | Attack modes | by value | by value | by value | plain only |
//!
//! Only Smart reads a stance: [`knobs`] answers Balanced while the party
//! tactics are Classic, for a creature outside the party and for a hostile
//! the enemy tactician decides for.

use cotoroid_protocol::{EntityId, PartyStance, PartyTactics};

use crate::party::NPC_PLAYER;
use crate::world::World;

/// Balanced: a member below this share of its hit points is healed (the
/// phase-3 `HEAL_THRESHOLD_PERCENT`).
pub const BALANCED_HEAL_PERCENT: i64 = 50;
/// Aggressive heals only the badly hurt.
pub const AGGRESSIVE_HEAL_PERCENT: i64 = 25;
/// Support heals early.
pub const SUPPORT_HEAL_PERCENT: i64 = 70;
/// Balanced keeps Force points for one heal (phase 2's heal reserve).
pub const BALANCED_RESERVE_HEALS: i32 = 1;
/// Aggressive keeps none.
pub const AGGRESSIVE_RESERVE_HEALS: i32 = 0;
/// Support keeps enough for two.
pub const SUPPORT_RESERVE_HEALS: i32 = 2;
/// Balanced weight of a foe one expected round kills (the phase-3
/// `FINISH_PERCENT`).
pub const BALANCED_FINISH_PERCENT: i64 = 100;
/// Aggressive favours finishing blows.
pub const AGGRESSIVE_FINISH_PERCENT: i64 = 200;
/// Balanced worth of a hold, per cent of its phase-2 value.
pub const BALANCED_CONTROL_PERCENT: i64 = 100;
/// Support prefers control powers over damage.
pub const SUPPORT_CONTROL_PERCENT: i64 = 150;
/// Balanced falls back below this share (the phase-4 `RETREAT_HP_PERCENT`).
pub const BALANCED_RETREAT_PERCENT: i64 = 20;
/// Support falls back earlier.
pub const SUPPORT_RETREAT_PERCENT: i64 = 30;
/// Conserve spends a pack or a stim only on a member below this share.
pub const CONSERVE_CONSUMABLE_PERCENT: i64 = 25;

/// Whom a member's buffs go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuffTargets {
    /// Any party member, the best value wins (phase 3).
    Anyone,
    /// Itself only.
    SelfOnly,
    /// Another member when any is worth buffing, else itself.
    OthersFirst,
}

/// The tactician's numbers for one member (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StanceKnobs {
    /// The stance they come from.
    pub stance: PartyStance,
    /// A party member below this share of its hit points is healed.
    pub heal_percent: i64,
    /// The heals' worth of Force points kept back from other casts.
    pub reserve_heals: i32,
    /// Whom its buffs go to.
    pub buffs: BuffTargets,
    /// Its Force-point buffs are allowed.
    pub force_buffs: bool,
    /// Targeting weight of a foe one expected round kills.
    pub finish_percent: i64,
    /// What a hold is worth, per cent of its phase-2 value.
    pub control_percent: i64,
    /// It falls back below this share (`None`: never).
    pub retreat_percent: Option<i64>,
    /// A pack or stim only on a member below this share (`None`: any).
    pub consumable_below: Option<i64>,
    /// Its hostile Force powers must hold (control) to be worth anything.
    pub force_only_control: bool,
    /// It uses attack modes.
    pub modes: bool,
}

impl StanceKnobs {
    /// The knobs of `stance`.
    #[must_use]
    pub const fn of(stance: PartyStance) -> Self {
        let balanced = Self {
            stance: PartyStance::Balanced,
            heal_percent: BALANCED_HEAL_PERCENT,
            reserve_heals: BALANCED_RESERVE_HEALS,
            buffs: BuffTargets::Anyone,
            force_buffs: true,
            finish_percent: BALANCED_FINISH_PERCENT,
            control_percent: BALANCED_CONTROL_PERCENT,
            retreat_percent: Some(BALANCED_RETREAT_PERCENT),
            consumable_below: None,
            force_only_control: false,
            modes: true,
        };
        match stance {
            PartyStance::Aggressive => Self {
                stance,
                heal_percent: AGGRESSIVE_HEAL_PERCENT,
                reserve_heals: AGGRESSIVE_RESERVE_HEALS,
                buffs: BuffTargets::SelfOnly,
                finish_percent: AGGRESSIVE_FINISH_PERCENT,
                retreat_percent: None,
                ..balanced
            },
            PartyStance::Support => Self {
                stance,
                heal_percent: SUPPORT_HEAL_PERCENT,
                reserve_heals: SUPPORT_RESERVE_HEALS,
                buffs: BuffTargets::OthersFirst,
                control_percent: SUPPORT_CONTROL_PERCENT,
                retreat_percent: Some(SUPPORT_RETREAT_PERCENT),
                ..balanced
            },
            PartyStance::Conserve => Self {
                stance,
                force_buffs: false,
                consumable_below: Some(CONSERVE_CONSUMABLE_PERCENT),
                force_only_control: true,
                modes: false,
                ..balanced
            },
            _ => balanced,
        }
    }

    /// Whether these are the Balanced knobs.
    #[must_use]
    pub const fn balanced(&self) -> bool {
        self.stance.is_balanced()
    }
}

/// The key a member's stance is kept under: its party-table slot (NPC id),
/// [`NPC_PLAYER`] for the player character; `None` for a creature that has
/// neither (a stance cannot be set for it).
#[must_use]
pub fn stance_key(world: &World, member: EntityId) -> Option<i32> {
    if world.player() == Some(member) {
        return Some(NPC_PLAYER);
    }
    world.party.npc_of(member)
}

/// The stance kept for `member` (Balanced when none is).
#[must_use]
pub fn stance_of(world: &World, member: EntityId) -> PartyStance {
    if world.settings.party_stances.is_empty() {
        return PartyStance::Balanced;
    }
    stance_key(world, member)
        .and_then(|k| world.settings.party_stances.get(&k).copied())
        .unwrap_or_default()
}

/// The tactician's numbers for `member`: its stance's under Smart party
/// tactics while it is in the party, else Balanced (Classic ignores stances;
/// the enemy tactician uses Balanced).
#[must_use]
pub fn knobs(world: &World, member: EntityId) -> StanceKnobs {
    if world.settings.party_stances.is_empty()
        || world.settings.party_tactics != PartyTactics::Smart
        || !world.control.in_party(member)
    {
        return StanceKnobs::of(PartyStance::Balanced);
    }
    StanceKnobs::of(stance_of(world, member))
}

impl World {
    /// (ADR-0056 decision 13) The stance kept for `member` (Balanced when none
    /// is set).
    #[must_use]
    pub fn party_stance(&self, member: EntityId) -> PartyStance {
        stance_of(self, member)
    }

    /// (ADR-0056 decision 13) `SetPartyStance`: keeps `stance` for `member`
    /// under its party-table slot (Balanced removes it).
    ///
    /// # Errors
    ///
    /// `UnknownEntity` when there is no such entity; `NotInParty` when it is
    /// not a party member, or has no slot of its own and is not the player
    /// character.
    pub(crate) fn set_party_stance(
        &mut self,
        member: EntityId,
        stance: PartyStance,
    ) -> Result<(), cotoroid_protocol::RejectReason> {
        use cotoroid_protocol::RejectReason;
        if !self.entities.contains_key(&member) {
            return Err(RejectReason::UnknownEntity);
        }
        if !self.control.in_party(member) {
            return Err(RejectReason::NotInParty);
        }
        let key = stance_key(self, member).ok_or(RejectReason::NotInParty)?;
        if stance.is_balanced() {
            self.settings.party_stances.remove(&key);
        } else {
            self.settings.party_stances.insert(key, stance);
        }
        Ok(())
    }

    /// (ADR-0056 decision 14) The stance kept for party-table slot `npc`
    /// (Balanced when none is), whether or not its companion is in the party.
    #[must_use]
    pub fn slot_stance(&self, npc: i32) -> PartyStance {
        self.settings
            .party_stances
            .get(&npc)
            .copied()
            .unwrap_or_default()
    }

    /// (ADR-0056 decision 14) `SetSlotStance`: keeps `stance` for party-table
    /// slot `npc` (Balanced removes it), in the party or not.
    ///
    /// # Errors
    ///
    /// `CannotChooseParty(UnknownNpc)` when the party table has no such slot.
    pub(crate) fn set_slot_stance(
        &mut self,
        npc: i32,
        stance: PartyStance,
    ) -> Result<(), cotoroid_protocol::RejectReason> {
        use cotoroid_protocol::{PartyChoiceRefusal, RejectReason};
        if !self.party.slots.contains_key(&npc) {
            return Err(RejectReason::CannotChooseParty(
                PartyChoiceRefusal::UnknownNpc,
            ));
        }
        if stance.is_balanced() {
            self.settings.party_stances.remove(&npc);
        } else {
            self.settings.party_stances.insert(npc, stance);
        }
        Ok(())
    }

    /// Counts a combat choice the tactician made for `member` under its
    /// stance (`AiStats::tactics_*_decisions`; nothing for Balanced).
    pub(crate) fn count_stance_decision(&mut self, member: EntityId) {
        let stance = knobs(self, member).stance;
        let stats = &mut self.ai.stats;
        match stance {
            PartyStance::Aggressive => stats.tactics_aggressive_decisions += 1,
            PartyStance::Support => stats.tactics_support_decisions += 1,
            PartyStance::Conserve => stats.tactics_conserve_decisions += 1,
            _ => {}
        }
    }

    /// The party members whose stance is not Balanced, in party order (the
    /// snapshot's `party_stances`).
    pub(crate) fn party_stance_views(&self) -> Vec<cotoroid_protocol::PartyStanceView> {
        if self.settings.party_stances.is_empty() {
            return Vec::new();
        }
        self.control
            .party()
            .iter()
            .map(|m| (*m, stance_of(self, *m)))
            .filter(|(_, s)| !s.is_balanced())
            .map(|(member, stance)| cotoroid_protocol::PartyStanceView { member, stance })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn balanced_knobs_are_the_phase_constants_adr0056() {
        use crate::ai::safety::RETREAT_HP_PERCENT;
        use crate::ai::support::{FINISH_PERCENT, HEAL_THRESHOLD_PERCENT};
        let b = StanceKnobs::of(PartyStance::Balanced);
        assert_eq!(b.heal_percent, HEAL_THRESHOLD_PERCENT);
        assert_eq!(b.finish_percent, FINISH_PERCENT);
        assert_eq!(b.retreat_percent, Some(RETREAT_HP_PERCENT));
        assert_eq!(b.reserve_heals, 1);
        assert_eq!(b.control_percent, 100);
        assert!(b.modes && b.force_buffs && !b.force_only_control);
        assert_eq!(b.buffs, BuffTargets::Anyone);
        assert_eq!(b.consumable_below, None);
    }

    #[test]
    fn each_stance_moves_only_its_own_knobs_adr0056() {
        let a = StanceKnobs::of(PartyStance::Aggressive);
        assert_eq!(
            (a.reserve_heals, a.buffs, a.retreat_percent, a.heal_percent),
            (0, BuffTargets::SelfOnly, None, 25)
        );
        assert!(a.finish_percent > BALANCED_FINISH_PERCENT);
        let s = StanceKnobs::of(PartyStance::Support);
        assert_eq!(
            (s.heal_percent, s.reserve_heals, s.buffs, s.retreat_percent),
            (70, 2, BuffTargets::OthersFirst, Some(30))
        );
        assert!(s.control_percent > 100);
        let c = StanceKnobs::of(PartyStance::Conserve);
        assert!(!c.modes && !c.force_buffs && c.force_only_control);
        assert_eq!(c.consumable_below, Some(25));
        assert_eq!(c.heal_percent, BALANCED_HEAL_PERCENT);
        const {
            assert!(SUPPORT_RETREAT_PERCENT < crate::ai::safety::RESUME_HP_PERCENT);
        };
    }
}
