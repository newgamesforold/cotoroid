// SPDX-License-Identifier: GPL-3.0-or-later
//! What works on someone: small pictures below their name on which the time runs off (`effect_icon_strip.gd`), and all of
//! it in words beside whoever the mouse is on while a key is held (`effects_panel.gd`).

use std::f32::consts::{FRAC_PI_2, TAU};

use cotoroid_frontend::stepper::active_effects::EffectGroup;
use siloxide::prelude::*;

use super::fight::Fight;
use crate::area::View;
use crate::play::Play;
use crate::ui::kit::Ink;
use crate::ui::theme::{COLORS, SIZE};
use crate::ui::{icons, kit};

/// The side of a small picture.
pub const SLOT: f32 = 1.5 * SIZE;
/// Ticks of the core in a second.
const TICKS: u64 = 60;

/// What a small picture shows, but for the time and the strength, which change all the while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub key: String,
    pub icon: String,
    pub glyph: &'static str,
    pub is_good: bool,
}

/// Those that wear off.
#[must_use]
pub fn looks(groups: &[EffectGroup]) -> Vec<Look> {
    let passing = groups.iter().filter(|group| !group.permanent);
    passing
        .map(|group| Look {
            key: group.key.clone(),
            icon: group.icon.clone(),
            glyph: glyph(group.glyph),
            is_good: group.good,
        })
        .collect()
}

/// Letters for a kind of effect that has no picture.
fn glyph(word: &str) -> &'static str {
    match word {
        "shield" => "Sh",
        "stasis" => "St",
        "stun" => "Sn",
        "sleep" => "Zz",
        "force_held" => "Hd",
        "fear" => "Fr",
        "confused" => "?!",
        "poison" => "Ps",
        "rooted" => "Rt",
        "slow" => "Sl",
        "haste" => "Hs",
        "static" => "Es",
        "weakened" => "Wk",
        "strengthened" => "+",
        "immune" => "Im",
        "heal" => "Hl",
        "concealed" => "Cn",
        _ => "*",
    }
}

/// The share of its time that is gone.
fn gone(group: &EffectGroup) -> f32 {
    if group.permanent || group.ticks_total == 0 {
        return 0.0;
    }
    (1.0 - group.ticks_left as f32 / group.ticks_total as f32).clamp(0.0, 1.0)
}

/// How long it still lasts, in words.
#[must_use]
pub fn time_text(group: &EffectGroup) -> String {
    if group.permanent {
        return "Permanent".to_owned();
    }
    let seconds = group.ticks_left.div_ceil(TICKS);
    if seconds < 60 {
        format!("{seconds} s left")
    } else {
        format!("{} min {} s left", seconds / 60, seconds % 60)
    }
}

fn shield_text(group: &EffectGroup) -> Option<String> {
    let has_shield = group.shield_max > 0;
    has_shield.then(|| {
        format!(
            "{} of {} shield points",
            group.shield_left, group.shield_max
        )
    })
}

/// What is written in the corner: what is left of a shield, or the last seconds.
fn corner(group: &EffectGroup) -> String {
    if group.shield_max > 0 {
        return group.shield_left.to_string();
    }
    let seconds = group.ticks_left.div_ceil(TICKS);
    if group.permanent || seconds >= 10 {
        String::new()
    } else {
        seconds.to_string()
    }
}

/// The part of a square that a hand of a clock has passed, as corners around its middle.
fn swept(room: Rect, share: f32) -> Vec<Vec2> {
    let (middle, half) = (room.center(), room.size() / 2.0);
    let edge = |angle: f32| {
        let way = Vec2::from_angle(angle - FRAC_PI_2);
        let far = (half.x / way.x.abs().max(1e-4)).min(half.y / way.y.abs().max(1e-4));
        middle + way * far
    };
    let end = share * TAU;
    let mut points = vec![middle, edge(0.0)];
    for corner in [0.125, 0.375, 0.625, 0.875] {
        if corner < share {
            points.push(edge(corner * TAU));
        }
    }
    points.push(edge(end));
    points
}

fn find<'a>(tree: &'a Tree, index: usize, key: &str) -> Option<&'a EffectGroup> {
    let groups = tree.resource::<Fight>()?.effects.get(&index)?;
    groups.iter().find(|group| group.key == key)
}

/// The small picture of an effect on someone.
pub fn icon(tree: &Tree, index: usize, place: usize, look: &Look) -> Element<Plain> {
    let picture = icons::icon(tree, Some(&look.icon), SLOT - 4.0);
    let has_picture = picture.is_some();
    let (glyph, rim) = (
        look.glyph,
        if look.is_good {
            COLORS.better
        } else {
            COLORS.worse
        },
    );
    let key = look.key.clone();
    let told = key.clone();
    let over = plain().fill().untouchable().draw(move |tree, _, painter| {
        painter.redraw_in(0.1);
        let Some(group) = find(tree, index, &key) else {
            return;
        };
        let room = painter.rect();
        let share = gone(group);
        if share > 0.0 {
            // The part may be hollow, so it is drawn as triangles around the middle.
            let points = swept(room, share);
            for pair in points[1..].windows(2) {
                let part = [points[0], pair[0], pair[1]];
                painter
                    .canvas
                    .fill_polygon(&part, Color::rgba(0, 0, 0, 128));
            }
            if let Some(last) = points.last() {
                let white = Color::WHITE.with_alpha(115);
                painter.canvas.line(points[0], *last, 1.0, white);
            }
        }
        let text = corner(group);
        if !text.is_empty() {
            let mut style = kit::letters(painter, "HudKey").with_outline(1.5, Color::BLACK);
            style.size = SIZE * 0.6;
            let place = Rect {
                min: Vec2::new(room.min.x, room.max.y - SIZE * 0.7),
                max: room.max - Vec2::new(1.0, 0.0),
            };
            painter.text_in(place, &text, style, Align::End);
        }
    });
    let slot = plain()
        .min_size(SLOT, SLOT)
        .name(&format!("effect {}", place + 1))
        .mouse(MouseFilter::Pass)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            painter.canvas.fill_rect(room, Color::rgba(8, 18, 28, 217));
            painter.canvas.stroke_rect(room, 1.0, rim);
            if !has_picture {
                let mut style = kit::letters(painter, "HudKey");
                style.color = COLORS.text;
                painter.text_in(room, glyph, style, Align::Center);
            }
        })
        .tooltip_with(move |tree, node| {
            let Some(words) = find(tree, index, &told).map(|group| words(group, true)) else {
                return;
            };
            words.add(tree, node);
        });
    let slot = match picture {
        Some(picture) => slot.child(picture.place(Place::Center, 0.0)),
        None => slot,
    };
    slot.child(over)
}

/// All about an effect in words.
fn words(group: &EffectGroup, is_tip: bool) -> Element<Column> {
    let color = if group.good {
        COLORS.better
    } else {
        COLORS.worse
    };
    let mut words = column()
        .gap(1.0)
        .child(label(&group.name).style("Strong").ink(color));
    for line in &group.lines {
        words = words.child(label(line).style("Faint"));
    }
    let mut state = vec![time_text(group)];
    state.extend(shield_text(group));
    if is_tip {
        for line in state {
            words = words.child(label(&line).style("Faint"));
        }
        words
    } else {
        words.child(label(&state.join(" · ")).style("Faint"))
    }
}

/// How far beside someone the panel is, and from the edge of the window.
const BESIDE: f32 = 24.0;
const EDGE: f32 = 8.0;

/// Everything that works on whoever the mouse is on, while the key is held.
pub fn examined() -> Element<Follow> {
    follow(
        |tree| {
            let index = tree.resource::<Fight>()?.examined?;
            let groups = tree.resource::<Fight>()?.effects.get(&index)?;
            // The seconds are enough here.
            let shown = groups.iter().map(|group| {
                let mut group = group.clone();
                group.ticks_left = group.ticks_left.div_ceil(TICKS) * TICKS;
                group.shield_rows.clear();
                Shown(group)
            });
            let name = super::name_at(&tree.resource::<Play>()?.stepper, index);
            Some((name, shown.collect::<Vec<_>>()))
        },
        |tree, shown| {
            let Some((name, groups)) = shown else {
                return Child::from(plain().untouchable());
            };
            let mut rows = column().gap(SIZE * 0.4);
            if let Some(name) = name {
                rows = rows.child(label(name).style("Subheading"));
            }
            for Shown(group) in groups {
                let mut line = row().gap(SIZE * 0.5);
                if let Some(picture) = icons::icon(tree, Some(&group.icon), SLOT) {
                    line = line.child(picture.align_y(Align::Start));
                }
                rows = rows.child(line.child(words(group, false)));
            }
            if groups.is_empty() {
                rows = rows.child(label("No active effects").style("Faint"));
            }
            panel()
                .style("Tip")
                .name("effects")
                .untouchable()
                .child(rows)
                .into()
        },
    )
    .untouchable()
    .at(0.0, 0.0, 0.0, 0.0)
    .behavior(Beside)
}

/// An effect as the panel shows it.
#[derive(Debug, Clone)]
struct Shown(EffectGroup);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        let (one, other) = (&self.0, &other.0);
        (&one.key, &one.name, one.ticks_left, one.permanent)
            == (&other.key, &other.name, other.ticks_left, other.permanent)
            && (one.shield_left, one.shield_max, &one.lines)
                == (other.shield_left, other.shield_max, &other.lines)
    }
}

/// Keeps the panel beside whoever it is about.
#[derive(Debug)]
struct Beside;

impl Behavior for Beside {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let place = || {
            let index = tree.resource::<Fight>()?.examined?;
            let above = tree.resource::<Play>()?.position(index) + Vec3::Y;
            let camera = &tree.resource::<View>()?.camera;
            camera.project(above, tree.ui_size())
        };
        let Some(at) = place() else { return };
        let (room, size) = (tree.ui_size(), tree.min_size(node));
        let mut left = at.x + BESIDE;
        if left + size.x > room.x - EDGE {
            left = at.x - BESIDE - size.x;
        }
        let most = (room - size - Vec2::splat(EDGE)).max(Vec2::splat(EDGE));
        let at = Vec2::new(left, at.y - size.y / 2.0).clamp(Vec2::splat(EDGE), most);
        tree.shift(node, at, Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(left: u64, total: u64) -> EffectGroup {
        EffectGroup {
            key: "a".to_owned(),
            spell_id: 1,
            name: "Aura".to_owned(),
            glyph: "shield",
            icon: String::new(),
            effect_icon: None,
            good: true,
            permanent: total == 0,
            ticks_left: left,
            ticks_total: total,
            shield_left: 0,
            shield_max: 0,
            shield_rows: Vec::new(),
            lines: Vec::new(),
        }
    }

    #[test]
    fn the_time_is_told_in_minutes_and_seconds() {
        assert_eq!(time_text(&group(90, 600)), "2 s left");
        assert_eq!(time_text(&group(60 * 75, 60 * 100)), "1 min 15 s left");
        assert_eq!(time_text(&group(0, 0)), "Permanent");
        assert_eq!(corner(&group(60 * 9, 6000)), "9");
        assert_eq!(corner(&group(60 * 10, 6000)), "");
        let shield = EffectGroup {
            shield_left: 12,
            shield_max: 20,
            ..group(60, 600)
        };
        assert_eq!(corner(&shield), "12");
        assert_eq!(looks(&[group(0, 0), shield]).len(), 1);
    }

    #[test]
    fn the_time_runs_off_like_on_a_clock() {
        let room = Rect::from_center(Vec2::splat(10.0), Vec2::splat(20.0));
        assert_eq!(gone(&group(150, 600)), 0.75);
        let points = swept(room, 0.5);
        // The middle, the top, the corners at the right and the bottom.
        assert_eq!(points.len(), 5);
        assert!(points[1].distance(Vec2::new(10.0, 0.0)) < 1e-3);
        assert!(points[2].distance(Vec2::new(20.0, 0.0)) < 1e-2);
        assert!(points[4].distance(Vec2::new(10.0, 20.0)) < 1e-2);
    }
}
