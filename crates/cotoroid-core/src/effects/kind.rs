// SPDX-License-Identifier: GPL-3.0-or-later

//! What an effect does (ADR-0026 decision 1) and how a constructor record
//! becomes one.
//!
//! A constructor routine (`EffectHeal(5)`, `EffectLinkEffects(a, b)`,
//! `MagicalEffect(e)`, ...) is world-free (`cotoroid-ncs` `structs.rs`): it
//! stores a record of its name and arguments. [`parse`] reads such a record
//! when a script applies it:
//!
//! * a **modelled** constructor gives one [`EffectKind`];
//! * `EffectLinkEffects(child, parent)` gives the leaves of both, child
//!   first (the declaration's order), as one link group;
//! * `MagicalEffect`, `SupernaturalEffect` and `ExtraordinaryEffect` give
//!   the leaves of their effect with that sub type; `SetEffectIcon` gives
//!   its effect with the icon number kept on every leaf (C8: a HUD shows it,
//!   no rule reads it);
//! * the `Versus*` wrappers are refused: applying their effect without the
//!   condition would be wrong;
//! * every other constructor is counted by name and not applied
//!   (`EffectBeam` is presentation; the rest are not built yet).
//!   `EffectVisualEffect` is modelled ([`EffectKind::Visual`]):
//!   kept on a creature when temporary or permanent, presentation only
//!   otherwise (`World::apply_effect_record`).
//!
//! The constants an argument is compared with (`SAVING_THROW_*`,
//! `AC_*_BONUS`, `DAMAGE_BONUS_*`) are read from the profile's registry by
//! name when the derived view is computed; nothing here names a module, tag
//! or resref of the game.

use cotoroid_ncs::actions::StructStore as _;
use cotoroid_ncs::vm::{EngineHandle, EngineType, HostValue};
use cotoroid_protocol::{EffectKind as Tag, EntityId, ScriptObject};
use serde::{Deserialize, Serialize};

use crate::world::World;

/// The state effects: the creature can neither act nor move while one is on
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StateKind {
    /// `EffectParalyze`.
    Paralyze,
    /// `EffectStunned`.
    Stunned,
    /// `EffectDroidStun`.
    DroidStun,
    /// `EffectSleep`.
    Sleep,
    /// `EffectHorrified`.
    Horrified,
    /// `EffectCutSceneParalyze`.
    CutSceneParalyze,
    /// `EffectCutSceneStunned`.
    CutSceneStunned,
    /// `EffectCutSceneHorrified`.
    CutSceneHorrified,
    /// `EffectChoke`: held by a Force choke.
    Choked,
    /// `EffectForcePushed`: thrown back and knocked down.
    Pushed,
    /// `EffectWhirlWind`: lifted and held.
    Whirlwind,
}

/// What one effect does. The numbers are the constructor's arguments as
/// given (a decrease stores the positive amount it removes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    /// `EffectHeal(nDamageToHeal)`.
    Heal {
        /// Hit points restored.
        amount: i32,
    },
    /// `EffectResurrection()`.
    Resurrection,
    /// `EffectDamage(nDamageAmount, nDamageType, nDamagePower)`.
    Damage {
        /// The damage.
        amount: i32,
        /// `DAMAGE_TYPE_*`.
        damage_type: i32,
        /// `DAMAGE_POWER_*`: decides whether a damage reduction on the target
        /// applies (it does when this is below the reduction's own power).
        power: i32,
    },
    /// `EffectDeath(...)`.
    Death,
    /// `EffectHealForcePoints(nHeal)`.
    HealForcePoints {
        /// Force points restored.
        amount: i32,
    },
    /// `EffectDamageForcePoints(nDamage)`.
    DamageForcePoints {
        /// Force points removed.
        amount: i32,
    },
    /// `EffectAbilityIncrease(nAbilityToIncrease, nModifyBy)`.
    AbilityIncrease {
        /// `ABILITY_*`.
        ability: i32,
        /// The bonus.
        amount: i32,
    },
    /// `EffectAbilityDecrease(nAbility, nModifyBy)`.
    AbilityDecrease {
        /// `ABILITY_*`.
        ability: i32,
        /// The penalty.
        amount: i32,
    },
    /// `EffectACIncrease(nValue, nModifyType, nDamageType)`.
    DefenceIncrease {
        /// The bonus.
        amount: i32,
        /// `AC_*_BONUS`.
        modify_type: i32,
        /// `AC_VS_DAMAGE_TYPE_ALL` or a damage type (not used).
        damage_type: i32,
    },
    /// `EffectACDecrease(nValue, nModifyType, nDamageType)`.
    DefenceDecrease {
        /// The penalty.
        amount: i32,
        /// `AC_*_BONUS`.
        modify_type: i32,
        /// Not used.
        damage_type: i32,
    },
    /// `EffectAttackIncrease(nBonus, nModifierType)`.
    AttackIncrease {
        /// The bonus.
        amount: i32,
        /// `ATTACK_BONUS_*`.
        modifier_type: i32,
    },
    /// `EffectAttackDecrease(nPenalty, nModifierType)`.
    AttackDecrease {
        /// The penalty.
        amount: i32,
        /// `ATTACK_BONUS_*`.
        modifier_type: i32,
    },
    /// `EffectDamageIncrease(nBonus, nDamageType)`; `nBonus` is a
    /// `DAMAGE_BONUS_*` constant.
    DamageIncrease {
        /// `DAMAGE_BONUS_*`.
        bonus: i32,
        /// `DAMAGE_TYPE_*`.
        damage_type: i32,
    },
    /// `EffectDamageDecrease(nPenalty, nDamageType)`.
    DamageDecrease {
        /// `DAMAGE_BONUS_*`.
        penalty: i32,
        /// `DAMAGE_TYPE_*`.
        damage_type: i32,
    },
    /// `EffectSavingThrowIncrease(nSave, nValue, nSaveType)`.
    SaveIncrease {
        /// `SAVING_THROW_*`.
        save: i32,
        /// The bonus.
        amount: i32,
        /// `SAVING_THROW_TYPE_*`.
        save_type: i32,
    },
    /// `EffectSavingThrowDecrease(nSave, nValue, nSaveType)`.
    SaveDecrease {
        /// `SAVING_THROW_*`.
        save: i32,
        /// The penalty.
        amount: i32,
        /// `SAVING_THROW_TYPE_*`.
        save_type: i32,
    },
    /// `EffectSkillIncrease(nSkill, nValue)`.
    SkillIncrease {
        /// `SKILL_*` (a row of `skills.2da`).
        skill: i32,
        /// The bonus.
        amount: i32,
    },
    /// `EffectSkillDecrease(nSkill, nValue)`.
    SkillDecrease {
        /// `SKILL_*`.
        skill: i32,
        /// The penalty.
        amount: i32,
    },
    /// `EffectMovementSpeedIncrease(nNewSpeedPercent)`, normalised to the
    /// added percent (the declaration: below 100, 100 is added; 100 and
    /// above is the new speed).
    SpeedIncrease {
        /// Percent added to the speed.
        percent: i32,
    },
    /// `EffectMovementSpeedDecrease(nPercentChange)`: the percent removed.
    SpeedDecrease {
        /// Percent removed from the speed.
        percent: i32,
    },
    /// `EffectTemporaryHitpoints(nHitPoints)`.
    TemporaryHitPoints {
        /// Hit points given.
        amount: i32,
        /// Of those, not yet lost to damage.
        remaining: i32,
    },
    /// `EffectTemporaryForcePoints(nTempForce)`.
    TemporaryForcePoints {
        /// Force points given.
        amount: i32,
        /// Of those, still held.
        remaining: i32,
    },
    /// A state effect.
    State(StateKind),
    /// `EffectPoison(nPoisonType)`.
    Poison {
        /// `POISON_*`.
        poison_type: i32,
    },
    /// `EffectImmunity(nImmunityType)`.
    Immunity {
        /// `IMMUNITY_TYPE_*`.
        immunity: i32,
    },
    /// `EffectDamageResistance(nDamageType, nAmount, nLimit)`: the first
    /// `amount` points of each hit of that type are removed, up to `limit`
    /// points in all (0: no limit).
    DamageResistance {
        /// `DAMAGE_TYPE_*` bits.
        damage_type: i32,
        /// Points removed from each hit.
        amount: i32,
        /// The most it absorbs before it ends (0: no limit).
        limit: i32,
        /// Absorbed so far.
        absorbed: i32,
    },
    /// `EffectDamageReduction(nAmount, nDamagePower, nLimit)`.
    DamageReduction {
        /// Points removed from each hit.
        amount: i32,
        /// `DAMAGE_POWER_*`: the reduction applies only to damage whose power is
        /// below this.
        power: i32,
        /// The most it absorbs before it ends (0: no limit).
        limit: i32,
        /// Absorbed so far.
        absorbed: i32,
    },
    /// `EffectDamageImmunityIncrease(nDamageType, nPercentImmunity)`.
    DamageImmunityIncrease {
        /// `DAMAGE_TYPE_*` bits.
        damage_type: i32,
        /// Per cent of the damage removed.
        percent: i32,
    },
    /// `EffectDamageImmunityDecrease(nDamageType, nPercentImmunity)`.
    DamageImmunityDecrease {
        /// `DAMAGE_TYPE_*` bits.
        damage_type: i32,
        /// Per cent of the damage added.
        percent: i32,
    },
    /// `EffectRegenerate(nAmount, fIntervalSeconds)`.
    Regenerate {
        /// Hit points per interval.
        amount: i32,
        /// The interval in ticks (at least 1).
        interval_ticks: i32,
    },
    /// What the Force regeneration item property gives: Force
    /// points per interval, as `Regenerate` gives hit points. No script
    /// constructor builds it; it answers as `EffectRegenerate`.
    RegenerateForcePoints {
        /// Force points per interval.
        amount: i32,
        /// The interval in ticks (at least 1).
        interval_ticks: i32,
    },
    /// `EffectHaste()`.
    Haste,
    /// `EffectSlow()`.
    Slow,
    /// `EffectConcealment(nPercentage)`.
    Concealment {
        /// Per cent chance an attack on the creature misses.
        percent: i32,
    },
    /// `EffectMissChance(nPercentage)`.
    MissChance {
        /// Per cent chance the creature's own attacks miss.
        percent: i32,
    },
    /// `EffectDisguise(nDisguiseAppearance)` (presentation reads it).
    Disguise {
        /// `appearance.2da` row.
        appearance: i32,
    },
    /// `EffectAssuredHit()`.
    AssuredHit,
    /// `EffectAssuredDeflection(nReturn)`.
    AssuredDeflection {
        /// The deflected bolt returns (not used).
        returns: i32,
    },
    /// `EffectInvisibility(nInvisibilityType)`.
    Invisibility {
        /// `INVISIBILITY_TYPE_*`.
        invisibility: i32,
    },
    /// `EffectTrueSeeing()`.
    TrueSeeing,
    /// `EffectSeeInvisible()`.
    SeeInvisible,
    /// `EffectEntangle()`.
    Entangle,
    /// `EffectFrightened()`.
    Frightened,
    /// `EffectForceResistanceIncrease(nValue)`.
    ForceResistanceIncrease {
        /// The value.
        value: i32,
    },
    /// `EffectForceResistanceDecrease(nValue)`.
    ForceResistanceDecrease {
        /// The value.
        value: i32,
    },
    /// `EffectSpellImmunity(nImmunityToSpell)`.
    SpellImmunity {
        /// A power row, or `FORCE_POWER_ALL_FORCE_POWERS`.
        power: i32,
    },
    /// `EffectModifyAttacks(nAttacks)`.
    ModifyAttacks {
        /// Extra attacks each round.
        attacks: i32,
    },
    /// `EffectForcePushTargeted(lCentre, nIgnoreTestDirectLine)`:
    /// pushed from a place. The centre is read when the effect is parsed.
    ForcePushTargeted {
        /// The centre of the push in mm, `None` until it is read.
        centre: Option<[i32; 2]>,
        /// The push ignores the walkmesh edges.
        ignore_line: bool,
    },
    /// `EffectForceFizzle()`: a cue.
    ForceFizzle,
    /// `EffectForceResisted(oSource)`: a cue.
    ForceResisted {
        /// The power's caster.
        source: Option<EntityId>,
    },
    /// `EffectForceShield(nShield)`: absorbs damage.
    ForceShield {
        /// The `forceshields.2da` row.
        shield: i32,
        /// `DAMAGE_TYPE_*` bits it absorbs (read from the row when applied).
        mask: i32,
        /// Points it can still absorb (`permanent` rows never run out).
        remaining: i32,
        /// The row never wears out.
        permanent: bool,
    },
    /// `EffectLightsaberThrow(oTarget1, oTarget2, oTarget3, nAdvancedDamage)`:
    /// a cue.
    LightsaberThrow {
        /// The targets in order.
        targets: [Option<EntityId>; 3],
        /// `nAdvancedDamage`.
        advanced: i32,
    },
    /// `EffectBodyFuel()`.
    BodyFuel,
    /// `EffectPsychicStatic()`.
    PsychicStatic,
    /// `EffectBlasterDeflectionIncrease(nChange)`.
    BlasterDeflectionIncrease {
        /// Per cent chance a ranged hit is deflected.
        percent: i32,
    },
    /// `EffectBlasterDeflectionDecrease(nChange)`.
    BlasterDeflectionDecrease {
        /// Per cent taken off the deflection chance.
        percent: i32,
    },
    /// `EffectConfused()`.
    Confused,
    /// `EffectVisualEffect(nVisualEffectId, ...)` applied as a
    /// temporary or permanent effect to a creature, a placeable or a door: kept so that
    /// scripts find and remove it, with no effect on play. Its look is the
    /// presentation event that names this effect as `kept`.
    Visual {
        /// The `VFX_*` number (a row of `visualeffects.2da`).
        vfx: i32,
    },
    /// `EffectBeam(nBeamVisualEffect, oEffector, nBodyPart, bMissEffect)`
    /// applied as a temporary or permanent effect to a creature, a placeable or a
    /// door (ADR-0026 amendments 19 and 59): kept so that
    /// `RemoveEffect` and expiry end the beam; death does not (amendment 51). The effector is the
    /// object the beam starts from. Changes nothing in play; its look is the
    /// `Beam` presentation event that names this effect as `kept`.
    Beam {
        /// The `VFX_*` number (a row of `visualeffects.2da`).
        vfx: i32,
        /// Where the beam starts (`oEffector`).
        effector: EntityId,
        /// `BODY_NODE_*` on the effector.
        body_part: i32,
        /// `bMissEffect`: the beam misses its target.
        miss: bool,
    },
    /// `EffectForceBody(nLevel)` (KotOR II routine 770): while it lasts, casting a Force power pays a share of the
    /// evaluated Force point cost in hit points ([`force_body_percent`]).
    ForceBody {
        /// 0 Force Body, 1 Improved, 2 Master. Only 0 to 2 are kept (a
        /// constructor with another level is refused and counted).
        level: i32,
    },
}

impl EffectKind {
    /// Whether this is a cutscene state: a script's staging, which neither
    /// death ([`crate::World::ends_at_death`]) nor a bulk clear ends.
    #[must_use]
    pub const fn is_cutscene_state(&self) -> bool {
        matches!(
            self,
            Self::State(
                StateKind::CutSceneParalyze
                    | StateKind::CutSceneStunned
                    | StateKind::CutSceneHorrified
            )
        )
    }

    /// The protocol tag.
    #[must_use]
    pub const fn tag(&self) -> Tag {
        match self {
            Self::Heal { .. } => Tag::Heal,
            Self::Resurrection => Tag::Resurrection,
            Self::Damage { .. } => Tag::Damage,
            Self::Death => Tag::Death,
            Self::HealForcePoints { .. } => Tag::HealForcePoints,
            Self::DamageForcePoints { .. } => Tag::DamageForcePoints,
            Self::AbilityIncrease { .. } => Tag::AbilityIncrease,
            Self::AbilityDecrease { .. } => Tag::AbilityDecrease,
            Self::DefenceIncrease { .. } => Tag::DefenceIncrease,
            Self::DefenceDecrease { .. } => Tag::DefenceDecrease,
            Self::AttackIncrease { .. } => Tag::AttackIncrease,
            Self::AttackDecrease { .. } => Tag::AttackDecrease,
            Self::DamageIncrease { .. } => Tag::DamageIncrease,
            Self::DamageDecrease { .. } => Tag::DamageDecrease,
            Self::SaveIncrease { .. } => Tag::SavingThrowIncrease,
            Self::SaveDecrease { .. } => Tag::SavingThrowDecrease,
            Self::SkillIncrease { .. } => Tag::SkillIncrease,
            Self::SkillDecrease { .. } => Tag::SkillDecrease,
            Self::SpeedIncrease { .. } => Tag::MovementSpeedIncrease,
            Self::SpeedDecrease { .. } => Tag::MovementSpeedDecrease,
            Self::TemporaryHitPoints { .. } => Tag::TemporaryHitPoints,
            Self::TemporaryForcePoints { .. } => Tag::TemporaryForcePoints,
            Self::State(s) => match s {
                StateKind::Paralyze => Tag::Paralyze,
                StateKind::Stunned => Tag::Stunned,
                StateKind::DroidStun => Tag::DroidStun,
                StateKind::Sleep => Tag::Sleep,
                StateKind::Horrified => Tag::Horrified,
                StateKind::CutSceneParalyze => Tag::CutSceneParalyze,
                StateKind::CutSceneStunned => Tag::CutSceneStunned,
                StateKind::CutSceneHorrified => Tag::CutSceneHorrified,
                StateKind::Choked => Tag::Choke,
                StateKind::Pushed => Tag::ForcePushed,
                StateKind::Whirlwind => Tag::WhirlWind,
            },
            Self::Poison { .. } => Tag::Poison,
            Self::Immunity { .. } => Tag::Immunity,
            Self::DamageResistance { .. } => Tag::DamageResistance,
            Self::DamageReduction { .. } => Tag::DamageReduction,
            Self::DamageImmunityIncrease { .. } => Tag::DamageImmunityIncrease,
            Self::DamageImmunityDecrease { .. } => Tag::DamageImmunityDecrease,
            Self::Regenerate { .. } | Self::RegenerateForcePoints { .. } => Tag::Regenerate,
            Self::Haste => Tag::Haste,
            Self::Slow => Tag::Slow,
            Self::Concealment { .. } => Tag::Concealment,
            Self::MissChance { .. } => Tag::MissChance,
            Self::Disguise { .. } => Tag::Disguise,
            Self::AssuredHit => Tag::AssuredHit,
            Self::AssuredDeflection { .. } => Tag::AssuredDeflection,
            Self::Invisibility { .. } => Tag::Invisibility,
            Self::TrueSeeing => Tag::TrueSeeing,
            Self::SeeInvisible => Tag::SeeInvisible,
            Self::Entangle => Tag::Entangle,
            Self::Frightened => Tag::Frightened,
            Self::ForceResistanceIncrease { .. } => Tag::ForceResistanceIncrease,
            Self::ForceResistanceDecrease { .. } => Tag::ForceResistanceDecrease,
            Self::SpellImmunity { .. } => Tag::SpellImmunity,
            Self::ModifyAttacks { .. } => Tag::ModifyAttacks,
            Self::ForcePushTargeted { .. } => Tag::ForcePushTargeted,
            Self::ForceFizzle => Tag::ForceFizzle,
            Self::ForceResisted { .. } => Tag::ForceResisted,
            Self::ForceShield { .. } => Tag::ForceShield,
            Self::LightsaberThrow { .. } => Tag::LightsaberThrow,
            Self::BodyFuel => Tag::BodyFuel,
            Self::PsychicStatic => Tag::PsychicStatic,
            Self::BlasterDeflectionIncrease { .. } => Tag::BlasterDeflectionIncrease,
            Self::BlasterDeflectionDecrease { .. } => Tag::BlasterDeflectionDecrease,
            Self::Confused => Tag::Confused,
            Self::Visual { .. } => Tag::Visual,
            Self::Beam { .. } => Tag::Beam,
            Self::ForceBody { .. } => Tag::ForceBody,
        }
    }

    /// The numbers of the kind, in the order its protocol tag documents.
    #[must_use]
    pub fn values(&self) -> Vec<i32> {
        match *self {
            Self::Heal { amount }
            | Self::HealForcePoints { amount }
            | Self::DamageForcePoints { amount } => vec![amount],
            Self::Resurrection
            | Self::Death
            | Self::State(_)
            | Self::Haste
            | Self::Slow
            | Self::AssuredHit
            | Self::TrueSeeing
            | Self::SeeInvisible
            | Self::Entangle
            | Self::Frightened
            | Self::ForceFizzle
            | Self::BodyFuel
            | Self::PsychicStatic
            | Self::Confused => Vec::new(),
            Self::Poison { poison_type: v }
            | Self::Immunity { immunity: v }
            | Self::Concealment { percent: v }
            | Self::MissChance { percent: v }
            | Self::Disguise { appearance: v }
            | Self::AssuredDeflection { returns: v }
            | Self::Invisibility { invisibility: v }
            | Self::ForceResistanceIncrease { value: v }
            | Self::ForceResistanceDecrease { value: v }
            | Self::SpellImmunity { power: v }
            | Self::ModifyAttacks { attacks: v }
            | Self::BlasterDeflectionIncrease { percent: v }
            | Self::BlasterDeflectionDecrease { percent: v }
            | Self::Visual { vfx: v }
            | Self::ForceBody { level: v } => vec![v],
            Self::Beam {
                vfx,
                effector,
                body_part,
                miss,
            } => vec![
                vfx,
                entity_value(Some(effector)),
                body_part,
                i32::from(miss),
            ],
            Self::ForcePushTargeted {
                centre,
                ignore_line,
            } => {
                let [x, y] = centre.unwrap_or([0, 0]);
                vec![x, y, i32::from(ignore_line)]
            }
            Self::ForceResisted { source } => vec![entity_value(source)],
            Self::ForceShield {
                shield,
                mask,
                remaining,
                ..
            } => vec![shield, mask, remaining],
            Self::LightsaberThrow { targets, advanced } => {
                let mut v: Vec<i32> = targets.iter().map(|t| entity_value(*t)).collect();
                v.push(advanced);
                v
            }
            Self::DamageResistance {
                damage_type,
                amount,
                limit,
                absorbed,
            } => vec![damage_type, amount, limit, absorbed],
            Self::DamageReduction {
                amount,
                power,
                limit,
                absorbed,
            } => vec![amount, power, limit, absorbed],
            Self::DamageImmunityIncrease {
                damage_type,
                percent,
            }
            | Self::DamageImmunityDecrease {
                damage_type,
                percent,
            } => vec![damage_type, percent],
            Self::Regenerate {
                amount,
                interval_ticks,
            }
            | Self::RegenerateForcePoints {
                amount,
                interval_ticks,
            } => vec![amount, interval_ticks],
            Self::Damage {
                amount,
                damage_type,
                power,
            } => vec![amount, damage_type, power],
            Self::AbilityIncrease { ability, amount }
            | Self::AbilityDecrease { ability, amount } => vec![ability, amount],
            Self::DefenceIncrease {
                amount,
                modify_type,
                damage_type,
            }
            | Self::DefenceDecrease {
                amount,
                modify_type,
                damage_type,
            } => vec![amount, modify_type, damage_type],
            Self::AttackIncrease {
                amount,
                modifier_type,
            }
            | Self::AttackDecrease {
                amount,
                modifier_type,
            } => vec![amount, modifier_type],
            Self::DamageIncrease { bonus, damage_type } => vec![bonus, damage_type],
            Self::DamageDecrease {
                penalty,
                damage_type,
            } => vec![penalty, damage_type],
            Self::SaveIncrease {
                save,
                amount,
                save_type,
            }
            | Self::SaveDecrease {
                save,
                amount,
                save_type,
            } => vec![save, amount, save_type],
            Self::SkillIncrease { skill, amount } | Self::SkillDecrease { skill, amount } => {
                vec![skill, amount]
            }
            Self::SpeedIncrease { percent } | Self::SpeedDecrease { percent } => vec![percent],
            Self::TemporaryHitPoints { amount, remaining }
            | Self::TemporaryForcePoints { amount, remaining } => vec![amount, remaining],
        }
    }

    /// Whether the kind acts once and is never kept (whatever the duration
    /// type it is applied with).
    #[must_use]
    pub const fn is_instant(&self) -> bool {
        matches!(
            self,
            Self::Heal { .. }
                | Self::Resurrection
                | Self::Damage { .. }
                | Self::Death
                | Self::HealForcePoints { .. }
                | Self::DamageForcePoints { .. }
                | Self::ForceFizzle
                | Self::ForceResisted { .. }
                | Self::LightsaberThrow { .. }
        )
    }

    /// Whether applying the kind moves its target (a force push).
    #[must_use]
    pub const fn is_push(&self) -> bool {
        matches!(
            self,
            Self::State(StateKind::Pushed) | Self::ForcePushTargeted { .. }
        )
    }

    /// The holding state the kind puts its holder in, if any: a state
    /// effect, or a targeted push (it knocks down like a push).
    #[must_use]
    pub const fn held_state(&self) -> Option<StateKind> {
        match self {
            Self::State(s) => Some(*s),
            Self::ForcePushTargeted { .. } => Some(StateKind::Pushed),
            _ => None,
        }
    }

    /// The `EFFECT_TYPE_*` constant `GetEffectType` returns, by name
    /// (`EFFECT_TYPE_INVALIDEFFECT` for kinds the interface gives no type:
    /// heal, damage, death, Force points).
    #[must_use]
    pub const fn type_constant(&self) -> &'static str {
        match self {
            Self::Resurrection => "EFFECT_TYPE_RESURRECTION",
            Self::AbilityIncrease { .. } => "EFFECT_TYPE_ABILITY_INCREASE",
            Self::AbilityDecrease { .. } => "EFFECT_TYPE_ABILITY_DECREASE",
            Self::DefenceIncrease { .. } => "EFFECT_TYPE_AC_INCREASE",
            Self::DefenceDecrease { .. } => "EFFECT_TYPE_AC_DECREASE",
            Self::AttackIncrease { .. } => "EFFECT_TYPE_ATTACK_INCREASE",
            Self::AttackDecrease { .. } => "EFFECT_TYPE_ATTACK_DECREASE",
            Self::DamageIncrease { .. } => "EFFECT_TYPE_DAMAGE_INCREASE",
            Self::DamageDecrease { .. } => "EFFECT_TYPE_DAMAGE_DECREASE",
            Self::SaveIncrease { .. } => "EFFECT_TYPE_SAVING_THROW_INCREASE",
            Self::SaveDecrease { .. } => "EFFECT_TYPE_SAVING_THROW_DECREASE",
            Self::SkillIncrease { .. } => "EFFECT_TYPE_SKILL_INCREASE",
            Self::SkillDecrease { .. } => "EFFECT_TYPE_SKILL_DECREASE",
            Self::SpeedIncrease { .. } => "EFFECT_TYPE_MOVEMENT_SPEED_INCREASE",
            Self::SpeedDecrease { .. } => "EFFECT_TYPE_MOVEMENT_SPEED_DECREASE",
            Self::TemporaryHitPoints { .. } => "EFFECT_TYPE_TEMPORARY_HITPOINTS",
            Self::State(StateKind::Paralyze | StateKind::CutSceneParalyze) => {
                "EFFECT_TYPE_PARALYZE"
            }
            Self::State(StateKind::Stunned | StateKind::DroidStun | StateKind::CutSceneStunned) => {
                "EFFECT_TYPE_STUNNED"
            }
            Self::State(StateKind::Sleep) => "EFFECT_TYPE_SLEEP",
            Self::State(StateKind::Horrified | StateKind::CutSceneHorrified) => {
                "EFFECT_TYPE_FRIGHTENED"
            }
            Self::State(StateKind::Choked) => "EFFECT_TYPE_PARALYZE",
            Self::State(StateKind::Pushed | StateKind::Whirlwind)
            | Self::ForcePushTargeted { .. }
            | Self::ForceFizzle
            | Self::ForceResisted { .. }
            | Self::ForceShield { .. }
            | Self::BodyFuel
            | Self::PsychicStatic
            | Self::BlasterDeflectionIncrease { .. }
            | Self::BlasterDeflectionDecrease { .. } => "EFFECT_TYPE_INVALIDEFFECT",
            Self::LightsaberThrow { .. } => "EFFECT_TYPE_LIGHTSABERTHROW",
            Self::Confused => "EFFECT_TYPE_CONFUSED",
            Self::Visual { .. } => "EFFECT_TYPE_VISUAL",
            Self::Beam { .. } => "EFFECT_TYPE_BEAM",
            Self::ForceBody { .. } => "EFFECT_TYPE_INVALIDEFFECT",
            Self::Poison { .. } => "EFFECT_TYPE_POISON",
            Self::Immunity { .. } => "EFFECT_TYPE_IMMUNITY",
            Self::DamageResistance { .. } => "EFFECT_TYPE_DAMAGE_RESISTANCE",
            Self::DamageReduction { .. } => "EFFECT_TYPE_DAMAGE_REDUCTION",
            Self::DamageImmunityIncrease { .. } => "EFFECT_TYPE_DAMAGE_IMMUNITY_INCREASE",
            Self::DamageImmunityDecrease { .. } => "EFFECT_TYPE_DAMAGE_IMMUNITY_DECREASE",
            Self::Regenerate { .. } | Self::RegenerateForcePoints { .. } => {
                "EFFECT_TYPE_REGENERATE"
            }
            Self::Haste => "EFFECT_TYPE_HASTE",
            Self::Slow => "EFFECT_TYPE_SLOW",
            Self::Concealment { .. } => "EFFECT_TYPE_CONCEALMENT",
            Self::MissChance { .. } => "EFFECT_TYPE_MISS_CHANCE",
            Self::Disguise { .. } => "EFFECT_TYPE_DISGUISE",
            Self::AssuredHit => "EFFECT_TYPE_ASSUREDHIT",
            Self::AssuredDeflection { .. } => "EFFECT_TYPE_ASSUREDDEFLECTION",
            Self::Invisibility { .. } => "EFFECT_TYPE_INVISIBILITY",
            Self::TrueSeeing => "EFFECT_TYPE_TRUESEEING",
            Self::SeeInvisible => "EFFECT_TYPE_SEEINVISIBLE",
            Self::Entangle => "EFFECT_TYPE_ENTANGLE",
            Self::Frightened => "EFFECT_TYPE_FRIGHTENED",
            Self::ForceResistanceIncrease { .. } => "EFFECT_TYPE_FORCE_RESISTANCE_INCREASE",
            Self::ForceResistanceDecrease { .. } => "EFFECT_TYPE_FORCE_RESISTANCE_DECREASE",
            Self::SpellImmunity { .. } => "EFFECT_TYPE_SPELL_IMMUNITY",
            Self::ModifyAttacks { .. } => "EFFECT_TYPE_INVALIDEFFECT",
            Self::Heal { .. }
            | Self::Damage { .. }
            | Self::Death
            | Self::HealForcePoints { .. }
            | Self::DamageForcePoints { .. }
            | Self::TemporaryForcePoints { .. } => "EFFECT_TYPE_INVALIDEFFECT",
        }
    }

    /// The constructor routine that makes this kind.
    #[must_use]
    pub const fn constructor(&self) -> &'static str {
        match self {
            Self::Heal { .. } => "EffectHeal",
            Self::Resurrection => "EffectResurrection",
            Self::Damage { .. } => "EffectDamage",
            Self::Death => "EffectDeath",
            Self::HealForcePoints { .. } => "EffectHealForcePoints",
            Self::DamageForcePoints { .. } => "EffectDamageForcePoints",
            Self::AbilityIncrease { .. } => "EffectAbilityIncrease",
            Self::AbilityDecrease { .. } => "EffectAbilityDecrease",
            Self::DefenceIncrease { .. } => "EffectACIncrease",
            Self::DefenceDecrease { .. } => "EffectACDecrease",
            Self::AttackIncrease { .. } => "EffectAttackIncrease",
            Self::AttackDecrease { .. } => "EffectAttackDecrease",
            Self::DamageIncrease { .. } => "EffectDamageIncrease",
            Self::DamageDecrease { .. } => "EffectDamageDecrease",
            Self::SaveIncrease { .. } => "EffectSavingThrowIncrease",
            Self::SaveDecrease { .. } => "EffectSavingThrowDecrease",
            Self::SkillIncrease { .. } => "EffectSkillIncrease",
            Self::SkillDecrease { .. } => "EffectSkillDecrease",
            Self::SpeedIncrease { .. } => "EffectMovementSpeedIncrease",
            Self::SpeedDecrease { .. } => "EffectMovementSpeedDecrease",
            Self::TemporaryHitPoints { .. } => "EffectTemporaryHitpoints",
            Self::TemporaryForcePoints { .. } => "EffectTemporaryForcePoints",
            Self::State(StateKind::Paralyze) => "EffectParalyze",
            Self::State(StateKind::Stunned) => "EffectStunned",
            Self::State(StateKind::DroidStun) => "EffectDroidStun",
            Self::State(StateKind::Sleep) => "EffectSleep",
            Self::State(StateKind::Horrified) => "EffectHorrified",
            Self::State(StateKind::CutSceneParalyze) => "EffectCutSceneParalyze",
            Self::State(StateKind::CutSceneStunned) => "EffectCutSceneStunned",
            Self::State(StateKind::CutSceneHorrified) => "EffectCutSceneHorrified",
            Self::State(StateKind::Choked) => "EffectChoke",
            Self::State(StateKind::Pushed) => "EffectForcePushed",
            Self::State(StateKind::Whirlwind) => "EffectWhirlWind",
            Self::ForcePushTargeted { .. } => "EffectForcePushTargeted",
            Self::ForceFizzle => "EffectForceFizzle",
            Self::ForceResisted { .. } => "EffectForceResisted",
            Self::ForceShield { .. } => "EffectForceShield",
            Self::LightsaberThrow { .. } => "EffectLightsaberThrow",
            Self::BodyFuel => "EffectBodyFuel",
            Self::PsychicStatic => "EffectPsychicStatic",
            Self::BlasterDeflectionIncrease { .. } => "EffectBlasterDeflectionIncrease",
            Self::BlasterDeflectionDecrease { .. } => "EffectBlasterDeflectionDecrease",
            Self::Confused => "EffectConfused",
            Self::Visual { .. } => "EffectVisualEffect",
            Self::Beam { .. } => "EffectBeam",
            Self::ForceBody { .. } => "EffectForceBody",
            Self::Poison { .. } => "EffectPoison",
            Self::Immunity { .. } => "EffectImmunity",
            Self::DamageResistance { .. } => "EffectDamageResistance",
            Self::DamageReduction { .. } => "EffectDamageReduction",
            Self::DamageImmunityIncrease { .. } => "EffectDamageImmunityIncrease",
            Self::DamageImmunityDecrease { .. } => "EffectDamageImmunityDecrease",
            Self::Regenerate { .. } | Self::RegenerateForcePoints { .. } => "EffectRegenerate",
            Self::Haste => "EffectHaste",
            Self::Slow => "EffectSlow",
            Self::Concealment { .. } => "EffectConcealment",
            Self::MissChance { .. } => "EffectMissChance",
            Self::Disguise { .. } => "EffectDisguise",
            Self::AssuredHit => "EffectAssuredHit",
            Self::AssuredDeflection { .. } => "EffectAssuredDeflection",
            Self::Invisibility { .. } => "EffectInvisibility",
            Self::TrueSeeing => "EffectTrueSeeing",
            Self::SeeInvisible => "EffectSeeInvisible",
            Self::Entangle => "EffectEntangle",
            Self::Frightened => "EffectFrightened",
            Self::ForceResistanceIncrease { .. } => "EffectForceResistanceIncrease",
            Self::ForceResistanceDecrease { .. } => "EffectForceResistanceDecrease",
            Self::SpellImmunity { .. } => "EffectSpellImmunity",
            Self::ModifyAttacks { .. } => "EffectModifyAttacks",
        }
    }
}

/// `GetEffectType` of constructors that are not modelled, by name (the
/// interface's closest `EFFECT_TYPE_*`). A constructor not listed
/// here and not modelled gives `EFFECT_TYPE_INVALIDEFFECT`.
pub const UNMODELLED_TYPES: &[(&str, &str)] = &[
    // Presentation (the frontend draws it). `EffectVisualEffect` is modelled
    // (`EffectKind::Visual`).
    ("EffectBeam", "EFFECT_TYPE_BEAM"),
    // Not built: motion and visuals of powers, or an effect
    // another system owns. Counted and refused when applied.
    ("EffectTimeStop", "EFFECT_TYPE_TIMESTOP"),
    ("EffectAreaOfEffect", "EFFECT_TYPE_AREA_OF_EFFECT"),
    ("EffectForceJump", "EFFECT_TYPE_FORCEJUMP"),
    (
        "EffectSpellLevelAbsorption",
        "EFFECT_TYPE_SPELLLEVELABSORPTION",
    ),
    ("EffectDispelMagicAll", "EFFECT_TYPE_DISPELMAGICALL"),
    ("EffectDispelMagicBest", "EFFECT_TYPE_DISPELMAGICBEST"),
];

/// One effect a constructor record yields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leaf {
    /// What it does.
    pub kind: EffectKind,
    /// `SUBTYPE_*` from a wrapper, if any.
    pub sub_type: Option<i32>,
    /// The `effecticon.2da` row a `SetEffectIcon` wrapper gave it (C8), if any.
    pub icon: Option<i32>,
}

/// What a record yields when applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// The effects to apply, in order.
    pub leaves: Vec<Leaf>,
    /// Constructors that are not applied, with the reason
    /// (`constructor:reason`), in order.
    pub refused: Vec<String>,
    /// The record was (or held) a link.
    pub linked: bool,
}

/// The deepest nesting of links and wrappers [`parse`] follows.
pub const MAX_DEPTH: usize = 16;

fn int(args: &[HostValue], i: usize, default: i32) -> i32 {
    match args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => default,
    }
}

/// The entity an object argument names (the encoding is pure, so no world is
/// needed; a stale handle is checked when the effect is applied).
fn entity(args: &[HostValue], i: usize) -> Option<EntityId> {
    match args.get(i) {
        Some(HostValue::Object(o)) => match crate::script::decode_object(*o) {
            Some(ScriptObject::Entity(e)) => Some(e),
            _ => None,
        },
        _ => None,
    }
}

/// An entity as a number of an event's `values`: its slot index, -1 for none.
fn entity_value(e: Option<EntityId>) -> i32 {
    e.map_or(-1, |e| i32::try_from(e.index).unwrap_or(-1))
}

fn to_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

fn handle(args: &[HostValue], i: usize) -> Option<EngineHandle> {
    match args.get(i) {
        Some(HostValue::Engine(EngineType::Effect, h)) => Some(*h),
        _ => None,
    }
}

/// The speed bonus of `EffectMovementSpeedIncrease(n)`: the declaration's
/// rule (below 100, 100 is added; 100 and above is the resulting speed).
#[must_use]
pub const fn speed_increase_percent(n: i32) -> i32 {
    if n < 100 { n } else { n.saturating_sub(100) }
}

/// The share of a Force power's evaluated cost that
/// hit points pay under `EffectForceBody` of `level`, in per cent: 50 for
/// level 0 (Force Body), 40 for 1 (Improved), 30 for 2 (Master); `None` for
/// any other level (the constructor is refused, counted).
#[must_use]
pub const fn force_body_percent(level: i32) -> Option<i32> {
    match level {
        0 => Some(50),
        1 => Some(40),
        2 => Some(30),
        _ => None,
    }
}

/// The kind a modelled constructor makes from its arguments, `None` when the
/// constructor is not modelled.
#[must_use]
pub fn kind_of(constructor: &str, args: &[HostValue], universal_damage: i32) -> Option<EffectKind> {
    let a = |i| int(args, i, 0);
    Some(match constructor {
        "EffectHeal" => EffectKind::Heal { amount: a(0) },
        "EffectResurrection" => EffectKind::Resurrection,
        "EffectDamage" => EffectKind::Damage {
            amount: a(0),
            damage_type: int(args, 1, universal_damage),
            power: a(2),
        },
        "EffectDeath" => EffectKind::Death,
        "EffectHealForcePoints" => EffectKind::HealForcePoints { amount: a(0) },
        "EffectDamageForcePoints" => EffectKind::DamageForcePoints { amount: a(0) },
        "EffectAbilityIncrease" => EffectKind::AbilityIncrease {
            ability: a(0),
            amount: a(1),
        },
        "EffectAbilityDecrease" => EffectKind::AbilityDecrease {
            ability: a(0),
            amount: a(1),
        },
        "EffectACIncrease" => EffectKind::DefenceIncrease {
            amount: a(0),
            modify_type: a(1),
            damage_type: a(2),
        },
        "EffectACDecrease" => EffectKind::DefenceDecrease {
            amount: a(0),
            modify_type: a(1),
            damage_type: a(2),
        },
        "EffectAttackIncrease" => EffectKind::AttackIncrease {
            amount: a(0),
            modifier_type: a(1),
        },
        "EffectAttackDecrease" => EffectKind::AttackDecrease {
            amount: a(0),
            modifier_type: a(1),
        },
        "EffectDamageIncrease" => EffectKind::DamageIncrease {
            bonus: a(0),
            damage_type: int(args, 1, universal_damage),
        },
        "EffectDamageDecrease" => EffectKind::DamageDecrease {
            penalty: a(0),
            damage_type: int(args, 1, universal_damage),
        },
        "EffectSavingThrowIncrease" => EffectKind::SaveIncrease {
            save: a(0),
            amount: a(1),
            save_type: a(2),
        },
        "EffectSavingThrowDecrease" => EffectKind::SaveDecrease {
            save: a(0),
            amount: a(1),
            save_type: a(2),
        },
        "EffectSkillIncrease" => EffectKind::SkillIncrease {
            skill: a(0),
            amount: a(1),
        },
        "EffectSkillDecrease" => EffectKind::SkillDecrease {
            skill: a(0),
            amount: a(1),
        },
        "EffectMovementSpeedIncrease" => EffectKind::SpeedIncrease {
            percent: speed_increase_percent(a(0)),
        },
        "EffectMovementSpeedDecrease" => EffectKind::SpeedDecrease { percent: a(0) },
        "EffectTemporaryHitpoints" => EffectKind::TemporaryHitPoints {
            amount: a(0),
            remaining: a(0),
        },
        "EffectTemporaryForcePoints" => EffectKind::TemporaryForcePoints {
            amount: a(0),
            remaining: a(0),
        },
        "EffectParalyze" => EffectKind::State(StateKind::Paralyze),
        "EffectStunned" => EffectKind::State(StateKind::Stunned),
        "EffectDroidStun" => EffectKind::State(StateKind::DroidStun),
        "EffectSleep" => EffectKind::State(StateKind::Sleep),
        "EffectHorrified" => EffectKind::State(StateKind::Horrified),
        "EffectCutSceneParalyze" => EffectKind::State(StateKind::CutSceneParalyze),
        "EffectCutSceneStunned" => EffectKind::State(StateKind::CutSceneStunned),
        "EffectCutSceneHorrified" => EffectKind::State(StateKind::CutSceneHorrified),
        "EffectChoke" => EffectKind::State(StateKind::Choked),
        "EffectPoison" => EffectKind::Poison { poison_type: a(0) },
        "EffectImmunity" => EffectKind::Immunity { immunity: a(0) },
        "EffectDamageResistance" => EffectKind::DamageResistance {
            damage_type: a(0),
            amount: a(1),
            limit: a(2),
            absorbed: 0,
        },
        "EffectDamageReduction" => EffectKind::DamageReduction {
            amount: a(0),
            power: a(1),
            limit: a(2),
            absorbed: 0,
        },
        "EffectDamageImmunityIncrease" => EffectKind::DamageImmunityIncrease {
            damage_type: a(0),
            percent: a(1),
        },
        "EffectDamageImmunityDecrease" => EffectKind::DamageImmunityDecrease {
            damage_type: a(0),
            percent: a(1),
        },
        "EffectRegenerate" => EffectKind::Regenerate {
            amount: a(0),
            interval_ticks: match args.get(1) {
                Some(HostValue::Float(f)) => {
                    i32::try_from(crate::script::delay_ticks_of(*f).max(1)).unwrap_or(i32::MAX)
                }
                Some(HostValue::Int(v)) => (*v).max(1),
                _ => 1,
            },
        },
        "EffectHaste" => EffectKind::Haste,
        "EffectSlow" => EffectKind::Slow,
        "EffectConcealment" => EffectKind::Concealment {
            percent: a(0).clamp(0, 100),
        },
        "EffectMissChance" => EffectKind::MissChance {
            percent: a(0).clamp(0, 100),
        },
        "EffectDisguise" => EffectKind::Disguise { appearance: a(0) },
        "EffectAssuredHit" => EffectKind::AssuredHit,
        "EffectAssuredDeflection" => EffectKind::AssuredDeflection { returns: a(0) },
        "EffectInvisibility" => EffectKind::Invisibility { invisibility: a(0) },
        "EffectTrueSeeing" => EffectKind::TrueSeeing,
        "EffectSeeInvisible" => EffectKind::SeeInvisible,
        "EffectEntangle" => EffectKind::Entangle,
        "EffectFrightened" => EffectKind::Frightened,
        "EffectForceResistanceIncrease" => EffectKind::ForceResistanceIncrease { value: a(0) },
        "EffectForceResistanceDecrease" => EffectKind::ForceResistanceDecrease { value: a(0) },
        "EffectSpellImmunity" => EffectKind::SpellImmunity {
            power: int(args, 0, -1),
        },
        "EffectModifyAttacks" => EffectKind::ModifyAttacks { attacks: a(0) },
        "EffectForcePushed" => EffectKind::State(StateKind::Pushed),
        "EffectWhirlWind" => EffectKind::State(StateKind::Whirlwind),
        "EffectForcePushTargeted" => EffectKind::ForcePushTargeted {
            centre: None,
            ignore_line: a(1) != 0,
        },
        "EffectForceFizzle" => EffectKind::ForceFizzle,
        "EffectForceResisted" => EffectKind::ForceResisted {
            source: entity(args, 0),
        },
        "EffectForceShield" => EffectKind::ForceShield {
            shield: a(0),
            mask: 0,
            remaining: 0,
            permanent: false,
        },
        "EffectLightsaberThrow" => EffectKind::LightsaberThrow {
            targets: [entity(args, 0), entity(args, 1), entity(args, 2)],
            advanced: a(3),
        },
        "EffectBodyFuel" => EffectKind::BodyFuel,
        "EffectPsychicStatic" => EffectKind::PsychicStatic,
        "EffectBlasterDeflectionIncrease" => EffectKind::BlasterDeflectionIncrease {
            percent: a(0).clamp(0, 100),
        },
        "EffectBlasterDeflectionDecrease" => EffectKind::BlasterDeflectionDecrease {
            percent: a(0).clamp(0, 100),
        },
        "EffectConfused" => EffectKind::Confused,
        "EffectVisualEffect" => EffectKind::Visual { vfx: a(0) },
        "EffectForceBody" => EffectKind::ForceBody { level: a(0) },
        "EffectBeam" => EffectKind::Beam {
            vfx: a(0),
            effector: entity(args, 1)?,
            body_part: a(2),
            miss: a(3) != 0,
        },
        _ => return None,
    })
}

/// The sub type a wrapper gives, by its constant's name.
const fn wrapper_sub_type(constructor: &str) -> Option<&'static str> {
    match constructor.as_bytes() {
        b"MagicalEffect" => Some("SUBTYPE_MAGICAL"),
        b"SupernaturalEffect" => Some("SUBTYPE_SUPERNATURAL"),
        b"ExtraordinaryEffect" => Some("SUBTYPE_EXTRAORDINARY"),
        _ => None,
    }
}

/// Reads the effect record behind `h` (see the module docs). An empty,
/// unknown or too deeply nested handle yields a refusal, never a panic.
#[must_use]
pub fn parse(world: &World, h: EngineHandle) -> Parsed {
    let mut out = Parsed::default();
    let universal = world.script_constant("DAMAGE_TYPE_UNIVERSAL", 8);
    walk(world, h, None, None, 0, universal, &mut out);
    out
}

fn walk(
    world: &World,
    h: EngineHandle,
    sub_type: Option<i32>,
    icon: Option<i32>,
    depth: usize,
    universal: i32,
    out: &mut Parsed,
) {
    if depth > MAX_DEPTH {
        out.refused.push("link:too_deep".into());
        return;
    }
    let Some(record) = world.env.structs.get(EngineType::Effect, h) else {
        out.refused.push("invalid:no_record".into());
        return;
    };
    let name = record.constructor.as_str();
    if name == "EffectLinkEffects" {
        out.linked = true;
        for i in [0, 1] {
            match handle(&record.args, i) {
                Some(inner) => walk(world, inner, sub_type, icon, depth + 1, universal, out),
                None => out.refused.push("EffectLinkEffects:no_effect".into()),
            }
        }
        return;
    }
    if let Some(constant) = wrapper_sub_type(name) {
        let value = world.script_constant(constant, 0);
        match handle(&record.args, 0) {
            Some(inner) => walk(world, inner, Some(value), icon, depth + 1, universal, out),
            None => out.refused.push(format!("{name}:no_effect")),
        }
        return;
    }
    if name == "SetEffectIcon" {
        // The icon is the row of `effecticon.2da` (its label column); the wrapper nearest the
        // effect wins over one around it.
        let given = match record.args.get(1) {
            Some(HostValue::Int(v)) => Some(*v),
            _ => None,
        };
        match handle(&record.args, 0) {
            Some(inner) => walk(
                world,
                inner,
                sub_type,
                given.or(icon),
                depth + 1,
                universal,
                out,
            ),
            None => out.refused.push(format!("{name}:no_effect")),
        }
        return;
    }
    if name.starts_with("Versus") {
        out.refused.push(format!("{name}:condition_not_modelled"));
        return;
    }
    match kind_of(name, &record.args, universal) {
        Some(EffectKind::ForcePushTargeted { ignore_line, .. }) => {
            // The centre is a location structure: world state.
            let centre = match record.args.first() {
                Some(HostValue::Engine(EngineType::Location, h)) => world
                    .script
                    .as_ref()
                    .and_then(|s| s.locations.get(h.0))
                    .map(|l| [to_i32(l.x_mm), to_i32(l.y_mm)]),
                _ => None,
            };
            match centre {
                Some(centre) => out.leaves.push(Leaf {
                    kind: EffectKind::ForcePushTargeted {
                        centre: Some(centre),
                        ignore_line,
                    },
                    sub_type,
                    icon,
                }),
                None => out.refused.push(format!("{name}:no_location")),
            }
        }
        Some(kind) => out.leaves.push(Leaf {
            kind,
            sub_type,
            icon,
        }),
        None => {
            let reason = if name == "EffectBeam" {
                "presentation"
            } else {
                "not_modelled"
            };
            out.refused.push(format!("{name}:{reason}"));
        }
    }
}

/// `GetEffectType` of a record that is not an applied effect: its kind's
/// type, the listed type of an unmodelled constructor, the inner effect's
/// type through a wrapper, else `EFFECT_TYPE_INVALIDEFFECT`.
#[must_use]
pub fn record_type_constant(world: &World, h: EngineHandle) -> &'static str {
    let mut current = h;
    for _ in 0..=MAX_DEPTH {
        let Some(record) = world.env.structs.get(EngineType::Effect, current) else {
            return "EFFECT_TYPE_INVALIDEFFECT";
        };
        let name = record.constructor.as_str();
        if wrapper_sub_type(name).is_some() || name == "SetEffectIcon" {
            match handle(&record.args, 0) {
                Some(inner) => {
                    current = inner;
                    continue;
                }
                None => return "EFFECT_TYPE_INVALIDEFFECT",
            }
        }
        if let Some(kind) = kind_of(name, &record.args, 8) {
            return kind.type_constant();
        }
        return UNMODELLED_TYPES
            .iter()
            .find(|(c, _)| *c == name)
            .map_or("EFFECT_TYPE_INVALIDEFFECT", |(_, t)| *t);
    }
    "EFFECT_TYPE_INVALIDEFFECT"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_modelled_constructor_round_trips_its_name_and_tag() {
        let args = vec![HostValue::Int(1), HostValue::Int(2), HostValue::Int(3)];
        for name in [
            "EffectHeal",
            "EffectResurrection",
            "EffectDamage",
            "EffectDeath",
            "EffectHealForcePoints",
            "EffectDamageForcePoints",
            "EffectAbilityIncrease",
            "EffectAbilityDecrease",
            "EffectACIncrease",
            "EffectACDecrease",
            "EffectAttackIncrease",
            "EffectAttackDecrease",
            "EffectDamageIncrease",
            "EffectDamageDecrease",
            "EffectSavingThrowIncrease",
            "EffectSavingThrowDecrease",
            "EffectSkillIncrease",
            "EffectSkillDecrease",
            "EffectMovementSpeedIncrease",
            "EffectMovementSpeedDecrease",
            "EffectTemporaryHitpoints",
            "EffectTemporaryForcePoints",
            "EffectParalyze",
            "EffectStunned",
            "EffectDroidStun",
            "EffectSleep",
            "EffectHorrified",
            "EffectCutSceneParalyze",
            "EffectCutSceneStunned",
            "EffectCutSceneHorrified",
            "EffectChoke",
            "EffectPoison",
            "EffectImmunity",
            "EffectDamageResistance",
            "EffectDamageReduction",
            "EffectDamageImmunityIncrease",
            "EffectDamageImmunityDecrease",
            "EffectRegenerate",
            "EffectHaste",
            "EffectSlow",
            "EffectConcealment",
            "EffectMissChance",
            "EffectDisguise",
            "EffectAssuredHit",
            "EffectAssuredDeflection",
            "EffectInvisibility",
            "EffectTrueSeeing",
            "EffectSeeInvisible",
            "EffectEntangle",
            "EffectFrightened",
            "EffectForceResistanceIncrease",
            "EffectForceResistanceDecrease",
            "EffectSpellImmunity",
            "EffectModifyAttacks",
            "EffectForcePushed",
            "EffectForcePushTargeted",
            "EffectForceFizzle",
            "EffectForceResisted",
            "EffectForceShield",
            "EffectLightsaberThrow",
            "EffectWhirlWind",
            "EffectBodyFuel",
            "EffectPsychicStatic",
            "EffectBlasterDeflectionIncrease",
            "EffectBlasterDeflectionDecrease",
            "EffectConfused",
            "EffectForceBody",
            "EffectVisualEffect",
        ] {
            let kind = kind_of(name, &args, 8).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(kind.constructor(), name);
            assert!(kind.type_constant().starts_with("EFFECT_TYPE_"));
            let _ = kind.tag();
            assert!(kind.values().len() <= 4);
        }
        assert_eq!(
            kind_of("EffectVisualEffect", &args, 8),
            Some(EffectKind::Visual { vfx: 1 })
        );
        assert!(kind_of("EffectForceJump", &[], 8).is_none());
    }

    #[test]
    fn force_body_names_its_level_and_a_share_only_for_levels_0_to_2() {
        let kind = kind_of("EffectForceBody", &[HostValue::Int(2)], 8).expect("force body");
        assert_eq!(kind, EffectKind::ForceBody { level: 2 });
        assert_eq!(kind.constructor(), "EffectForceBody");
        assert_eq!(kind.tag(), Tag::ForceBody);
        assert_eq!(kind.values(), vec![2]);
        assert_eq!(kind.type_constant(), "EFFECT_TYPE_INVALIDEFFECT");
        assert!(!kind.is_instant());
        assert_eq!(
            [0, 1, 2].map(force_body_percent),
            [Some(50), Some(40), Some(30)]
        );
        for level in [-1, 3, i32::MAX, i32::MIN] {
            assert_eq!(force_body_percent(level), None, "{level}");
        }
        // A missing argument reads as level 0, as every integer argument does.
        assert_eq!(
            kind_of("EffectForceBody", &[], 8),
            Some(EffectKind::ForceBody { level: 0 })
        );
    }

    #[test]
    fn a_beam_needs_a_named_effector_and_keeps_its_arguments() {
        let effector = EntityId::new(7, 2);
        let args = [
            HostValue::Int(613),
            HostValue::Object(crate::script::encode_object(ScriptObject::Entity(effector))),
            HostValue::Int(2),
            HostValue::Int(1),
        ];
        let kind = kind_of("EffectBeam", &args, 8).expect("a beam");
        assert_eq!(
            kind,
            EffectKind::Beam {
                vfx: 613,
                effector,
                body_part: 2,
                miss: true
            }
        );
        assert_eq!(kind.constructor(), "EffectBeam");
        assert_eq!(kind.type_constant(), "EFFECT_TYPE_BEAM");
        assert_eq!(kind.tag(), Tag::Beam);
        assert_eq!(kind.values(), vec![613, 7, 2, 1]);
        // No effector (an invalid object) is not a beam: the caller counts it.
        let none = [
            HostValue::Int(613),
            HostValue::Object(cotoroid_ncs::vm::ObjectId::INVALID),
            HostValue::Int(2),
        ];
        assert!(kind_of("EffectBeam", &none, 8).is_none());
        assert!(kind_of("EffectBeam", &[], 8).is_none());
    }

    #[test]
    fn the_speed_increase_follows_the_declaration_rule() {
        assert_eq!(speed_increase_percent(50), 50);
        assert_eq!(speed_increase_percent(99), 99);
        assert_eq!(speed_increase_percent(100), 0);
        assert_eq!(speed_increase_percent(200), 100);
        assert_eq!(speed_increase_percent(i32::MIN), i32::MIN);
    }

    #[test]
    fn missing_arguments_take_defaults() {
        assert_eq!(
            kind_of("EffectDamage", &[HostValue::Int(4)], 8),
            Some(EffectKind::Damage {
                amount: 4,
                damage_type: 8,
                power: 0
            })
        );
        assert_eq!(
            kind_of("EffectHeal", &[], 8),
            Some(EffectKind::Heal { amount: 0 })
        );
    }
}
