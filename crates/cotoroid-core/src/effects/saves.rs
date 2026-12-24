// SPDX-License-Identifier: GPL-3.0-or-later

//! Saving throws and experience (ADR-0026 decisions 5 and 6).
//!
//! # Saving throws ([`World::saving_throw`])
//!
//! `FortitudeSave`, `ReflexSave` and `WillSave` roll one d20 from the
//! world's **combat dice** (stream 2, ADR-0022 decision 4) at the moment the
//! script calls them, so the draw order is the order of the calls in the
//! script phase. There is no natural rule: a 1 can succeed and
//! a 20 can fail; the save succeeds when `d20 + save >= DC` (KotOR.js
//! needs `>`; reone has none). The save is the
//! derived view's against the save type. A creature immune to
//! what the save type stands for (mind-affecting: mind spells; disease:
//! disease) or a droid against a mind-affecting save (racial
//! type `RACIAL_TYPE_DROID`) makes no roll and the result is `Immune` (2); every other type
//! reads no immunity here (the effect that follows is stopped by
//! `blocked_by_immunity`). Every roll is a
//! `SavingThrowRolled` event with its parts. An object that is not a
//! creature fails without a roll.
//!
//! `GetReflexAdjustedDamage` rolls a Reflex save the same way: success halves
//! the damage (rounded down), as does an immune result;
//! failure keeps it. In KotOR II a creature with the Evasion feat takes none
//! instead of half (`GameTraits::evasion_voids_damage`, ADR-0026 amendment
//! 52).
//!
//! # Experience ([`World::change_experience`])
//!
//! `GiveXPToCreature` adds to the sheet's experience, `SetXP` sets it; the
//! value never decreases: a `SetXP` below the current
//! value and a negative `GiveXPToCreature` are rejected and leave the value
//! (and the event stream) unchanged. The sheet holds an `i32`, so the
//! 32-bit unsigned bound of the research is the `i32` range here. When the experience table gives a higher level
//! than the creature's hit dice, the level is pending (counted and in
//! `ExperienceChanged`; `levelup.rs` takes it).
//!
//! **The party's share** (ADR-0027 amendment 4, `CP-1`): experience *added*
//! to the player is also added to each other party member at
//! [`PARTY_XP_SHARE_PERCENT`] per cent, rounded down (real saves of the original game:
//! 170 of 173 observed gains of members in the party are 80 per cent of the
//! player's). Experience given to a member, or set, is not shared, and a
//! creature outside the party gets none of it (the
//! real saves of the original game: 598 of 761 gains of available companions outside the
//! party are 0, 35 are 80 per cent). A **plot award** is the exception
//! ([`World::award_plot_experience`]): every companion of the party table gets the share, in the
//! party or not.

use cotoroid_protocol::{CoreEvent, EntityId, Modifier, ModifierSource, SaveKind, SaveResult};
use cotoroid_rules::Save;

use crate::world::World;

/// The d20.
const D20: u32 = 20;

/// The per cent of the experience added to the player that each other party
/// member gets (`CP-1`).
pub const PARTY_XP_SHARE_PERCENT: i32 = 80;

const fn rules_save(save: SaveKind) -> Save {
    match save {
        SaveKind::Fortitude => Save::Fortitude,
        SaveKind::Reflex => Save::Reflex,
        SaveKind::Will => Save::Will,
    }
}

const fn ability_source(save: SaveKind) -> ModifierSource {
    match save {
        SaveKind::Fortitude => ModifierSource::Constitution,
        SaveKind::Reflex => ModifierSource::Dexterity,
        SaveKind::Will => ModifierSource::Wisdom,
    }
}

const fn save_name(save: SaveKind) -> &'static str {
    match save {
        SaveKind::Fortitude => "fortitude",
        SaveKind::Reflex => "reflex",
        SaveKind::Will => "will",
    }
}

/// The immunity a save type stands for, by constant name and fallback:
/// only the two types whose immunity no effect constructor reads.
fn save_type_immunity(world: &World, save_type: i32) -> Option<(&'static str, i32)> {
    let is = |name: &str, fallback: i32| world.script_constant(name, fallback) == save_type;
    if is("SAVING_THROW_TYPE_MIND_AFFECTING", 10) {
        Some(("IMMUNITY_TYPE_MIND_SPELLS", 1))
    } else if is("SAVING_THROW_TYPE_DISEASE", 5) {
        Some(("IMMUNITY_TYPE_DISEASE", 3))
    } else {
        None
    }
}

impl World {
    /// The parts of `creature`'s save against `save_type`, as modifiers
    /// (the effect part includes the bonuses restricted to that type).
    #[must_use]
    pub fn save_modifiers(
        &self,
        creature: EntityId,
        save: SaveKind,
        save_type: i32,
    ) -> Option<Vec<Modifier>> {
        let d = self.derived(creature)?;
        let parts = d.values.save(rules_save(save));
        let effects = parts.effects_against(save_type);
        let mut out = vec![
            Modifier {
                source: ModifierSource::ClassSave,
                value: parts.base,
            },
            Modifier {
                source: ability_source(save),
                value: parts.ability,
            },
        ];
        if parts.template != 0 {
            out.push(Modifier {
                source: ModifierSource::TemplateBonus,
                value: parts.template,
            });
        }
        // The room's share counts toward the most effects may give, but what it
        // takes off has no limit.
        let room = self.room_force_on_saves(creature);
        let effects = if room == 0 {
            effects
        } else {
            let cap = self.game.traits().effect_caps.save;
            effects.saturating_add(room).min(cap.bonus)
        };
        if effects != 0 {
            out.push(Modifier {
                source: ModifierSource::Effect,
                value: effects,
            });
        }
        Some(out)
    }

    /// What the Force rating of the room gives every save of `creature`
    /// (`GameTraits::room_force_moves_saves`): the rating at alignment 60 or
    /// above, the rating against it at 40 or below, nothing between.
    fn room_force_on_saves(&self, creature: EntityId) -> i32 {
        if !self.game.traits().room_force_moves_saves {
            return 0;
        }
        let rating = self.room_force_rating(creature);
        match self.sheet(creature).map(|s| s.good_evil) {
            Some(60..) => rating,
            Some(..=40) => rating.saturating_neg(),
            _ => 0,
        }
    }

    /// Whether `creature` is a droid facing a mind-affecting
    /// save: droids are innately immune.
    fn droid_immune_to_save(&self, creature: EntityId, save_type: i32) -> bool {
        self.script_constant("SAVING_THROW_TYPE_MIND_AFFECTING", 10) == save_type
            && self
                .sheet(creature)
                .is_some_and(|s| s.race == self.script_constant("RACIAL_TYPE_DROID", 5))
    }

    /// A saving throw (see the module docs). `None` when `creature` has no
    /// sheet (nothing is drawn).
    pub fn saving_throw(
        &mut self,
        creature: EntityId,
        save: SaveKind,
        dc: i32,
        save_type: i32,
    ) -> Option<SaveResult> {
        self.saving_throw_versus(creature, None, save, dc, save_type)
    }

    /// [`Self::saving_throw`] against `versus`, the opponent whose stream it
    /// draws from (ADR-0051); `None` takes the running script's object.
    pub(crate) fn saving_throw_versus(
        &mut self,
        creature: EntityId,
        versus: Option<EntityId>,
        save: SaveKind,
        dc: i32,
        save_type: i32,
    ) -> Option<SaveResult> {
        self.saving_throw_rolled(creature, versus, save, dc, save_type)
    }

    /// The saving throw of the on-hit dispatcher: the
    /// total must reach the difficulty, and a natural 1 or 20 does not decide
    /// it. Draws as [`Self::saving_throw_versus`] does.
    pub(crate) fn saving_throw_plain(
        &mut self,
        creature: EntityId,
        versus: Option<EntityId>,
        save: SaveKind,
        dc: i32,
        save_type: i32,
    ) -> Option<SaveResult> {
        self.saving_throw_rolled(creature, versus, save, dc, save_type)
    }

    fn saving_throw_rolled(
        &mut self,
        creature: EntityId,
        versus: Option<EntityId>,
        save: SaveKind,
        dc: i32,
        save_type: i32,
    ) -> Option<SaveResult> {
        let modifiers = self.save_modifiers(creature, save, save_type)?;
        let immune = save_type_immunity(self, save_type).is_some_and(|(name, fallback)| {
            self.is_immune_to(creature, self.script_constant(name, fallback))
        }) || self.droid_immune_to_save(creature, save_type);
        if immune {
            *self
                .effects
                .stats
                .saves
                .entry(format!("{}:immune", save_name(save)))
                .or_insert(0) += 1;
            let tick = self.tick();
            self.out.push(CoreEvent::SavingThrowRolled {
                tick,
                creature,
                save,
                dc,
                save_type,
                roll: None,
                bonus: 0,
                modifiers: Vec::new(),
                result: SaveResult::Immune,
            });
            return Some(SaveResult::Immune);
        }
        let bonus = modifiers
            .iter()
            .fold(0i32, |s, m| s.saturating_add(m.value));
        // (ADR-0056 phase 2) In the party tactician's copy of a world the
        // save is not rolled: it is noted, and comes out as the copy asks.
        if let Some(probe) = self.powers.probe.as_mut() {
            return Some(probe.save(creature, save, save_type, bonus, dc));
        }
        self.open_save_die(creature, versus);
        let roll = self.combat.dice.roll(D20);
        let total_reaches = i64::from(roll) + i64::from(bonus) >= i64::from(dc);
        let success = total_reaches;
        let result = if success {
            SaveResult::Succeeded
        } else {
            SaveResult::Failed
        };
        *self
            .effects
            .stats
            .saves
            .entry(format!(
                "{}:{}",
                save_name(save),
                if success { "succeeded" } else { "failed" }
            ))
            .or_insert(0) += 1;
        let tick = self.tick();
        self.out.push(CoreEvent::SavingThrowRolled {
            tick,
            creature,
            save,
            dc,
            save_type,
            roll: Some(roll),
            bonus,
            modifiers,
            result,
        });
        Some(result)
    }

    /// `GetReflexAdjustedDamage` (see the module docs).
    pub fn reflex_adjusted_damage(
        &mut self,
        damage: i32,
        creature: EntityId,
        dc: i32,
        save_type: i32,
    ) -> i32 {
        self.effects.stats.reflex_adjusted += 1;
        match self.saving_throw(creature, SaveKind::Reflex, dc, save_type) {
            Some(SaveResult::Succeeded | SaveResult::Immune) if damage > 0 => {
                let evades = self.game.traits().evasion_voids_damage
                    && self.has_feat(creature, self.script_constant("FEAT_EVASION", 125));
                if evades { 0 } else { damage / 2 }
            }
            _ => damage,
        }
    }

    /// Adds `change` to (`set`: sets to `value`) the experience of
    /// `creature` (see the module docs). Experience added to the player is
    /// shared with the party. Returns whether it is a creature.
    pub fn change_experience(&mut self, creature: EntityId, value: i32, set: bool) -> bool {
        let is_player = self.player() == Some(creature);
        if is_player && !set && self.main_character_aside() {
            return self
                .gain_for_main_character_aside(creature, value)
                .is_some();
        }
        let Some(change) = self.apply_experience(creature, value, set) else {
            return false;
        };
        if is_player && !set && change > 0 {
            self.share_experience(creature, change);
        }
        true
    }

    /// Whether the main character is set aside while a companion plays
    /// (ADR-0027 amendment 23, KotOR II).
    pub(crate) fn main_character_aside(&self) -> bool {
        self.game.traits().switch_sets_protagonist_aside && self.party.left_player.is_some()
    }

    /// (ADR-0027 amendment 35) Experience the player earns while a companion
    /// plays in the main character's place: the main character, kept as a
    /// snapshot, gains it in full, the companion and any member the party's
    /// share. Returns the main character's gain, `None` when `played` is no
    /// creature.
    fn gain_for_main_character_aside(&mut self, played: EntityId, amount: i32) -> Option<i32> {
        self.sheet(played)?;
        let gain = amount.max(0);
        if let Some(sheet) = self
            .party
            .left_player
            .as_mut()
            .and_then(|c| c.entity.sheet.as_mut())
        {
            let xp = &mut sheet.progression.experience;
            *xp = xp.saturating_add(gain);
        }
        let share =
            i32::try_from(i64::from(gain) * i64::from(PARTY_XP_SHARE_PERCENT) / 100).unwrap_or(0);
        if let Some(given) = self.apply_experience(played, share, false) {
            self.levelup.stats.xp_shared += i64::from(given);
        }
        self.share_experience(played, gain);
        Some(gain)
    }

    /// Experience `creature` earns (a kill, a script's award): as
    /// [`Self::change_experience`], the player's with the party's bonus.
    pub fn earn_experience(&mut self, creature: EntityId, amount: i32) -> bool {
        let amount = if self.player() == Some(creature) {
            self.with_experience_bonus(amount)
        } else {
            amount
        };
        self.change_experience(creature, amount, false)
    }

    /// `amount` with what the best feat of the party adds to the
    /// experience earned (`GameTraits::experience_feats`; KotOR II's Mentor),
    /// any fraction counting as a whole point.
    fn with_experience_bonus(&self, amount: i32) -> i32 {
        let feats = self
            .rules
            .as_deref()
            .and_then(cotoroid_rules::RulesTables::game_traits)
            .map_or(&[][..], |t| t.experience_feats);
        let best = self
            .control()
            .party()
            .iter()
            .filter_map(|m| self.sheet(*m))
            .flat_map(|s| {
                feats
                    .iter()
                    .filter(|(feat, level, _)| {
                        s.progression.has_feat(*feat) && s.hit_dice() >= *level
                    })
                    .map(|(_, _, percent)| *percent)
            })
            .max()
            .unwrap_or(0);
        let total = i64::from(amount) * i64::from(100 + best);
        if amount <= 0 || best == 0 {
            return amount;
        }
        i32::try_from((total + 99) / 100).unwrap_or(i32::MAX)
    }

    /// Gives each party member other than `giver` [`PARTY_XP_SHARE_PERCENT`]
    /// per cent of `change` (rounded down), in party order. Nothing else is
    /// added: the dropped catch-up that
    /// brought a member below 80 per cent of the giver's total up to it (in
    /// real saves none of the 173 gains of members in the party
    /// needed it).
    fn share_experience(&mut self, giver: EntityId, change: i32) {
        let share =
            i32::try_from(i64::from(change.max(0)) * i64::from(PARTY_XP_SHARE_PERCENT) / 100)
                .unwrap_or(0);
        if share <= 0 {
            return;
        }
        let members: Vec<EntityId> = self
            .control()
            .party()
            .iter()
            .copied()
            .filter(|m| *m != giver)
            .collect();
        for member in members {
            if let Some(given) = self.apply_experience(member, share, false) {
                self.levelup.stats.xp_shared += i64::from(given);
            }
        }
    }

    /// A plot award (`GivePlotXP`, a dialogue node's `PlotIndex`): `amount`
    /// to the player, the party's share as for any experience the player
    /// gains, and the same share to every companion of the party table
    /// outside the party: one
    /// standing in the module and one held on the bench. Kill experience
    /// stays with the active party. Returns whether there is a player.
    pub fn award_plot_experience(&mut self, amount: i32) -> bool {
        let Some(player) = self.player() else {
            return false;
        };
        let amount = self.with_experience_bonus(amount);
        let change = if self.main_character_aside() {
            self.gain_for_main_character_aside(player, amount)
        } else {
            let change = self.apply_experience(player, amount, false);
            if let Some(change) = change.filter(|c| *c > 0) {
                self.share_experience(player, change);
            }
            change
        };
        let Some(change) = change else {
            return false;
        };
        if change > 0 {
            self.share_plot_experience_off_party(player, change);
        }
        true
    }

    /// The plot share of the companions outside the party (see
    /// [`Self::award_plot_experience`]), in NPC id order. A benched companion
    /// has no creature in the module: its held sheet gains the share, and
    /// the level it reaches is taken when it joins again.
    fn share_plot_experience_off_party(&mut self, giver: EntityId, change: i32) {
        let share =
            i32::try_from(i64::from(change.max(0)) * i64::from(PARTY_XP_SHARE_PERCENT) / 100)
                .unwrap_or(0);
        if share <= 0 {
            return;
        }
        let standing: Vec<EntityId> = self
            .party
            .slots
            .values()
            .filter_map(|s| s.entity)
            .filter(|e| *e != giver && !self.control().in_party(*e))
            .collect();
        for companion in standing {
            if let Some(given) = self.apply_experience(companion, share, false) {
                self.levelup.stats.xp_shared_off_party += i64::from(given);
            }
        }
        let mut benched = 0_i64;
        for carry in self.party.benched.values_mut() {
            if let Some(sheet) = carry.entity.sheet.as_mut() {
                let before = sheet.progression.experience;
                sheet.progression.experience = before.saturating_add(share);
                benched += i64::from(sheet.progression.experience - before);
            }
        }
        self.levelup.stats.xp_shared_off_party += benched;
    }

    /// Brings a member that joins the party up to the experience the
    /// engine gives it (ADR-0027 amendment 4, `CP-2`): at least the
    /// [`PARTY_XP_SHARE_PERCENT`] share of the player's experience and at
    /// least the table's threshold for the level it already has (a template
    /// can be above the level its own experience reaches). Never lowers it.
    /// The levels this reaches are pending, like the player's: taken by the
    /// automatic policy at the end of the tick or by a `LevelUp` command.
    pub(crate) fn sync_joining_experience(&mut self, member: EntityId) {
        let Some(player) = self.player() else {
            return;
        };
        if player == member {
            return;
        }
        let Some(rules) = self.rules.clone() else {
            return;
        };
        let (Some(player_xp), Some((xp, level))) = (
            self.sheet(player).map(|s| s.progression.experience),
            self.sheet(member)
                .map(|s| (s.progression.experience, s.hit_dice())),
        ) else {
            return;
        };
        let share =
            i32::try_from(i64::from(player_xp.max(0)) * i64::from(PARTY_XP_SHARE_PERCENT) / 100)
                .unwrap_or(0);
        let floor = u32::try_from(level)
            .ok()
            .filter(|l| *l >= 1)
            .and_then(|l| rules.xp_for_level(l).ok())
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(0);
        let target = xp.max(share).max(floor);
        if target > xp
            && let Some(given) = self.apply_experience(member, target, true)
        {
            self.levelup.stats.xp_synced += i64::from(given);
        }
    }

    /// (ADR-0027 amendment 35, `CP-9`, KotOR II) An NPC made from the party
    /// table (`SpawnAvailableNPC`, or a switch to one newly made available by
    /// template) has at least the party's share of the main character's
    /// experience, member or not. Its levels are pending, as on joining.
    /// Unlike joining, its own level sets no floor.
    pub(crate) fn sync_made_experience(&mut self, npc: EntityId) {
        if !self.game.traits().made_npc_gets_share {
            return;
        }
        let main = match &self.party.left_player {
            Some(c) => c.entity.sheet.as_ref(),
            None => self.player().and_then(|p| self.sheet(p)),
        };
        let (Some(main), Some(own)) = (
            main.map(|s| s.progression.experience),
            self.sheet(npc).map(|s| s.progression.experience),
        ) else {
            return;
        };
        let share = i32::try_from(i64::from(main.max(0)) * i64::from(PARTY_XP_SHARE_PERCENT) / 100)
            .unwrap_or(0);
        if share > own
            && let Some(given) = self.apply_experience(npc, share, true)
        {
            self.levelup.stats.xp_synced += i64::from(given);
        }
    }

    /// The write of [`Self::change_experience`]: the sheet, the counters and
    /// the event. Returns the change made, `None` for a non-creature.
    fn apply_experience(&mut self, creature: EntityId, value: i32, set: bool) -> Option<i32> {
        let is_player = self.player() == Some(creature);
        let Some(before) = self.sheet(creature).map(|s| s.progression.experience) else {
            self.effects.stats.xp_no_creature += 1;
            return None;
        };
        // Experience never decreases: a set below the
        // current value and a negative add are rejected and change nothing.
        let target = if set {
            value
        } else {
            before.saturating_add(value)
        };
        let rejected = target < before;
        let after = if rejected { before } else { target };
        let change = after.saturating_sub(before);
        if let Some(s) = self.sheet_mut(creature) {
            s.progression.experience = after;
        }
        let level = self
            .sheet(creature)
            .map_or(0, crate::creature::CreatureSheet::hit_dice);
        let level_pending = self
            .rules
            .as_deref()
            .and_then(|r| r.level_for_xp(i64::from(after)).ok())
            .and_then(|l| i32::try_from(l).ok())
            .is_some_and(|l| l > level);
        let stats = &mut self.effects.stats;
        if set {
            stats.xp_set_calls += 1;
        } else {
            stats.xp_calls += 1;
            stats.xp_given = stats.xp_given.saturating_add(i64::from(change));
            if is_player {
                stats.xp_to_player = stats.xp_to_player.saturating_add(i64::from(change));
            }
        }
        if rejected {
            return Some(0);
        }
        if level_pending {
            stats.levels_pending += 1;
        }
        let tick = self.tick();
        self.out.push(CoreEvent::ExperienceChanged {
            tick,
            creature,
            experience: after,
            change,
            level_pending,
        });
        Some(change)
    }
}
