// SPDX-License-Identifier: GPL-3.0-or-later
//! What leads to what among the feats and the Force powers, drawn: each chain is a line from the left to the right, with arrows
//! between, and the light and the dark side have their colours.

use std::collections::BTreeMap;

use cotoroid_frontend::growth::{Family, Growth, families};
use siloxide::prelude::*;
use siloxide::ui::{FocusEntered, MouseEntered};

use super::character::well;
use super::kit::{Ink, Looks, u};
use super::theme::{self, COLORS, draw_box};

/// How many are in a line. A longer chain goes on below.
const TIERS: usize = 3;
/// How high each is at least and at most, how large its picture is at most, and how long the arrow to the next one.
const HIGH: [f32; 2] = [2.05, 3.0];
const ROOMY: f32 = 2.5;
const PICTURE: f32 = 2.0;
const ARROW: f32 = 0.95;
/// Between two lines, and between two columns of them.
const BETWEEN: f32 = 0.25;
const COLUMNS: f32 = 1.4;
/// Narrower than this, a name has no room beside its picture.
pub const LEAST: f32 = 8.0;

/// How it is with one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// They have it.
    Held,
    /// It can be chosen now.
    Open,
    Chosen,
    /// Something has to come first.
    Later,
}

/// A feat or a power on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub growth: Growth,
    pub name: String,
    pub icon: Option<String>,
    pub standing: Standing,
    /// Why it cannot be chosen, or what it costs in picks.
    pub note: String,
}

/// Those that are drawn together, such as all powers of the dark side.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub title: String,
    pub tint: Color,
    pub nodes: Vec<Node>,
}

/// What has to come before one that cannot be chosen yet. `has` says which ones are there, and `name` what each is called.
pub fn missing(
    growth: &Growth,
    level: u32,
    has: impl Fn(i32) -> bool,
    name: impl Fn(i32) -> Option<String>,
) -> String {
    let needs = growth.needs.iter().filter(|need| !has(**need));
    let names: Vec<String> = needs.filter_map(|need| name(*need)).collect();
    let is_met = growth.is_any && growth.needs.iter().any(|need| has(*need));
    let mut words = Vec::new();
    if !names.is_empty() && !is_met {
        words.push(names.join(if growth.is_any { " or " } else { " and " }));
    }
    if let Some(from) = growth.level.filter(|from| *from > i64::from(level)) {
        words.push(format!("level {from}"));
    }
    if words.is_empty() {
        return "not at this level".to_owned();
    }
    format!("needs {}", words.join(" and "))
}

/// A line of the board: at most [`TIERS`] of a chain, or as many that stand alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Strip {
    cells: [Option<usize>; TIERS],
    /// Whether an arrow leads to each of them.
    is_led: [bool; TIERS],
    /// It goes on from the line above.
    goes_on: bool,
}

/// The lines of a family.
fn strips(family: &Family) -> Vec<Strip> {
    let mut all: BTreeMap<(usize, usize), Strip> = BTreeMap::new();
    for one in &family.placed {
        let (wrap, cell) = (one.tier / TIERS, one.tier % TIERS);
        let strip = all.entry((one.line, wrap)).or_default();
        strip.cells[cell] = Some(one.at);
        strip.is_led[cell] = one.from.is_some() && cell > 0;
        strip.goes_on = one.line > 0 || wrap > 0;
    }
    all.into_values().collect()
}

/// All lines of a group: the chains first, and then those that stand alone, several in a line. Lines that belong together are
/// one entry.
fn lines(nodes: &[Node]) -> Vec<Vec<Strip>> {
    let all: Vec<Growth> = nodes.iter().map(|node| node.growth.clone()).collect();
    let (alone, chains): (Vec<_>, Vec<_>) = families(&all)
        .into_iter()
        .partition(|family| family.placed.len() == 1);
    let mut lines: Vec<Vec<Strip>> = chains.iter().map(strips).collect();
    let alone: Vec<usize> = alone.iter().map(|family| family.placed[0].at).collect();
    lines.extend(alone.chunks(TIERS).map(|some| {
        let mut strip = Strip::default();
        for (cell, at) in some.iter().enumerate() {
            strip.cells[cell] = Some(*at);
        }
        vec![strip]
    }));
    lines
}

/// Share the lines out over columns, from the top down.
fn in_columns(lines: Vec<Vec<Strip>>, columns: usize) -> Vec<Vec<Strip>> {
    let count: usize = lines.iter().map(Vec::len).sum();
    let most = count.div_ceil(columns.max(1));
    let mut all: Vec<Vec<Strip>> = vec![Vec::new()];
    for family in lines {
        let is_full = all
            .last()
            .is_some_and(|own| own.len() + family.len() > most);
        if is_full && all.len() < columns && all.last().is_some_and(|own| !own.is_empty()) {
            all.push(Vec::new());
        }
        if let Some(own) = all.last_mut() {
            own.extend(family);
        }
    }
    all
}

/// How many columns of lines there is room for.
#[must_use]
pub fn columns_in(width: f32) -> usize {
    let one = u(TIERS as f32 * LEAST + (TIERS - 1) as f32 * ARROW);
    (((width + u(COLUMNS)) / (one + u(COLUMNS))) as usize).clamp(1, 3)
}

/// How much room a group has.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub width: f32,
    /// The lines are as high as lets all of them be seen at once, if they can be.
    pub height: f32,
    pub columns: usize,
}

/// How many lines the longest column of a group has.
fn longest(nodes: &[Node], columns: usize) -> usize {
    let shared = in_columns(lines(nodes), columns);
    shared.iter().map(Vec::len).max().unwrap_or(0)
}

/// The side of a group, in its colour, and everything in it. `act` is told which one was pressed, and `look` which one the mouse
/// or the focus is on.
pub fn group(
    tree: &Tree,
    group: &Group,
    space: Room,
    act: impl Fn(&mut Tree, i32) + Clone + 'static,
    look: impl Fn(&mut Tree, i32) + Clone + 'static,
) -> Element<Column> {
    let (width, columns) = (space.width, space.columns.max(1));
    let rows = longest(&group.nodes, columns).max(1) as f32;
    let head = if group.title.is_empty() { 0.0 } else { u(2.3) };
    let high = (space.height - head) / rows - u(BETWEEN);
    let high = if high < u(HIGH[0]) {
        // One has to scroll all the same, so that none of them need be small.
        u(ROOMY)
    } else {
        high.min(u(HIGH[1])).floor()
    };
    let room = (width - u(COLUMNS) * (columns - 1) as f32) / columns as f32;
    let wide = ((room - u(ARROW) * (TIERS - 1) as f32) / TIERS as f32).floor();
    let tint = group.tint;
    let cell = |strip: &Strip, at: usize| -> Child {
        match strip.cells[at] {
            Some(own) => {
                let node = &group.nodes[own];
                let size = Vec2::new(wide, high);
                let is_led = strip.is_led[at];
                one(tree, node, tint, size, is_led, act.clone(), look.clone()).into()
            }
            None => plain().min_size(wide, high).untouchable().into(),
        }
    };
    let line = |strip: &Strip| {
        let mut all = row().gap(0.0);
        for at in 0..TIERS {
            if at > 0 {
                let leads = strip.is_led[at] && strip.cells[at - 1].is_some();
                let is_held = strip.cells[at - 1].is_some_and(|before| {
                    matches!(
                        group.nodes[before].standing,
                        Standing::Held | Standing::Chosen
                    )
                });
                all = all.child(arrow(
                    high,
                    leads,
                    if is_held { tint } else { COLORS.dimmed() },
                ));
            }
            all = all.child(cell(strip, at));
        }
        let color = COLORS.dimmed();
        if strip.goes_on {
            // Down from the line above.
            let first = strip.cells.iter().position(Option::is_some);
            let aside = first.unwrap_or_default() as f32 * (wide + u(ARROW)) + u(1.0);
            all.draw(move |_, _, painter| {
                let room = painter.rect();
                let (x, y) = (room.min.x + aside, room.min.y);
                let from = Vec2::new(x, y - u(BETWEEN));
                painter
                    .canvas
                    .line(from, Vec2::new(x, y), theme::THIN * 1.6, color);
            })
        } else {
            all
        }
    };
    let shared = in_columns(lines(&group.nodes), columns);
    let shared = shared.into_iter().map(|own| {
        let lines: Vec<_> = own.iter().map(&line).collect();
        column().gap(u(BETWEEN)).children(lines)
    });
    let title = label(&group.title).style("Subheading").ink(tint);
    let title_line = column().gap(u(0.25)).expand_x().child(title).child(
        plain()
            .min_height(theme::THICK)
            .expand_x()
            .untouchable()
            .draw(move |_, _, painter| {
                let room = painter.rect();
                painter.canvas.fill_rect(room, tint);
            }),
    );
    let all = column().gap(u(0.5)).expand_x();
    let all = if group.title.is_empty() {
        all
    } else {
        all.child(title_line)
    };
    all.child(row().gap(u(COLUMNS)).children(shared))
}

/// What leads from one to the next.
fn arrow(high: f32, is_there: bool, color: Color) -> Element<Plain> {
    plain()
        .min_size(u(ARROW), high)
        .untouchable()
        .draw(move |_, _, painter| {
            if !is_there {
                return;
            }
            let room = painter.rect();
            let y = room.center().y;
            let thick = theme::THIN * 1.6;
            let end = Vec2::new(room.max.x - u(0.12), y);
            let canvas = &mut *painter.canvas;
            canvas.line(Vec2::new(room.min.x, y), end, thick, color);
            let back = u(0.34);
            let wings = [
                end + Vec2::new(-back, -back),
                end,
                end + Vec2::new(-back, back),
            ];
            canvas.polyline(&wings, thick, color);
        })
}

fn one(
    tree: &Tree,
    node: &Node,
    tint: Color,
    size: Vec2,
    is_led: bool,
    act: impl Fn(&mut Tree, i32) + 'static,
    look: impl Fn(&mut Tree, i32) + Clone + 'static,
) -> Element<ButtonBox> {
    let standing = node.standing;
    let row_id = node.growth.row;
    let words = match standing {
        Standing::Chosen => COLORS.highlight,
        Standing::Open => COLORS.text,
        Standing::Held => COLORS.text_2,
        Standing::Later => COLORS.dimmed(),
    };
    let faint = if standing == Standing::Later {
        120
    } else {
        255
    };
    // "Weapon Focus: Lightsaber" behind "Lightsaber" need not say that again.
    let short = node.name.split_once(':').filter(|_| is_led);
    let short = short.map_or(node.name.as_str(), |(first, _)| first);
    let side = (size.y - u(0.3)).min(u(PICTURE));
    let name = label(short)
        // Two lines of it have to fit.
        .style(if size.y < u(2.5) { "SmallNode" } else { "Node" })
        .ink(words)
        .wrap(Wrap::WordSmart)
        .max_lines(2)
        .shrink_to(0.7)
        .ellipsis()
        .expand_x()
        .align_y(Align::Center);
    let picture = well(tree, node.icon.as_deref(), side).tint(Color::WHITE.with_alpha(faint));
    let content = row()
        .gap(u(0.3))
        .untouchable()
        .child(plain().min_size(0.0, 0.0))
        .child(picture.align_y(Align::Center))
        .child(name)
        .child(plain());
    let state = match standing {
        Standing::Held => "known",
        Standing::Open => "can be chosen",
        Standing::Chosen => "chosen",
        Standing::Later => "not yet",
    };
    let tip = if node.note.is_empty() {
        format!("{} ({state})", node.name)
    } else {
        format!("{} ({state}): {}", node.name, node.note)
    };
    let again = look.clone();
    button_box(content)
        .style("Bare")
        .label(&node.name)
        .tooltip(&tip)
        .min_size(size.x, size.y)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let is_hot = painter.is_hovered();
            let (fill, line) = match standing {
                Standing::Chosen => (COLORS.chosen, COLORS.highlight),
                Standing::Held => (tint.with_alpha(if is_hot { 92 } else { 58 }), tint),
                Standing::Open if is_hot => (COLORS.over, COLORS.text),
                Standing::Open => (COLORS.cell, COLORS.text_2),
                Standing::Later if is_hot => (COLORS.over, Color::TRANSPARENT),
                Standing::Later => (COLORS.cell.with_alpha(110), Color::TRANSPARENT),
            };
            draw_box(painter.canvas, room, theme::ROUND, fill, line);
            if standing == Standing::Chosen {
                super::kit::ring(painter.canvas, room, theme::THICK, COLORS.highlight);
            }
            if standing == Standing::Held {
                // A tick in the corner: the colour alone would not say it to everyone.
                let at = Vec2::new(room.min.x + side + u(0.1), room.max.y - u(0.55));
                painter.canvas.fill_circle(at, u(0.5), COLORS.key);
                let tick = [
                    at + Vec2::new(-u(0.25), 0.0),
                    at + Vec2::new(-u(0.05), u(0.22)),
                    at + Vec2::new(u(0.28), -u(0.2)),
                ];
                painter
                    .canvas
                    .polyline(&tick, theme::THIN * 1.6, COLORS.text);
            }
            Looks::focus(painter, room);
        })
        .on(move |tree, _, _: &MouseEntered| look(tree, row_id))
        .on(move |tree, _, _: &FocusEntered| again(tree, row_id))
        .on_press(move |tree, _| act(tree, row_id))
}

/// What the colours and the signs of the board mean.
#[must_use]
pub fn key() -> Element<Row> {
    let one = |words: &str, color: Color, line: Color, fill: Color| {
        let sign = plain()
            .min_size(u(1.0), u(1.0))
            .align_y(Align::Center)
            .untouchable()
            .draw(move |_, _, painter| {
                let room = painter.rect();
                draw_box(painter.canvas, room, theme::ROUND, fill, line);
            });
        row().gap(u(0.4)).child(sign).child(
            label(words)
                .style("Faint")
                .ink(color)
                .align_y(Align::Center),
        )
    };
    let held = COLORS.line.with_alpha(90);
    row()
        .gap(u(1.3))
        .untouchable()
        .align_y(Align::Center)
        .child(one("Known", COLORS.text_2, COLORS.line, held))
        .child(one(
            "Can be chosen",
            COLORS.text,
            COLORS.text_2,
            COLORS.cell,
        ))
        .child(one(
            "Needs something first",
            COLORS.dimmed(),
            COLORS.line.with_alpha(70),
            COLORS.cell,
        ))
}

#[cfg(test)]
mod tests {
    use cotoroid_core::alignment::PowerSide;

    use super::*;

    fn node(row: i32, needs: &[i32]) -> Node {
        Node {
            growth: Growth {
                row,
                needs: needs.to_vec(),
                is_any: false,
                level: None,
                side: PowerSide::Neutral,
            },
            name: String::new(),
            icon: None,
            standing: Standing::Open,
            note: String::new(),
        }
    }

    #[test]
    fn a_long_chain_goes_on_below() {
        let nodes: Vec<_> = (0..5)
            .map(|at| {
                node(
                    at,
                    if at == 0 {
                        &[]
                    } else {
                        &[0, 1, 2, 3][..at as usize]
                    },
                )
            })
            .collect();
        let lines = lines(&nodes);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0][0].cells, [Some(0), Some(1), Some(2)]);
        assert_eq!(lines[0][1].cells, [Some(3), Some(4), None]);
        assert!(lines[0][1].goes_on && !lines[0][0].goes_on);
        assert_eq!(lines[0][1].is_led, [false, true, false]);
    }

    #[test]
    fn those_that_stand_alone_share_lines_after_the_chains() {
        let nodes = [node(1, &[]), node(2, &[]), node(3, &[2]), node(4, &[])];
        let lines = lines(&nodes);
        assert_eq!(lines[0][0].cells, [Some(1), Some(2), None]);
        assert_eq!(lines[1][0].cells, [Some(0), Some(3), None]);
        assert_eq!(lines[1][0].is_led, [false; 3]);
    }

    #[test]
    fn what_a_chain_branches_into_has_its_own_line_and_nothing_is_lost() {
        let nodes = [
            node(1, &[]),
            node(2, &[1]),
            node(3, &[2]),
            node(4, &[1]),
            node(5, &[4]),
        ];
        let lines = lines(&nodes);
        let shown: Vec<_> = lines
            .iter()
            .flatten()
            .flat_map(|strip| strip.cells.iter().flatten().copied())
            .collect();
        assert_eq!(shown.len(), nodes.len());
        assert_eq!(lines[0][1].cells, [None, Some(3), Some(4)]);
    }

    #[test]
    fn the_columns_have_about_as_much_each() {
        let nodes: Vec<_> = (0..14).map(|at| node(at, &[])).collect();
        let shared = in_columns(lines(&nodes), 3);
        let counts: Vec<_> = shared.iter().map(Vec::len).collect();
        assert_eq!(counts, [2, 2, 1]);
    }

    #[test]
    fn what_is_missing_is_named() {
        let mut growth = Growth {
            row: 3,
            needs: vec![1, 2],
            is_any: false,
            level: Some(8),
            side: PowerSide::Neutral,
        };
        let name = |row: i32| Some(format!("F{row}"));
        assert_eq!(
            missing(&growth, 4, |row| row == 1, name),
            "needs F2 and level 8"
        );
        assert_eq!(missing(&growth, 9, |_| false, name), "needs F1 and F2");
        growth.is_any = true;
        assert_eq!(missing(&growth, 9, |_| false, name), "needs F1 or F2");
        assert_eq!(missing(&growth, 4, |row| row == 1, name), "needs level 8");
        assert_eq!(
            missing(&growth, 9, |row| row == 1, name),
            "not at this level"
        );
    }
}
