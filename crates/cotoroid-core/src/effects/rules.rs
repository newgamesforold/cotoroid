// SPDX-License-Identifier: GPL-3.0-or-later

//! What the basic effects do (ADR-0026 amendment 6,
//! `specs/effects.md` section 12).
//!
//! # Immunity
//!
//! A creature is **immune** to an `IMMUNITY_TYPE_*` when it carries an
//! `EffectImmunity` of that type or a Force immunity feat of it
//! ([`PASSIVE_FEATS`]). A lasting effect (and `EffectDeath`) whose kind maps
//! to an immunity type ([`immunities_blocking`]) is **not applied** to an
//! immune creature: it is counted as `constructor:immune`.
//! `GetIsImmune`, `GetIsLinkImmune` and `ResistForce` read the same rule.
//!
//! # Damage
//!
//! A hit on a creature passes through, in this order: the net damage
//! immunity of its type (increases minus decreases, clamped to -100..=100
//! per cent; a negative value is a vulnerability; for 1 to 100 per cent the
//! part loses the greater of 1 and the whole part of `part * per cent / 100`),
//! then the damage resistance (the greatest matching
//! unlimited one, not their sum; each finite one takes the first `amount`
//! points of every hit of a matching type, up to `limit` points in all, the
//! effect ending when its limit is spent), then
//! each damage reduction (the same, every type). Improved or Master Toughness
//! takes 2 points off the hit, once, in the resistance stage; in KotOR II a
//! tenth of the weapon's own damage where that is more. KotOR II takes
//! the feats' share before the resistance ([`passive_damage_resistance`]).
//! A type matches when its bits
//! share one with the hit's, or it is `DAMAGE_TYPE_UNIVERSAL`. Provisional
//! order (NWN's).
//!
//! # Attacks
//!
//! [`World::attack_effects`] gives the three things the d20 does not know:
//! **assured hit** (the attacker's attack always hits), **assured deflection**
//! (a ranged attack on its holder always misses) and the **miss chance**: the
//! larger of the holder's concealment and the attacker's own miss chance, the
//! concealment floored at 50 per cent when the attacker cannot see an
//! invisible target (no true seeing, no see invisible). A hit with a miss chance rolls one d100
//! on the combat dice; it misses when the roll is at most the chance.
//! **Haste** and `EffectModifyAttacks` add attacks to the round; **slow**
//! takes haste's away (never below the plain round).
//!
//! # Over time
//!
//! Poison follows its row of `poison.2da`: it
//! acts when it takes hold and then every `period` seconds until `duration`
//! seconds after it arrived, when it leaves, whatever duration a script gave
//! it. Each act takes the row's hit points and Force points and lowers each
//! ability by one more step of the row's points; the decrease ends with the
//! poison (`abil_dur` is not read). A creature carries one poison at a time:
//! another that arrives is dropped ([`World::already_poisoned`]). A profile without the table keeps the older rule: 1, 2 or 3 hit
//! points once per combat round, or Constitution -1, -2 or -3 while it lasts.
//! Regenerate
//! heals its amount every interval, from the tick it arrived;
//! `RegenerateForcePoints`, which the Force regeneration item
//! property gives, restores Force points the same way.
//!
//! # Force resistance and the power DC
//!
//! A creature's Force resistance is the sum of its resistance increases
//! minus its decreases (at least 0). `ResistForce` makes no roll against
//! resistance 0 (the NWN rule, as before); otherwise the caster rolls
//! `d20 + caster level` on the combat dice and the power is resisted when
//! that is below the resistance (ties and higher penetrate). The caster
//! level is the sum of its raw class levels, or twice the power's innate
//! level less one for a caster with none ([`World::force_caster_level`]). A spell immunity to the power (or to
//! every power) resists without a roll. `GetSpellSaveDC` is 5 plus the caster's
//! total class level plus its Wisdom and Charisma modifiers plus its
//! highest Force Focus tier (`World::spell_save_dc`).
//!
//! # Feats
//!
//! [`PASSIVE_FEATS`] states the passive feats the core models; the weapon
//! focus and specialisation feats are read from `baseitems.2da`
//! (`focfeat`, `specfeat`). Nothing here names a module, tag or resref.

use cotoroid_protocol::{DamageCause, EntityId};
use cotoroid_rules::{Bonus, SaveSelector};

use super::{EffectKind, StateKind, bump};
use crate::combat::ROUND_TICKS;
use crate::world::World;

/// The maximum Force points Force Sensitive adds.
pub const FORCE_SENSITIVE_POINTS: i32 = 40;

/// What a passive feat gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passive {
    /// +2 to one saving throw: a specific save feat. No
    /// `feat.2da` row of K1 is one, so [`PASSIVE_FEATS`] lists none.
    Save(SaveSelector),
    /// The Conditioning chain: +1, +2 or +3 to all three
    /// saves; the chain is exclusive, the highest rank held counts.
    Conditioning(i32),
    /// Toughness: +1 hit point per hit die.
    HitPointPerDie,
    /// Improved Toughness: 2 points off every hit, whatever its damage types
    /// (more for a party member of KotOR II).
    ImprovedToughness,
    /// Master Toughness: +2 hit points per hit die in all, whatever other
    /// Toughness feat is held, and the 2 points of resistance.
    MasterToughness,
    /// Wookiee Endurance: +2 hit points per hit die, added to Toughness's.
    WookieeEndurance,
    /// A tier of KotOR II's Wookiee Toughness above the first, which is
    /// Wookiee Endurance: 2 or 3 (ADR-0026 amendment 54). The highest held
    /// counts alone.
    WookieeToughness(i32),
    /// Immunity to an `IMMUNITY_TYPE_*`, by constant name and fallback.
    Immune(&'static str, i32),
    /// Force Sensitive: 40 maximum Force points.
    ForceSensitive,
}

/// The passive feats the core models: the constant name in `nwscript.nss`,
/// the `feat.2da` row when the registry lacks the name, and what it gives.
/// **Provisional**: `feat.2da` states no
/// bonus, so the values are the research's. Rows 13, 21 and 22 are the
/// Conditioning chain (their constants carry the names of the NWN save feats).
/// Jedi Defense (55, 1, 24) gives no save bonus: no source is known
/// for one.
pub const PASSIVE_FEATS: &[(&str, i32, Passive)] = &[
    ("FEAT_GREAT_FORTITUDE", 13, Passive::Conditioning(1)),
    ("FEAT_IRON_WILL", 21, Passive::Conditioning(2)),
    ("FEAT_LIGHTNING_REFLEXES", 22, Passive::Conditioning(3)),
    ("FEAT_TOUGHNESS", 84, Passive::HitPointPerDie),
    ("FEAT_WOOKIE_ENDURANCE", 95, Passive::WookieeEndurance),
    ("FEAT_IMPROVED_TOUGHNESS", 123, Passive::ImprovedToughness),
    ("FEAT_MASTER_TOUGHNESS", 124, Passive::MasterToughness),
    ("FEAT_FORCE_SENSITIVE", 116, Passive::ForceSensitive),
    (
        "FEAT_FORCE_IMMUNITY_FEAR",
        98,
        Passive::Immune("IMMUNITY_TYPE_FEAR", 4),
    ),
    (
        "FEAT_FORCE_IMMUNITY_STUN",
        99,
        Passive::Immune("IMMUNITY_TYPE_STUN", 12),
    ),
    (
        "FEAT_FORCE_IMMUNITY_PARALYSIS",
        100,
        Passive::Immune("IMMUNITY_TYPE_PARALYSIS", 6),
    ),
];

/// The passive feats a creature has: those of [`PASSIVE_FEATS`] and the
/// tiers the game adds. `has` answers for a constant name and its fallback
/// row; a tier has no constant, so its name is empty.
#[must_use]
pub fn passives_held(
    traits: Option<&cotoroid_resources::GameTraits>,
    has: impl Fn(&str, i32) -> bool,
) -> Vec<Passive> {
    let tiers = traits.map_or(&[][..], |t| t.wookiee_toughness_tiers);
    PASSIVE_FEATS
        .iter()
        .filter(|(name, row, _)| has(name, *row))
        .map(|(_, _, p)| *p)
        .chain(
            tiers
                .iter()
                .filter(|(row, _)| has("", *row))
                .map(|(_, tier)| Passive::WookieeToughness(*tier)),
        )
        .collect()
}

/// The highest tier of Wookiee Toughness among `passives`, 0 with none.
fn wookiee_tier(passives: &[Passive]) -> i32 {
    passives
        .iter()
        .map(|p| match p {
            Passive::WookieeEndurance => 1,
            Passive::WookieeToughness(tier) => *tier,
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

/// The saving-throw bonuses of a set of passive feats: the
/// Conditioning chain gives its highest rank held to all three saves, a
/// specific save feat gives 2 to its own save.
#[must_use]
pub fn passive_save_bonuses(passives: &[Passive]) -> Vec<Bonus> {
    let mut out = Vec::new();
    let rank = passives
        .iter()
        .filter_map(|p| match p {
            Passive::Conditioning(r) => Some(*r),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    if rank > 0 {
        out.push(Bonus::Save {
            save: SaveSelector::All,
            save_type: 0,
            value: rank,
        });
    }
    for p in passives {
        if let Passive::Save(save) = p {
            out.push(Bonus::Save {
                save: *save,
                save_type: 0,
                value: 2,
            });
        }
    }
    out
}

/// The maximum hit points per hit die the passive feats
/// give: Toughness 1, Master Toughness 2 in all (whatever else of the chain is
/// held), Wookiee Endurance 2 more; the second and third tier of KotOR II 3
/// and 4 in its place.
#[must_use]
pub fn passive_hit_points_per_die(passives: &[Passive]) -> i32 {
    let has = |q: Passive| passives.contains(&q);
    let toughness = if has(Passive::MasterToughness) {
        2
    } else {
        i32::from(has(Passive::HitPointPerDie))
    };
    toughness
        + match wookiee_tier(passives) {
            0 => 0,
            tier => tier + 1,
        }
}

/// The flat maximum hit points the feats of
/// [`cotoroid_resources::GameTraits::hit_point_feats`] add (KotOR II's War
/// Veteran, 25). `has` answers for one feat row.
#[must_use]
pub fn flat_hit_point_feats(
    traits: Option<&cotoroid_resources::GameTraits>,
    has: impl Fn(i32) -> bool,
) -> i32 {
    traits.map_or(0, |t| {
        t.hit_point_feats
            .iter()
            .filter(|(feat, _)| has(*feat))
            .fold(0i32, |sum, (_, points)| sum.saturating_add(*points))
    })
}

/// What the feats of a creature take off a hit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DamageFeats {
    /// The passive feats it holds.
    pub passives: Vec<Passive>,
    /// The per cent its greatest `GameTraits::damage_cut_feats` takes.
    pub cut_percent: i32,
    /// The per cent Improved and Master Toughness take where that is more
    /// than their 2 points (`GameTraits::toughness_percent`).
    pub toughness_percent: i32,
}

/// The points the feats take off a hit of `damage` points, all its damage
/// types together, once a hit (ADR-0026 amendments 56 and 59). `own` is the
/// part of `damage` the weapon itself deals, which alone counts for the per
/// cent of Toughness: damage of another type and what an upgrade adds are left
/// out. In order, each from
/// what the one before left and every share rounded down: the cut of
/// [`DamageFeats::cut_percent`]; 2 points with Improved or Master Toughness
/// (not 4 with both), or their per cent where that is more; 2 with Wookiee
/// Endurance, while the second tier of KotOR II takes 5 and 5 per cent of what
/// is left after them, the third 8 and 10 per cent. May be more than `damage`.
#[must_use]
pub fn passive_damage_resistance(feats: &DamageFeats, damage: i64, own: i64) -> i64 {
    let share = |of: i64, percent: i64| of.max(0).saturating_mul(percent) / 100;
    let cut = share(damage, i64::from(feats.cut_percent));
    let tough = feats
        .passives
        .iter()
        .any(|p| matches!(p, Passive::ImprovedToughness | Passive::MasterToughness));
    let toughness = if tough {
        let own = own.min(damage);
        let left = own - share(own, i64::from(feats.cut_percent));
        share(left, i64::from(feats.toughness_percent)).max(2)
    } else {
        0
    };
    let taken = cut + toughness;
    let with_share = |flat: i64, percent: i64| flat + share(damage - taken - flat, percent);
    taken
        + match wookiee_tier(&feats.passives) {
            0 => 0,
            1 => 2,
            2 => with_share(5, 5),
            _ => with_share(8, 10),
        }
}

/// The Sith Marauder's damage chain (`CombatTraits::prestige_damage_feats`).
const COMBAT_DAMAGE_FEATS: (&str, [i32; 3]) = ("FEAT_INCREASE_COMBAT_DAMAGE_I", [153, 154, 155]);

/// The Weapon Master's melee damage chain.
const MELEE_DAMAGE_FEATS: (&str, [i32; 3]) = ("FEAT_INCREASE_MELEE_DAMAGE_I", [172, 173, 174]);

/// KotOR II's Superior Weapon Focus: Lightsaber chain: each rank adds 1 to hit
/// with a lightsaber (`CombatTraits::superior_saber_focus`).
const SUPERIOR_SABER_FOCUS_FEATS: (&str, [i32; 3]) =
    ("FEAT_SUPER_WEAPON_FOCUS_LIGHTSABER_I", [156, 157, 158]);

/// The Dueling chain: constant name of the first rank and
/// the rows (the chain follows `feat.2da` `successor`).
const DUELING_FEATS: (&str, [i32; 3]) = ("FEAT_DUELING", [113, 114, 115]);

/// The skill feats: the chain and the skills each rank
/// adds its +1, +2 or +3 to, by constant name and `skills.2da` row.
/// A skill feat chain (constant name, rows) and the skills it adds to.
type SkillFeat = ((&'static str, [i32; 3]), &'static [(&'static str, i32)]);

const SKILL_FEATS: [SkillFeat; 3] = [
    (
        ("FEAT_CAUTIOUS", [7, 117, 118]),
        &[("SKILL_DEMOLITIONS", 1), ("SKILL_STEALTH", 2)],
    ),
    (
        ("FEAT_GEAR_HEAD", [12, 119, 120]),
        &[
            ("SKILL_COMPUTER_USE", 0),
            ("SKILL_REPAIR", 5),
            ("SKILL_SECURITY", 6),
        ],
    ),
    (
        ("FEAT_EMPATHY", [10, 121, 122]),
        &[
            ("SKILL_AWARENESS", 3),
            ("SKILL_PERSUADE", 4),
            ("SKILL_TREAT_INJURY", 7),
        ],
    ),
];

/// Implant feats, lowest first: the level is the highest held.
pub const IMPLANT_FEATS: [(&str, i32); 3] = [
    ("FEAT_IMPLANT_LEVEL_1", 14),
    ("FEAT_IMPLANT_LEVEL_2", 15),
    ("FEAT_IMPLANT_LEVEL_3", 16),
];

/// Provisional: the Constitution a poison of ability type `n` (0 to
/// 2) removes is `n + 1`; the hit points a damage poison (3 to 5) removes
/// each round is `n - 2`.
const fn poison_strength(poison_type: i32) -> (bool, i32) {
    if poison_type >= 3 {
        (false, poison_type - 2)
    } else {
        (true, poison_type + 1)
    }
}

/// The order of the ability columns of a poison row.
const POISON_ABILITIES: [cotoroid_rules::Ability; 6] = [
    cotoroid_rules::Ability::Str,
    cotoroid_rules::Ability::Dex,
    cotoroid_rules::Ability::Con,
    cotoroid_rules::Ability::Int,
    cotoroid_rules::Ability::Wis,
    cotoroid_rules::Ability::Cha,
];

impl World {
    /// What `poison_type` does by the content's table.
    pub(crate) fn poison_row(&self, poison_type: i32) -> Option<crate::items::PoisonRow> {
        self.items
            .stat
            .table
            .meanings()
            .poison_row(poison_type)
            .copied()
    }
}

/// The immunity types that stop a kind being applied, as constant name and
/// fallback. Cutscene states are never stopped. Immunity to
/// mind-affecting spells also stops what acts on the mind: stun, fear, horror
/// and confusion (ADR-0026 amendment 46), but not
/// paralysis.
#[must_use]
pub const fn immunities_blocking(kind: &EffectKind) -> &'static [(&'static str, i32)] {
    match kind {
        EffectKind::Poison { .. } => &[("IMMUNITY_TYPE_POISON", 2)],
        EffectKind::State(StateKind::Paralyze) => &[("IMMUNITY_TYPE_PARALYSIS", 6)],
        EffectKind::State(StateKind::Stunned) => {
            &[("IMMUNITY_TYPE_STUN", 12), ("IMMUNITY_TYPE_MIND_SPELLS", 1)]
        }
        // droid stun is stopped by the stun and the dazed channels.
        EffectKind::State(StateKind::DroidStun) => {
            &[("IMMUNITY_TYPE_STUN", 12), ("IMMUNITY_TYPE_DAZED", 18)]
        }
        EffectKind::State(StateKind::Sleep) => &[
            ("IMMUNITY_TYPE_SLEEP", 13),
            ("IMMUNITY_TYPE_MIND_SPELLS", 1),
        ],
        EffectKind::State(StateKind::Horrified) | EffectKind::Frightened => {
            &[("IMMUNITY_TYPE_FEAR", 4), ("IMMUNITY_TYPE_MIND_SPELLS", 1)]
        }
        EffectKind::Entangle => &[("IMMUNITY_TYPE_ENTANGLE", 10)],
        // A push knocks down; a confusion is `IMMUNITY_TYPE_CONFUSED`.
        EffectKind::State(StateKind::Pushed) | EffectKind::ForcePushTargeted { .. } => {
            &[("IMMUNITY_TYPE_KNOCKDOWN", 28)]
        }
        EffectKind::Confused => &[
            ("IMMUNITY_TYPE_CONFUSED", 16),
            ("IMMUNITY_TYPE_MIND_SPELLS", 1),
        ],
        EffectKind::Slow => &[("IMMUNITY_TYPE_SLOW", 9)],
        EffectKind::SpeedDecrease { .. } => &[("IMMUNITY_TYPE_MOVEMENT_SPEED_DECREASE", 24)],
        EffectKind::AbilityDecrease { .. } => &[("IMMUNITY_TYPE_ABILITY_DECREASE", 19)],
        EffectKind::AttackDecrease { .. } => &[("IMMUNITY_TYPE_ATTACK_DECREASE", 20)],
        EffectKind::DamageDecrease { .. } => &[("IMMUNITY_TYPE_DAMAGE_DECREASE", 21)],
        EffectKind::DamageImmunityDecrease { .. } => {
            &[("IMMUNITY_TYPE_DAMAGE_IMMUNITY_DECREASE", 22)]
        }
        EffectKind::DefenceDecrease { .. } => &[("IMMUNITY_TYPE_AC_DECREASE", 23)],
        EffectKind::SaveDecrease { .. } => &[("IMMUNITY_TYPE_SAVING_THROW_DECREASE", 25)],
        EffectKind::ForceResistanceDecrease { .. } => {
            &[("IMMUNITY_TYPE_FORCE_RESISTANCE_DECREASE", 26)]
        }
        EffectKind::SkillDecrease { .. } => &[("IMMUNITY_TYPE_SKILL_DECREASE", 27)],
        EffectKind::Death => &[("IMMUNITY_TYPE_DEATH", 32)],
        _ => &[],
    }
}

/// What the attack roll does not know (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttackEffects {
    /// The attack always hits.
    pub assured: bool,
    /// The attack always misses: an eligible defender has assured deflection.
    pub deflected: bool,
    /// An assured deflection's nonzero return parameter: the result is
    /// deflected (9) rather than parried (8).
    pub deflected_hard: bool,
    /// The defender rolls to deflect the attack: what it
    /// adds to its d20.
    pub deflection: Option<i32>,
    /// The damage types (`DAMAGE_TYPE_*` bits) of a weapon whose bolt can be
    /// deflected; 0: every weapon's. Read through
    /// [`AttackEffects::for_weapon`].
    pub deflectable: i32,
    /// Per cent chance a hit misses, 0 to 100.
    pub miss_percent: i32,
    /// The target is immune to critical hits: a confirmed
    /// critical is an ordinary hit.
    pub critical_immune: bool,
    /// What the attacker adds to its critical confirmation
    /// roll beyond its attack bonus (Juyo's 4); 0 for every KotOR I attack.
    pub confirm_bonus: i32,
}

impl AttackEffects {
    /// Nothing changes the roll.
    #[must_use]
    pub const fn is_none(&self) -> bool {
        !self.assured
            && !self.deflected
            && self.deflection.is_none()
            && self.miss_percent == 0
            && !self.critical_immune
            && self.confirm_bonus == 0
    }

    /// These effects for an attack with a weapon of `damage_type`: without
    /// the deflection when its bolt cannot be deflected.
    #[must_use]
    pub const fn for_weapon(mut self, damage_type: i32) -> Self {
        if self.deflectable != 0 && self.deflectable & damage_type == 0 {
            self.deflected = false;
            self.deflected_hard = false;
            self.deflection = None;
        }
        self
    }
}

impl World {
    fn feat_row(&self, name: &str, fallback: i32) -> i32 {
        self.script_constant(name, fallback)
    }

    /// The modelled passive feats `id` has.
    #[must_use]
    pub fn passive_feats(&self, id: EntityId) -> Vec<Passive> {
        passives_held(Some(self.game.traits()), |name, fallback| {
            self.has_feat(id, self.feat_row(name, fallback))
        })
    }

    /// The derived-view bonuses of `id`'s passive feats and of the effects
    /// whose rule is a bonus (poison of the ability types, haste, slow,
    /// entangle, frightened).
    pub(crate) fn rule_bonuses(&self, id: EntityId) -> Vec<Bonus> {
        let mut out = self.mastery_bonuses(id);
        out.extend(passive_save_bonuses(&self.passive_feats(id)));
        // Dueling's defence, and the skill feats.
        let dueling = self.dueling_rank(id);
        if dueling > 0 {
            out.push(Bonus::Defence {
                kind: cotoroid_rules::DefenceKind::Dodge,
                value: dueling,
            });
        }
        for ((name, rows), skills) in SKILL_FEATS {
            let rank = self.chain_rank(id, name, rows);
            if rank == 0 {
                continue;
            }
            for (skill, fallback) in skills {
                if let Ok(row) = u32::try_from(self.script_constant(skill, *fallback)) {
                    out.push(Bonus::Skill {
                        skill: cotoroid_rules::SkillId(row),
                        value: rank,
                    });
                }
            }
        }
        // KotOR II's camouflage powers raise Stealth at all times.
        let camouflage = self.stealth_power_bonus(id);
        if camouflage != 0
            && let Ok(row) = u32::try_from(self.stealth_skill_row())
        {
            out.push(Bonus::Skill {
                skill: cotoroid_rules::SkillId(row),
                value: camouflage,
            });
        }
        // The hidden Haste and Slow states follow the sign of
        // the count: Defence as observed, the attack bonus still provisional.
        let (attack, dodge) = match self.effects.haste_sign(id) {
            1 => (1, 4),
            -1 => (-1, -2),
            _ => (0, 0),
        };
        if dodge != 0 {
            out.push(Bonus::Attack { value: attack });
            out.push(Bonus::Defence {
                kind: cotoroid_rules::DefenceKind::Dodge,
                value: dodge,
            });
        }
        out.extend(self.poison_ability_bonuses(id));
        for e in self.effects.of(id) {
            match e.kind {
                EffectKind::Poison { poison_type } => {
                    if self.poison_row(poison_type).is_some() {
                        // Summed below, overlap by overlap.
                        continue;
                    }
                    let (ability, n) = poison_strength(poison_type);
                    if ability {
                        out.push(Bonus::Ability {
                            ability: cotoroid_rules::Ability::Con,
                            value: -n,
                        });
                    }
                }
                EffectKind::Entangle => {
                    // Dexterity -4. The size of the attack
                    // penalty is not given; -2 stays (provisional).
                    out.push(Bonus::Attack { value: -2 });
                    out.push(Bonus::Ability {
                        ability: cotoroid_rules::Ability::Dex,
                        value: -4,
                    });
                }
                EffectKind::Frightened => {
                    out.push(Bonus::Attack { value: -2 });
                    out.push(Bonus::Save {
                        save: SaveSelector::All,
                        save_type: 0,
                        value: -2,
                    });
                }
                _ => {}
            }
        }
        out
    }

    /// The highest rank (0 to 3) `id` holds of a three-feat chain.
    pub(crate) fn chain_rank(&self, id: EntityId, name: &str, fallback: [i32; 3]) -> i32 {
        let chain = self.feat_chain(name, fallback);
        (0..3)
            .rev()
            .find(|k| self.has_feat(id, chain[*k]))
            .map_or(0, |k| i32::try_from(k).unwrap_or(0) + 1)
    }

    /// The Dueling rank (0 to 3) in force: the creature
    /// wields one one-handed melee weapon (stun baton or one-handed sword
    /// wield) with nothing in the off hand. Provisional: the research states
    /// no table for "one-handed".
    #[must_use]
    pub fn dueling_rank(&self, id: EntityId) -> i32 {
        let held = self
            .items
            .store
            .equipped(id, crate::items::slots::RIGHT_WEAPON);
        self.dueling_rank_with(id, held)
    }

    /// [`Self::dueling_rank`] with `main` in the main hand (the equipment
    /// comparison judges a weapon that is not held).
    pub(crate) fn dueling_rank_with(
        &self,
        id: EntityId,
        main: Option<crate::items::ItemId>,
    ) -> i32 {
        let (name, rows) = DUELING_FEATS;
        let rank = self.chain_rank(id, name, rows);
        if rank == 0 {
            return 0;
        }
        let store = &self.items.store;
        if store
            .equipped(id, crate::items::slots::LEFT_WEAPON)
            .is_some()
        {
            return 0;
        }
        let Some(item) = main.and_then(|i| store.get(i)) else {
            return 0;
        };
        let row = self.items.stat.table.get(item.base_item);
        let rules_row = self.rules.as_ref().and_then(|r| {
            r.base_items.get(cotoroid_rules::BaseItemId(
                u32::try_from(item.base_item).ok()?,
            ))
        });
        let ranged = row
            .map(|r| r.ranged)
            .or_else(|| rules_row.map(|r| r.ranged))
            .unwrap_or(false);
        let wield = row
            .and_then(|r| r.weapon_wield)
            .or_else(|| rules_row.and_then(|r| r.weapon_wield.map(|w| w.raw())));
        if !ranged && matches!(wield, Some(1 | 2)) {
            rank
        } else {
            0
        }
    }

    /// The hit points the passive feats add to the maximum.
    #[must_use]
    pub fn feat_hit_points(&self, id: EntityId) -> i32 {
        let per_die = passive_hit_points_per_die(&self.passive_feats(id));
        let dice = self
            .sheet(id)
            .map_or(0, crate::creature::CreatureSheet::effective_level);
        per_die
            .saturating_mul(dice)
            .saturating_add(flat_hit_point_feats(Some(self.game.traits()), |f| {
                self.has_feat(id, f)
            }))
    }

    /// The maximum Force points the feats of `id` add.
    ///
    /// The research also gave KotOR II's feat row 109 (Master Sense) 50
    /// points. The saved Exiles that hold it have none, so it adds
    /// nothing.
    #[must_use]
    pub fn feat_force_points(&self, id: EntityId) -> i32 {
        if self.passive_feats(id).contains(&Passive::ForceSensitive) {
            FORCE_SENSITIVE_POINTS
        } else {
            0
        }
    }

    /// Whether `creature` is immune to `immunity` (an `IMMUNITY_TYPE_*`):
    /// an immunity effect or a Force immunity feat.
    #[must_use]
    pub fn is_immune_to(&self, creature: EntityId, immunity: i32) -> bool {
        if immunity == self.script_constant("IMMUNITY_TYPE_NONE", 0) {
            return false;
        }
        if self
            .effects
            .of(creature)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Immunity { immunity: i } if i == immunity))
        {
            return true;
        }
        if self.has_mastery(creature, cotoroid_protocol::AlignmentMastery::DarkSentinel)
            && self.game.traits().dark_sentinel_dexterity == 0
            && immunity == self.script_constant("IMMUNITY_TYPE_POISON", 2)
        {
            return true;
        }
        self.passive_feats(creature).iter().any(|p| match p {
            Passive::Immune(name, fallback) => self.script_constant(name, *fallback) == immunity,
            _ => false,
        })
    }

    /// Whether an immunity of `target` stops `kind` being applied.
    #[must_use]
    pub fn blocked_by_immunity(&self, target: EntityId, kind: &EffectKind) -> bool {
        immunities_blocking(kind).iter().any(|(name, fallback)| {
            self.is_immune_to(target, self.script_constant(name, *fallback))
        })
    }

    /// The ability decreases of the poisons `id`
    /// carries. Tick k of a poison (tick 1 when it takes hold, then one each
    /// `period`) lowers each ability of its row by k times the row's points
    /// for `duration - (k - 1) * period` seconds, replacing its own earlier
    /// tick's decrease: so the decrease grows by the row's points each period
    /// and is gone `duration` seconds after the poison arrived (`abil_dur` is
    /// not read). A tick also replaces the decrease another poison put on the
    /// same ability with the same spell id: of those, the one that ticked last
    /// counts (the later applied on a tie). Only a save made before
    /// the one-poison rule was built can hold more than one.
    fn poison_ability_bonuses(&self, id: EntityId) -> Vec<Bonus> {
        let now = self.tick().0;
        // (ability, spell id) -> (last tick, effect id, points)
        let mut held: std::collections::BTreeMap<(usize, i32), (u64, u64, i32)> =
            std::collections::BTreeMap::new();
        for e in self.effects.of(id) {
            let EffectKind::Poison { poison_type } = e.kind else {
                continue;
            };
            let Some(row) = self.poison_row(poison_type) else {
                continue;
            };
            let age = now.saturating_sub(e.applied);
            if age >= row.acting_ticks() {
                continue;
            }
            let done = age / row.period_ticks();
            let last = e
                .applied
                .saturating_add(done.saturating_mul(row.period_ticks()));
            let acts = i32::try_from(done.saturating_add(1)).unwrap_or(i32::MAX);
            for (i, n) in row.abilities.iter().enumerate() {
                if *n == 0 {
                    continue;
                }
                let value = n.saturating_mul(acts);
                let entry = held.entry((i, e.spell_id)).or_insert((last, e.id, value));
                if (last, e.id) > (entry.0, entry.1) {
                    *entry = (last, e.id, value);
                }
            }
        }
        held.into_iter()
            .map(|((i, _), (_, _, value))| Bonus::Ability {
                ability: POISON_ABILITIES[i],
                value: value.saturating_neg(),
            })
            .collect()
    }

    /// One act of a poison on `owner`: its hit points and Force points.
    pub(crate) fn poison_act(
        &mut self,
        owner: EntityId,
        poison_type: i32,
        creator: Option<EntityId>,
    ) {
        let universal = self.script_constant("DAMAGE_TYPE_UNIVERSAL", 8);
        bump(&mut self.effects.stats.over_time, "poison");
        let (amount, force) = self
            .poison_row(poison_type)
            .map_or((poison_strength(poison_type).1, 0), |r| {
                (r.hit_points, r.force_points)
            });
        if force > 0
            && let Some(s) = self.sheet_mut(owner)
        {
            s.force_points = s.force_points.saturating_sub(force).max(0);
        }
        if amount > 0 {
            self.apply_damage(owner, creator, amount, universal, DamageCause::Effect);
        }
    }

    /// Whether `id` carries a poison effect (`GetIsPoisoned`).
    #[must_use]
    pub fn is_poisoned(&self, id: EntityId) -> bool {
        self.effects
            .of(id)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Poison { .. }))
    }

    /// The Force resistance of `id`: increases minus decreases, at least 0.
    #[must_use]
    pub fn force_resistance(&self, id: EntityId) -> i32 {
        let sum = self.effects.of(id).iter().fold(0i32, |s, e| match e.kind {
            EffectKind::ForceResistanceIncrease { value } => s.saturating_add(value),
            EffectKind::ForceResistanceDecrease { value } => s.saturating_sub(value),
            _ => s,
        });
        sum.max(0)
    }

    /// Whether `id` is spell-immune to `power` (a power row) or to every
    /// power.
    #[must_use]
    pub fn spell_immune_to(&self, id: EntityId, power: i32) -> bool {
        let all = self.script_constant("FORCE_POWER_ALL_FORCE_POWERS", -1);
        self.effects.of(id).iter().any(|e| match e.kind {
            EffectKind::SpellImmunity { power: p } => p == all || (power >= 0 && p == power),
            _ => false,
        })
    }

    /// The caster level a Force resistance check adds for
    /// `caster`'s power `spell`: the sum of the raw levels of all its
    /// classes (Force-using or not) when it has any; otherwise
    /// twice the power's innate level (`spells.2da` `inate`, blank 0) less
    /// one, with no floor. The research's item level (an item's cast) and
    /// override caster level are not modelled: such a cast takes the
    /// creature's rule. This is the resistance-check quantity only (the
    /// script `GetCasterLevel` is a separate query).
    #[must_use]
    pub fn force_caster_level(&self, caster: Option<EntityId>, spell: i32) -> i32 {
        let class_levels = caster.and_then(|c| self.sheet(c)).map_or(0, |sheet| {
            sheet
                .classes
                .iter()
                .map(|c| i32::from(c.level).max(0))
                .fold(0i32, i32::saturating_add)
        });
        if class_levels > 0 {
            return class_levels;
        }
        let innate = self
            .rules
            .as_deref()
            .zip(u32::try_from(spell).ok())
            .and_then(|(r, id)| r.spells.get(cotoroid_rules::SpellId(id)))
            .and_then(|row| {
                ["inate", "innate"]
                    .iter()
                    .find_map(|c| row.extra.get(*c).and_then(|v| v.as_deref()))
                    .and_then(|v| v.trim().parse::<i32>().ok())
            })
            .unwrap_or(0);
        innate.saturating_mul(2).saturating_sub(1)
    }

    /// `ResistForce(oSource, oTarget)` (see the module docs).
    /// Returns whether the target resists.
    pub fn resist_force(&mut self, source: Option<EntityId>, target: EntityId) -> bool {
        let power = self.running_spell().map_or(-1, |s| s.spell);
        if self.spell_immune_to(target, power) {
            bump(&mut self.effects.stats.force_resistance, "spell_immune");
            return true;
        }
        // (ADR-0056 phase 2) In the party tactician's copy of a world the
        // check is not rolled: that the power asks for it is noted, and it
        // gets through.
        if let Some(probe) = self.powers.probe.as_mut() {
            probe.resist(target);
            return false;
        }
        let resistance = self.force_resistance(target);
        if resistance <= 0 {
            bump(&mut self.effects.stats.force_resistance, "no_resistance");
            return false;
        }
        let level = self.force_caster_level(source, power);
        self.open_force_resist_die(source, target);
        let roll = self.combat.dice.roll(20);
        let resisted = i64::from(roll) + i64::from(level) < i64::from(resistance);
        bump(
            &mut self.effects.stats.force_resistance,
            if resisted { "resisted" } else { "overcome" },
        );
        resisted
    }

    /// `GetIsLinkImmune(oTarget, eEffect)`: some effect of the record would
    /// not be applied to `target`.
    #[must_use]
    pub fn is_link_immune(&self, target: EntityId, record: cotoroid_ncs::vm::EngineHandle) -> bool {
        super::kind::parse(self, record)
            .leaves
            .iter()
            .any(|l| self.blocked_by_immunity(target, &l.kind))
    }

    /// The stored immunity, in per cent, that a damage
    /// type mask consults on `target`. Each single type's value is folded in
    /// the order the effects were applied (an increase adds, a decrease
    /// subtracts), clamped to -100..=100 after every step; a mask of several
    /// types consults the lowest value among its set bits. An effect applies to
    /// a type when it shares a bit with it; `DAMAGE_TYPE_UNIVERSAL` is one type,
    /// not every type.
    #[must_use]
    pub(crate) fn stored_immunity(&self, target: EntityId, mask: i32) -> i64 {
        let single = |bit: i32| -> i64 {
            self.effects.of(target).iter().fold(0i64, |s, e| {
                let (t, delta) = match e.kind {
                    EffectKind::DamageImmunityIncrease {
                        damage_type,
                        percent,
                    } => (damage_type, i64::from(percent)),
                    EffectKind::DamageImmunityDecrease {
                        damage_type,
                        percent,
                    } => (damage_type, -i64::from(percent)),
                    _ => return s,
                };
                if t & bit != 0 {
                    (s + delta).clamp(-100, 100)
                } else {
                    s
                }
            })
        };
        let bits: Vec<i32> = (0..31)
            .map(|n| 1i32 << n)
            .filter(|b| mask & b != 0)
            .collect();
        if bits.is_empty() {
            return single(0);
        }
        bits.into_iter().map(single).min().unwrap_or(0)
    }

    /// The `DAMAGE_POWER_*` value of an attack with a
    /// weapon of enhancement `value`: 1 to 5 map to `DAMAGE_POWER_PLUS_ONE`
    /// up to `DAMAGE_POWER_PLUS_FIVE` (consecutive constants), anything else
    /// to `DAMAGE_POWER_NORMAL`. A reduction applies when this is below its
    /// own power.
    #[must_use]
    pub(crate) fn damage_power_of_enhancement(&self, value: i32) -> i32 {
        let normal = self.script_constant("DAMAGE_POWER_NORMAL", 0);
        if !(1..=5).contains(&value) {
            return normal;
        }
        let one = self.script_constant("DAMAGE_POWER_PLUS_ONE", 1);
        let five = self.script_constant("DAMAGE_POWER_PLUS_FIVE", 5);
        one.saturating_add(value - 1).min(five)
    }

    /// Passes a hit of several damage types, each `(amount, type)`, through
    /// the target's effects and returns what is left of each part.
    ///
    /// Each part, by its own type: the net immunity first (
    /// for 1 to 100 per cent it removes the greater of 1 and the whole part of
    /// `component * per cent / 100`; a negative net immunity, a vulnerability,
    /// adds that share), then a force shield, then the resistance: the
    /// greatest of the matching unlimited resistances (not their sum), then
    /// each finite one. The reductions then take what is left of the sum, in
    /// part order.
    ///
    /// The net immunity is the stored value, see
    /// [`World::stored_immunity`]. Of the reductions only
    /// the greatest applies, and only when `power` (the incoming damage
    /// power, a `DAMAGE_POWER_*` value) is below the reduction's own power;
    /// see [`World::damage_power_of_enhancement`] for a weapon's power. The
    /// resistance stage takes the single greatest matching resistance,
    /// unlimited or finite (a finite limit caps what it subtracts and its
    /// capacity falls by that), then the points of Improved or Master
    /// Toughness and of Wookiee Endurance
    /// (see [`passive_damage_resistance`]).
    pub(crate) fn mitigate_parts(
        &mut self,
        target: EntityId,
        parts: &[(i32, i32)],
        power: i32,
    ) -> Vec<i32> {
        let plan = self.mitigation_plan(target, parts, power);
        self.commit_mitigation(target, &plan)
    }

    /// Whether `observer` can see `target` for the purposes of an attack:
    /// false when `target` is invisible and `observer` has neither true
    /// seeing nor see invisible.
    #[must_use]
    pub fn can_see_target(&self, observer: EntityId, target: EntityId) -> bool {
        let invisible = self
            .effects
            .of(target)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Invisibility { .. }));
        if !invisible {
            return true;
        }
        self.effects
            .of(observer)
            .iter()
            .any(|e| matches!(e.kind, EffectKind::TrueSeeing | EffectKind::SeeInvisible))
    }

    /// The effects on an attack of `attacker` on `target` (see the module
    /// docs).
    #[must_use]
    pub fn attack_effects(
        &self,
        attacker: EntityId,
        target: EntityId,
        ranged: bool,
    ) -> AttackEffects {
        let has = |id, f: fn(&EffectKind) -> bool| self.effects.of(id).iter().any(|e| f(&e.kind));
        let assured = has(attacker, |k| matches!(k, EffectKind::AssuredHit));
        // Assured deflection needs what the roll needs.
        let can_deflect = ranged && self.can_deflect(attacker, target);
        let deflected = can_deflect
            && has(target, |k| {
                matches!(k, EffectKind::AssuredDeflection { .. })
            });
        let deflected_hard = deflected
            && self.effects.of(target).iter().any(
                |e| matches!(e.kind, EffectKind::AssuredDeflection { returns } if returns != 0),
            );
        let best = |id, pick: fn(&EffectKind) -> Option<i32>| {
            self.effects
                .of(id)
                .iter()
                .filter_map(|e| pick(&e.kind))
                .max()
                .unwrap_or(0)
        };
        let concealment = best(target, |k| match k {
            EffectKind::Concealment { percent } => Some(*percent),
            _ => None,
        });
        let miss = best(attacker, |k| match k {
            EffectKind::MissChance { percent } => Some(*percent),
            _ => None,
        });
        let unseen = if self.can_see_target(attacker, target) {
            0
        } else {
            50
        };
        // One chance: the higher of the attacker's miss chance
        // and the target's concealment, the concealment floored at the unseen
        // 50 per cent.
        AttackEffects {
            assured,
            deflected,
            deflected_hard,
            deflection: (can_deflect && !deflected).then(|| {
                self.deflection_bonus(target)
                    .saturating_sub(self.deflection_hindrance(attacker))
            }),
            deflectable: self.deflectable_damage(),
            miss_percent: concealment.max(miss).max(unseen).clamp(0, 100),
            critical_immune: self.is_immune_to(
                target,
                self.script_constant("IMMUNITY_TYPE_CRITICAL_HIT", 31),
            ),
            confirm_bonus: 0,
        }
    }

    /// The attacks haste and `EffectModifyAttacks` add to `id`'s round
    /// (slow takes haste's away; never negative).
    #[must_use]
    pub fn effect_extra_attacks(&self, id: EntityId) -> u32 {
        let list = self.effects.of(id);
        // Extra attacks follow the sign of the Haste and Slow count.
        let mut n = self.effects.haste_sign(id);
        for e in list {
            if let EffectKind::ModifyAttacks { attacks } = e.kind {
                n += attacks.clamp(0, 5);
            }
        }
        u32::try_from(n.max(0)).unwrap_or(0)
    }

    /// The highest implant level `id` has (0 to 3).
    #[must_use]
    pub fn implant_level(&self, id: EntityId) -> u8 {
        (1..=3u8)
            .rev()
            .find(|k| {
                let (name, fallback) = IMPLANT_FEATS[usize::from(*k) - 1];
                self.has_feat(id, self.feat_row(name, fallback))
            })
            .unwrap_or(0)
    }

    /// Whether `id` has the all-proficiency feat: it passes every
    /// base-item required-feat gate.
    #[must_use]
    pub(crate) fn has_all_proficiency(&self, id: EntityId) -> bool {
        self.has_feat(id, self.feat_row("FEAT_PROFICIENCY_ALL", 93))
    }

    /// Whether `id` has the proficiency a base item needs: the item
    /// names no required feat, or `id` has one of them, or the all-proficiency
    /// feat. A gate for equipping, not applied by the derived view.
    #[must_use]
    pub fn is_proficient(&self, id: EntityId, base_item: i32) -> bool {
        let Some(row) = u32::try_from(base_item).ok().and_then(|r| {
            self.rules
                .as_deref()?
                .base_items
                .get(cotoroid_rules::BaseItemId(r))
        }) else {
            return true;
        };
        if row.required_feats.is_empty() {
            return true;
        }
        if self.has_all_proficiency(id) {
            return true;
        }
        row.required_feats
            .iter()
            .filter_map(|f| i32::try_from(f.0).ok())
            .any(|f| self.has_feat(id, f))
    }

    /// The attack and damage bonuses the weapon feats give `attacker` with a
    /// weapon of `base_item`: +1 to hit with the weapon's focus
    /// feat, +2 damage with its specialisation feat (the values KotOR.js
    /// uses). KotOR II's Superior Weapon Focus adds its rank with a
    /// lightsaber (`CombatTraits::superior_saber_focus`).
    #[must_use]
    pub fn weapon_feat_bonuses(&self, attacker: EntityId, base_item: i32) -> (i32, i32) {
        let Some(row) = u32::try_from(base_item).ok().and_then(|r| {
            self.rules
                .as_deref()?
                .base_items
                .get(cotoroid_rules::BaseItemId(r))
        }) else {
            return (0, 0);
        };
        let has = |f: Option<cotoroid_rules::FeatId>| {
            f.and_then(|f| i32::try_from(f.0).ok())
                .is_some_and(|f| self.has_feat(attacker, f))
        };
        let saber = row
            .focus_feat
            .and_then(|f| i32::try_from(f.0).ok())
            .is_some_and(|f| f == self.script_constant("FEAT_WEAPON_FOCUS_LIGHTSABER", 36));
        let superior = if saber && self.combat_traits().superior_saber_focus {
            let (name, rows) = SUPERIOR_SABER_FOCUS_FEATS;
            self.chain_rank(attacker, name, rows)
        } else {
            0
        };
        (
            i32::from(has(row.focus_feat)) + superior + self.dueling_rank(attacker),
            if has(row.specialization_feat) { 2 } else { 0 },
        )
    }

    /// What the damage feats of the prestige classes add to a hit of
    /// `attacker` (`CombatTraits::prestige_damage_feats`): 2 per rank of
    /// Increase Combat Damage with any weapon, 2 per rank of Increase Melee
    /// Damage in melee and with bare hands. A critical hit multiplies them.
    pub(crate) fn prestige_damage(&self, attacker: EntityId, ranged: bool) -> i32 {
        if !self.combat_traits().prestige_damage_feats {
            return 0;
        }
        let rank = |(name, rows): (&str, [i32; 3])| self.chain_rank(attacker, name, rows);
        let melee = if ranged { 0 } else { rank(MELEE_DAMAGE_FEATS) };
        2 * (rank(COMBAT_DAMAGE_FEATS) + melee)
    }

    /// What the feats of `target` take off a hit on it.
    pub(crate) fn damage_feats(&self, target: EntityId) -> DamageFeats {
        let traits = self.game.traits();
        DamageFeats {
            passives: self.passive_feats(target),
            cut_percent: traits
                .damage_cut_feats
                .iter()
                .filter(|(row, _)| self.has_feat(target, *row))
                .map(|(_, percent)| *percent)
                .max()
                .unwrap_or(0),
            toughness_percent: traits.toughness_percent,
        }
    }

    /// The poison and regeneration of this tick, after the expiry:
    /// creature by creature in handle order, effect by effect in id order.
    pub(crate) fn effect_ticks(&mut self) {
        let now = self.tick().0;
        // Poison does not act during a conversation, on
        // anyone; a beat that falls inside one is lost, not made up later.
        let conversation = matches!(
            self.control.context(),
            cotoroid_protocol::PlayContext::Conversation { .. }
        );
        let mut acts: Vec<(EntityId, EffectKind, Option<EntityId>)> = Vec::new();
        for (owner, list) in &self.effects.lists {
            for e in list {
                let age = now.saturating_sub(e.applied);
                match e.kind {
                    EffectKind::Poison { poison_type } => {
                        if let Some(row) = self.poison_row(poison_type) {
                            if age > 0
                                && age < row.acting_ticks()
                                && age % row.period_ticks() == 0
                                && (row.hit_points > 0 || row.force_points > 0)
                            {
                                acts.push((*owner, e.kind, e.creator));
                            }
                        } else if age > 0
                            && age % ROUND_TICKS == 0
                            && !poison_strength(poison_type).0
                        {
                            acts.push((*owner, e.kind, e.creator));
                        }
                    }
                    // Body fuel refills at each combat-round
                    // reset while it lasts.
                    EffectKind::BodyFuel if age > 0 && age % ROUND_TICKS == 0 => {
                        acts.push((*owner, e.kind, e.creator));
                    }
                    EffectKind::Regenerate { interval_ticks, .. }
                    | EffectKind::RegenerateForcePoints { interval_ticks, .. }
                        if age > 0
                            && age % u64::try_from(interval_ticks.max(1)).unwrap_or(1) == 0 =>
                    {
                        acts.push((*owner, e.kind, e.creator));
                    }
                    _ => {}
                }
            }
        }
        for (owner, kind, creator) in acts {
            if self.is_dead(owner) {
                continue;
            }
            match kind {
                EffectKind::Poison { .. } if conversation => {
                    bump(
                        &mut self.effects.stats.over_time,
                        "poison_held_in_conversation",
                    );
                }
                EffectKind::Poison { poison_type } => {
                    self.poison_act(owner, poison_type, creator);
                }
                EffectKind::BodyFuel => self.body_fuel(owner),
                EffectKind::RegenerateForcePoints { amount, .. } => {
                    bump(&mut self.effects.stats.over_time, "regenerate_force_points");
                    let max = self.max_force(owner);
                    if let Some(s) = self.sheet_mut(owner)
                        && s.force_points < max
                    {
                        s.force_points = s.force_points.saturating_add(amount.max(0)).min(max);
                    }
                }
                EffectKind::Regenerate { amount, .. } => {
                    bump(&mut self.effects.stats.over_time, "regenerate");
                    let max = self.derived(owner).map_or(0, |d| d.max_hit_points);
                    if let Some(s) = self.sheet_mut(owner)
                        && s.hit_points < max
                    {
                        s.hit_points = s.hit_points.saturating_add(amount.max(0)).min(max);
                    }
                }
                _ => {}
            }
        }
    }
}
