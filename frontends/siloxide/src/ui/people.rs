// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pages about somebody share: who it is, how they stand in the bay with their vitality and Force, and the
//! party to choose from. Every such page puts these at the same spots, so that going from tab to tab is one place.

use cotoroid_protocol::EntityId;
use siloxide::ModelViewElement;
use siloxide::asset::Aabb;
use siloxide::prelude::*;

use super::backdrop::{self, Bay};
use super::bay::{self, Around, Frame, RAIL, Side, Spot};
use super::figure::{figure, look_of};
use super::kit::{self, Curves, Ink, face, share, u};
use super::theme::COLORS;
use super::{Screens, hud, member};
use crate::play::Play;

/// Whose page it is.
pub type Whose = fn(&Tree) -> Option<EntityId>;

/// From the edges of a panel to what is in it.
#[must_use]
pub fn pad() -> f32 {
    u(1.1)
}

/// How the left side is shared out: two parts of the page's own and the party.
pub const LEFT: [f32; 3] = [16.2, 16.2, 10.4];
pub const LEFT_TIGHT: [f32; 3] = [14.5, 14.5, 12.0];
/// How much of the bay whoever stands in it leaves free: for their name over them, and for the scale of their alignment below.
const NAME: [f32; 2] = [5.4, 3.4];
const SCALE: f32 = 3.4;

/// Where the parts `from` to `to` of the left side are.
#[must_use]
pub fn left(from: usize, to: usize) -> Spot {
    left_of([&LEFT, &LEFT_TIGHT], from, to)
}

/// The same for a page that shares out the left side in its own way. The second shares are for where there is little room.
#[must_use]
pub fn left_of(shares: [&'static [f32]; 2], from: usize, to: usize) -> Spot {
    let last = shares[0].len() - 1;
    Spot::beside(Side::Left, move |frame| {
        let shares = shares[usize::from(frame.is_tight())];
        let [top, _] = frame.part(shares, from);
        let [_, bottom] = frame.part(shares, to);
        Rect {
            min: Vec2::new(frame.left + frame.margin(), top),
            max: Vec2::new(0.0, bottom),
        }
    })
    .broad([from == 0, false, false, to == last])
}

/// A part of the right side. `range` gives its top and foot.
#[must_use]
pub fn right(range: impl Fn(&Frame) -> [f32; 2] + 'static, [top, foot]: [bool; 2]) -> Spot {
    Spot::beside(Side::Right, move |frame| {
        let [from, to] = range(frame);
        Rect {
            min: Vec2::new(0.0, from),
            max: Vec2::new(frame.right - frame.margin(), to),
        }
    })
    .broad([false, top, foot, false])
}

/// All of the window, for what places itself.
#[must_use]
pub fn whole() -> Spot {
    Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    })
}

/// Parts of a page that are other ones where there is little room.
#[must_use]
pub fn by_room(build: fn(&mut Tree, bool) -> Element<Around>) -> Element<Follow> {
    follow(
        |tree| {
            let frame = Frame::of(tree.ui_size());
            (frame.is_tight(), frame.is_narrow())
        },
        move |tree, (is_tight, _)| build(tree, *is_tight),
    )
}

/// The name of whoever stands in the bay, at its head.
#[must_use]
pub fn title() -> Spot {
    Spot::straight(|frame| {
        let (top, middle) = (frame.top(), frame.middle().x);
        // Inside the bars, which come together towards the top.
        let half = frame.right_at(RAIL, 0.0, top + u(0.4)) - middle - u(0.9);
        Rect {
            min: Vec2::new(middle - half, top),
            max: Vec2::new(middle + half, top + name_room(frame)),
        }
    })
}

fn name_room(frame: &Frame) -> f32 {
    u(NAME[usize::from(frame.is_tight())])
}

/// Where somebody stands in the bay.
#[must_use]
pub fn standing() -> Spot {
    standing_over(0.0)
}

/// The same over the scale of the alignment.
#[must_use]
pub fn standing_on_scale() -> Spot {
    standing_over(SCALE - 0.6)
}

fn standing_over(below: f32) -> Spot {
    Spot::straight(move |frame| {
        let middle = frame.middle();
        Rect {
            min: Vec2::new(
                frame.left_at(bay::EDGE, 0.0, middle.y) + u(1.0),
                frame.top() + name_room(frame) - u(0.4),
            ),
            max: Vec2::new(
                frame.right_at(bay::EDGE, 0.0, middle.y) - u(1.0),
                frame.foot() + u(0.6 - below),
            ),
        }
    })
}

/// Whoever it is about, from head to toe.
#[must_use]
pub fn body(whose: Whose) -> Element<View> {
    closer(figure(move |tree| {
        look_of(tree.resource::<Play>()?, whose(tree)?, None)
    }))
    .name("figure")
}

/// Someone who stands in the bay, a little larger than the room that a view leaves around what it shows, and at the same scale
/// as everyone else: whoever is small is so beside the others, and what they hold does not make them smaller.
#[must_use]
pub fn closer(who: Element<View>) -> Element<View> {
    who.margins(-0.08, -0.08, -0.08, -0.08)
        .model_view(|view| view.frame = Some(standing_room()))
}

/// What of the space around someone is shown, in metres: as high as most of them are, with a little over the head.
#[must_use]
pub fn standing_room() -> Aabb {
    Aabb {
        min: Vec3::new(-0.3, 0.0, -0.3),
        max: Vec3::new(0.3, 2.0, 0.3),
    }
}

/// The display behind the page, with the bars of whoever it is about along the bay.
#[must_use]
pub fn behind(whose: Whose) -> Element<Plain> {
    backdrop::with_bay(move |tree| {
        let sheet = tree.resource::<Play>().zip(whose(tree));
        let sheet = sheet.and_then(|(play, member)| play.stepper.character_sheet(member));
        let part = |now, most| (most > 0).then(|| share(now, most));
        Bay {
            shift: 0.0,
            vitality: sheet
                .as_ref()
                .and_then(|sheet| part(sheet.hit_points, sheet.max_hit_points)),
            force: sheet.and_then(|sheet| part(sheet.force_points, sheet.max_force_points)),
        }
    })
}

/// The name, the level and the class of whoever it is about.
#[must_use]
pub fn who(whose: Whose) -> Element<Follow> {
    follow(
        move |tree| {
            let play = tree.resource::<Play>()?;
            let member = whose(tree)?;
            let sheet = play.stepper.character_sheet(member);
            let level = sheet.map(|sheet| {
                let classes = sheet.classes.iter();
                let classes: Vec<_> = if sheet.classes.len() > 1 {
                    classes
                        .map(|class| {
                            let name = cotoroid_frontend::stepper::row_display(&class.class);
                            format!("{name} {}", class.level)
                        })
                        .collect()
                } else {
                    classes
                        .map(|class| cotoroid_frontend::stepper::row_display(&class.class))
                        .collect()
                };
                format!("Level {}, {}", sheet.level, classes.join(" / "))
            });
            let is_tight = Frame::of(tree.ui_size()).is_tight();
            let name = hud::name_of(play, member);
            Some((name, level.unwrap_or_default(), is_tight))
        },
        |_, who| {
            let (name, level, is_tight) = who.clone().unwrap_or_default();
            let (style, under) = if is_tight {
                ("Heading", "Caption")
            } else {
                ("Person", "Second")
            };
            let in_middle = |words: Element<Label>| words.ellipsis().text_align(Align::Center);
            column()
                .untouchable()
                .child(in_middle(
                    label(&name).style(style).shrink_to(0.6).name("person"),
                ))
                .child(in_middle(label(&level).style(under).shrink_to(0.75)))
        },
    )
}

/// Over the shoulders of whoever stands in the bay.
#[must_use]
pub fn bars() -> Spot {
    Spot::straight(|frame| {
        let top = frame.top() + name_room(frame) + u(if frame.is_tight() { 1.3 } else { 0.4 });
        let middle = frame.middle().x;
        // Inside the bars, which come together towards the top.
        let half = frame.right_at(RAIL, 0.0, top + u(0.6)) - middle - u(1.1);
        Rect {
            min: Vec2::new(middle - half, top),
            max: Vec2::new(middle + half, top + u(4.0)),
        }
    })
}

/// How much vitality and Force they have, in figures. The curves beside them show the same.
#[must_use]
pub fn vitals(whose: Whose) -> Element<Follow> {
    follow(
        move |tree| {
            let play = tree.resource::<Play>()?;
            let sheet = play.stepper.character_sheet(whose(tree)?)?;
            let figures = [
                (sheet.hit_points, sheet.max_hit_points),
                (sheet.force_points, sheet.max_force_points),
            ];
            Some((figures, Frame::of(tree.ui_size()).is_narrow()))
        },
        |_, vitals| {
            let ([vitality, force], is_narrow) = vitals.unwrap_or_default();
            // Where the bay has little width, the curves beside them say which is which.
            if is_narrow {
                let figure = |name: &str, (now, most): (i32, i32), color: Color| {
                    label(&format!("{now} / {most}"))
                        .style("Strong")
                        .ink(color)
                        .tooltip(name)
                };
                let mut line = row()
                    .child(figure("Vitality", vitality, COLORS.vitality))
                    .child(spacer());
                if force.1 > 0 {
                    line = line.child(figure("Force", force, COLORS.force));
                }
                return Child::from(line);
            }
            let part = |name: &str, (now, most): (i32, i32), align: Align| {
                column()
                    .child(label(name).style("Caption").align_x(align))
                    .child(
                        row()
                            .gap(u(0.35))
                            .align_x(align)
                            .child(label(&now.to_string()).style("Value"))
                            .child(
                                label(&format!("/ {most}"))
                                    .style("Second")
                                    .align_y(Align::End),
                            ),
                    )
            };
            let mut line = row()
                .untouchable()
                .child(part("Vitality", vitality, Align::Start))
                .child(spacer());
            if force.1 > 0 {
                line = line.child(part("Force", force, Align::End));
            }
            line.into()
        },
    )
}

/// Where the scale of the alignment is: under the feet of whoever stands in the bay.
#[must_use]
pub fn scale() -> Spot {
    Spot::straight(|frame| {
        let middle = frame.middle().x;
        let bay = frame.right_at(RAIL, 0.0, frame.foot()) - middle - u(0.8);
        let half = bay.min(u(10.5));
        Rect {
            min: Vec2::new(middle - half, frame.foot() - u(SCALE)),
            max: Vec2::new(middle + half, frame.foot() + u(0.5)),
        }
    })
}

/// How far someone has gone to either side of the Force, on a curve from the dark to the light.
#[must_use]
pub fn alignment(whose: Whose) -> Element<Follow> {
    follow(
        move |tree| {
            let play = tree.resource::<Play>()?;
            let sheet = play.stepper.character_sheet(whose(tree)?)?;
            Some((sheet.alignment, sheet.mastery.map(|mastery| mastery.word())))
        },
        |_, known| {
            let Some((value, mastery)) = *known else {
                return Child::from(plain().untouchable());
            };
            let side = match value {
                ..=40 => "Dark side",
                60.. => "Light side",
                _ => "Neither side",
            };
            let more = mastery
                .and_then(hud::alignment::mastery)
                .unwrap_or_default();
            let tip =
                format!("Alignment {value} of 100: 0 is the dark side, 100 the light side. {more}");
            plain()
                .tooltip(tip.trim())
                .label(&format!("Alignment {value}, {side}"))
                .name("alignment")
                .mouse(MouseFilter::Pass)
                .draw(move |_, _, painter| curve(painter, value))
                .into()
        },
    )
}

/// Draw the scale: short strokes side by side, bright from the middle to where the character is.
fn curve(painter: &mut Painter<'_>, value: i32) {
    const STROKES: i32 = 40;
    /// How far up its ends are.
    const RISE: f32 = 1.0;
    let room = painter.rect();
    let half = room.size().x / 2.0;
    let rise = u(RISE);
    let radius = (half * half + rise * rise) / (2.0 * rise);
    let low = room.min.y + u(1.7);
    let center = Vec2::new(room.center().x, low - radius);
    let at = |share: f32| {
        let across = (share * 2.0 - 1.0) * half;
        let down = (radius * radius - across * across).max(0.0).sqrt();
        center + Vec2::new(across, down)
    };
    let here = value.clamp(0, 100) as f32 / 100.0;
    let grey = COLORS.text_2;
    for stroke in 0..STROKES {
        let share = (stroke as f32 + 0.5) / STROKES as f32;
        let side = if share < 0.5 {
            COLORS.dark_side
        } else {
            COLORS.light_side
        };
        let color = grey.mix(side, ((share - 0.5).abs() * 2.6).min(1.0));
        let (least, most) = (here.min(0.5), here.max(0.5));
        let is_lit = (least..=most).contains(&share);
        let point = at(share);
        let out = (point - center).normalize_or_zero();
        let long = u(if is_lit { 0.62 } else { 0.4 });
        let color = color.with_alpha(if is_lit { 255 } else { 150 });
        painter
            .canvas
            .line(point - out * long, point + out * long, u(0.24), color);
    }
    // Where they are, with the number over it.
    let point = at(here);
    let size = u(0.5);
    let side = match value {
        ..=40 => COLORS.dark_side,
        60.. => COLORS.light_side,
        _ => COLORS.text,
    };
    let mark = [
        point + Vec2::new(0.0, -size * 1.5),
        point + Vec2::new(size, 0.0),
        point + Vec2::new(0.0, size * 1.5),
        point + Vec2::new(-size, 0.0),
    ];
    painter.canvas.fill_polygon(&mark, COLORS.text);
    painter.canvas.stroke_polygon(&mark, u(0.14), COLORS.key);
    let words = |painter: &mut Painter<'_>,
                 from: f32,
                 text: &str,
                 style: &str,
                 color: Color,
                 align: Align| {
        let mut letters = kit::letters(painter, style);
        letters.color = color;
        let line = Rect {
            min: Vec2::new(room.min.x, from),
            max: Vec2::new(room.max.x, from + u(1.5)),
        };
        painter.text_in(line, text, letters, align);
    };
    let below = low + u(0.6);
    let [dark, light] = if room.size().x < u(15.0) {
        ["Dark", "Light"]
    } else {
        ["Dark side", "Light side"]
    };
    words(
        painter,
        below,
        &value.to_string(),
        "Item",
        side,
        Align::Center,
    );
    words(
        painter,
        below,
        dark,
        "Strong",
        COLORS.dark_side,
        Align::Start,
    );
    words(
        painter,
        below,
        light,
        "Strong",
        COLORS.light_side,
        Align::End,
    );
}

/// Everyone in the party, to look at another one.
#[must_use]
pub fn party() -> Element<Follow> {
    party_in(6.6)
}

/// The same with faces of so many units, where there is room for them.
#[must_use]
pub fn party_in(side: f32) -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let chosen = member(tree);
            let party = play.stepper.party_members().into_iter().map(|one| {
                let sheet = play.stepper.character_sheet(one.actor);
                let curves = sheet.map(|sheet| Curves {
                    vitality: share(sheet.hit_points, sheet.max_hit_points),
                    force: (sheet.max_force_points > 0)
                        .then(|| share(sheet.force_points, sheet.max_force_points)),
                });
                (
                    one.actor,
                    hud::name_of(play, one.actor),
                    one.index.and_then(|index| hud::portrait(play, index)),
                    curves.unwrap_or_default(),
                    chosen == Some(one.actor),
                )
            });
            let is_tight = Frame::of(tree.ui_size()).is_tight();
            Some((party.collect::<Vec<_>>(), is_tight))
        },
        move |tree, party| {
            let is_tight = party.as_ref().is_some_and(|(_, is_tight)| *is_tight);
            let party = party.as_ref().map(|(party, _)| party);
            let faces = party
                .into_iter()
                .flatten()
                .map(|(id, name, portrait, curves, is_on)| {
                    let (id, is_on) = (*id, *is_on);
                    let first = name.split_whitespace().next().unwrap_or(name);
                    let style = if is_on { "GoldStrong" } else { "Strong" };
                    let side = u(if is_tight { 4.0 } else { side });
                    let content = column()
                        .untouchable()
                        .align_y(Align::Center)
                        .child(center().expand_y().child(face(
                            tree,
                            name,
                            portrait.as_deref(),
                            side,
                            Some(*curves),
                            is_on,
                        )))
                        .child(
                            label(first)
                                .style(style)
                                .shrink_to(0.75)
                                .ellipsis()
                                .text_align(Align::Center),
                        );
                    button_box(content)
                        .style("Bare")
                        .name(name)
                        .label(name)
                        .expand_x()
                        .draw(|_, _, painter| {
                            let room = painter.rect();
                            if painter.is_hovered() {
                                painter.canvas.fill_rect(room, COLORS.over);
                            }
                            kit::Looks::focus(painter, room);
                        })
                        .on_press(move |tree, _| {
                            if let Some(screens) = tree.resource_mut::<Screens>() {
                                screens.member = Some(id);
                            }
                        })
                });
            row().gap(u(0.2)).children(faces)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{HEIGHT, WIDTH};

    /// 16:9, 4:3, and 16:9 with the interface at 150%.
    const WINDOWS: [Vec2; 3] = [
        Vec2::new(WIDTH, HEIGHT),
        Vec2::new(HEIGHT * 4.0 / 3.0, HEIGHT),
        Vec2::new(WIDTH / 1.5, HEIGHT / 1.5),
    ];

    #[test]
    fn the_parts_of_the_left_side_are_below_each_other() {
        for window in WINDOWS {
            let parts = [left(0, 0), left(1, 1), left(2, 2)].map(|spot| spot.place(window));
            assert!(parts.windows(2).all(|two| two[0].max.y < two[1].min.y));
            assert_eq!(parts[0].min.y, Frame::of(window).top());
        }
    }

    #[test]
    fn whoever_stands_in_the_bay_is_between_its_edges() {
        for window in WINDOWS {
            let frame = Frame::of(window);
            let y = frame.middle().y;
            let place = standing().place(window);
            assert!(place.min.x > frame.left_at(bay::EDGE, 0.0, y));
            assert!(place.max.x < frame.right_at(bay::EDGE, 0.0, y));
            assert!(place.size().x > 0.25 * window.y, "{window:?}");
        }
    }
}
