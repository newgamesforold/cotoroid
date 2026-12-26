// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine's own names for a `VFX_*` number and for the `DAMAGE_TYPE_*`
//! bits of a hit (ADR-0026 amendment 30), from the profile's script constants
//! (`World::int_constant_name`, `World::int_constant`). The frontend keys the
//! looks of beams, grenades and typed hits on these API names, never on a
//! module, tag or row number. Read only; presentation only.

use super::Stepper;

/// The `DAMAGE_TYPE_*` names a hit can carry, as lowercase look keys.
const DAMAGE_TYPES: [&str; 13] = [
    "BLUDGEONING",
    "PIERCING",
    "SLASHING",
    "UNIVERSAL",
    "ACID",
    "COLD",
    "LIGHT_SIDE",
    "ELECTRICAL",
    "FIRE",
    "DARK_SIDE",
    "SONIC",
    "ION",
    "BLASTER",
];

impl Stepper {
    /// The `VFX_*` constant name of visual effect `effect` (e.g.
    /// `VFX_FNF_GRENADE_CRYOBAN`). When the profile's `nwscript.nss` declares
    /// none, the row's `visualeffects.2da` label if that is a `VFX_*` name
    /// (ADR-0062: many rows, such as `VFX_IMP_FEAR`, have no constant); ""
    /// for neither.
    #[must_use]
    pub fn visual_effect_name(&self, effect: i64) -> String {
        i32::try_from(effect)
            .ok()
            .and_then(|v| self.world.int_constant_name("VFX_", v))
            .map_or_else(|| self.combat_fx.visual_effect_label(effect), str::to_owned)
    }

    /// The visual effect numbers [`Self::visual_effect_name`] calls `name`,
    /// ascending: the constant's number and the rows labelled so.
    #[must_use]
    pub fn visual_effects_named(&self, name: &str) -> Vec<i64> {
        if !name.starts_with("VFX_") {
            return Vec::new();
        }
        let mut out: Vec<i64> = self
            .world
            .int_constant(name)
            .map(i64::from)
            .into_iter()
            .chain(self.combat_fx.visual_effects_labelled(name))
            .filter(|&effect| self.visual_effect_name(effect) == name)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The `FORCE_POWER_*` constant name of `spells.2da` row `spell` (e.g.
    /// `FORCE_POWER_FORCE_PUSH`), "" when the profile declares none. The
    /// frontend keys its designed power looks on it (fx-redesign 1.7).
    #[must_use]
    pub fn spell_constant_name(&self, spell: i64) -> String {
        i32::try_from(spell)
            .ok()
            .and_then(|v| self.world.int_constant_name("FORCE_POWER_", v))
            .unwrap_or_default()
            .to_owned()
    }

    /// (ADR-0062 V4) The `visualeffects.2da` label of visual effect
    /// `effect` when it is a `VFX_*` name, "" otherwise. The constant and the
    /// label can differ (K1CP's droid rows: `VFX_PRO_DROID_*` constants,
    /// `VFX_IMP_DROID_*` labels), so a family's rows are matched by both.
    #[must_use]
    pub fn visual_effect_label(&self, effect: i64) -> String {
        self.combat_fx.visual_effect_label(effect)
    }

    /// (ADR-0062 V4) The row of `FORCE_POWER_*` constant `name`, -1 when the
    /// profile declares no such constant (or it is not a power's).
    #[must_use]
    pub fn spell_of_constant(&self, name: &str) -> i64 {
        if !name.starts_with("FORCE_POWER_") {
            return -1;
        }
        self.world.int_constant(name).map_or(-1, i64::from)
    }

    /// The side `spells.2da` row `spell` is on (`goodevil`): "light", "dark",
    /// or "universal" (neutral, or no such row). The redesigned power looks
    /// take their accent from it (fx-redesign 1.2a): gold for light, ink and
    /// crimson for dark, Force blue alone for universal.
    #[must_use]
    pub fn spell_side(&self, spell: i64) -> &'static str {
        let side = i32::try_from(spell)
            .ok()
            .and_then(|v| self.world.power(v))
            .map(|row| row.side);
        match side {
            Some(cotoroid_core::alignment::PowerSide::Light) => "light",
            Some(cotoroid_core::alignment::PowerSide::Dark) => "dark",
            _ => "universal",
        }
    }

    /// (fx-redesign 11) The phase lengths of `spells.2da` row `spell` in
    /// ticks: `(conjure, cast, catch)`, from `conjtime`, `casttime` and
    /// `catchtime`. A Force power takes effect as conjuration completes and
    /// the caster's arm stays up until `conjure + cast` after the cast's start
    /// (`powers::sequence`), where a thrown saber is caught. `None` for no
    /// such row. A designed power look times its held beam and the saber's
    /// return by it.
    #[must_use]
    pub fn power_phase_ticks(&self, spell: i64) -> Option<(u64, u64, u64)> {
        let row = self.world.power(i32::try_from(spell).ok()?)?;
        Some((row.conjure_ticks, row.cast_ticks, row.catch_ticks))
    }

    /// The damage types whose `DAMAGE_TYPE_*` bit is set in `bits`, lowercase
    /// without the prefix (`fire`, `cold`, `ion`, ...), in declaration order.
    /// A type the profile does not declare is left out.
    #[must_use]
    pub fn damage_type_names(&self, bits: i64) -> Vec<String> {
        DAMAGE_TYPES
            .iter()
            .filter(|name| {
                self.world
                    .int_constant(&format!("DAMAGE_TYPE_{name}"))
                    .is_some_and(|v| v > 0 && bits & i64::from(v) != 0)
            })
            .map(|name| name.to_ascii_lowercase())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::StepperConfig;
    use super::*;

    fn stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let world =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap()
                .world;
        Stepper::with_world(world, StepperConfig::new(0))
    }

    #[test]
    fn damage_bits_are_named_by_the_profile_constants() {
        let s = stepper();
        let Some(fire) = s.world.int_constant("DAMAGE_TYPE_FIRE") else {
            assert!(s.damage_type_names(0xffff).is_empty());
            return;
        };
        let names = s.damage_type_names(i64::from(fire));
        assert_eq!(names, vec!["fire".to_owned()]);
        assert!(s.damage_type_names(0).is_empty());
    }

    #[test]
    fn an_unknown_visual_effect_has_no_name() {
        assert_eq!(stepper().visual_effect_name(-5), "");
        assert_eq!(stepper().visual_effect_name(i64::MAX), "");
    }

    #[test]
    fn a_visual_effect_is_found_by_the_name_it_is_given() {
        let s = stepper();
        assert!(s.visual_effects_named("").is_empty());
        assert!(
            s.visual_effects_named("VFX_NOT_AN_EFFECT_AT_ALL")
                .is_empty()
        );
        assert!(s.visual_effects_named("FORCE_POWER_FORCE_PUSH").is_empty());
        // Each named effect is among the ones its own name finds.
        for effect in 0..6000 {
            let name = s.visual_effect_name(effect);
            if !name.is_empty() {
                assert!(s.visual_effects_named(&name).contains(&effect), "{effect}");
            }
        }
    }

    #[test]
    fn an_unknown_spell_has_no_name() {
        assert_eq!(stepper().spell_constant_name(-5), "");
        assert_eq!(stepper().spell_constant_name(i64::MAX), "");
    }

    #[test]
    fn a_power_constant_names_its_row_and_nothing_else_does_adr0062() {
        let s = stepper();
        assert_eq!(s.spell_of_constant("FORCE_POWER_NOT_A_POWER_AT_ALL"), -1);
        assert_eq!(
            s.spell_of_constant("DAMAGE_TYPE_FIRE"),
            -1,
            "not a power's name"
        );
        assert_eq!(s.spell_of_constant(""), -1);
        // A name the profile declares answers its own row, both ways round.
        if let Some(row) = s.world.int_constant("FORCE_POWER_FORCE_PUSH") {
            assert_eq!(
                s.spell_of_constant("FORCE_POWER_FORCE_PUSH"),
                i64::from(row)
            );
            assert_eq!(
                s.spell_constant_name(i64::from(row)),
                "FORCE_POWER_FORCE_PUSH"
            );
        }
    }

    #[test]
    fn an_unknown_spell_is_universal() {
        assert_eq!(stepper().spell_side(-5), "universal");
        assert_eq!(stepper().spell_side(i64::MAX), "universal");
    }

    #[test]
    fn an_unknown_spell_has_no_phases() {
        assert_eq!(stepper().power_phase_ticks(-5), None);
        assert_eq!(stepper().power_phase_ticks(i64::MAX), None);
    }
}
