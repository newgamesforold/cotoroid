// SPDX-License-Identifier: GPL-3.0-or-later
//! The outlines of the kinds of equipment, drawn where there is no picture (`draw_glyph` in `ui_kit.gd`).

use siloxide::prelude::*;

/// Lines through points of a square from (0, 0) to (1, 1), and whether the last goes back to the first.
type Lines = &'static [(&'static [[f32; 2]], bool)];

const HEAD: Lines = &[
    (
        &[
            [0.22, 0.56],
            [0.22, 0.36],
            [0.31, 0.19],
            [0.5, 0.11],
            [0.69, 0.19],
            [0.78, 0.36],
            [0.78, 0.56],
            [0.7, 0.63],
            [0.7, 0.85],
            [0.3, 0.85],
            [0.3, 0.63],
        ],
        true,
    ),
    (&[[0.3, 0.42], [0.7, 0.42]], false),
];
const IMPLANT: Lines = &[
    (&[[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]], true),
    (&[[0.4, 0.3], [0.4, 0.14]], false),
    (&[[0.4, 0.7], [0.4, 0.86]], false),
    (&[[0.3, 0.4], [0.14, 0.4]], false),
    (&[[0.7, 0.4], [0.86, 0.4]], false),
    (&[[0.6, 0.3], [0.6, 0.14]], false),
    (&[[0.6, 0.7], [0.6, 0.86]], false),
    (&[[0.3, 0.6], [0.14, 0.6]], false),
    (&[[0.7, 0.6], [0.86, 0.6]], false),
    (
        &[[0.43, 0.43], [0.57, 0.43], [0.57, 0.57], [0.43, 0.57]],
        true,
    ),
];
const BODY: Lines = &[
    (
        &[
            [0.3, 0.12],
            [0.7, 0.12],
            [0.9, 0.28],
            [0.8, 0.46],
            [0.74, 0.46],
            [0.74, 0.9],
            [0.26, 0.9],
            [0.26, 0.46],
            [0.2, 0.46],
            [0.1, 0.28],
        ],
        true,
    ),
    (&[[0.4, 0.12], [0.5, 0.26], [0.6, 0.12]], false),
];
const HANDS: Lines = &[
    (
        &[[0.27, 0.5], [0.73, 0.5], [0.73, 0.86], [0.27, 0.86]],
        true,
    ),
    (&[[0.3, 0.5], [0.3, 0.23]], false),
    (&[[0.43, 0.5], [0.43, 0.185]], false),
    (&[[0.57, 0.5], [0.57, 0.185]], false),
    (&[[0.7, 0.5], [0.7, 0.23]], false),
    (&[[0.27, 0.62], [0.12, 0.46]], false),
];
const LEFT_ARM: Lines = &[
    (
        &[[0.32, 0.12], [0.68, 0.12], [0.78, 0.88], [0.22, 0.88]],
        true,
    ),
    (&[[0.28, 0.4], [0.72, 0.4]], false),
    (&[[0.25, 0.64], [0.75, 0.64]], false),
    (&[[0.12, 0.3], [0.12, 0.7]], false),
];
const RIGHT_ARM: Lines = &[
    (
        &[[0.32, 0.12], [0.68, 0.12], [0.78, 0.88], [0.22, 0.88]],
        true,
    ),
    (&[[0.28, 0.4], [0.72, 0.4]], false),
    (&[[0.25, 0.64], [0.75, 0.64]], false),
    (&[[0.88, 0.3], [0.88, 0.7]], false),
];
const BELT: Lines = &[
    (
        &[[0.08, 0.42], [0.92, 0.42], [0.92, 0.62], [0.08, 0.62]],
        true,
    ),
    (
        &[[0.42, 0.36], [0.58, 0.36], [0.58, 0.68], [0.42, 0.68]],
        true,
    ),
];
const RIGHT_WEAPON: Lines = &[
    (&[[0.43, 0.62], [0.84, 0.14]], false),
    (&[[0.4, 0.55], [0.5, 0.7]], false),
    (&[[0.4, 0.66], [0.2, 0.88]], false),
];
const LEFT_WEAPON: Lines = &[
    (&[[0.57, 0.62], [0.16, 0.14]], false),
    (&[[0.6, 0.55], [0.5, 0.7]], false),
    (&[[0.6, 0.66], [0.8, 0.88]], false),
];
const OTHER: Lines = &[(&[[0.3, 0.3], [0.7, 0.3], [0.7, 0.7], [0.3, 0.7]], true)];

/// Draw the outline for the slot of this name.
pub fn draw(canvas: &mut Canvas, slot: &str, room: Rect, color: Color) {
    let lines = match slot {
        "head" => HEAD,
        "implant" => IMPLANT,
        "body" => BODY,
        "hands" => HANDS,
        "leftarm" => LEFT_ARM,
        "rightarm" => RIGHT_ARM,
        "belt" => BELT,
        "rightweapon" | "rightweapon2" => RIGHT_WEAPON,
        "leftweapon" | "leftweapon2" => LEFT_WEAPON,
        _ => OTHER,
    };
    let side = room.size().min_element();
    let from = room.center() - Vec2::splat(side / 2.0);
    for (points, is_closed) in lines {
        let points = points.iter().map(|point| from + Vec2::from(*point) * side);
        let mut points: Vec<Vec2> = points.collect();
        if *is_closed {
            points.push(points[0]);
        }
        canvas.polyline(&points, 1.6, color);
    }
}
