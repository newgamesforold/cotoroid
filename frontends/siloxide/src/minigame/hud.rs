// SPDX-License-Identifier: GPL-3.0-or-later
//! What is written over a race or a turret game: the hull, the speed or the time, and what just happened. The rules are those of
//! `frontends/godot/scripts/minigame_hud.gd`.

use cotoroid_protocol::{MinigameKind, MinigameView};
use siloxide::prelude::*;

use crate::ui::theme::{COLORS, SIZE};

const TICKS: u64 = 60;
/// How long a notice stays, and how long the picture is red after a hit, in seconds.
const NOTICE: f32 = 1.6;
const FLASH: f32 = 0.25;
const FLASH_ALPHA: f32 = 0.28;

/// What the lines say. A resource of the tree while a session goes on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Readout {
    /// The models are still being read.
    pub is_loading: bool,
    hull: [i32; 2],
    is_shielded: bool,
    lines: Vec<(String, bool)>,
    notice: Option<String>,
}

/// What passes by.
#[derive(Debug, Default)]
pub struct Notices {
    notice: Option<(String, f32)>,
    /// How long the picture is still red.
    flash: f32,
}

/// How red the picture is, from 0 to 1. A resource of the tree.
#[derive(Debug, Clone, Copy, Default)]
struct Flash(f32);

impl Notices {
    pub fn tell(&mut self, text: String) {
        self.notice = Some((text, NOTICE));
    }

    /// The player's craft was hit.
    pub fn flash(&mut self) {
        self.flash = FLASH;
    }
}

/// What the lines say about a view of the core.
fn lines(view: &MinigameView) -> Vec<(String, bool)> {
    if view.kind == MinigameKind::Race {
        // A race has its clock on the craft's own instruments.
        let speed = view.craft.speed_milli as f64 / 1000.0;
        return vec![
            (format!("Speed  {speed:.0}"), true),
            (format!("Speed-ups  {}", view.craft.raises), true),
        ];
    }
    let seconds = view.clock_ticks / TICKS;
    vec![(format!("{}:{:02}", seconds / 60, seconds % 60), false)]
}

/// Bring the readout up to date. `seconds` have passed, or none while the world waits.
pub fn update(
    tree: &mut Tree,
    notices: &mut Notices,
    view: &MinigameView,
    delta: f32,
    seconds: f32,
) {
    if let Some((_, left)) = &mut notices.notice {
        *left -= delta;
    }
    notices.notice.take_if(|(_, left)| *left <= 0.0);
    notices.flash = (notices.flash - seconds).max(0.0);
    let flash = if super::has_effects(tree) {
        tree.comfort().flash(notices.flash / FLASH)
    } else {
        0.0
    };
    tree.insert_resource(Flash(flash));
    let readout = Readout {
        is_loading: false,
        hull: [view.craft.hit_points, view.craft.max_hit_points.max(1)],
        is_shielded: view.craft.invulnerable,
        lines: lines(view),
        notice: notices.notice.as_ref().map(|(text, _)| text.clone()),
    };
    tree.insert_resource(readout);
}

/// The models are still being read.
pub fn wait(tree: &mut Tree) {
    tree.insert_resource(Readout {
        is_loading: true,
        ..Readout::default()
    });
}

/// There is nothing to read any more.
pub fn remove(tree: &mut Tree) {
    tree.remove_resource::<Readout>();
    tree.remove_resource::<Flash>();
}

/// The whole of it, over the picture.
#[must_use]
pub fn screen() -> Element<Follow> {
    follow(
        |tree| tree.resource::<Readout>().cloned().unwrap_or_default(),
        |_, readout| {
            if readout.is_loading {
                // `menu::loading` covers everything then.
                return Child::from(plain().untouchable());
            }
            let everything = plain().name("minigame").untouchable();
            everything
                .draw(|tree, _, painter| {
                    let red = tree.resource::<Flash>().map_or(0.0, |flash| flash.0);
                    if red > 0.0 {
                        let color = Color::rgb(255, 64, 38);
                        let alpha = (red * FLASH_ALPHA * 255.0) as u8;
                        let everything = painter.rect();
                        painter
                            .canvas
                            .fill_rect(everything, color.with_alpha(alpha));
                        painter.redraw_in(0.0);
                    }
                })
                .child(plate(readout).place(Place::TopLeft, 1.2 * SIZE))
                .children(readout.notice.as_ref().map(|notice| {
                    label(notice)
                        .name("notice")
                        .style("Warning")
                        .place(Place::Top, 3.5 * SIZE)
                }))
                .into()
        },
    )
    .fill()
    .untouchable()
}

fn plate(readout: &Readout) -> Element<Panel> {
    let [hull, most] = readout.hull;
    let shield = if readout.is_shielded {
        "  (shielded)"
    } else {
        ""
    };
    let share = (hull as f32 / most as f32).clamp(0.0, 1.0);
    let bar = plain()
        .min_size(11.0 * SIZE, 0.5 * SIZE)
        .draw(move |_, _, painter| {
            let mut bar = painter.rect();
            painter.canvas.fill_rect(bar, Color::rgba(0, 0, 0, 160));
            bar.max.x = bar.min.x + bar.size().x * share;
            painter.canvas.fill_rect(bar, COLORS.vitality);
        });
    let lines = readout.lines.iter().map(|(line, is_bright)| {
        let line = label(line);
        if *is_bright {
            line
        } else {
            line.style("Faint")
        }
    });
    panel().style("Frame").name("hull").child(
        column()
            .gap(3.0)
            .child(label(&format!("Hull  {hull} / {most}{shield}")).tint(COLORS.label))
            .child(bar)
            .children(lines),
    )
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{CraftView, Position};

    use super::*;

    #[test]
    fn a_race_tells_the_speed_and_a_turret_game_the_time() {
        let mut view = MinigameView {
            kind: MinigameKind::Race,
            clock_ticks: 60 * 83 + 59,
            craft: CraftView {
                position: Position::new(0, 0, 0),
                offset_micro: [0; 3],
                speed_milli: 149_600,
                target_speed_milli: 0,
                raises: 3,
                hit_points: 1,
                max_hit_points: 1,
                invulnerable: false,
                rotation_q30: [0, 0, 0, 1 << 30],
            },
            followers: Vec::new(),
            gone: Vec::new(),
            bullets: Vec::new(),
            speed_blur_milli: None,
            clip_mm: (100, 1000),
        };
        let of = |view: &MinigameView| -> Vec<String> {
            lines(view).into_iter().map(|(line, _)| line).collect()
        };
        assert_eq!(of(&view), ["Speed  150", "Speed-ups  3"]);
        view.kind = MinigameKind::Turret;
        assert_eq!(of(&view), ["1:23"]);
    }
}
