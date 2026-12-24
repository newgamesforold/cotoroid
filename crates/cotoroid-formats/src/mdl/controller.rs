// SPDX-License-Identifier: GPL-3.0-or-later

//! Node controllers: keyed or single-value tracks of a node property.
//!
//! The layout (a 16-byte key record per controller that indexes into one float
//! array per node) is the one all reference engines agree on; the reader keeps
//! every controller as raw rows so unknown types lose nothing. This file adds
//! typed views over those rows.
//!
//! [`decode_compressed_quaternion`] follows the arithmetic of xoreos
//! (`src/graphics/aurora/model_kotor.cpp`, `readOrientationController`,
//! commit 6774724d5c05e09ce0d01e00b8b62f956ddcb74b) and reone
//! (`src/libs/graphics/format/mdlmdxreader.cpp`, `readQuaternionController`,
//! commit 9417f636f2d13c7b2f359308525009f286d765c0), which are identical. The
//! original notices:
//!
//! * xoreos: "xoreos is the legal property of its developers, whose names can
//!   be found in the AUTHORS file distributed with this source distribution.
//!   xoreos is free software; you can redistribute it and/or modify it under
//!   the terms of the GNU General Public License as published by the Free
//!   Software Foundation; either version 3 of the License, or (at your option)
//!   any later version."
//! * reone: "Copyright (c) 2020-2023 The reone project contributors", GNU
//!   General Public License, version 3 or (at your option) any later version.
//!
//! See `docs/THIRD_PARTY.md`.

/// The controller type id of a node's position.
pub const CONTROLLER_POSITION: u32 = 8;
/// The controller type id of a node's orientation.
pub const CONTROLLER_ORIENTATION: u32 = 20;
/// The controller type id of a node's scale.
pub const CONTROLLER_SCALE: u32 = 36;
/// Bit of the column count that marks Bezier keys (three values per column).
pub const BEZIER_FLAG: u8 = 0x10;

/// Which family of node a controller id is interpreted against. The same id
/// means different things for different nodes (100 is the self-illumination
/// colour of a mesh, the vertical displacement of a light and the drag of an
/// emitter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ControllerClass {
    /// Dummy and reference nodes: position, orientation and scale only.
    Base,
    /// Light nodes.
    Light,
    /// Emitter nodes.
    Emitter,
    /// Any mesh node.
    Mesh,
}

/// A recognised controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ControllerKind {
    /// Node position.
    Position,
    /// Node orientation.
    Orientation,
    /// Node scale.
    Scale,
    /// Colour (light colour).
    Color,
    /// Alpha (mesh opacity).
    Alpha,
    /// Self-illumination colour (mesh).
    SelfIllumColor,
    /// Any other id, named by [`controller_name`] when known.
    Other(u32),
}

/// The name of a controller id for a node class, when one is known.
#[must_use]
pub fn controller_name(class: ControllerClass, type_id: u32) -> Option<&'static str> {
    let common = match type_id {
        CONTROLLER_POSITION => Some("position"),
        CONTROLLER_ORIENTATION => Some("orientation"),
        CONTROLLER_SCALE => Some("scale"),
        _ => None,
    };
    if common.is_some() {
        return common;
    }
    match (class, type_id) {
        (ControllerClass::Mesh, 100) => Some("selfillumcolor"),
        (ControllerClass::Mesh, 132) => Some("alpha"),
        (ControllerClass::Light, 76) => Some("color"),
        (ControllerClass::Light, 88) => Some("radius"),
        (ControllerClass::Light, 96) => Some("shadowradius"),
        (ControllerClass::Light, 100) => Some("verticaldisplacement"),
        (ControllerClass::Light, 140) => Some("multiplier"),
        (ControllerClass::Emitter, id) => emitter_controller_name(id),
        _ => None,
    }
}

fn emitter_controller_name(type_id: u32) -> Option<&'static str> {
    Some(match type_id {
        80 => "alphaend",
        84 => "alphastart",
        88 => "birthrate",
        92 => "bounce_co",
        96 => "combinetime",
        100 => "drag",
        104 => "fps",
        108 => "frameend",
        112 => "framestart",
        116 => "grav",
        120 => "lifeexp",
        124 => "mass",
        128 => "p2p_bezier2",
        132 => "p2p_bezier3",
        136 => "particlerot",
        140 => "randvel",
        144 => "sizestart",
        148 => "sizeend",
        152 => "sizestart_y",
        156 => "sizeend_y",
        160 => "spread",
        164 => "threshold",
        168 => "velocity",
        172 => "xsize",
        176 => "ysize",
        180 => "blurlength",
        184 => "lightningdelay",
        188 => "lightningradius",
        192 => "lightningscale",
        196 => "lightningsubdiv",
        200 => "lightningzigzag",
        216 => "alphamid",
        220 => "percentstart",
        224 => "percentmid",
        228 => "percentend",
        232 => "sizemid",
        236 => "sizemid_y",
        240 => "randombirthrate",
        252 => "targetsize",
        256 => "numcontrolpts",
        260 => "controlptradius",
        264 => "controlptdelay",
        268 => "tangentspread",
        272 => "tangentlength",
        284 => "colormid",
        380 => "colorend",
        392 => "colorstart",
        502 => "detonate",
        _ => return None,
    })
}

/// One orientation key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientationKey {
    /// Time in seconds.
    pub time: f32,
    /// Quaternion as (w, x, y, z).
    pub quaternion: [f32; 4],
}

/// A controller track, kept as the raw rows of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Controller {
    /// The controller type id.
    pub type_id: u32,
    /// The 16-bit word after the type (a supermodel link in some tools).
    pub link: u16,
    /// Number of keyframe rows.
    pub row_count: u16,
    /// Index of the first time key in the node's controller data.
    pub time_index: u16,
    /// Index of the first value in the node's controller data.
    pub data_index: u16,
    /// Columns per row as stored, including [`BEZIER_FLAG`].
    pub column_count: u8,
    /// The time keys, one per row.
    pub times: Vec<f32>,
    /// The values, row by row ([`Controller::values_per_row`] each).
    pub values: Vec<f32>,
}

impl Controller {
    /// True when the keys are Bezier keys (three values per column).
    #[must_use]
    pub fn is_bezier(&self) -> bool {
        self.column_count & BEZIER_FLAG != 0
    }

    /// The column count without the Bezier flag.
    #[must_use]
    pub fn base_columns(&self) -> u8 {
        self.column_count & !BEZIER_FLAG
    }

    /// True for an orientation track stored as one packed word per row.
    #[must_use]
    pub fn is_compressed_orientation(&self) -> bool {
        self.type_id == CONTROLLER_ORIENTATION && self.column_count == 2
    }

    /// How many floats one row of [`Controller::values`] takes.
    #[must_use]
    pub fn values_per_row(&self) -> usize {
        values_per_row(self.type_id, self.column_count)
    }

    /// True when the track has a single key (a constant value).
    #[must_use]
    pub fn is_single_value(&self) -> bool {
        self.row_count == 1
    }

    /// The values of row `i`.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<&[f32]> {
        let n = self.values_per_row();
        let start = i.checked_mul(n)?;
        self.values.get(start..start.checked_add(n)?)
    }

    /// The orientation keys, for a 4-column or compressed orientation track.
    #[must_use]
    pub fn orientation_keys(&self) -> Option<Vec<OrientationKey>> {
        if self.type_id != CONTROLLER_ORIENTATION {
            return None;
        }
        let mut out = Vec::with_capacity(self.times.len());
        match self.column_count {
            2 => {
                for (i, time) in self.times.iter().enumerate() {
                    let packed = self.values.get(i)?.to_bits();
                    out.push(OrientationKey {
                        time: *time,
                        quaternion: decode_compressed_quaternion(packed),
                    });
                }
            }
            4 => {
                for (i, time) in self.times.iter().enumerate() {
                    let r = self.row(i)?;
                    out.push(OrientationKey {
                        time: *time,
                        // Rows are stored x, y, z, w.
                        quaternion: [*r.get(3)?, *r.first()?, *r.get(1)?, *r.get(2)?],
                    });
                }
            }
            _ => return None,
        }
        Some(out)
    }

    /// The (time, xyz) keys of a three-column track (position, scale-like
    /// colours); Bezier rows contribute their first three values.
    #[must_use]
    pub fn vector_keys(&self) -> Option<Vec<(f32, [f32; 3])>> {
        if self.base_columns() != 3 {
            return None;
        }
        let mut out = Vec::with_capacity(self.times.len());
        for (i, time) in self.times.iter().enumerate() {
            let r = self.row(i)?;
            out.push((*time, [*r.first()?, *r.get(1)?, *r.get(2)?]));
        }
        Some(out)
    }

    /// The (time, value) keys of a one-column track; Bezier rows contribute
    /// their first value.
    #[must_use]
    pub fn scalar_keys(&self) -> Option<Vec<(f32, f32)>> {
        if self.base_columns() != 1 {
            return None;
        }
        let mut out = Vec::with_capacity(self.times.len());
        for (i, time) in self.times.iter().enumerate() {
            out.push((*time, *self.row(i)?.first()?));
        }
        Some(out)
    }
}

/// The number of floats per row for a controller type and stored column count.
#[must_use]
pub(super) fn values_per_row(type_id: u32, column_count: u8) -> usize {
    let base = usize::from(column_count & !BEZIER_FLAG);
    if type_id == CONTROLLER_ORIENTATION && column_count == 2 {
        1
    } else if column_count & BEZIER_FLAG != 0 {
        base * 3
    } else {
        base
    }
}

/// Decodes the packed 32-bit orientation of a two-column orientation track to a
/// unit quaternion (w, x, y, z). Eleven bits for x, eleven for y and ten for z,
/// each mapped to `1 - v / max`; w is the negative root that makes the length 1,
/// or 0 when the xyz part is already at least unit length (then xyz is
/// normalised).
#[must_use]
pub fn decode_compressed_quaternion(packed: u32) -> [f32; 4] {
    // The masks keep every term below 2048, which converts to f32 exactly.
    let mut x = 1.0 - ((packed & 0x7ff) as f32) / 1023.0;
    let mut y = 1.0 - (((packed >> 11) & 0x7ff) as f32) / 1023.0;
    let mut z = 1.0 - ((packed >> 22) as f32) / 511.0;
    let dot = x * x + y * y + z * z;
    if dot < 1.0 {
        [-(1.0 - dot).sqrt(), x, y, z]
    } else {
        let len = dot.sqrt();
        x /= len;
        y /= len;
        z /= len;
        [0.0, x, y, z]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_quaternion_identity_like() {
        // x = y = 1023 and z = 511 map to 0 each: the identity rotation has
        // w = -1 in this encoding.
        let packed = 1023 | (1023 << 11) | (511 << 22);
        let q = decode_compressed_quaternion(packed);
        assert_eq!(q, [-1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn compressed_quaternion_zero_word_is_normalised_xyz() {
        // Every component is 1.0: dot = 3 >= 1, so xyz is normalised and w = 0.
        let q = decode_compressed_quaternion(0);
        let n = 1.0 / 3.0_f32.sqrt();
        assert_eq!(q[0], 0.0);
        for c in &q[1..] {
            assert!((c - n).abs() < 1e-6);
        }
    }

    #[test]
    fn row_layout_by_columns() {
        assert_eq!(values_per_row(CONTROLLER_POSITION, 3), 3);
        assert_eq!(values_per_row(CONTROLLER_POSITION, 3 | BEZIER_FLAG), 9);
        assert_eq!(values_per_row(CONTROLLER_ORIENTATION, 4), 4);
        assert_eq!(values_per_row(CONTROLLER_ORIENTATION, 2), 1);
        assert_eq!(values_per_row(132, 1), 1);
    }

    #[test]
    fn names_depend_on_class() {
        assert_eq!(
            controller_name(ControllerClass::Mesh, 100),
            Some("selfillumcolor")
        );
        assert_eq!(controller_name(ControllerClass::Emitter, 100), Some("drag"));
        assert_eq!(
            controller_name(ControllerClass::Light, 100),
            Some("verticaldisplacement")
        );
        assert_eq!(controller_name(ControllerClass::Base, 8), Some("position"));
        assert_eq!(controller_name(ControllerClass::Base, 9999), None);
    }

    #[test]
    fn orientation_keys_from_rows() {
        let c = Controller {
            type_id: CONTROLLER_ORIENTATION,
            link: 0,
            row_count: 2,
            time_index: 0,
            data_index: 2,
            column_count: 4,
            times: vec![0.0, 1.0],
            values: vec![0.0, 0.0, 0.0, 1.0, 0.1, 0.2, 0.3, 0.9],
        };
        let keys = c.orientation_keys().unwrap();
        assert_eq!(keys[0].quaternion, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(keys[1].quaternion, [0.9, 0.1, 0.2, 0.3]);
        assert_eq!(keys[1].time, 1.0);
    }
}
