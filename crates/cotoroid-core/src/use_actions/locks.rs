// SPDX-License-Identifier: GPL-3.0-or-later

//! Locks (ADR-0030 decision 3): what a door or a placeable says about its
//! lock, a Security check, a key, and the unlock itself.
//!
//! # What content says ([`LockInfo`])
//!
//! `Lockable`, `KeyRequired`, `KeyName` (the key's item tag), `OpenLockDC`,
//! `CloseLockDC` and `AutoRemoveKey` of a UTD or UTP (instance first, then
//! template). Whether the object **is** locked is the script state's flag
//! (`SetLocked`, `Locked` at load), as before.
//!
//! # The Security check ([`World::attempt_security`])
//!
//! One attempt is a roll plus the actor's Security skill value:
//! a fixed [`FIXED_SKILL_ROLL`] outside combat, with no die
//! opened or drawn, and one `d20` from the world's combat dice (the stream
//! saving throws use, ADR-0022 decision 4) while the actor is in combat
//! ([`World::in_combat`], `GetIsInCombat`'s answer). The skill value is the
//! `skills.2da` row of the registry's `SKILL_SECURITY` (ranks, the key
//! ability's modifier, effect bonuses; ADR-0026's derived view), against the
//! lock's difficulty ([`World::unlock_dc`]): it opens when `roll + skill >= DC`. There
//! are no natural rules for a skill check (NWN has none). A worn item's skill bonus (or penalty) is already in that
//! value: an item property becomes a skill-increase effect while worn
//! (`item_properties` test `..._skill001_r007`). A lock that needs a
//! key cannot be opened this way (`KeyRequired`). A skill the profile's `skills.2da` marks as not
//! usable untrained cannot be tried with no ranks (`Untrained`).
//! **Retries** are unlimited and free (KotOR.js does the same); a failure
//! leaves the lock and queues the object's `OnFailToOpen` (KotOR.js
//! `attemptUnlock` runs it), a success unlocks it and queues `OnUnlock`
//! before the default act (open) follows.
//!
//! # A key ([`World::try_key`])
//!
//! A door or placeable that names a key (`KeyName`) opens, when the act is
//! to open it, for an actor whose party holds an item with that tag (tags
//! compare ignoring ASCII case; any party member's pack counts, the party
//! inventory being shared). The lock opens, `OnUnlock` is queued and the act
//! goes on. `AutoRemoveKey` spends one unit of the key.
//!
//! Nothing here names a tag, resref or module of the game.

use crate::combat::dice::StreamDomain;
use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{CoreEvent, Difficulty, EntityId, EntityKind, LockRefusal, UnlockMethod};
use serde::{Deserialize, Serialize};

use crate::use_actions::{FIXED_SKILL_ROLL, UseStats};
use crate::world::World;

/// What content says about an object's lock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockInfo {
    /// `Lockable`.
    pub lockable: bool,
    /// `KeyRequired`: only the key opens it.
    pub key_required: bool,
    /// `KeyName`: the tag of the key item, lowercase (`None`: no key).
    pub key_tag: Option<String>,
    /// `OpenLockDC`.
    pub open_dc: i32,
    /// `OpenLockDiff` (KotOR II): the lock's grade, 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grade: i32,
    /// `OpenLockDiffMod` (KotOR II).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grade_mod: i32,
    /// `PCLevelAtSpawn` (KotOR II): the level of the main character when the
    /// object was first met, kept for a lock of grade 3 only. Content has
    /// none; an original save does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub met_at: Option<i32>,
    /// `CloseLockDC`.
    pub close_dc: i32,
    /// `AutoRemoveKey`: the key is spent when it opens the lock.
    pub auto_remove_key: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's form
const fn is_zero(v: &i32) -> bool {
    *v == 0
}

/// What a graded lock asks for at the normal difficulty.
const GRADED_LOCK_DC: i32 = 21;
/// What the easy and the difficult setting take off or add.
const LOCK_DIFFICULTY_STEP: i32 = 5;
/// The grade that grows with the main character.
const LEVEL_GRADE: i32 = 3;
/// What a lock of [`LEVEL_GRADE`] adds besides the level.
const LEVEL_GRADE_DC: i32 = 7;
/// The grade that keeps the object's own `OpenLockDC`.
const OWN_DC_GRADE: i32 = 4;

fn int_of(instance: &Struct, template: Option<&Struct>, label: &str) -> Option<i64> {
    instance
        .get_integer(label)
        .or_else(|| template.and_then(|t| t.get_integer(label)))
        .and_then(|v| i64::try_from(v).ok())
}

fn text_of(instance: &Struct, template: Option<&Struct>, label: &str) -> Option<String> {
    instance
        .get_string(label)
        .map(str::to_owned)
        .or_else(|| instance.get_resref(label).map(|r| r.as_str().to_owned()))
        .or_else(|| {
            template.and_then(|t| {
                t.get_string(label)
                    .map(str::to_owned)
                    .or_else(|| t.get_resref(label).map(|r| r.as_str().to_owned()))
            })
        })
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
}

impl LockInfo {
    /// The lock fields of a door or placeable (`None` for other kinds).
    #[must_use]
    pub fn read(kind: EntityKind, template: Option<&Struct>, instance: &Struct) -> Option<Self> {
        if !matches!(kind, EntityKind::Door | EntityKind::Placeable) {
            return None;
        }
        let flag = |l: &str| int_of(instance, template, l).is_some_and(|v| v != 0);
        let dc = |l: &str| {
            int_of(instance, template, l)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0)
        };
        Some(Self {
            lockable: flag("Lockable"),
            key_required: flag("KeyRequired"),
            key_tag: text_of(instance, template, "KeyName"),
            open_dc: dc("OpenLockDC"),
            grade: dc("OpenLockDiff"),
            grade_mod: dc("OpenLockDiffMod"),
            met_at: int_of(instance, None, "PCLevelAtSpawn")
                .and_then(|v| i32::try_from(v).ok())
                .filter(|v| *v > 0 && dc("OpenLockDiff") == LEVEL_GRADE),
            close_dc: dc("CloseLockDC"),
            auto_remove_key: flag("AutoRemoveKey"),
        })
    }
}

/// The result of one Security attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SecurityResult {
    /// The check failed; the lock holds.
    Failed,
    /// The lock opened.
    Opened,
}

impl World {
    /// The lock data of a door or placeable.
    #[must_use]
    pub fn lock_info(&self, id: EntityId) -> Option<&LockInfo> {
        self.interactable(id).and_then(|i| i.lock.as_ref())
    }

    /// What Security must reach on this lock, and what `GetLockUnlockDC`
    /// answers: its `OpenLockDC`, or where the game grades locks
    /// (ADR-0030 amendment 26) 21 + the
    /// modifier for grades 0 to 2, the same + 7 + the main character's level
    /// when the object was first met for grade 3, and the `OpenLockDC` for
    /// grade 4. A graded lock is 5 easier or harder with the difficulty
    /// setting.
    #[must_use]
    pub fn unlock_dc(&self, target: EntityId) -> i32 {
        let Some(lock) = self.lock_info(target) else {
            return 0;
        };
        if !self.game.traits().graded_locks {
            return lock.open_dc;
        }
        let setting = self.lock_difficulty_step();
        if lock.grade == OWN_DC_GRADE {
            return lock.open_dc.saturating_add(setting).max(0);
        }
        let dc = GRADED_LOCK_DC + setting + lock.grade_mod;
        if lock.grade == LEVEL_GRADE {
            let level = lock.met_at.unwrap_or_else(|| self.balance_level());
            return dc.saturating_add(LEVEL_GRADE_DC).saturating_add(level);
        }
        dc
    }

    /// What the difficulty setting adds to a graded lock and to attaching a
    /// mine.
    pub(crate) fn lock_difficulty_step(&self) -> i32 {
        match self.settings.difficulty {
            Difficulty::Easy => -LOCK_DIFFICULTY_STEP,
            Difficulty::Difficult => LOCK_DIFFICULTY_STEP,
            _ => 0,
        }
    }

    /// Fixes the level of a lock that grows with the main character, when the
    /// object is first met (`PCLevelAtSpawn`). Nothing happens a second time,
    /// or in a game without graded locks.
    pub(crate) fn settle_lock_level(&mut self, id: EntityId) {
        // The rules know the game before the world does (module loading).
        let graded = |r: &cotoroid_rules::RulesTables| r.game_traits().map(|t| t.graded_locks);
        if self.rules.as_deref().and_then(graded) != Some(true) {
            return;
        }
        let level = self.balance_level();
        if let Some(lock) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
            .and_then(|i| i.lock.as_mut())
            .filter(|l| l.grade == LEVEL_GRADE)
        {
            lock.met_at.get_or_insert(level);
        }
    }

    /// The row of the Security skill (the registry's `SKILL_SECURITY`).
    pub(crate) fn security_skill_row(&self) -> i32 {
        self.script_constant("SKILL_SECURITY", 6)
    }

    /// The actor's Security skill value (ranks, key ability modifier,
    /// effects), `None` when it has no derived view (no rules tables).
    #[must_use]
    pub fn security_value(&self, actor: EntityId) -> Option<i32> {
        let row = usize::try_from(self.security_skill_row()).ok()?;
        self.derived(actor)?.values.skills.get(row).copied()
    }

    /// Whether the actor may not use the Security skill for lack of ranks:
    /// no ranks, and the profile's `skills.2da` says the skill is not
    /// usable untrained.
    #[must_use]
    pub fn security_untrained(&self, actor: EntityId) -> bool {
        let Ok(row) = u32::try_from(self.security_skill_row()) else {
            return false;
        };
        let ranks = self
            .sheet(actor)
            .and_then(|s| s.progression.skills.get(row as usize).copied())
            .unwrap_or(0);
        let usable_untrained = self
            .rules
            .as_deref()
            .and_then(|r| r.skills.get(cotoroid_rules::SkillId(row)))
            .is_none_or(|s| s.untrained);
        ranks <= 0 && !usable_untrained
    }

    /// Why `Security` is refused for this target now (the lock part of the
    /// check order of ADR-0030 decision 3), if it is.
    #[must_use]
    pub fn security_refusal(&self, actor: EntityId, target: EntityId) -> Option<LockRefusal> {
        let kind = self.entities.get(&target).map(|e| e.kind)?;
        let data = self.interactable(target)?;
        if !matches!(kind, EntityKind::Door | EntityKind::Placeable) || data.is_static {
            return Some(LockRefusal::NotLockable);
        }
        if !self.is_locked(target) {
            return Some(LockRefusal::NotLocked);
        }
        if data.lock.as_ref().is_some_and(|l| l.key_required) {
            return Some(LockRefusal::KeyRequired);
        }
        if self.security_untrained(actor) {
            return Some(LockRefusal::Untrained);
        }
        None
    }

    /// One Security attempt by `actor` on `target` (see the module docs):
    /// rolls, reports [`CoreEvent::UnlockAttempted`] and, on success, opens
    /// the lock ([`World::unlock`]).
    pub(crate) fn attempt_security(&mut self, actor: EntityId, target: EntityId) -> SecurityResult {
        let dc = self.unlock_dc(target);
        // A door or placeable that unlocks something from its own script
        // (`AssignCommand`/`DelayCommand` inside a conversation it owns, as in
        // a cutscene that has a character "work" the lock) has no skill to
        // roll: the unlock succeeds.
        if self
            .entities
            .get(&actor)
            .is_some_and(|e| matches!(e.kind, EntityKind::Door | EntityKind::Placeable))
        {
            let tick = self.tick();
            self.out.push(CoreEvent::UnlockAttempted {
                tick,
                actor,
                target,
                method: UnlockMethod::Security,
                roll: None,
                bonus: 0,
                dc,
                success: true,
            });
            *self
                .use_stats
                .unlocks
                .entry("security:scripted_object".to_owned())
                .or_insert(0) += 1;
            self.unlock(target, Some(actor));
            return SecurityResult::Opened;
        }
        let bonus = self.security_value(actor).unwrap_or_else(|| {
            self.use_stats.rules_unavailable += 1;
            0
        });
        // a fixed 20 outside combat (no die is opened or drawn),
        // one d20 in combat.
        let roll = if self.in_combat(actor) {
            self.open_pair_die(StreamDomain::Security, actor, target);
            self.combat.dice.roll(20)
        } else {
            FIXED_SKILL_ROLL
        };
        let success = i64::from(roll) + i64::from(bonus) >= i64::from(dc);
        let tick = self.tick();
        self.out.push(CoreEvent::UnlockAttempted {
            tick,
            actor,
            target,
            method: UnlockMethod::Security,
            roll: Some(roll),
            bonus,
            dc,
            success,
        });
        let key = if success {
            "security:opened"
        } else {
            "security:failed"
        };
        *self.use_stats.unlocks.entry(key.to_owned()).or_insert(0) += 1;
        if success {
            self.unlock(target, Some(actor));
            SecurityResult::Opened
        } else {
            SecurityResult::Failed
        }
    }

    /// Opens the lock of `target` (`SetLocked(FALSE)`'s state, a
    /// [`CoreEvent::LockChanged`] and the record `GetLastUnlocked` reads).
    /// The caller queues `OnUnlock`.
    pub(crate) fn unlock(&mut self, target: EntityId, by: Option<EntityId>) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&target))
        {
            o.locked = false;
        } else if let Some(i) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.locked_at_load = false;
        }
        if let Some(i) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.last_unlocked_by = by;
        }
        let tick = self.tick();
        self.out.push(CoreEvent::LockChanged {
            tick,
            entity: target,
            locked: false,
            by,
        });
    }

    /// Tries the keys of the party on the lock of `target` (see the module
    /// docs). On success the lock is open (the caller queues `OnUnlock`).
    pub(crate) fn try_key(&mut self, actor: EntityId, target: EntityId) -> bool {
        let Some(info) = self.lock_info(target).cloned() else {
            return false;
        };
        let Some(tag) = info.key_tag.as_deref() else {
            return false;
        };
        let party: Vec<EntityId> = self.party_pack_holders();
        let found = party.iter().find_map(|member| {
            self.items
                .store
                .inventory(*member)
                .iter()
                .copied()
                .find(|id| {
                    self.items
                        .store
                        .get(*id)
                        .is_some_and(|i| i.tag.trim().eq_ignore_ascii_case(tag))
                })
        });
        let Some(key) = found else {
            self.use_stats.keys_missing += 1;
            return false;
        };
        let tick = self.tick();
        self.out.push(CoreEvent::UnlockAttempted {
            tick,
            actor,
            target,
            method: UnlockMethod::Key,
            roll: None,
            bonus: 0,
            dc: self.unlock_dc(target),
            success: true,
        });
        *self
            .use_stats
            .unlocks
            .entry("key:opened".to_owned())
            .or_insert(0) += 1;
        self.unlock(target, Some(actor));
        if info.auto_remove_key {
            self.spend_unit(key);
        }
        true
    }
}

impl World {
    /// The counters of the player actions (tooling; not hashed).
    #[must_use]
    pub fn use_stats(&self) -> &UseStats {
        &self.use_stats
    }

    /// **Test-only tool.** Locks a door or container that is not static
    /// (`--lock` of the CLI): the script state's flag, a
    /// [`CoreEvent::LockChanged`] is not reported. `false` for anything
    /// else.
    pub fn lock_object(&mut self, id: EntityId) -> bool {
        let ok = self.entities.get(&id).is_some_and(|e| {
            matches!(e.kind, EntityKind::Door | EntityKind::Placeable)
                && e.interact.as_deref().is_some_and(|i| !i.is_static)
        });
        if !ok {
            return false;
        }
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&id))
        {
            o.locked = true;
        } else if let Some(i) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.locked_at_load = true;
        }
        true
    }
}
