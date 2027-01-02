// SPDX-License-Identifier: GPL-3.0-or-later
//! The second step: the sections of the character in a list, whoever comes of it in the middle, and what the open section
//! has to choose from beside them, with the numbers of the character below.

use siloxide::ModelView;
use siloxide::app::System;
use siloxide::prelude::*;
use siloxide::ui::{MenuChosen, MenuItem, Style, TextSubmitted};

use super::build::{FEMALE, Section};
use super::parts::{self, Marks, signed};
use super::sections::NARROW;
use super::{
    Creation, beside, change, code, copy_code, focus_section, get, go_to, keys, play, randomise,
    recommend, save_preset, sections, stage, standing, step_back, use_code,
};
use crate::menu::pad::uses_pad;
use crate::ui::bay::{Around, EDGE, Frame, GAP, Put, Side, Spot, around};
use crate::ui::kit::u;
use crate::ui::level_up::flat;
use crate::ui::page::between_strips;
use crate::ui::theme::{COLORS, SIZE};

/// How close the view begins to a face: 1 would be as close as it gets.
const CLOSE: f32 = 0.85;
/// How long the difference of a number stays, and how long it takes to go, in seconds.
const STAY: f32 = 1.1;
const GO: f32 = 0.6;
/// The first of the numbers in the menu of the codes that stand for one that was kept.
const PRESETS: i32 = 100;
/// The list of the sections and the numbers below it, and the same where there is little room.
const LEFT: [f32; 2] = [17.4, 24.6];
const LEFT_TIGHT: [f32; 2] = [15.0, 10.0];
/// Under the character there is the light's button and how to turn them.
const UNDER: f32 = 4.6;

/// The part of the left side, which has other shares where there is little room.
fn left(at: usize, window: Vec2) -> Spot {
    let is_tight = Frame::of(window).is_tight();
    beside(Side::Left, if is_tight { &LEFT_TIGHT } else { &LEFT }, at)
}

pub fn page(window: Vec2) -> Element<Plain> {
    let sheet = follow(without_bay, move |_, section| {
        let body = match *section {
            Some(section) => board(window, section),
            None => beside_bay(window),
        };
        body.expand().name("sheet")
    });
    let head = row().align_y(Align::Center).child(
        follow(state, |tree, _| head(tree))
            .expand_x()
            .align_y(Align::Center),
    );
    plain()
        .mouse(MouseFilter::Ignore)
        .child(between_strips(head, foot(), plain(), around()))
        .child(sheet.fill().mouse(MouseFilter::Ignore))
}

/// The section for which the character makes room: the feats, and where there is little room also the abilities and skills.
fn without_bay(tree: &Tree) -> Option<Section> {
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let section = get(tree, |creation| Some(creation.section))?;
    let is_wide = match section {
        Section::Feats => true,
        Section::Abilities | Section::Skills => is_tight,
        Section::Appearance | Section::Name | Section::Summary => false,
    };
    is_wide.then_some(section)
}

/// How far the bay is moved to the side.
pub fn shift(tree: &Tree) -> f32 {
    let is_editor = tree
        .resource::<Creation>()
        .is_some_and(|creation| creation.step == super::Step::Editor);
    if is_editor && without_bay(tree).is_some() {
        Frame::of(tree.ui_size()).gone()
    } else {
        0.0
    }
}

/// The list of the sections, and the numbers below it with what is told about the last thing that one has looked at.
fn left_side(list_at: &Spot, numbers_at: &Spot) -> [Element<Panel>; 2] {
    let told = follow(
        |tree| {
            let is_tight = Frame::of(tree.ui_size()).is_tight();
            get(tree, |creation| Some(creation.section)).filter(|_| !is_tight)
        },
        |_, section| -> Child {
            match section.and_then(sections::about) {
                Some(text) => column()
                    .gap(u(0.5))
                    .expand()
                    .child(separator(Axis::X))
                    .child(scroll_down().expand().child(text.expand_x()))
                    .into(),
                None => plain().into(),
            }
        },
    );
    let numbers = column()
        .gap(u(0.5))
        .expand()
        .child(label("Your character").style("Caption"))
        .child(numbers())
        .child(told.expand());
    [
        list_at.panel("Sheet", u(0.7), follow(state, |tree, _| list(tree))),
        numbers_at.panel("Sheet", u(0.7), numbers),
    ]
}

/// The character in the bay, between the sections and what there is to choose.
fn beside_bay(window: Vec2) -> Element<Around> {
    let right = beside(Side::Right, &[1.0], 0);
    let pad = u(0.7);
    // What the panel has room for, for the portraits.
    let width = right.place(window).size().x - right.lost(window)[0] - 2.0 * pad - u(1.0);
    let (list_at, numbers_at) = (left(0, window), left(1, window));
    // The view goes down to the strip, so that a close-up is not cut off above the buttons.
    let stand = standing();
    let figure = stage::figure(u(UNDER) / stand.place(window).size().y).then(|tree, node| {
        let view = tree.children(node).first().copied();
        if let Some(view) = view {
            tree.attach(view, Framing(None));
        }
    });
    let [list, numbers] = left_side(&list_at, &numbers_at);
    around()
        .put(&stand, figure)
        .put(&list_at, list)
        .put(&numbers_at, numbers)
        .put(&under(), turning())
        .put(
            &right,
            right
                .panel("Sheet", pad, choices([width, 0.0]))
                .name("choices"),
        )
}

/// What needs the place of the character too: the feats, and where there is little room the abilities and skills.
fn board(window: Vec2, section: Section) -> Element<Around> {
    let pad = u(0.7);
    let is_tight = Frame::of(window).is_tight();
    // Where there is little room, a feat is told about under the board. Otherwise that stands at the left.
    let is_told = is_tight && section == Section::Feats;
    let (wide, below) = match (is_tight, is_told) {
        (true, true) => (19.0, 6.4 + GAP),
        (true, false) => (19.0, 0.0),
        _ => (21.0, 0.0),
    };
    let shares: &'static [f32] = if is_tight { &LEFT_TIGHT } else { &LEFT };
    let side = |at: usize| {
        flat(
            move |frame| {
                let [top, bottom] = frame.part(shares, at);
                let left = frame.left + frame.margin();
                [left, top, left + u(wide), bottom]
            },
            [at == 0, false, false, at == 1],
        )
    };
    let (list_at, numbers_at) = (side(0), side(1));
    let edge = move |frame: &Frame| frame.left + frame.margin() + u(wide + GAP);
    let board_at = flat(
        move |frame| {
            let right = frame.right - frame.margin();
            [edge(frame), frame.top(), right, frame.foot() - u(below)]
        },
        [false, true, !is_told, false],
    );
    let size = board_at.place(window).size();
    let room = [
        size.x - 2.0 * pad - u(1.4),
        size.y - 2.0 * pad - u(if is_tight { 5.6 } else { 5.4 }),
    ];
    let [list, numbers] = left_side(&list_at, &numbers_at);
    let mut all = around().put(&list_at, list).put(&numbers_at, numbers).put(
        &board_at,
        board_at.panel("Sheet", pad, choices(room)).name("choices"),
    );
    if is_told && let Some(text) = sections::about(section) {
        let about_at = flat(
            move |frame| {
                let right = frame.right - frame.margin();
                let top = frame.foot() - u(below - GAP);
                [edge(frame), top, right, frame.foot()]
            },
            [false, false, true, false],
        );
        let text = scroll_down().expand().child(text.expand_x());
        all = all.put(&about_at, about_at.panel("Sheet", pad, text));
    }
    all
}

/// The place under the character.
fn under() -> Spot {
    Spot::straight(|frame| {
        let middle = frame.middle().x;
        // As wide as the bay is down there.
        let bay = middle - frame.left_at(EDGE, 0.0, frame.foot());
        let half = bay.min(0.19 * frame.height());
        Rect {
            min: Vec2::new(middle - half, frame.foot() - u(UNDER - 0.2)),
            max: Vec2::new(middle + half, frame.foot()),
        }
    })
}

/// The light on the figure, and how it is turned.
fn turning() -> Element<Column> {
    let light = follow(
        |tree| get(tree, Creation::is_neutral),
        |_, is_neutral| {
            let name = if *is_neutral { "neutral" } else { "stage" };
            button(&format!("Lighting: {name}"))
                .style("SmallButton")
                .name("light")
                .on_press(|tree, _| {
                    if let Some(creation) = tree.resource_mut::<Creation>() {
                        creation.is_neutral = Some(!creation.is_neutral());
                    }
                })
        },
    );
    let how = follow(uses_pad, |_, is_pad| {
        label(if *is_pad {
            "Right stick to turn and zoom"
        } else {
            "Drag or Q / E to turn, wheel to zoom"
        })
        .style("Faint")
        .wrap(Wrap::WordSmart)
        .text_align(Align::Center)
    });
    column()
        .gap(u(0.3))
        .child(row().align_x(Align::Center).child(light))
        // On a close-up it lies over the clothes.
        .child(panel().style("Plate").expand_x().child(how.expand_x()))
}

/// The keys, why the character cannot be played, and the button that begins.
fn foot() -> Element<Row> {
    let hints = follow(uses_pad, |_, is_pad| {
        if *is_pad {
            keys(&[
                ("B", "Back"),
                ("LB / RB", "Section"),
                ("X", "Recommended"),
                ("Start", "Play"),
            ])
        } else {
            keys(&[
                ("Esc", "Back"),
                ("Tab", "Next section"),
                ("R", "Recommended"),
            ])
        }
    });
    let why = follow(issue, |_, issue| {
        label(issue)
            .name("issue")
            .style("SmallError")
            .wrap(Wrap::WordSmart)
            .max_lines(2)
            .text_align(Align::End)
            .align_y(Align::Center)
    });
    let play = follow(
        |tree| (play_text(tree), issue(tree).is_empty()),
        |_, (text, is_ready)| {
            button(text)
                .name("play")
                .style("Primary")
                .disabled(!is_ready)
                .min_width(u(15.0))
                .on_press(|tree, _| play(tree))
        },
    );
    row()
        .gap(u(0.8))
        .align_y(Align::Center)
        .child(hints)
        .child(why.expand_x())
        .child(play)
}

/// What most of the page depends on.
fn state(tree: &Tree) -> (u64, u64) {
    get(tree, |creation| (creation.changes, creation.typed))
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
        ("Custom build", "Strong")
    } else {
        ("Recommended build", "Faint")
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
fn list(tree: &mut Tree) -> Element<Scroll> {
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
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let (height, gap) = if is_tight { (2.1, 0.2) } else { (2.3, 0.3) };
    let entries = marks.into_iter().map(|(section, marks)| {
        parts::entry(section, marks)
            .min_height(u(height))
            .expand_x()
            .on_press(move |tree, _| {
                go_to(tree, section);
                focus_section(tree);
            })
    });
    scroll_down()
        .name("sections")
        .expand()
        .child(column().gap(u(gap)).expand_x().children(entries))
}

/// The panel with what the open section has to choose from.
fn choices(room: [f32; 2]) -> Element<Column> {
    let width = room[0];
    let section = |tree: &Tree| tree.resource::<Creation>().map(|creation| creation.section);
    let top = follow(state, move |tree, _| {
        let known = tree.resource::<Creation>().map(|creation| {
            let (section, build) = (creation.section, &creation.build);
            let help = sections::help(section);
            let (is_custom, is_locked) = (build.is_custom(section), build.is_locked(section));
            (section, help, is_custom, is_locked)
        });
        let Some((section, help, is_custom, is_locked)) = known else {
            return column();
        };
        let title = label(section.title())
            .style("Item")
            .ellipsis()
            .align_y(Align::Center)
            .expand_x();
        let mut buttons = row().gap(u(0.4)).align_x(Align::End);
        if section != Section::Summary {
            buttons = buttons
                .child(
                    button("Recommended")
                        .style("SmallButton")
                        .name("recommended")
                        .tooltip("Put this section back to the recommended build (R).")
                        .disabled(!is_custom)
                        .on_press(|tree, _| recommend(tree)),
                )
                .child(
                    button("Lock")
                        .style("SmallButton")
                        .name("lock")
                        .tooltip("A locked section is never changed by Randomise.")
                        .toggle()
                        .on_if(is_locked)
                        .on_press(move |tree, _| {
                            change(tree, |creation| creation.build.lock(section, !is_locked));
                        }),
                );
        }
        let help = label(help).style("SettingHelp").wrap(Wrap::WordSmart);
        // Where there is little room the buttons have a line of their own, under the title.
        let head: Child = if width < NARROW {
            column().gap(u(0.3)).child(title).child(buttons).into()
        } else {
            row().gap(u(0.4)).child(title).child(buttons).into()
        };
        let help: Child = if section == Section::Feats {
            let is_tight = Frame::of(tree.ui_size()).is_tight();
            let count = get(tree, |creation| {
                Some(sections::feats_head(&creation.build, is_tight))
            });
            row()
                .gap(u(1.0))
                .child(help.expand_x().align_y(Align::Center))
                .child(count.unwrap_or_else(row))
                .into()
        } else {
            help.into()
        };
        column().gap(u(0.5)).child(head).child(help)
    });
    let note = follow(
        |tree| get(tree, |creation| creation.note.clone()),
        |_, note| -> Child {
            if note.is_empty() {
                return plain().into();
            }
            label(note)
                .name("note")
                .style("Faint")
                .wrap(Wrap::WordSmart)
                .into()
        },
    );
    // Each section has a place of its own, from which it is scrolled.
    let scrolled = follow(section, move |_, section| {
        let name = section.map_or("", Section::title);
        scroll_down()
            .child(content(room).expand_x())
            .name(name)
            .expand()
    });
    column()
        .gap(u(0.6))
        .child(top)
        .child(separator(Axis::X))
        .child(scrolled.expand())
        .child(note)
}

/// What the open section has to choose from.
fn content(room: [f32; 2]) -> Element<Follow> {
    follow(
        |tree| get(tree, |creation| creation.changes),
        move |tree, _| sections::content(tree, room),
    )
}

/// The numbers of the character. One that changes says for a moment by how much.
fn numbers() -> Element<Grid> {
    let names = sections::sheet(&super::view::Sheet::default());
    let cells = names.into_iter().enumerate().flat_map(|(at, (name, ..))| {
        let title: Child = label(name).style("SettingHelp").into();
        let value: Child = row()
            .gap(u(0.25))
            .expand_x()
            .child(
                label("")
                    .look(Style::new().text(COLORS.text))
                    .name(&format!("sheet {name}")),
            )
            .child(label("").style("Faint").name("difference"))
            .behavior(Number { at, shown: None })
            .into();
        [title, value]
    });
    grid(4)
        .with(|grid| grid.gap = [Some(u(0.5)), Some(u(0.15))])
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
