// SPDX-License-Identifier: GPL-3.0-or-later

//! Level-up (ADR-0026 amendment 1, `specs/creature.md` section 8): taking a
//! pending level, by the `LevelUp` command or by the run's automatic policy.
//!
//! * **Pending.** A creature has a pending level when the experience table
//!   gives its experience a higher level than its hit dice
//!   ([`World::pending_level`]). It is computed on every read from the
//!   sheet and the rules handle, never stored, so a loaded save, a `SetXP`
//!   and a script's `GiveXPToCreature` all agree.
//! * **Taking it.** One level in one class: the table-driven gain comes
//!   from [`cotoroid_rules::RulesTables::level_gain`] (hit die plus the base
//!   Constitution modifier, the Force die, the class tables' attack and save
//!   changes, the automatic feat grants, feat picks, skill points and power
//!   picks); the picks come from the command's [`LevelUpChoices`], then, if
//!   asked (`fill_automatic`) or under the automatic policy, from the
//!   documented automatic policy. A refused level changes nothing.
//! * **Unspent picks** stay on the sheet (`Progression::skill_points`,
//!   `feat_picks`, `power_picks`) and add to the next level's.
//! * **The automatic policy** ([`LevelUpPolicy::Automatic`], a run setting,
//!   not saved) takes every pending level of [`World::level_up_subjects`] at
//!   the end of the tick that made it pending (after the script phase), in
//!   the class [`default_class`] picks, spending everything by the rules
//!   crate's policy. It is for the bot and for runs with no choices; it is
//!   not a claim about the original's recommended picks.
//! * **Who levels.** The player, and party members (ADR-0027) through the
//!   party check of the command (`ControlState::in_party`) and
//!   [`World::level_up_subjects`], the one place the party code adds its
//!   members to.
//!
//! Nothing here names a module, tag or resref of the game, draws a random
//! number or reads a clock.

use std::collections::BTreeMap;

use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, LevelUpChoices, LevelUpRefusal, RejectReason,
};
use cotoroid_rules::{
    ClassId, ClassLevel, FeatId, FeatSlots, Held, PickError, PickState, RulesTables, SkillId,
    SpellId, levelup::BuildStats,
};

use crate::alignment::AlignmentBand;
use crate::creature::{AbilityScores, CreatureSheet, MAX_CLASSES};
use crate::world::World;

/// How pending levels are taken in a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LevelUpPolicy {
    /// Only the `LevelUp` command takes a level (the default).
    #[default]
    Manual,
    /// Every pending level of [`World::level_up_subjects`] is taken at the
    /// end of its tick, with the automatic picks.
    Automatic,
}

/// Which recommendation the automatic fill of a level follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickPolicy {
    /// The recommended picks (ADR-0027 amendment 4, ADR-0026 amendment 25):
    /// everyone's level-ups. `light_side` chooses the Force power ranking.
    Recommended {
        /// Whether the creature follows the light-side ranking: every band
        /// but the dark one.
        light_side: bool,
        /// Whether the creature is the player, whose skills follow the
        /// player's advice (Persuade first; ADR-0026 amendment 26).
        player: bool,
    },
}

/// Level-up counters (not hashed; the CLI prints them).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LevelUpStats {
    /// `LevelUp` commands, as `accepted` or `rejected:<refusal>`.
    pub commands: BTreeMap<String, u64>,
    /// Levels taken by a command.
    pub taken_by_command: u64,
    /// Levels taken by the automatic policy.
    pub taken_by_policy: u64,
    /// Levels taken per class row.
    pub by_class: BTreeMap<i32, u64>,
    /// Automatic levels the policy could not take, by refusal.
    pub policy_refused: BTreeMap<String, u64>,
    /// Hit points gained, Force points gained.
    pub hit_points: i64,
    /// Force points gained.
    pub force_points: i64,
    /// Skill ranks bought.
    pub skill_ranks: u64,
    /// Feats gained (grants and picks).
    pub feats: u64,
    /// Powers gained.
    pub powers: u64,
    /// Levels whose gain was floored at 1 hit point.
    pub hit_point_floor: u64,
    /// `ShowLevelUpGUI` calls and how many found a pending level.
    pub gui_calls: u64,
    /// `ShowLevelUpGUI` calls that found a pending level.
    pub gui_pending: u64,
    /// Experience forced by the test-only flag.
    pub forced_experience: u64,
    /// Levels the engine took for party members (ADR-0027 amendment 4).
    #[serde(default)]
    pub taken_for_members: u64,
    /// Members found with a pending level.
    #[serde(default)]
    pub member_levels_checked: u64,
    /// Experience the party members got as their share of the player's
    /// (`CP-1`).
    #[serde(default)]
    pub xp_shared: i64,
    /// Plot experience companions outside the party got (standing in the
    /// module or benched). Left out of a save while 0, so
    /// older saves re-encode to the same bytes.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub xp_shared_off_party: i64,
    /// Experience members were brought up by when they joined.
    #[serde(default)]
    pub xp_synced: i64,
    /// `AddMultiClass` calls, as `accepted` or `ignored:<refusal>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub class_changes: BTreeMap<String, u64>,
}

/// Why an `AddMultiClass` was ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassChangeRefusal {
    /// The object is not a creature with a sheet.
    NotACreature,
    /// The row is not a class of the profile's table, or not one a character
    /// can take (`playerclass`).
    BadClass,
    /// A class the creature does not hold, and it holds three already.
    TooManyClasses,
}

impl ClassChangeRefusal {
    /// The stable name (counters, the CLI).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotACreature => "not_a_creature",
            Self::BadClass => "bad_class",
            Self::TooManyClasses => "too_many_classes",
        }
    }
}

/// A refusal's stable name (counters, the CLI).
#[must_use]
pub const fn refusal_name(r: LevelUpRefusal) -> &'static str {
    match r {
        LevelUpRefusal::NotACreature => "not_a_creature",
        LevelUpRefusal::Dead => "dead",
        LevelUpRefusal::NoRules => "no_rules",
        LevelUpRefusal::AtLevelCap => "at_level_cap",
        LevelUpRefusal::NoPendingLevel => "no_pending_level",
        LevelUpRefusal::BadClass => "bad_class",
        LevelUpRefusal::BadSkill => "bad_skill",
        LevelUpRefusal::NotEnoughSkillPoints => "not_enough_skill_points",
        LevelUpRefusal::BadFeat => "bad_feat",
        LevelUpRefusal::BadPower => "bad_power",
        LevelUpRefusal::BadAbility => "bad_ability",
        _ => "other",
    }
}

/// The level-up part of the world.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct LevelUpWorld {
    pub(crate) policy: LevelUpPolicy,
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: LevelUpStats,
    /// Experience to give at the start of a tick: `(tick, creature,
    /// amount)`, in the order added (the test-only flag).
    pub(crate) forced: Vec<(u64, EntityId, i32)>,
}

/// Whether `body` is the level-up command.
#[must_use]
pub(crate) fn is_level_command(body: &CoreCommand) -> bool {
    matches!(body, CoreCommand::LevelUp { .. })
}

/// The class a level goes in by default: the last class of the list, which
/// `AddMultiClass` makes the new one.
#[must_use]
pub fn default_class(sheet: &CreatureSheet) -> Option<i32> {
    sheet.classes.last().map(|c| c.class)
}

fn pick_refusal(e: PickError) -> LevelUpRefusal {
    match e {
        PickError::BadSkill => LevelUpRefusal::BadSkill,
        PickError::NotEnoughSkillPoints => LevelUpRefusal::NotEnoughSkillPoints,
        PickError::BadFeat => LevelUpRefusal::BadFeat,
        PickError::BadPower => LevelUpRefusal::BadPower,
        PickError::BadAbility => LevelUpRefusal::BadAbility,
    }
}

fn row(n: i32) -> Option<u32> {
    u32::try_from(n).ok()
}

fn as_i32(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Everything a level needs, computed and checked before anything changes.
struct Plan {
    class: i32,
    class_level: i32,
    level: i32,
    hit_points: i32,
    force_points: i32,
    attack_bonus: i32,
    saves: [i32; 3],
    skill_points: i32,
    skill_left: i32,
    skills: Vec<(i32, u32)>,
    feat_picks: [i32; 2],
    feat_left: [i32; 2],
    granted: Vec<i32>,
    picked: Vec<i32>,
    power_picks: i32,
    power_left: i32,
    powers: Vec<i32>,
    /// Powers the level grants outright, no pick spent.
    granted_powers: Vec<i32>,
    abilities: Vec<(u8, u32)>,
}

impl World {
    /// The run's level-up policy.
    #[must_use]
    pub fn level_up_policy(&self) -> LevelUpPolicy {
        self.levelup.policy
    }

    /// Sets the run's level-up policy (a run setting; it is not saved).
    pub fn set_level_up_policy(&mut self, policy: LevelUpPolicy) {
        self.levelup.policy = policy;
    }

    /// The level-up counters.
    #[must_use]
    pub fn level_up_stats(&self) -> &LevelUpStats {
        &self.levelup.stats
    }

    /// `AddMultiClass(class, creature)` (ADR-0052): the
    /// class joins the list at class level 0, so it is the last class and the
    /// next levels go in it, and the creature is given the experience that
    /// reaches the first threshold above what it holds, through the ordinary
    /// award (the player's is shared with the party). The level itself is
    /// taken as any other. A class already on the list changes nothing and
    /// gives nothing (repeats are unconfirmed against the original game). The class must
    /// be a row a character can take and fit in the three-class list.
    ///
    /// # Errors
    ///
    /// The refusal; nothing changed. The call is counted either way.
    pub fn add_multi_class(
        &mut self,
        creature: EntityId,
        class: i32,
    ) -> Result<(), ClassChangeRefusal> {
        let result = self.check_class_change(creature, class);
        if result.is_ok() {
            self.join_class(creature, class);
        }
        let key = match result {
            Ok(()) => "accepted".to_owned(),
            Err(r) => format!("ignored:{}", r.name()),
        };
        *self.levelup.stats.class_changes.entry(key).or_insert(0) += 1;
        result
    }

    fn join_class(&mut self, creature: EntityId, class: i32) {
        let before = self.mastery_of(creature);
        let overwrite = self.game.traits().multiclass_overwrites_second_slot;
        let joined = self.sheet_mut(creature).is_some_and(|s| {
            if overwrite && s.classes.len() >= MAX_CLASSES {
                s.overwrite_second_class(class)
            } else {
                s.insert_class(class)
            }
        });
        if !joined {
            return;
        }
        if let Some(grant) = self.multiclass_experience(creature) {
            self.change_experience(creature, grant, false);
        }
        self.mastery_changed(creature, before, 0);
    }

    /// The experience `AddMultiClass` gives `creature` after the class
    /// change: KotOR I's reaches the first threshold above the experience
    /// held; KotOR II's is `exptable[hit dice] -
    /// experience` when positive (`GameTraits::multiclass_xp_from_hit_dice`).
    fn multiclass_experience(&self, creature: EntityId) -> Option<i32> {
        let rules = self.rules.as_deref()?;
        let sheet = self.sheet(creature)?;
        let experience = i64::from(sheet.progression.experience);
        let target = if self.game.traits().multiclass_xp_from_hit_dice {
            let next = u32::try_from(sheet.hit_dice()).ok()?.checked_add(1)?;
            if next > rules.level_cap() {
                return None;
            }
            rules.exp.xp_for_level(next)?
        } else {
            rules.next_xp_threshold(experience)?
        };
        i32::try_from(target - experience)
            .ok()
            .filter(|grant| *grant > 0 || !self.game.traits().multiclass_xp_from_hit_dice)
    }

    fn check_class_change(&self, creature: EntityId, class: i32) -> Result<(), ClassChangeRefusal> {
        let sheet = self
            .sheet(creature)
            .ok_or(ClassChangeRefusal::NotACreature)?;
        if let Some(rules) = self.rules.as_deref() {
            let id = ClassId(row(class).ok_or(ClassChangeRefusal::BadClass)?);
            let info = rules.class(id).map_err(|_| ClassChangeRefusal::BadClass)?;
            if !info.player_class {
                return Err(ClassChangeRefusal::BadClass);
            }
        } else if class < 0 {
            return Err(ClassChangeRefusal::BadClass);
        }
        if !sheet.holds_class(class)
            && sheet.classes.len() >= MAX_CLASSES
            && !self.game.traits().multiclass_overwrites_second_slot
        {
            return Err(ClassChangeRefusal::TooManyClasses);
        }
        Ok(())
    }

    /// The level `creature`'s experience reaches when it is higher than its
    /// hit dice (a pending level), else `None`. `None` too for a creature
    /// without a sheet, a world without rules tables, and a creature at the
    /// level cap.
    #[must_use]
    pub fn pending_level(&self, creature: EntityId) -> Option<u32> {
        let rules = self.rules.as_deref()?;
        let sheet = self.sheet(creature)?;
        if sheet.classes.is_empty() {
            return None;
        }
        let reached = rules
            .level_for_xp(i64::from(sheet.progression.experience))
            .ok()?;
        (i64::from(reached) > i64::from(sheet.hit_dice())).then_some(reached)
    }

    /// The creatures the automatic policy levels: the player, then the
    /// other party members in party order (ADR-0027).
    #[must_use]
    pub fn level_up_subjects(&self) -> Vec<EntityId> {
        let player = self.player();
        player
            .into_iter()
            .chain(
                self.control
                    .party()
                    .iter()
                    .copied()
                    .filter(|e| Some(*e) != player),
            )
            .collect()
    }

    /// The Force powers `creature` knows, as the level-up reads them
    /// (ascending `spells` rows): the known-powers store of ADR-0028
    /// ([`World::known_powers`]), which holds the class lists of the template,
    /// the player spec's powers and the powers taken at level-up alike.
    #[must_use]
    pub fn known_level_up_powers(&self, creature: EntityId) -> Vec<i32> {
        self.known_powers(creature)
    }

    /// Adds Force powers (`spells` rows) to what `creature` knows, without
    /// repeats, through [`World::learn_power`]. See
    /// [`World::known_level_up_powers`].
    pub fn grant_level_up_powers(&mut self, creature: EntityId, powers: &[i32]) {
        for p in powers {
            self.learn_power(creature, *p);
        }
    }

    /// **Test-only.** Gives `creature` `amount` experience at the start of
    /// tick `tick`, as `GiveXPToCreature` would, for runs whose content
    /// gives none (`module run --force-xp`).
    pub fn force_experience(&mut self, tick: u64, creature: EntityId, amount: i32) {
        self.levelup.forced.push((tick, creature, amount));
    }

    /// The level-up phase at the start of a tick: forced experience.
    pub(crate) fn levelup_start_phase(&mut self) {
        if self.levelup.forced.is_empty() {
            return;
        }
        let now = self.tick.0;
        let due: Vec<(EntityId, i32)> = self
            .levelup
            .forced
            .iter()
            .filter(|(t, _, _)| *t == now)
            .map(|(_, c, a)| (*c, *a))
            .collect();
        for (creature, amount) in due {
            if self.change_experience(creature, amount, false) {
                self.levelup.stats.forced_experience += 1;
            }
        }
    }

    /// The level-up phase at the end of a tick: under the automatic policy
    /// every subject takes its pending levels by the recommended picks, the
    /// player as each party member (ADR-0027 amendment 4, ADR-0026 amendment
    /// 24). Without the policy nobody levels by itself: the player
    /// and the members have pending levels that `CoreCommand::LevelUp` takes.
    pub(crate) fn levelup_end_phase(&mut self) {
        if self.levelup.policy != LevelUpPolicy::Automatic {
            return;
        }
        let player = self.player();
        for creature in self.level_up_subjects() {
            if Some(creature) == player {
                let policy = self.fill_policy(creature);
                self.take_pending_levels(creature, policy);
            } else {
                self.level_member(creature);
            }
        }
    }

    /// The picks `fill_automatic` follows for `creature`: the recommended
    /// ones for everyone, the player included (ADR-0027 amendment 4, ADR-0026
    /// amendment 25), so the level-up screen's auto-fill, its default choices
    /// and the automatic policy agree for everyone. The table-order picks
    /// gave a Jedi the lowest rows (heavy armour, Cautious) over the class's
    /// advice.
    pub(crate) fn fill_policy(&self, creature: EntityId) -> PickPolicy {
        let light_side = self
            .sheet(creature)
            .is_some_and(|s| AlignmentBand::of(s.good_evil) != AlignmentBand::Dark);
        let player = self.player() == Some(creature);
        PickPolicy::Recommended { light_side, player }
    }

    /// Takes every pending level of a party member by the recommended picks
    /// (ADR-0027 amendment 4, under the automatic policy). A dead member
    /// waits; a member without a pending level costs one table lookup.
    pub(crate) fn level_member(&mut self, creature: EntityId) {
        if self.pending_level(creature).is_none() || self.is_dead(creature) {
            return;
        }
        let policy = self.fill_policy(creature);
        self.take_pending_levels(creature, policy);
        self.levelup.stats.member_levels_checked += 1;
    }

    /// Takes every pending level of `creature` with the automatic picks of
    /// `policy`, bounded by the level cap of the tables (and by the cap of
    /// 32,767 levels a sheet can hold).
    fn take_pending_levels(&mut self, creature: EntityId, policy: PickPolicy) {
        for _ in 0..64 {
            if self.pending_level(creature).is_none() {
                break;
            }
            let auto = LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            };
            if let Err(r) = self.take_level_with(creature, &auto, true, policy) {
                *self
                    .levelup
                    .stats
                    .policy_refused
                    .entry(refusal_name(r).to_owned())
                    .or_insert(0) += 1;
                break;
            }
            if self.player() != Some(creature) {
                self.levelup.stats.taken_for_members += 1;
            }
        }
    }

    /// Validates and applies one `LevelUp` command (phase 1).
    ///
    /// # Errors
    ///
    /// The command's reject reason; nothing changed.
    pub(crate) fn run_level_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let CoreCommand::LevelUp { actor, choices } = body else {
            return Err(RejectReason::UnsupportedCommand);
        };
        let result = self.check_actor(*actor, false, None, false).and_then(|()| {
            self.take_level(*actor, choices, false)
                .map_err(RejectReason::CannotLevelUp)
        });
        let key = match result {
            Ok(()) => "accepted".to_owned(),
            Err(RejectReason::CannotLevelUp(r)) => format!("rejected:{}", refusal_name(r)),
            Err(_) => "rejected:actor".to_owned(),
        };
        *self.levelup.stats.commands.entry(key).or_insert(0) += 1;
        result
    }

    /// Takes one pending level of `creature` with `choices` (see the module
    /// docs) and reports it as [`CoreEvent::LevelGained`].
    ///
    /// # Errors
    ///
    /// The refusal; nothing changed.
    pub(crate) fn take_level(
        &mut self,
        creature: EntityId,
        choices: &LevelUpChoices,
        automatic: bool,
    ) -> Result<(), LevelUpRefusal> {
        let policy = self.fill_policy(creature);
        self.take_level_with(creature, choices, automatic, policy)
    }

    /// [`Self::take_level`] with the automatic fill of `policy`.
    ///
    /// # Errors
    ///
    /// The refusal; nothing changed.
    pub(crate) fn take_level_with(
        &mut self,
        creature: EntityId,
        choices: &LevelUpChoices,
        automatic: bool,
        policy: PickPolicy,
    ) -> Result<(), LevelUpRefusal> {
        let rules = self.rules.clone();
        let plan = {
            let sheet = self.sheet(creature).ok_or(LevelUpRefusal::NotACreature)?;
            if sheet.is_dead() {
                return Err(LevelUpRefusal::Dead);
            }
            let rules = rules.as_deref().ok_or(LevelUpRefusal::NoRules)?;
            plan_level(rules, sheet, choices, policy)?
        };
        let tick = self.tick();
        let (gain_hp, floored) = (plan.hit_points.max(1), plan.hit_points < 1);
        let rank_count: u64 = plan.skills.iter().map(|(_, n)| u64::from(*n)).sum();
        // What the maximums were before the level.
        let (hp_before, fp_before) = self
            .derived(creature)
            .map_or((0, 0), |d| (d.max_hit_points, d.max_force_points));
        let Some(sheet) = self.sheet_mut(creature) else {
            return Err(LevelUpRefusal::NotACreature);
        };
        let old_abilities = sheet.abilities;
        // A Jedi level gives its Force die plus the base
        // Wisdom and Charisma modifiers, at least 1; a class without a Force
        // die gives none.
        let m = cotoroid_rules::ability_modifier;
        let wisdom = rules
            .as_deref()
            .filter(|r| crate::derived::follows_wisdom(r))
            .map(|r| {
                let total = |s: &CreatureSheet| {
                    let dormant = if crate::derived::holds_force_class(r, s) {
                        i64::from(s.dormant_force)
                    } else {
                        0
                    };
                    crate::derived::level_force_points(r, s, m(s.abilities.wisdom), 0)
                        .saturating_add(dormant)
                };
                let mut after = sheet.clone();
                after.add_class_levels(plan.class, 1);
                let step = total(&after).saturating_sub(total(sheet));
                i32::try_from(step).unwrap_or(0)
            });
        // KotOR II: what the new level adds to the whole sum, so a
        // first Force-using level brings the Wisdom of the levels before it.
        let force_gain = if let Some(step) = wisdom {
            step
        } else if plan.force_points > 0 {
            plan.force_points
                .saturating_add(m(sheet.abilities.wisdom))
                .saturating_add(m(sheet.abilities.charisma))
                .max(1)
        } else {
            0
        };
        sheet.add_class_levels(plan.class, 1);
        sheet.max_hit_points = sheet.max_hit_points.saturating_add(gain_hp);
        sheet.max_force_points = sheet.max_force_points.saturating_add(force_gain).max(0);
        let p = &mut sheet.progression;
        for f in plan.granted.iter().chain(plan.picked.iter()) {
            if !p.feats.contains(f) {
                p.feats.push(*f);
            }
        }
        for (skill, n) in &plan.skills {
            let Some(i) = usize::try_from(*skill).ok() else {
                continue;
            };
            if p.skills.len() <= i {
                p.skills.resize(i + 1, 0);
            }
            p.skills[i] = p.skills[i].saturating_add(i32::try_from(*n).unwrap_or(0));
        }
        p.skill_points = plan.skill_left;
        p.feat_picks = plan.feat_left;
        p.power_picks = plan.power_left;
        for (ability, n) in &plan.abilities {
            raise_ability(&mut sheet.abilities, *ability, *n);
        }
        // An ability point moves the maximums of
        // every past level, this one included.
        let (hp_step, fp_step) = self.base_ability_steps(creature, &old_abilities);
        if let Some(sheet) = self.sheet_mut(creature) {
            sheet.max_hit_points = sheet.max_hit_points.saturating_add(hp_step);
            sheet.max_force_points = sheet.max_force_points.saturating_add(fp_step).max(0);
        }
        // Current hit points become the new maximum;
        // current Force points rise by the net gain of the maximum.
        let (max_hit_points, max_force) = self
            .derived(creature)
            .map_or((0, 0), |d| (d.max_hit_points, d.max_force_points));
        let temporary = self.effects.temporary_hit_points(creature);
        if let Some(sheet) = self.sheet_mut(creature) {
            sheet.hit_points = max_hit_points.saturating_add(temporary);
            sheet.force_points = sheet
                .force_points
                .saturating_add(max_force.saturating_sub(fp_before))
                .clamp(0, max_force.max(sheet.force_points));
        }
        let gain_hp = max_hit_points.saturating_sub(hp_before);
        let force_gain = max_force.saturating_sub(fp_before);
        self.grant_level_up_powers(creature, &plan.granted_powers);
        self.grant_level_up_powers(creature, &plan.powers);
        let stats = &mut self.levelup.stats;
        if automatic {
            stats.taken_by_policy += 1;
        } else {
            stats.taken_by_command += 1;
        }
        *stats.by_class.entry(plan.class).or_insert(0) += 1;
        stats.hit_points += i64::from(gain_hp);
        stats.force_points += i64::from(force_gain);
        stats.skill_ranks += rank_count;
        stats.feats += (plan.granted.len() + plan.picked.len()) as u64;
        stats.powers += (plan.granted_powers.len() + plan.powers.len()) as u64;
        stats.hit_point_floor += u64::from(floored);
        let mut feats = plan.granted;
        feats.extend(plan.picked);
        let mut powers = plan.granted_powers;
        powers.extend(plan.powers);
        self.out.push(CoreEvent::LevelGained {
            tick,
            creature,
            class: plan.class,
            class_level: plan.class_level,
            level: plan.level,
            hit_points: gain_hp,
            max_hit_points,
            force_points: force_gain,
            attack_bonus: plan.attack_bonus,
            saves: plan.saves,
            skill_points: plan.skill_points,
            skills: plan.skills,
            feat_picks: plan.feat_picks,
            feats,
            power_picks: plan.power_picks,
            powers,
            automatic,
            abilities: plan.abilities,
        });
        // A player level moves the prestige tier of drift.
        self.influence_level_gained(creature);
        if self.player() == Some(creature) {
            self.keep_player_level();
        }
        Ok(())
    }

    /// Pure computation of default level-up choices for `creature`'s next pending level (ADR-0035).
    pub fn default_level_up_choices(
        &self,
        creature: EntityId,
    ) -> Result<LevelUpChoices, LevelUpRefusal> {
        let sheet = self.sheet(creature).ok_or(LevelUpRefusal::NotACreature)?;
        if sheet.is_dead() {
            return Err(LevelUpRefusal::Dead);
        }
        if self.pending_level(creature).is_none() {
            return Err(LevelUpRefusal::NoPendingLevel);
        }
        let rules = self.rules.as_deref().ok_or(LevelUpRefusal::NoRules)?;
        let auto = LevelUpChoices {
            fill_automatic: true,
            ..Default::default()
        };
        let plan = plan_level(rules, sheet, &auto, self.fill_policy(creature))?;
        Ok(LevelUpChoices {
            class: Some(plan.class),
            skills: plan.skills,
            feats: plan.picked,
            powers: plan.powers,
            fill_automatic: false,
            abilities: plan.abilities,
        })
    }
}

/// What a level in one class gives and offers before any pick: the part of
/// the check that [`plan_level`] (the command and the automatic policy) and
/// the options query ([`World::level_up_options`]) share, so what is offered
/// is what is accepted.
pub(crate) struct LevelBase {
    /// The class row.
    pub(crate) class_row: i32,
    /// The class.
    pub(crate) class: ClassId,
    /// The hit dice now.
    pub(crate) level: i32,
    /// The total level the level reaches.
    pub(crate) new_level: u32,
    /// The table-driven gain.
    pub(crate) gain: cotoroid_rules::LevelGain,
    /// Skill points to spend: this level's and the unspent ones.
    pub(crate) skill_avail: i32,
    /// Feat picks to spend: regular, bonus.
    pub(crate) feat_avail: [i32; 2],
    /// Force power picks to spend.
    pub(crate) power_avail: i32,
    /// Ability points the level grants.
    pub(crate) ability_avail: i32,
    /// The feats the class grants now (not yet held).
    pub(crate) granted: Vec<i32>,
    /// The Force powers the level grants outright, not yet known.
    pub(crate) granted_powers: Vec<i32>,
    /// Feats held after the automatic grants.
    pub(crate) held_feats: Vec<i32>,
    /// Skill ranks now, by skill row.
    pub(crate) ranks: Vec<i32>,
    /// Known Force powers now.
    pub(crate) powers: Vec<i32>,
    /// The classes held after the level (the rank cap reads them).
    pub(crate) held_classes: Vec<ClassId>,
    /// Base abilities and the base attack bonus before the level
    /// (the feat requirements read them).
    pub(crate) stats: BuildStats,
    /// Whether the creature is the player character, the only one offered
    /// a conversation power.
    pub(crate) player: bool,
}

impl LevelBase {
    /// What decides which skills are class skills: the classes after the
    /// level and the feats held before it.
    pub(crate) fn held(&self) -> Held<'_> {
        let before = self.held_feats.len().saturating_sub(self.granted.len());
        Held {
            classes: &self.held_classes,
            feats: &self.held_feats[..before],
        }
    }

    /// The state every feat requirement of the level reads,
    /// for the options query and the command alike: the skill ranks and
    /// the feats held before this level's purchases (the automatic grants
    /// count), so a rank or a feat bought in the level unlocks nothing
    /// until the next one. The character level is the level reached.
    pub(crate) fn pick_state(&self) -> PickState<'_> {
        PickState {
            character_level: self.new_level,
            feats: &self.held_feats,
            ranks: &self.ranks,
            powers: &self.powers,
            player: self.player,
        }
    }
}

/// The checks every level goes through, in order: the level cap, a pending
/// level, the class (named, else the policy's; an existing class always
/// qualifies, a new one must be a class a character can take and fit), and
/// the table-driven gain. Nothing is changed.
///
/// # Errors
///
/// The refusal, in check order.
pub(crate) fn level_base(
    rules: &RulesTables,
    sheet: &CreatureSheet,
    class: Option<i32>,
    player: bool,
) -> Result<LevelBase, LevelUpRefusal> {
    let level = sheet.hit_dice();
    let cap = rules.level_cap();
    if cap > 0 && i64::from(level) >= i64::from(cap) {
        return Err(LevelUpRefusal::AtLevelCap);
    }
    let reached = rules
        .level_for_xp(i64::from(sheet.progression.experience))
        .map_err(|_| LevelUpRefusal::NoRules)?;
    if i64::from(reached) <= i64::from(level) {
        return Err(LevelUpRefusal::NoPendingLevel);
    }
    // Once a second class is on the list, levels go in the last class and no
    // other (ADR-0052).
    if let Some(named) = class
        && sheet.classes.len() > 1
        && default_class(sheet) != Some(named)
    {
        return Err(LevelUpRefusal::BadClass);
    }
    let class_row = class
        .or_else(|| default_class(sheet))
        .ok_or(LevelUpRefusal::BadClass)?;
    let class = ClassId(row(class_row).ok_or(LevelUpRefusal::BadClass)?);
    let class_info = rules.class(class).map_err(|_| LevelUpRefusal::BadClass)?;
    if !sheet.holds_class(class_row)
        && (!class_info.player_class || sheet.classes.len() >= MAX_CLASSES)
    {
        return Err(LevelUpRefusal::BadClass);
    }
    let levels: Vec<ClassLevel> = sheet
        .classes
        .iter()
        .filter_map(|c| {
            Some(ClassLevel::new(
                ClassId(row(c.class)?),
                u32::try_from(c.level).ok()?,
            ))
        })
        .collect();
    let con = sheet.abilities.constitution_modifier();
    let int = cotoroid_rules::ability_modifier(sheet.abilities.intelligence);
    let gain = rules
        .level_gain(&levels, class, con, int)
        .map_err(|_| LevelUpRefusal::BadClass)?;
    let new_level = gain.character_level;
    let mut after: Vec<ClassLevel> = levels.clone();
    match after.iter_mut().find(|e| e.class == class) {
        Some(e) => e.levels = e.levels.saturating_add(1),
        None => after.push(ClassLevel::new(class, 1)),
    }
    let held_classes: Vec<ClassId> = after.iter().map(|e| e.class).collect();
    // The requirements read the values from before the
    // level: the scores now and the base attack bonus of the classes held
    // now.
    let stats = BuildStats {
        abilities: sheet.abilities.to_array(),
        attack_bonus: rules.base_attack_bonus(&levels).unwrap_or(0),
    };

    // What is available: this level's and the unspent ones.
    let p = &sheet.progression;
    let skill_avail = p.skill_points.saturating_add(gain.skill_points);
    let feat_avail = [
        p.feat_picks[0].saturating_add(gain.feat_slots.regular),
        p.feat_picks[1].saturating_add(gain.feat_slots.bonus),
    ];
    let power_avail = p.power_picks.saturating_add(gain.power_picks);

    // Feats held after the automatic grants.
    let mut held_feats: Vec<i32> = p.feats.clone();
    // The game's Force-user-level feats read the sum of
    // the Force-user levels; the others, the class level.
    let traits = crate::prestige::traits_of(rules);
    let granted: Vec<i32> =
        crate::prestige::granted_feats(rules, traits, class, &gain.granted_feats, &after)
            .into_iter()
            .filter(|f| !held_feats.contains(f))
            .collect();
    held_feats.extend(granted.iter().copied());
    // Milestone powers and forms cost no pick.
    let granted_powers = crate::prestige::milestone_powers(rules, traits, class, &after, &p.powers);

    Ok(LevelBase {
        class_row,
        class,
        level,
        new_level,
        skill_avail,
        feat_avail,
        power_avail,
        ability_avail: rules.ability_points_at(new_level),
        granted,
        granted_powers,
        held_feats,
        ranks: p.skills.clone(),
        powers: p.powers.clone(),
        held_classes,
        stats,
        gain,
        player,
    })
}

/// Which pick lists `feat` is selectable in: `(regular, bonus)`, with its
/// prerequisites met and not held; `None` when neither. Whether a set of
/// feats fits the picks left is [`assign_feat_picks`].
pub(crate) fn feat_lists(
    rules: &RulesTables,
    class: ClassId,
    feat: FeatId,
    state: &PickState<'_>,
    stats: &BuildStats,
) -> Option<(bool, bool)> {
    let on = |bonus| {
        rules
            .check_feat_pick_stats(class, feat, bonus, state, stats)
            .is_ok()
    };
    let (regular, bonus) = (on(false), on(true));
    (regular || bonus).then_some((regular, bonus))
}

/// The picks of `avail` (regular, bonus) left after the feats whose lists
/// are `lists`: a feat only the regular list holds (X)
/// takes a regular pick, one only the bonus list holds (Y) a bonus pick,
/// and one on both (Z) a regular pick first, then a bonus pick. The set fits
/// when X <= regular, Y <= bonus and X + Y + Z <= regular + bonus, whatever
/// the order the feats were named in (the level-up screen counts the same
/// way). `None` when it does not fit.
fn assign_feat_picks(avail: [i32; 2], lists: &[(bool, bool)]) -> Option<[i32; 2]> {
    let count = |want: (bool, bool)| i32::try_from(lists.iter().filter(|l| **l == want).count());
    let x = count((true, false)).ok()?;
    let y = count((false, true)).ok()?;
    let z = count((true, true)).ok()?;
    let [regular, bonus] = [avail[0].max(0), avail[1].max(0)];
    if x > regular || y > bonus || x + y + z > regular + bonus {
        return None;
    }
    let either_regular = z.min(regular - x);
    let either_bonus = z - either_regular;
    Some([avail[0] - x - either_regular, avail[1] - y - either_bonus])
}

/// Whether a power pick of `spell` is allowed with `left` picks left.
pub(crate) fn power_pick_allowed(
    rules: &RulesTables,
    class: ClassId,
    spell: SpellId,
    left: i32,
    state: &PickState<'_>,
) -> bool {
    left >= 1 && rules.power_learnable(class, spell, state)
}

/// Adds `n` points to ability `index` (0 to 5) of the base scores.
fn raise_ability(scores: &mut AbilityScores, index: u8, n: u32) {
    let mut a = scores.to_array();
    if let Some(slot) = a.get_mut(usize::from(index)) {
        *slot = slot.saturating_add(i32::try_from(n).unwrap_or(i32::MAX));
    }
    *scores = AbilityScores::from_array(a);
}

/// The level of `sheet` with `choices`, checked and complete (see the module
/// docs); nothing is changed.
fn plan_level(
    rules: &RulesTables,
    sheet: &CreatureSheet,
    choices: &LevelUpChoices,
    policy: PickPolicy,
) -> Result<Plan, LevelUpRefusal> {
    let PickPolicy::Recommended { player, .. } = policy;
    let base = level_base(rules, sheet, choices.class, player)?;
    let LevelBase {
        class_row,
        class,
        new_level,
        skill_avail,
        feat_avail,
        power_avail,
        ability_avail,
        granted,
        stats,
        gain,
        ..
    } = &base;
    let held = base.held();
    let (class_row, class, new_level) = (*class_row, *class, *new_level);
    let (skill_avail, feat_avail, power_avail, ability_avail) =
        (*skill_avail, *feat_avail, *power_avail, *ability_avail);
    let granted = granted.clone();
    let granted_powers = base.granted_powers.clone();
    // What the level changes as it goes; the feat requirements read `base`
    // not these.
    let mut held_feats = base.held_feats.clone();
    let mut ranks = base.ranks.clone();
    let mut powers_now = base.powers.clone();
    powers_now.extend(granted_powers.iter().copied());

    // Skills.
    let named_skills = choices
        .skills
        .iter()
        .map(|(s, n)| Ok((SkillId(row(*s).ok_or(LevelUpRefusal::BadSkill)?), *n)))
        .collect::<Result<Vec<_>, LevelUpRefusal>>()?;
    let spent = rules
        .check_skill_picks_held(class, held, new_level, &ranks, &named_skills, skill_avail)
        .map_err(pick_refusal)?;
    let mut skill_left = skill_avail - spent;
    let mut skills: BTreeMap<i32, u32> = BTreeMap::new();
    for (s, n) in &named_skills {
        *skills.entry(as_i32(s.0)).or_insert(0) += n;
    }
    let add_ranks = |ranks: &mut Vec<i32>, s: i32, n: u32| {
        if let Ok(i) = usize::try_from(s) {
            if ranks.len() <= i {
                ranks.resize(i + 1, 0);
            }
            ranks[i] = ranks[i].saturating_add(i32::try_from(n).unwrap_or(0));
        }
    };
    for (s, n) in &skills {
        add_ranks(&mut ranks, *s, *n);
    }

    // Feats: the prerequisites are checked in the order named (an earlier
    // pick can satisfy a later one's), the picks they take are counted as a
    // set (`assign_feat_picks`), so the order does not decide whether they
    // fit.
    let mut picked: Vec<i32> = Vec::new();
    let mut named_lists: Vec<(bool, bool)> = Vec::new();
    for f in &choices.feats {
        let feat = FeatId(row(*f).ok_or(LevelUpRefusal::BadFeat)?);
        if held_feats.contains(f) {
            return Err(LevelUpRefusal::BadFeat);
        }
        let lists = feat_lists(rules, class, feat, &base.pick_state(), stats)
            .ok_or(LevelUpRefusal::BadFeat)?;
        named_lists.push(lists);
        held_feats.push(*f);
        picked.push(*f);
    }
    let mut feat_left =
        assign_feat_picks(feat_avail, &named_lists).ok_or(LevelUpRefusal::BadFeat)?;

    // Powers.
    let mut powers: Vec<i32> = Vec::new();
    let mut known = powers_now.clone();
    let mut power_left = power_avail;
    for s in &choices.powers {
        let spell = SpellId(row(*s).ok_or(LevelUpRefusal::BadPower)?);
        let state = PickState {
            character_level: new_level,
            feats: &held_feats,
            ranks: &ranks,
            powers: &known,
            player: base.player,
        };
        if !power_pick_allowed(rules, class, spell, power_left, &state) {
            return Err(LevelUpRefusal::BadPower);
        }
        power_left -= 1;
        known.push(*s);
        powers.push(*s);
    }

    // Ability points (checked last: `BadAbility` is the last refusal).
    let ability_spent = rules
        .check_ability_picks(ability_avail, &choices.abilities)
        .map_err(pick_refusal)?;
    let mut abilities: BTreeMap<u8, u32> = BTreeMap::new();
    for (ability, n) in choices.abilities.iter().filter(|(_, n)| *n > 0) {
        *abilities.entry(*ability).or_insert(0) += n;
    }

    // The automatic fill: what is left, by the policy.
    if choices.fill_automatic {
        // Cotoroid's advice where the class has it (ADR-0026 amendment 26),
        // else the tables' recommendation columns.
        let PickPolicy::Recommended { light_side, player } = policy;
        let skill_picks = rules
            .auto_skill_picks_advised(class, held, new_level, &ranks, skill_left, player)
            .unwrap_or_else(|| {
                rules.auto_skill_picks_recommended_held(class, held, new_level, &ranks, skill_left)
            });
        for (s, n) in skill_picks {
            let id = as_i32(s.0);
            add_ranks(&mut ranks, id, n);
            *skills.entry(id).or_insert(0) += n;
            let unit = if rules.costs_as_class_skill(class, held, s) {
                1
            } else {
                2
            };
            skill_left -= unit * i32::try_from(n).unwrap_or(0);
        }
        let state = base.pick_state();
        let slots = FeatSlots {
            regular: feat_left[0],
            bonus: feat_left[1],
        };
        let feat_picks = rules
            .auto_feat_picks_advised_level(class, &state, stats, slots)
            .unwrap_or_else(|| {
                rules.auto_feat_picks_recommended_stats_level(class, &state, stats, slots)
            });
        for (feat, bonus) in feat_picks {
            let id = as_i32(feat.0);
            feat_left[usize::from(bonus)] -= 1;
            held_feats.push(id);
            picked.push(id);
        }
        let state = PickState {
            character_level: new_level,
            feats: &held_feats,
            ranks: &ranks,
            powers: &known,
            player: base.player,
        };
        let power_picks = rules
            .auto_power_picks_advised(class, &state, power_left, light_side)
            .unwrap_or_else(|| {
                rules.auto_power_picks_recommended(class, &state, power_left, light_side)
            });
        for spell in power_picks {
            let id = as_i32(spell.0);
            known.push(id);
            powers.push(id);
            power_left -= 1;
        }
        // The point goes to the class's primary ability;
        // a class that names none gives it to the highest base
        // ability, so the automatic fill never leaves it unspent.
        let points_left = ability_avail - ability_spent;
        let mut ability_picks = rules.auto_ability_picks(class, points_left);
        if ability_picks.is_empty() {
            ability_picks =
                cotoroid_rules::auto_ability_picks_highest(points_left, sheet.abilities.to_array());
        }
        for (ability, n) in ability_picks {
            *abilities.entry(ability).or_insert(0) += n;
        }
    }

    // Every feat pick that a legal feat can still
    // take, and the ability point, must be spent; nothing carries over.
    if rules.feat_picks_unspent_after(class, &base.pick_state(), stats, feat_left, &picked) {
        return Err(LevelUpRefusal::BadFeat);
    }
    let ability_list: Vec<(u8, u32)> = abilities.iter().map(|(a, n)| (*a, *n)).collect();
    if rules.ability_point_unspent(ability_avail, &ability_list) {
        return Err(LevelUpRefusal::BadAbility);
    }

    Ok(Plan {
        class: class_row,
        class_level: as_i32(gain.class_level),
        level: as_i32(new_level),
        hit_points: gain.hit_points,
        force_points: gain.force_points,
        attack_bonus: gain.attack_bonus,
        saves: [gain.saves.fortitude, gain.saves.reflex, gain.saves.will],
        skill_points: gain.skill_points,
        skill_left,
        skills: skills.into_iter().collect(),
        feat_picks: [gain.feat_slots.regular, gain.feat_slots.bonus],
        // Feat picks do not carry over: what no legal feat
        // can take is dropped.
        feat_left: [0, 0],
        granted,
        picked,
        power_picks: gain.power_picks,
        power_left,
        powers,
        granted_powers,
        abilities: abilities.into_iter().collect(),
    })
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
