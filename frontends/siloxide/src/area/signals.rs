// SPDX-License-Identifier: GPL-3.0-or-later
//! The lamps that count down to a race. Their glow is nearly white in the files of both games. Here each shines in its own
//! colour, as traffic lights do. `mesh_fx.gd` and `surface_materials.gd` have the same colours.

use siloxide::prelude::*;

/// The mesh of each lamp, the picture of the glow around it, and its colour, linear. What is below nothing takes daylight
/// of the other colours away, which would make the lamp pale.
const LAMPS: [(&str, &str, Vec3); 3] = [
    ("slightred", "lmg_lightredf", Vec3::new(0.5, -1.0, -1.0)),
    (
        "slightyellow",
        "lmg_lightyellowf",
        Vec3::new(0.5, 0.05, -1.0),
    ),
    (
        "slightgreen",
        "lmg_lightgreenf",
        Vec3::new(-1.0, 0.45, -0.3),
    ),
];

/// How much brighter the glow is than the lamp itself. The picture on the screen turns the brightest light pale, so the
/// strength is in what shines around the lamp.
const GLOW: f32 = 2.4;

/// The colour of a lamp's own light, by the name of its mesh. White for everything else.
#[must_use]
pub fn of_mesh(mesh: &str) -> Vec3 {
    let found = LAMPS.iter().find(|lamp| lamp.0.eq_ignore_ascii_case(mesh));
    found.map_or(Vec3::ONE, |lamp| lamp.2)
}

/// The colour of the glow around a lamp, by the name of its picture. White for everything else.
#[must_use]
pub fn of_glow(picture: &str) -> Vec3 {
    let found = LAMPS
        .iter()
        .find(|lamp| lamp.1.eq_ignore_ascii_case(picture));
    found.map_or(Vec3::ONE, |lamp| (lamp.2 * GLOW).max(Vec3::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lamp_has_one_colour_and_nothing_else_has_any() {
        for (mesh, picture, color) in LAMPS {
            assert_eq!(of_mesh(&mesh.to_uppercase()), color);
            assert_eq!(of_glow(picture), (color * GLOW).max(Vec3::ZERO));
        }
        assert_eq!(of_mesh("fuellight"), Vec3::ONE);
        assert_eq!(of_glow("lmg_lightyellow"), Vec3::ONE);
    }
}
