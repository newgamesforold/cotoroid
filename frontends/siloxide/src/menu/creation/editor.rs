// SPDX-License-Identifier: GPL-3.0-or-later
//! The second step: the sections of the character in a list, whoever comes of it in the middle, and what the open section
//! has to choose from beside them, with the numbers of the character below.

use siloxide::ModelView;
use siloxide::app::System;
use siloxide::prelude::*;
use siloxide::ui::{MenuChosen, MenuItem, Style, TextSubmitted};

use super::build::{FEMALE, Section};
use super::parts::{self, Marks, signed};
use super::{
    Creation, change, code, copy_code, focus_section, get, go_to, play, randomise, recommend,
    save_preset, sections, stage, step_back, use_code,
};
use crate::menu::pad::uses_pad;
use crate::ui::theme::{SIZE, TEXT};

/// How close the view begins to a face: 1 would be as close as it gets.
const CLOSE: f32 = 0.85;
/// How long the difference of a number stays, and how long it takes to go, in seconds.
const STAY: f32 = 1.1;
const GO: f32 = 0.6;
/// How far the panel comes from the right, as a share of the window's width, and how fast.
const SLIDE: f32 = 0.22;
/// The first of the numbers in the menu of the codes that stand for one that was kept.
const PRESETS: i32 = 100;

pub fn page(tree: &mut Tree, size: Vec2) -> Element<Plain> {
    let margin = size.y * 0.03;
    let side = (size.x * 0.025).max(margin);
    let bar = SIZE * 2.5;
    let top = margin * 0.8;
    let body_top = top + bar + margin * 0.6;
    let foot = size.y - margin - bar;
    let body_bottom = foot - margin * 0.5;
    let rail = (size.x * 0.15)
        .clamp(SIZE * 6.5, SIZE * 11.0)
        .max(SIZE * 13.5);
    let width = (size.x * 0.34).clamp(SIZE * 15.0, SIZE * 27.0);
    let left = size.x - side - width;

    let seen_left = side + rail + margin * 0.5;
    let seen = Rect {
        min: Vec2::new(seen_left, body_top - margin * 0.3),
        max: Vec2::new(left - margin * 0.5, body_bottom),
    };
    let room = seen.size();
    if let Some(creation) = tree.resource_mut::<Creation>() {
        let lamp = [
            seen.center().x,
            seen.max.y - room.y * 0.075,
            (room.x * 0.3).min(room.y * 0.32),
            0.8,
        ];
        creation.stage.lamps = [lamp, [0.0; 4], [0.0; 4], [0.0; 4]];
    }
    let figure = stage::figure(None)
        .at(seen.min.x, seen.min.y, room.x, room.y)
        .then(|tree, node| {
            let view = tree.children(node).first().copied();
            if let Some(view) = view {
                tree.attach(view, Framing(None));
            }
        });

    let light = follow(
        |tree| get(tree, Creation::is_neutral),
        |_, is_neutral| {
            let name = if *is_neutral { "neutral" } else { "stage" };
            button(&format!("Lighting: {name}"))
                .style("Choice")
                .name("light")
                .on_press(|tree, _| {
                    if let Some(creation) = tree.resource_mut::<Creation>() {
                        creation.is_neutral = Some(!creation.is_neutral());
                    }
                })
        },
    );
    let light_width = SIZE * 11.0;
    let play_width = width.min(SIZE * 22.0);
    let play_left = size.x - side - play_width;
    plain()
        .mouse(MouseFilter::Ignore)
        .child(figure)
        .child(
            follow(state, |tree, _| head(tree))
                .at(side, top, size.x - side * 2.0, bar)
                .mouse(MouseFilter::Ignore),
        )
        .child(follow(state, |tree, _| list(tree)).at(side, body_top, rail, body_bottom - body_top))
        .child(light.at(
            seen.center().x - light_width * 0.5,
            seen.max.y - SIZE * 2.0,
            light_width,
            SIZE * 2.1,
        ))
        .child(
            follow(uses_pad, |_, is_pad| {
                label(if *is_pad {
                    "Right stick to turn and zoom"
                } else {
                    "Drag or Q / E to turn  ·  Wheel to zoom"
                })
                .style("Faint")
                .text_align(Align::Center)
            })
            .at(seen.min.x, foot + bar * 0.25, room.x, bar),
        )
        .child(
            panel()
                .child(choices(width - SIZE * 2.6))
                .style("Frame")
                .name("choices")
                .at(left, body_top, width, body_bottom - body_top)
                .then(move |tree, node| slide(tree, node, size.x * 0.04)),
        )
        .child(
            follow(uses_pad, |_, is_pad| {
                label(if *is_pad {
                    "B  Back    LB / RB  Section    X  Recommended    Start  Play"
                } else {
                    "Esc  Back    Tab  Next section    R  Recommended"
                })
                .style("Faint")
                .name("keys")
            })
            .at(side, foot + bar * 0.25, size.x * 0.3, bar),
        )
        .child(
            follow(issue, |_, issue| {
                label(issue)
                    .name("issue")
                    .style("SmallError")
                    .wrap(Wrap::WordSmart)
                    .text_align(Align::End)
            })
            .at(size.x * 0.32, foot, play_left - size.x * 0.32 - SIZE, bar),
        )
        .child(
            follow(
                |tree| (play_text(tree), issue(tree).is_empty()),
                |_, (text, is_ready)| {
                    button(text)
                        .name("play")
                        .style("Primary")
                        .disabled(!is_ready)
                        .on_press(|tree, _| play(tree))
                },
            )
            .at(play_left, foot, play_width, bar),
        )
}

/// What most of the page depends on.
fn state(tree: &Tree) -> (u64, u64) {
    get(tree, |creation| (creation.changes, creation.typed))
}

/// Let the panel come in from the side.
fn slide(tree: &mut Tree, panel: NodeId, from: f32) {
    tree.tween(
        panel,
        Tween::new()
            .then(SLIDE, Ease::CubicOut, move |tree, panel, share| {
                let tint = Color::WHITE.with_alpha((share * 255.0) as u8);
                tree.shift(panel, Vec2::new(from * (1.0 - share), 0.0), tint);
            })
            .decorative(),
    );
}

fn play_text(tree: &Tree) -> String {
    let name = get(tree, |creation| creation.build.full_name());
    if name.is_empty() {
        "Play".to_owned()
    } else {
        format!("Play as {name}")
    }
}

/// Why the character cannot be played.
fn issue(tree: &Tree) -> String {
    get(tree, |creation| {
        let issues = &creation.build.view().issues;
        match issues.as_slice() {
            [] => String::new(),
            [only] => only.clone(),
            [first, more @ ..] => format!("{first}  (and {} more)", more.len()),
        }
    })
}

/// The line at the top: back, what this is, and what can be done with all of it at once.
fn head(tree: &mut Tree) -> Element<Row> {
    let (who, is_custom) = get(tree, |creation| {
        let build = &creation.build;
        let gender = if build.gender() == FEMALE {
            "Female"
        } else {
            "Male"
        };
        let who = format!("‹  {} · {gender}", build.class_name());
        (who, build.is_any_custom())
    });
    let (state, style) = if is_custom {
        ("CUSTOM BUILD", "SmallGold")
    } else {
        ("RECOMMENDED BUILD", "Faint")
    };
    let chance = [
        MenuItem::new("Everything", 0),
        MenuItem::new("Look only (portrait and name)", 1),
    ];
    let mut codes = vec![
        MenuItem::new("Copy build code", 0),
        MenuItem::new("Paste build code…", 1),
        MenuItem::new("Save as preset", 2),
    ];
    let presets = code::presets(tree);
    if !presets.is_empty() {
        codes.push(MenuItem {
            text: "Presets".to_owned(),
            ..MenuItem::separator()
        });
        let all = presets.iter().zip(PRESETS..);
        codes.extend(all.map(|(preset, id)| MenuItem::new(&format!("Load  {}", preset.name), id)));
    }
    row()
        .gap(0.6 * SIZE)
        .child(
            button(&who)
                .style("Choice")
                .name("back")
                .min_width(13.0 * SIZE)
                .on_press(|tree, _| step_back(tree)),
        )
        .child(
            label(state)
                .name("state")
                .style(style)
                .expand_x()
                .align_y(Align::Center),
        )
        .child(
            menu_button("Randomise ▾", chance)
                .style("Choice")
                .name("randomise")
                .min_width(9.0 * SIZE)
                .on(|tree, _, MenuChosen(id): &MenuChosen| randomise(tree, *id == 0)),
        )
        .child(
            menu_button("Build code ▾", codes)
                .style("Choice")
                .name("code")
                .min_width(9.5 * SIZE)
                .on(|tree, _, MenuChosen(id): &MenuChosen| match *id {
                    0 => copy_code(tree),
                    1 => ask_for_code(tree),
                    2 => save_preset(tree),
                    id => load_preset(tree, id - PRESETS),
                }),
        )
}

fn load_preset(tree: &mut Tree, at: i32) {
    let presets = code::presets(tree);
    let preset = usize::try_from(at).ok().and_then(|at| presets.get(at));
    if let Some(preset) = preset
        && let Err(problem) = use_code(tree, &preset.code)
    {
        change(tree, |creation| creation.note = problem);
    }
}

fn ask_for_code(tree: &mut Tree) {
    let copied = tree
        .resource::<System>()
        .and_then(|system| system.clipboard().text())
        .unwrap_or_default();
    let field = line_edit()
        .text(copied.trim())
        .placeholder("KCC1-...")
        .name("pasted code")
        .label("Build code")
        .expand_x()
        .on(|tree, field, _: &TextSubmitted| take_code(tree, field));
    let problem = label("")
        .name("code problem")
        .style("SmallError")
        .wrap(Wrap::WordSmart);
    let content = column()
        .gap(0.5 * SIZE)
        .expand_x()
        .child(field)
        .child(problem)
        .child(
            button("Use code")
                .style("Primary")
                .align_x(Align::End)
                .on_press(|tree, _| {
                    let root = tree.root();
                    if let Some(field) = tree.find_anywhere(root, "pasted code") {
                        take_code(tree, field);
                    }
                }),
        );
    let window = dialog("Paste a build code")
        .child(content)
        .confirm("Cancel")
        .width(29.0 * SIZE)
        .on_confirm(|tree, _| focus_section(tree))
        .open(tree);
    if let Some(creation) = tree.resource_mut::<Creation>() {
        creation.code_window = Some(window);
    }
}

/// Take what is in the field, and close its window if that is a code. Otherwise say below it what is wrong.
fn take_code(tree: &mut Tree, field: NodeId) {
    let text = tree
        .get::<LineEdit>(field)
        .map(|field| field.text().to_owned())
        .unwrap_or_default();
    let root = tree.root();
    match use_code(tree, &text) {
        Ok(()) => {
            let window = tree.resource_mut::<Creation>();
            if let Some(window) = window.and_then(|creation| creation.code_window.take()) {
                tree.close_popup(window);
            }
            focus_section(tree);
        }
        Err(problem) => {
            if let Some(node) = tree.find_anywhere(root, "code problem")
                && let Some(label) = tree.get_mut::<Label>(node)
            {
                label.text = problem;
            }
        }
    }
}

/// The sections, one below the other.
fn list(tree: &mut Tree) -> Element<Column> {
    let marks = get(tree, |creation| {
        let build = &creation.build;
        let marks = Section::ALL.map(|section| {
            let marks = Marks {
                is_open: section == creation.section,
                is_custom: build.is_custom(section),
                is_incomplete: build.is_incomplete(section),
                is_locked: build.is_locked(section),
            };
            (section, marks)
        });
        marks.to_vec()
    });
    column()
        .gap(0.25 * SIZE)
        .children(marks.into_iter().map(|(section, marks)| {
            parts::entry(section, marks)
                .min_height(2.7 * SIZE)
                .expand_x()
                .on_press(move |tree, _| {
                    go_to(tree, section);
                    focus_section(tree);
                })
        }))
}

/// The panel with what the open section has to choose from.
fn choices(width: f32) -> Element<Column> {
    let section = |tree: &Tree| tree.resource::<Creation>().map(|creation| creation.section);
    let top = follow(state, move |tree, _| {
        let known = tree.resource::<Creation>().map(|creation| {
            let (section, build) = (creation.section, &creation.build);
            let help = sections::help(section, build.view());
            let (is_custom, is_locked) = (build.is_custom(section), build.is_locked(section));
            (section, help, is_custom, is_locked)
        });
        let Some((section, help, is_custom, is_locked)) = known else {
            return column();
        };
        let mut line = row().gap(0.5 * SIZE).child(
            label(section.title())
                .uppercase()
                .style("Heading")
                .look(Style::new().size(1.4 * SIZE))
                .expand_x(),
        );
        if section != Section::Summary {
            line = line
                .child(
                    button("Recommended")
                        .style("Choice")
                        .name("recommended")
                        .tooltip("Put this section back to the recommended build (R).")
                        .disabled(!is_custom)
                        .on_press(|tree, _| recommend(tree)),
                )
                .child(
                    button("Lock")
                        .style("Choice")
                        .name("lock")
                        .tooltip("A locked section is never changed by Randomise.")
                        .toggle()
                        .on_if(is_locked)
                        .on_press(move |tree, _| {
                            change(tree, |creation| creation.build.lock(section, !is_locked));
                        }),
                );
        }
        let help = label(&help).style("SettingHelp").wrap(Wrap::WordSmart);
        column().gap(0.5 * SIZE).child(line).child(help)
    });
    let note = follow(
        |tree| get(tree, |creation| creation.note.clone()),
        |_, note| -> Child {
            if note.is_empty() {
                return plain().into();
            }
            label(note)
                .name("note")
                .style("SettingWarning")
                .wrap(Wrap::WordSmart)
                .into()
        },
    );
    // Each section has a place of its own, from which it is scrolled.
    let scrolled = follow(section, move |_, section| {
        let name = section.map_or("", Section::title);
        scroll_down()
            .child(content(width).expand_x())
            .name(name)
            .expand()
    });
    column()
        .gap(0.5 * SIZE)
        .child(top)
        .child(separator(Axis::X))
        .child(scrolled.expand())
        .child(note)
        .child(separator(Axis::X))
        .child(label("Your character").uppercase().style("SettingHelp"))
        .child(numbers())
}

/// What the open section has to choose from.
fn content(width: f32) -> Element<Follow> {
    follow(
        |tree| get(tree, |creation| creation.changes),
        move |tree, _| sections::content(tree, width),
    )
}

/// The numbers of the character. One that changes says for a moment by how much.
fn numbers() -> Element<Grid> {
    let names = sections::sheet(&super::view::Sheet::default());
    let cells = names.into_iter().enumerate().flat_map(|(at, (name, ..))| {
        let title: Child = label(name).style("SettingHelp").into();
        let value: Child = row()
            .gap(0.25 * SIZE)
            .expand_x()
            .child(
                label("")
                    .look(Style::new().text(TEXT))
                    .name(&format!("sheet {name}")),
            )
            .child(label("").style("Faint").name("difference"))
            .behavior(Number { at, shown: None })
            .into();
        [title, value]
    });
    grid(6)
        .with(|grid| grid.gap = [Some(0.5 * SIZE), Some(0.15 * SIZE)])
        .expand_x()
        .children(cells.collect::<Vec<_>>())
}

/// Shows one of the numbers.
#[derive(Debug)]
struct Number {
    at: usize,
    shown: Option<i32>,
}

impl Behavior for Number {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let now = tree.resource::<Creation>().and_then(|creation| {
            let sheet = sections::sheet(&creation.build.view().sheet);
            sheet.get(self.at).copied()
        });
        let Some((_, now, has_sign)) = now else {
            return;
        };
        if self.shown == Some(now) {
            return;
        }
        let before = self.shown.replace(now);
        let parts: Vec<NodeId> = tree.children(node).to_vec();
        let [value, difference] = parts[..] else {
            return;
        };
        if let Some(label) = tree.get_mut::<Label>(value) {
            label.text = if has_sign {
                signed(now)
            } else {
                now.to_string()
            };
        }
        let Some(by) = before.map(|before| now - before) else {
            return;
        };
        if let Some(label) = tree.get_mut::<Label>(difference) {
            label.text = signed(by);
        }
        let color = sections::color_of(by);
        tree.tween(
            difference,
            Tween::new()
                .then(STAY, Ease::Linear, move |tree, node, _| {
                    tree.shift(node, Vec2::ZERO, color);
                })
                .then(GO, Ease::Linear, move |tree, node, share| {
                    let alpha = ((1.0 - share) * 255.0) as u8;
                    tree.shift(node, Vec2::ZERO, color.with_alpha(alpha));
                }),
        );
    }
}

/// Looks at the face while that is what is chosen, and otherwise at all of the figure.
#[derive(Debug)]
struct Framing(Option<bool>);

impl Behavior for Framing {
    fn process(&mut self, tree: &mut Tree, view: NodeId, _: f32) {
        let wanted = get(tree, Creation::shows_head);
        if self.0 != Some(wanted) {
            self.0 = Some(wanted);
            if let Some(view) = tree.get_mut::<ModelView>(view) {
                view.zoom = if wanted { CLOSE } else { 0.0 };
            }
        }
    }
}
