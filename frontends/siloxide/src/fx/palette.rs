// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours of the designed effects, as the light they stand for.

use siloxide::prelude::*;

/// A colour as it is written on a screen, as light.
#[must_use]
pub const fn hex(code: u32) -> Vec3 {
    const fn light(byte: u32) -> f32 {
        // The usual curve of screens, by way of its square and cube, which are close to within half a step.
        let c = byte as f32 / 255.0;
        c * (c * (c * 0.305_306_01 + 0.682_171_1) + 0.012_522_878)
    }
    Vec3::new(
        light(code >> 16 & 255),
        light(code >> 8 & 255),
        light(code & 255),
    )
}

/// The same for shares from 0 to 1.
#[must_use]
pub fn shown(red: f32, green: f32, blue: f32) -> Vec3 {
    let light = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec3::new(light(red), light(green), light(blue))
}

pub const FORCE_CORE: Vec3 = hex(0x3A_6B_FF);
pub const FORCE_RIM: Vec3 = hex(0x7F_A6_FF);
pub const FORCE_DEEP: Vec3 = hex(0x14_29_7A);
pub const LIGHT_HEART: Vec3 = hex(0xFF_D9_8A);
pub const LIGHT_WHITE: Vec3 = hex(0xFF_F4_DC);
pub const DARK_INK: Vec3 = hex(0x0A_03_06);
pub const DARK_BLOOD: Vec3 = hex(0x5A_06_12);
pub const DARK_CRIMSON: Vec3 = hex(0xC0_18_2A);
pub const SITH_CORE: Vec3 = hex(0xEA_F0_FF);
pub const SITH_BLOOM: Vec3 = hex(0x5C_7D_FF);
pub const MIND_LIGHT: Vec3 = hex(0x9F_B8_FF);
pub const MIND_DARK: Vec3 = hex(0x5B_2A_8C);
pub const TECH_SHIELD: Vec3 = hex(0x47_E0_FF);
pub const ION: Vec3 = hex(0x4D_F2_E6);
pub const STUN_WHITE: Vec3 = hex(0xD8_F4_FF);
pub const STASIS_ICE: Vec3 = hex(0x9A_D8_FF);
pub const ELECTRIC: Vec3 = hex(0xCF_E0_FF);
pub const HASTE_AMBER: Vec3 = hex(0xFF_B3_47);
pub const VALOR_GOLD: Vec3 = hex(0xFF_C7_40);
pub const WEAK_RED: Vec3 = hex(0xFF_5A_4D);
pub const POISON_BILE: Vec3 = hex(0x5C_6B_1F);
pub const SLOW_SLATE: Vec3 = hex(0x7F_85_8F);
pub const SLOW_EDGE: Vec3 = hex(0x6B_47_99);
pub const FIRE: Vec3 = hex(0xFF_6A_1A);
pub const COLD: Vec3 = hex(0x8C_D1_FF);
pub const ACID: Vec3 = hex(0x9B_E8_36);
pub const SONIC: Vec3 = hex(0xC9_C2_E0);
pub const DUST: Vec3 = hex(0x8A_7F_70);

/// Which side of the Force a power is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Universal,
    Light,
    Dark,
}

impl Side {
    /// As the shared code names it.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match name {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Universal,
        }
    }

    /// What the side adds to the blue of the Force.
    #[must_use]
    pub fn accent(self) -> Vec3 {
        match self {
            Self::Universal => FORCE_RIM,
            Self::Light => LIGHT_HEART,
            Self::Dark => DARK_CRIMSON,
        }
    }

    /// Light rises and the dark sinks.
    #[must_use]
    pub fn drift(self) -> f32 {
        match self {
            Self::Universal => 0.0,
            Self::Light => 1.0,
            Self::Dark => -1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_colour_is_the_light_it_stands_for() {
        assert!(hex(0xFF_80_00).distance(shown(1.0, 128.0 / 255.0, 0.0)) < 0.004);
        let core = FORCE_CORE;
        assert!(core.z > 0.99 && core.x < 0.06);
    }
}
