// SPDX-License-Identifier: GPL-3.0-or-later
//! Which look a power or a visual effect of the tables has. Both are known by the names that the scripts give them.

use cotoroid_frontend::stepper::status_looks::StatusLook;

/// How a power looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Look {
    Push,
    Wave,
    Whirlwind,
    Wound,
    Choke,
    Kill,
    Slow,
    Affliction,
    Plague,
    DrainLife,
    DeathField,
    Fear,
    Horror,
    Insanity,
    DroidStun,
    DroidDisable,
    DroidDestroy,
    Stun,
    Stasis,
    StasisField,
    Heal,
    Cure,
    AffectMind,
    Dominate,
    /// Against heat and cold.
    Resist,
    ResistMore,
    /// Against the Force.
    ResistForce,
    Immunity,
    Speed,
    KnightSpeed,
    SpeedMastery,
    Valor,
    KnightMind,
    MindMastery,
    Suppress,
    Breach,
    Shock,
    Lightning,
    Storm,
    Throw,
    Aura,
    Shield,
    Armour,
}

/// Which part of the code draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Push,
    Hold,
    Choke,
    Sickness,
    Drain,
    Mind,
    Droid,
    Heal,
    Blessing,
    Strip,
    Lightning,
    Throw,
}

/// Where power gathers before it is let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hands {
    Left,
    Both,
    Chest,
    /// Nothing gathers.
    None,
}

const POWERS: [(&str, Look); 44] = [
    ("FORCE_PUSH", Look::Push),
    ("FORCE_WAVE", Look::Wave),
    ("FORCE_WHIRLWIND", Look::Whirlwind),
    ("WOUND", Look::Wound),
    ("CHOKE", Look::Choke),
    ("KILL", Look::Kill),
    ("SLOW", Look::Slow),
    ("AFFLICTION", Look::Affliction),
    ("PLAGUE", Look::Plague),
    ("DRAIN_LIFE", Look::DrainLife),
    ("DEATH_FIELD", Look::DeathField),
    ("FEAR", Look::Fear),
    ("HORROR", Look::Horror),
    ("INSANITY", Look::Insanity),
    ("DROID_STUN", Look::DroidStun),
    ("DROID_DISABLE", Look::DroidDisable),
    ("DROID_DESTROY", Look::DroidDestroy),
    ("STUN", Look::Stun),
    ("STASIS", Look::Stasis),
    ("HOLD", Look::Stasis),
    ("MASS_STASIS", Look::StasisField),
    ("SLEEP", Look::StasisField),
    ("HEAL", Look::Heal),
    ("CURE", Look::Cure),
    ("AFFECT_MIND", Look::AffectMind),
    ("DOMINATE", Look::Dominate),
    ("RESIST_COLD_HEAT_ENERGY", Look::Resist),
    ("RESIST_POISON_DISEASE_SONIC", Look::ResistMore),
    ("RESIST_FORCE", Look::ResistForce),
    ("FORCE_IMMUNITY", Look::Immunity),
    ("SPEED_BURST", Look::Speed),
    ("KNIGHT_SPEED", Look::KnightSpeed),
    ("SPEED_MASTERY", Look::SpeedMastery),
    ("FORCE_MIND", Look::Valor),
    ("KNIGHT_MIND", Look::KnightMind),
    ("MIND_MASTERY", Look::MindMastery),
    ("SUPRESS_FORCE", Look::Suppress),
    ("FORCE_BREACH", Look::Breach),
    ("SHOCK", Look::Shock),
    ("LIGHTNING", Look::Lightning),
    ("FORCE_STORM", Look::Storm),
    ("LIGHT_SABER_THROW", Look::Throw),
    ("LIGHT_SABER_THROW_ADVANCED", Look::Throw),
    ("FORCE_AURA", Look::Aura),
];

const MORE_POWERS: [(&str, Look); 2] = [
    ("FORCE_SHIELD", Look::Shield),
    ("FORCE_ARMOR", Look::Armour),
];

/// Visual effects that scripts show for these powers, also without anyone who casts one.
const EFFECTS: [(&str, Look); 39] = [
    ("IMP_FORCE_PUSH", Look::Push),
    ("IMP_FORCE_WAVE", Look::Wave),
    ("FNF_FORCE_WAVE", Look::Wave),
    ("IMP_FORCE_WHIRLWIND", Look::Whirlwind),
    ("DUR_FORCE_WHIRLWIND", Look::Whirlwind),
    ("IMP_CHOKE", Look::Choke),
    ("PRO_AFFLICT", Look::Affliction),
    ("PRO_DRAIN", Look::DrainLife),
    ("BEAM_DRAIN_LIFE", Look::DrainLife),
    ("PRO_DEATH_FIELD", Look::DeathField),
    ("BEAM_DEATH_FIELD_TENTACLE", Look::DeathField),
    ("IMP_FEAR", Look::Fear),
    ("IMP_HORROR", Look::Horror),
    ("IMP_INSANITY", Look::Insanity),
    ("IMP_DROID_DISABLE", Look::DroidDisable),
    ("IMP_DROID_KILL", Look::DroidDestroy),
    ("DUR_HOLD", Look::Stasis),
    ("IMP_HEAL", Look::Heal),
    ("IMP_CURE", Look::Cure),
    ("PRO_RESIST_ELEMENTS", Look::Resist),
    ("PRO_RESIST_FORCE", Look::ResistForce),
    ("PRO_RESIST_POISON", Look::ResistMore),
    ("DUR_SPEED", Look::Speed),
    ("DUR_KNIGHTS_SPEED", Look::KnightSpeed),
    ("IMP_MIND_FORCE", Look::Valor),
    // It is spelt like this.
    ("IMP_MIND_KINIGHT", Look::KnightMind),
    ("IMP_MIND_MASTERY", Look::MindMastery),
    ("IMP_FORCE_BREACH", Look::Breach),
    ("IMP_SUPPRESS_FORCE", Look::Suppress),
    ("PRO_LIGHTNING_L", Look::Lightning),
    ("PRO_LIGHTNING_S", Look::Shock),
    ("BEAM_LIGHTNING_DARK_L", Look::Lightning),
    ("BEAM_LIGHTNING_DARK_S", Look::Shock),
    ("BEAM_SHOCK", Look::Shock),
    ("BEAM_FORCE_STORM_ARC", Look::Storm),
    ("PRO_FORCE_AURA", Look::Aura),
    ("PRO_FORCE_SHIELD", Look::Shield),
    ("PRO_FORCE_ARMOR", Look::Armour),
    ("IMP_SPEED_MASTERY", Look::SpeedMastery),
];

impl Look {
    /// The look of a power, by the name of its constant.
    #[must_use]
    pub fn of_power(constant: &str) -> Option<Self> {
        let name = constant.strip_prefix("FORCE_POWER_")?;
        let mut all = POWERS.iter().chain(&MORE_POWERS);
        all.find(|own| own.0 == name).map(|own| own.1)
    }

    /// The look of a visual effect, by the name of its constant or its row.
    #[must_use]
    pub fn of_effect(name: &str) -> Option<Self> {
        let name = name.to_uppercase();
        let name = name.strip_prefix("VFX_")?;
        EFFECTS.iter().find(|own| own.0 == name).map(|own| own.1)
    }

    /// Whether something of it stays on someone for as long as an effect does.
    #[must_use]
    pub fn stays(self) -> bool {
        matches!(
            self.family(),
            Family::Push | Family::Choke | Family::Sickness | Family::Blessing | Family::Lightning
        )
    }

    /// Items and deaths play the visual effects of these too: they look so only where the power is the cause.
    #[must_use]
    pub fn needs_its_power(self) -> bool {
        matches!(self, Self::Cure | Self::DroidDestroy)
    }

    #[must_use]
    pub fn family(self) -> Family {
        match self {
            Self::Push | Self::Wave | Self::Whirlwind => Family::Push,
            Self::Stun | Self::Stasis | Self::StasisField => Family::Hold,
            Self::Wound | Self::Choke | Self::Kill => Family::Choke,
            Self::Slow | Self::Affliction | Self::Plague => Family::Sickness,
            Self::DrainLife | Self::DeathField => Family::Drain,
            Self::Fear | Self::Horror | Self::Insanity | Self::AffectMind | Self::Dominate => {
                Family::Mind
            }
            Self::DroidStun | Self::DroidDisable | Self::DroidDestroy => Family::Droid,
            Self::Heal | Self::Cure => Family::Heal,
            Self::Suppress | Self::Breach => Family::Strip,
            Self::Shock | Self::Lightning | Self::Storm => Family::Lightning,
            Self::Throw => Family::Throw,
            Self::Resist
            | Self::ResistMore
            | Self::ResistForce
            | Self::Immunity
            | Self::Speed
            | Self::KnightSpeed
            | Self::SpeedMastery
            | Self::Valor
            | Self::KnightMind
            | Self::MindMastery
            | Self::Aura
            | Self::Shield
            | Self::Armour => Family::Blessing,
        }
    }

    /// Where it gathers, how large the bent air becomes, and how many specks are drawn in.
    #[must_use]
    pub fn gathers(self) -> (Hands, f32, u32) {
        match self.family() {
            Family::Push if self == Self::Wave => (Hands::Chest, 0.4, 16),
            Family::Push => (Hands::Left, 0.25, 12),
            Family::Hold if self == Self::StasisField => (Hands::Both, 0.25, 10),
            Family::Hold | Family::Droid => (Hands::Left, 0.25, 10),
            Family::Drain => (Hands::Left, 0.2, 12),
            Family::Choke | Family::Sickness => (Hands::Left, 0.18, 8),
            Family::Mind if matches!(self, Self::AffectMind | Self::Dominate) => {
                (Hands::Left, 0.12, 6)
            }
            Family::Mind => (Hands::Left, 0.18, 8),
            Family::Heal => (Hands::Both, 0.25, 10),
            Family::Blessing if matches!(self, Self::Aura | Self::Shield | Self::Armour) => {
                (Hands::Chest, 0.25, 12)
            }
            Family::Blessing => (Hands::Both, 0.25, 8),
            Family::Strip => (Hands::Left, 0.25, 8),
            Family::Lightning | Family::Throw => (Hands::None, 0.0, 0),
        }
    }

    /// How far it reaches, for those that reach round a place.
    #[must_use]
    pub fn radius(self) -> Option<f32> {
        match self {
            Self::Wave
            | Self::DeathField
            | Self::Horror
            | Self::Insanity
            | Self::DroidDisable
            | Self::DroidDestroy => Some(8.0),
            Self::StasisField => Some(5.0),
            Self::Storm => Some(10.0),
            _ => None,
        }
    }

    /// Whether it takes the place of a condition that it causes.
    #[must_use]
    pub fn replaces(self, condition: StatusLook) -> bool {
        match self.family() {
            Family::Push | Family::Choke => condition == StatusLook::ForceHeld,
            Family::Sickness if self == Self::Slow => {
                matches!(condition, StatusLook::Slow | StatusLook::Weakened)
            }
            Family::Blessing => match self {
                Self::Speed | Self::KnightSpeed | Self::SpeedMastery => {
                    condition == StatusLook::Haste
                }
                Self::Valor | Self::KnightMind | Self::MindMastery => {
                    condition == StatusLook::Strengthened
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether it draws what runs between two people itself, so that the beam of the script is not shown.
    #[must_use]
    pub fn has_beams(self) -> bool {
        matches!(
            self.family(),
            Family::Lightning | Family::Drain | Family::Choke
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powers_and_effects_are_known_by_name() {
        assert_eq!(Look::of_power("FORCE_POWER_HOLD"), Some(Look::Stasis));
        assert_eq!(
            Look::of_power("FORCE_POWER_FORCE_ARMOR"),
            Some(Look::Armour)
        );
        assert_eq!(Look::of_power("FORCE_POWER_MASTER_ALTER"), None);
        assert_eq!(Look::of_effect("vfx_beam_shock"), Some(Look::Shock));
        assert_eq!(Look::of_effect("VFX_IMP_GRENADE"), None);
    }

    #[test]
    fn a_power_takes_the_place_of_what_it_causes() {
        assert!(Look::Choke.replaces(StatusLook::ForceHeld));
        assert!(Look::KnightSpeed.replaces(StatusLook::Haste));
        assert!(
            !Look::Aura.replaces(StatusLook::Haste) && !Look::Stasis.replaces(StatusLook::Stasis)
        );
    }
}
