// SPDX-License-Identifier: GPL-3.0-or-later

//! The words that item cards and combat hints share.

/// What the wielder adds to a weapon's damage, as one line.
#[must_use]
pub fn wielder_text(t: &cotoroid_core::items::weapon_total::WeaponTotal) -> String {
    use cotoroid_protocol::ModifierSource;
    let mut parts: Vec<String> = t
        .wielder
        .iter()
        .map(|m| {
            let name = match m.source {
                ModifierSource::Strength => "Strength",
                ModifierSource::Feat => "specialisation",
                ModifierSource::AttackMode => "form",
                _ => "effects",
            };
            format!("{name} {:+}", m.value)
        })
        .collect();
    parts.extend(
        t.wielder_dice
            .iter()
            .map(|(n, sides)| format!("mastery +{n}d{sides}")),
    );
    parts.join(", ")
}

/// The names of the `DAMAGE_TYPE_*` bits of a base item's `damageflags`, joined
/// with `/`; empty without flags.
#[must_use]
pub fn damage_type_text(flags: Option<i64>) -> &'static str {
    // The common single types and pairs; the mask is the engine's constants.
    match flags.unwrap_or(0) {
        0 => "",
        1 => "Bludgeoning",
        2 => "Piercing",
        3 => "Bludgeoning/Piercing",
        4 => "Slashing",
        5 => "Bludgeoning/Slashing",
        6 => "Piercing/Slashing",
        7 => "Physical",
        8 => "Universal",
        16 => "Acid",
        32 => "Cold",
        64 => "Light side",
        128 => "Electrical",
        256 => "Fire",
        512 => "Dark side",
        1024 => "Sonic",
        2048 => "Ion",
        4096 => "Blaster",
        _ => "Mixed",
    }
}
