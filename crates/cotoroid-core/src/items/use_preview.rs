// SPDX-License-Identifier: GPL-3.0-or-later

//! What using an item does to the user: a usable
//! item carries an activation property whose effect comes from the power's
//! impact script, so the item's property line names the power and not what
//! it does. [`World::item_use_preview`] answers by *doing it*: it clones the
//! world, has the item's holder use the item on themself through the same
//! command a player sends, steps the clone a bounded number of ticks and
//! reads the effects the use applied to the user (the `EffectApplied` events
//! of the use's power).
//!
//! Read-only and presentation: the real world is never touched (`&self`),
//! nothing is saved, hashed or sent in an event, and the English text exists
//! only in the returned lines. The run is deterministic (the clone carries
//! the world's random state). Nothing here names an item, a power or a
//! script of the game; the numbers come from the content's impact script.
//!
//! Limits: an item whose power is hostile (a grenade) is not previewed (it
//! is thrown at others, not used on oneself); an item no party member holds,
//! a dead user, a refused use and an item without a power give no lines.

use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, EffectDuration, EffectKind,
    EntityId, ItemId, QueueMode,
};

use crate::world::{TICK_RATE_HZ, World};

/// The longest a preview runs: ten seconds of ticks.
const MAX_TICKS: u32 = 10 * TICK_RATE_HZ;
/// Ticks to keep stepping after the use took effect, for the impact script
/// and anything it queues.
const SETTLE_TICKS: u32 = 12;
/// The id of the preview's command.
const PREVIEW_COMMAND: u64 = u64::MAX;

/// One effect the use applied to the user.
struct Applied {
    kind: EffectKind,
    values: Vec<i32>,
    duration: EffectDuration,
    ticks: Option<u64>,
}

impl World {
    /// One line per effect that using `item` on its holder (the leader when
    /// no party member holds it) applies to the user, with its duration;
    /// empty when the item does nothing to the user, is not usable, or the
    /// use is refused. The world itself is not changed.
    #[must_use]
    pub fn item_use_preview(&self, item: ItemId) -> Vec<String> {
        let Some(user) = self.preview_user(item) else {
            return Vec::new();
        };
        let Some(spell) = self.item_activation_spell(item) else {
            return Vec::new();
        };
        if self.power(spell).is_none() || self.item_power_is_hostile(item) {
            return Vec::new();
        }
        let mut clone = self.clone();
        let command = Command::new(
            CommandId(PREVIEW_COMMAND),
            CoreCommand::UseItem {
                actor: user,
                item,
                target: user,
                queue: QueueMode::Replace,
            },
        );
        let mut applied = Vec::new();
        let mut settle: Option<u32> = None;
        for tick in 0..MAX_TICKS {
            let sent = if tick == 0 {
                std::slice::from_ref(&command)
            } else {
                &[]
            };
            let (events, _) = clone.step(sent);
            for e in &events {
                match e {
                    CoreEvent::CommandResult { id, outcome, .. }
                        if id.0 == PREVIEW_COMMAND
                            && matches!(outcome, CommandOutcome::Rejected(_)) =>
                    {
                        return Vec::new();
                    }
                    CoreEvent::ItemUsed { .. } => settle = Some(SETTLE_TICKS),
                    CoreEvent::EffectApplied {
                        tick,
                        target,
                        kind,
                        values,
                        spell: s,
                        duration,
                        expires,
                        ..
                    } if *target == user && *s == spell => applied.push(Applied {
                        kind: *kind,
                        values: values.clone(),
                        duration: *duration,
                        ticks: expires.map(|x| x.0.saturating_sub(tick.0)),
                    }),
                    _ => {}
                }
            }
            match settle {
                Some(0) => break,
                Some(n) => settle = Some(n - 1),
                None => {}
            }
        }
        applied.iter().map(|a| self.effect_line(a)).collect()
    }

    /// Who uses `item` in a preview: its holder when a living party member,
    /// else the leader.
    fn preview_user(&self, item: ItemId) -> Option<EntityId> {
        let holder = self
            .items
            .store
            .get(item)
            .and_then(|i| match i.location {
                crate::items::ItemLocation::Equipped { owner, .. } => Some(owner),
                crate::items::ItemLocation::Inventory(_) => None,
            })
            .filter(|o| self.control.in_party(*o));
        let user = holder.or_else(|| self.control.leader())?;
        self.party_holds_item(item)
            .then_some(user)
            .filter(|u| self.sheet(*u).is_some_and(|s| s.hit_points > 0))
    }

    fn effect_line(&self, a: &Applied) -> String {
        let v = |i: usize| a.values.get(i).copied().unwrap_or(0);
        let signed = |n: i32| {
            if n < 0 {
                format!("{n}")
            } else {
                format!("+{n}")
            }
        };
        let body = match a.kind {
            EffectKind::Heal => format!("Heals {} hit points", v(0)),
            EffectKind::HealForcePoints => format!("Restores {} Force points", v(0)),
            EffectKind::DamageForcePoints => format!("Drains {} Force points", v(0)),
            EffectKind::Damage => format!("Deals {} damage", v(0)),
            EffectKind::Resurrection => "Brings the dead back to life".to_owned(),
            EffectKind::Death => "Kills".to_owned(),
            EffectKind::AbilityIncrease => format!("{} {}", ability_name(v(0)), signed(v(1))),
            EffectKind::AbilityDecrease => format!("{} {}", ability_name(v(0)), signed(-v(1))),
            EffectKind::DefenceIncrease => format!("Defence {}", signed(v(0))),
            EffectKind::DefenceDecrease => format!("Defence {}", signed(-v(0))),
            EffectKind::AttackIncrease => format!("Attack {}", signed(v(0))),
            EffectKind::AttackDecrease => format!("Attack {}", signed(-v(0))),
            EffectKind::DamageIncrease => format!("Damage {}", signed(v(0))),
            EffectKind::DamageDecrease => format!("Damage {}", signed(-v(0))),
            EffectKind::SavingThrowIncrease => {
                format!("{} {}", self.save_label(v(0)), signed(v(1)))
            }
            EffectKind::SavingThrowDecrease => {
                format!("{} {}", self.save_label(v(0)), signed(-v(1)))
            }
            EffectKind::SkillIncrease => format!("{} {}", self.skill_label(v(0)), signed(v(1))),
            EffectKind::SkillDecrease => format!("{} {}", self.skill_label(v(0)), signed(-v(1))),
            EffectKind::MovementSpeedIncrease => format!("Movement speed +{}%", v(0)),
            EffectKind::MovementSpeedDecrease => format!("Movement speed -{}%", v(0)),
            EffectKind::TemporaryHitPoints => format!("{} temporary hit points", signed(v(0))),
            EffectKind::TemporaryForcePoints => format!("{} temporary Force points", signed(v(0))),
            EffectKind::Immunity => format!("Immunity: {}", self.immunity_label(v(0))),
            EffectKind::Concealment => format!("Concealment {}%", v(0)),
            EffectKind::MissChance => format!("Miss chance {}%", v(0)),
            EffectKind::ForceResistanceIncrease => {
                format!("Force resistance {}", signed(v(0)))
            }
            EffectKind::ForceResistanceDecrease => {
                format!("Force resistance {}", signed(-v(0)))
            }
            other => humanize(&format!("{other:?}")),
        };
        match (a.duration, a.ticks) {
            (EffectDuration::Instant, _) => body,
            (EffectDuration::Permanent, _) => format!("{body} (permanent)"),
            (EffectDuration::Temporary, Some(t)) => {
                let hz = u64::from(TICK_RATE_HZ);
                format!("{body} for {} s", (t + hz / 2) / hz)
            }
            (EffectDuration::Temporary, None) => body,
        }
    }

    fn skill_label(&self, skill: i32) -> String {
        let t = crate::player_screens::skill_row_text(
            self.rules.as_deref(),
            self.talk.as_deref(),
            skill,
        );
        t.name
            .filter(|n| !n.is_empty())
            .or_else(|| Some(t.label).filter(|l| !l.is_empty()))
            .unwrap_or_else(|| format!("Skill {skill}"))
    }

    fn save_label(&self, save: i32) -> &'static str {
        let is = |name: &str, fallback: i32| self.script_constant(name, fallback) == save;
        if is("SAVING_THROW_FORT", 1) {
            "Fortitude save"
        } else if is("SAVING_THROW_REFLEX", 2) {
            "Reflex save"
        } else if is("SAVING_THROW_WILL", 3) {
            "Will save"
        } else if is("SAVING_THROW_ALL", 0) {
            "Saving throws"
        } else {
            "Saving throw"
        }
    }

    /// The immunity's name from the profile's `IMMUNITY_TYPE_*` constants.
    fn immunity_label(&self, immunity: i32) -> String {
        const NAMES: [&str; 32] = [
            "MIND_SPELLS",
            "POISON",
            "DISEASE",
            "FEAR",
            "TRAP",
            "PARALYSIS",
            "BLINDNESS",
            "DEAFNESS",
            "SLOW",
            "ENTANGLE",
            "SILENCE",
            "STUN",
            "SLEEP",
            "CHARM",
            "DOMINATE",
            "CONFUSE",
            "CURSE",
            "DAZED",
            "ABILITY_DECREASE",
            "ATTACK_DECREASE",
            "DAMAGE_DECREASE",
            "DAMAGE_IMMUNITY_DECREASE",
            "AC_DECREASE",
            "MOVEMENT_SPEED_DECREASE",
            "SAVING_THROW_DECREASE",
            "SPELL_RESISTANCE_DECREASE",
            "SKILL_DECREASE",
            "KNOCKDOWN",
            "NEGATIVE_LEVEL",
            "SNEAK_ATTACK",
            "CRITICAL_HIT",
            "DEATH_MAGIC",
        ];
        NAMES
            .iter()
            .find(|n| self.script_constant(&format!("IMMUNITY_TYPE_{n}"), i32::MIN) == immunity)
            .map_or_else(
                || format!("type {immunity}"),
                |n| n.to_lowercase().replace('_', " "),
            )
    }
}

/// `ABILITY_*` is the engine's fixed order.
const fn ability_name(ability: i32) -> &'static str {
    match ability {
        0 => "Strength",
        1 => "Dexterity",
        2 => "Constitution",
        3 => "Intelligence",
        4 => "Wisdom",
        5 => "Charisma",
        _ => "Ability",
    }
}

/// `MovementSpeedIncrease` as "Movement speed increase": the generic line
/// for an effect type with no label of its own.
fn humanize(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
