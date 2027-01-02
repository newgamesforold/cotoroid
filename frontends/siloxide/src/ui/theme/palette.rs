// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours of both games, by what they are for (section 2 of `specs/ui-design-language.md`).

use siloxide::prelude::Color;

/// What is drawn names one of these, and never a colour of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The lit display, from the middle outwards.
    pub lit: [Color; 3],
    /// The dark bay, from the middle outwards.
    pub bay: [Color; 3],
    /// The solid sliver along the edge of a bay.
    pub crescent: Color,
    /// Panels over the lit display.
    pub panel: Color,
    /// Tiles, rows and slots, and the same under the mouse.
    pub cell: Color,
    pub over: Color,
    /// Panels over the world.
    pub hud: Color,
    /// Behind subtitles and loose words over the world.
    pub plate: Color,
    pub line: Color,
    /// Key caps and the badges of numbers.
    pub key: Color,
    pub text: Color,
    pub text_2: Color,
    pub label: Color,
    /// The one that is chosen, and nothing else.
    pub highlight: Color,
    pub on_highlight: Color,
    pub chosen: Color,
    pub vitality: Color,
    pub force: Color,
    /// The empty part of a bar beside the dark bay, and on a panel over the world.
    pub track: Color,
    pub track_hud: Color,
    /// A comparison, always with an arrow and a word.
    pub better: Color,
    pub worse: Color,
    /// An answer that is meant to persuade.
    pub persuasion: Color,
    /// The two sides of the Force.
    pub light_side: Color,
    pub dark_side: Color,
}

impl Palette {
    /// The words of what cannot be used now.
    #[must_use]
    pub const fn dimmed(&self) -> Color {
        self.text_2.with_alpha(150)
    }
}

pub static FIRST: Palette = Palette {
    lit: [
        Color::rgb(0x15, 0x73, 0xC8),
        Color::rgb(0x0C, 0x58, 0x9F),
        Color::rgb(0x08, 0x3A, 0x70),
    ],
    bay: [
        Color::rgb(0x0A, 0x25, 0x47),
        Color::rgb(0x04, 0x10, 0x2A),
        Color::rgb(0x02, 0x06, 0x14),
    ],
    crescent: Color::rgb(0x0D, 0x4F, 0x8C),
    panel: Color::rgba(0x03, 0x12, 0x2B, 0xB3),
    cell: Color::rgba(0x03, 0x0F, 0x27, 0xD6),
    over: Color::rgba(0x0A, 0x28, 0x52, 0xE6),
    hud: Color::rgba(0x03, 0x0F, 0x24, 0xED),
    plate: Color::rgba(0x02, 0x0A, 0x1A, 0xDB),
    line: Color::rgb(0x4F, 0xA9, 0xE0),
    key: Color::rgb(0x02, 0x0C, 0x1F),
    text: Color::rgb(0xF4, 0xFB, 0xFF),
    text_2: Color::rgb(0xD3, 0xEB, 0xFD),
    label: Color::rgb(0xB4, 0xDA, 0xF5),
    highlight: Color::rgb(0xFF, 0xA4, 0x00),
    on_highlight: Color::rgb(0x23, 0x15, 0x00),
    chosen: Color::rgb(0x3A, 0x26, 0x00),
    vitality: Color::rgb(0xFF, 0x65, 0x58),
    force: Color::rgb(0x7F, 0xDC, 0xFF),
    track: Color::rgb(0x01, 0x08, 0x1A),
    track_hud: Color::rgb(0x0F, 0x2C, 0x52),
    better: Color::rgb(0x7D, 0xFF, 0x95),
    worse: Color::rgb(0xFF, 0xAB, 0x9F),
    persuasion: Color::rgb(0xFF, 0xCC, 0x5C),
    light_side: Color::rgb(0xA8, 0xD8, 0xFF),
    dark_side: Color::rgb(0xFF, 0x78, 0x70),
};

pub static SECOND: Palette = Palette {
    lit: [
        Color::rgb(0x12, 0x80, 0x69),
        Color::rgb(0x0A, 0x5D, 0x4A),
        Color::rgb(0x06, 0x3E, 0x31),
    ],
    bay: [
        Color::rgb(0x07, 0x35, 0x2A),
        Color::rgb(0x02, 0x1A, 0x13),
        Color::rgb(0x01, 0x10, 0x0B),
    ],
    crescent: Color::rgb(0x09, 0x5A, 0x46),
    panel: Color::rgba(0x02, 0x1B, 0x13, 0xB3),
    cell: Color::rgba(0x01, 0x16, 0x0F, 0xD6),
    over: Color::rgba(0x06, 0x3A, 0x2D, 0xE6),
    hud: Color::rgba(0x01, 0x14, 0x0E, 0xED),
    plate: Color::rgba(0x01, 0x0D, 0x09, 0xDB),
    line: Color::rgb(0x45, 0xB8, 0x96),
    key: Color::rgb(0x01, 0x13, 0x0D),
    text: Color::rgb(0xF3, 0xFF, 0xFB),
    text_2: Color::rgb(0xCD, 0xF5, 0xE8),
    label: Color::rgb(0xA9, 0xE8, 0xD5),
    highlight: Color::rgb(0xFF, 0xE0, 0x5C),
    on_highlight: Color::rgb(0x24, 0x1A, 0x05),
    chosen: Color::rgb(0x45, 0x43, 0x0E),
    vitality: Color::rgb(0xFF, 0x6E, 0x5F),
    force: Color::rgb(0x86, 0xF5, 0xD3),
    track: Color::rgb(0x01, 0x0D, 0x09),
    track_hud: Color::rgb(0x0C, 0x3A, 0x2D),
    better: Color::rgb(0xCE, 0xFF, 0x8C),
    worse: Color::rgb(0xFF, 0xB5, 0xA8),
    persuasion: Color::rgb(0xFF, 0xB8, 0x6B),
    light_side: Color::rgb(0x9C, 0xD4, 0xFF),
    dark_side: Color::rgb(0xFF, 0x7C, 0x74),
};

#[cfg(test)]
mod tests {
    use super::*;

    /// How bright a colour is for the eye, from 0 to 1, as WCAG has it.
    fn light([r, g, b]: [f32; 3]) -> f32 {
        let part = |value: f32| {
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    }

    fn channels(color: Color) -> [f32; 3] {
        [color.r, color.g, color.b].map(|value| f32::from(value) / 255.0)
    }

    /// A colour that lets some of what is behind it through.
    fn over(color: Color, behind: [f32; 3]) -> [f32; 3] {
        let share = f32::from(color.a) / 255.0;
        let own = channels(color);
        std::array::from_fn(|at| own[at] * share + behind[at] * (1.0 - share))
    }

    fn contrast(color: Color, behind: [f32; 3]) -> f32 {
        let (one, other) = (light(channels(color)), light(behind));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn words_can_be_read_at_the_worst_place() {
        for own in [&FIRST, &SECOND] {
            let words = [
                own.text,
                own.text_2,
                own.label,
                own.highlight,
                own.better,
                own.worse,
                own.persuasion,
                own.force,
                own.light_side,
                own.dark_side,
            ];
            let on_display = channels(own.lit[0]);
            let white = [1.0; 3];
            let places = [
                over(own.panel, on_display),
                over(own.cell, over(own.panel, on_display)),
                over(own.over, over(own.panel, on_display)),
                over(own.hud, white),
                over(own.plate, white),
                channels(own.key),
            ];
            for behind in places {
                for color in words {
                    let ratio = contrast(color, behind);
                    assert!(ratio >= 4.5, "{color:?} on {behind:?}: {ratio}");
                }
                assert!(contrast(own.vitality, behind) >= 3.0);
            }
            for on_chosen in [own.highlight, own.text, own.text_2] {
                assert!(contrast(on_chosen, channels(own.chosen)) >= 4.5);
            }
            assert!(contrast(own.on_highlight, channels(own.highlight)) >= 4.5);
            for track in [own.track, own.track_hud] {
                assert!(contrast(own.vitality, channels(track)) >= 4.5);
            }
        }
    }
}
