// SPDX-License-Identifier: GPL-3.0-or-later
//! What each section of the editor has to choose from.

use std::collections::BTreeMap;

use siloxide::prelude::*;
use siloxide::ui::{FocusEntered, MouseEntered};

use super::build::{Build, FEMALE, Section};
use super::parts::{self, PERMANENT, list_name, signed, tidy};
use super::view::{Sheet, Skill};
use super::{Creation, change, focus_section, get, go_to, icon, icon_file};
use crate::ui::arrows::{arrow, between};
use crate::ui::bay::Frame;
use crate::ui::kit::{Ink, u};
use crate::ui::level_up::packed;
use crate::ui::lineage::{self, Group, Node, Standing};
use crate::ui::section_title;
use crate::ui::theme::{COLORS, SIZE};

pub const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];
const SHORT: [&str; 6] = ["STR", "DEX", "CON", "INT", "WIS", "CHA"];
/// In a column narrower than this, a row of numbers has its name on a line of its own.
pub const NARROW: f32 = 21.0 * SIZE;
/// A column wider than this has the place of the character too, but is not high.
const WIDE: f32 = 36.0 * SIZE;
/// How many letters each part of a name can have.
const LONGEST_NAME: usize = 32;

/// The numbers of the finished character with their names, and whether each is written with its sign.
#[must_use]
pub fn sheet(sheet: &Sheet) -> [(&'static str, i32, bool); 9] {
    let [fortitude, reflex, will] = sheet.saves;
    [
        ("Vitality", sheet.vitality, false),
        ("Defence", sheet.defence, false),
        ("Force points", sheet.force_points, false),
        ("Melee attack", sheet.melee_attack, true),
        ("Ranged attack", sheet.ranged_attack, true),
        ("Base attack", sheet.base_attack, true),
        ("Fortitude", fortitude, true),
        ("Reflex", reflex, true),
        ("Will", will, true),
    ]
}

#[must_use]
pub fn help(section: Section) -> &'static str {
    match section {
        Section::Appearance => {
            "Your portrait picks your face and your body build for the class. It cannot be changed later."
        }
        Section::Abilities => {
            "Every two points of a score raise its modifier. Intelligence sets your skill points."
        }
        Section::Skills => "Points you leave unspent are kept for your next level.",
        Section::Feats => "Each line leads from the left to the right.",
        Section::Name => {
            "The name conversations use. A die draws one from the game's own name lists."
        }
        Section::Summary => {
            "Your whole build. Class, gender, portrait and name cannot be changed later."
        }
    }
}

/// What there is to choose, in a column of this width and height.
pub fn content(tree: &mut Tree, [width, height]: [f32; 2]) -> Element<Column> {
    let Some(creation) = tree.resource::<Creation>() else {
        return column();
    };
    let (section, build) = (creation.section, &creation.build);
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let mut all = match section {
        Section::Appearance => appearance(tree, build, width),
        Section::Abilities => abilities(build, width),
        Section::Skills => skills(build, width),
        Section::Feats => feats(tree, build, [width, height]),
        Section::Name => name(build),
        Section::Summary => summary(build),
    };
    // Otherwise it stands below the numbers of the character.
    if is_tight
        && section != Section::Feats
        && let Some(text) = about(section)
    {
        all = all.child(separator(Axis::X)).child(text);
    }
    all.gap(0.4 * SIZE).expand_x()
}

/// What is told about the ability or the skill that one has looked at last.
pub fn about(section: Section) -> Option<Element<Follow>> {
    match section {
        Section::Abilities => Some(detail(|creation, row| {
            let at = row.and_then(|row| usize::try_from(row).ok());
            about_ability(&creation.build, at.unwrap_or_default())
        })),
        Section::Skills => Some(detail(|creation, row| {
            let view = creation.build.view();
            let own = row.and_then(|row| view.skill(row));
            let skill = own.or_else(|| view.skills.first());
            skill.map_or_else(String::new, |skill| {
                format!("{}\n{}", skill.name, packed(&tidy(&skill.description)))
            })
        })),
        Section::Feats => Some(detail(|creation, row| {
            let view = creation.build.view();
            let Some(row) = row.or_else(|| view.chosen_feats.first().copied()) else {
                return String::new();
            };
            let (name, text) = creation.build.about_feat(row);
            format!("{name}\n{}", packed(&tidy(&text)))
        })),
        Section::Appearance | Section::Name | Section::Summary => None,
    }
}

fn heading(text: &str) -> Element<Label> {
    label(text).style("Caption")
}

/// The explanation of what the player has looked at last, below what there is to choose.
fn detail(explain: impl Fn(&Creation, Option<i32>) -> String + 'static) -> Element<Follow> {
    follow(
        move |tree| {
            get(tree, |creation| {
                explain(creation, creation.looked_at.get(&creation.section).copied())
            })
        },
        |_, text| {
            label(text)
                .style("Second")
                .name("detail")
                .wrap(Wrap::WordSmart)
        },
    )
}

/// Explain a row whenever the mouse or the focus gets to the widget.
fn explaining<W: Widget>(widget: Element<W>, row: i32) -> Element<W> {
    widget
        .on(move |tree, _, _: &MouseEntered| look_at(tree, row))
        .on(move |tree, _, _: &FocusEntered| look_at(tree, row))
}

fn look_at(tree: &mut Tree, row: i32) {
    if let Some(creation) = tree.resource_mut::<Creation>() {
        creation.looked_at.insert(creation.section, row);
    }
}

/// A number between an arrow that takes from it and one that adds to it.
fn stepper(
    name: &str,
    row: i32,
    (number, is_changed): (i32, bool),
    can: [bool; 2],
    act: impl Fn(&mut Tree, i32) + Copy + 'static,
) -> Element<Row> {
    let step = |is_more: bool| {
        let (way, tip, by) = if is_more {
            ("raise", "Raise", 1)
        } else {
            ("lower", "Lower", -1)
        };
        let own = arrow(is_more)
            .name(&format!("{way} {row}"))
            .label(&format!("{way} {name}"))
            .tooltip(&format!("{tip} {name}"))
            .disabled(!can[usize::from(is_more)])
            .on_press(move |tree, _| act(tree, by));
        explaining(own, row)
    };
    between(step(false), &number.to_string(), is_changed, step(true))
}

/// A line with something to spend points on.
fn line(row: i32, content: Element<Row>) -> Element<Panel> {
    let line = panel()
        .style("Entry")
        .expand_x()
        .child(content.gap(u(0.5)).expand_x());
    explaining(line, row)
}

/// What the columns of numbers are.
fn columns(parts: &[(&str, f32, Align)]) -> Element<Row> {
    let parts = parts.iter().map(|(name, width, side)| {
        label(name)
            .style("Caption")
            .text_align(*side)
            .min_width(u(*width))
            .align_y(Align::End)
    });
    row().gap(u(0.5)).expand_x().child(spacer()).children(parts)
}

/// How wide a number between its arrows is, with the frame of its line.
const STEPPER: f32 = 9.9;

fn points(text: &str, left: i32) -> Element<Label> {
    let style = match left {
        ..0 => "Error",
        0 => "Ordinary",
        _ => "Strong",
    };
    let points = label(text).style(style).name("points");
    if left > 0 {
        points.ink(COLORS.highlight)
    } else {
        points
    }
}

fn portrait_line(build: &Build) -> String {
    let all = &build.view().portraits;
    let own = build.portrait().map(|portrait| portrait.row);
    let at = all.iter().position(|portrait| Some(portrait.row) == own);
    format!("Portrait {} of {}", at.map_or(0, |at| at + 1), all.len())
}

fn appearance(tree: &Tree, build: &Build, width: f32) -> Element<Column> {
    let all = &build.view().portraits;
    if all.is_empty() {
        let none = "This install has no portrait for this gender.";
        return column().child(label(none).style("Warning"));
    }
    let gap = 0.4 * SIZE;
    let columns = ((width / (SIZE * 5.6)) as usize).clamp(3, 6);
    let side = ((width - gap * (columns as f32 - 1.0)) / columns as f32).floor();
    let own = build.portrait().map(|portrait| portrait.row);
    let faces = all.iter().enumerate().map(|(at, portrait)| {
        let row = portrait.row;
        let face = icon(tree, &portrait.picture).map(|(face, _)| face);
        let choose = move |tree: &mut Tree| {
            let is_other = get(tree, |creation| {
                creation.build.portrait().map(|portrait| portrait.row) != Some(row)
            });
            if is_other {
                change(tree, |creation| creation.build.set_portrait(row));
            }
        };
        let name = format!("Portrait {}", at + 1);
        parts::portrait(face, Some(row) == own, side)
            .name(&format!("portrait {row}"))
            .label(&name)
            .tooltip(&name)
            .on_press(move |tree, _| choose(tree))
            .on(move |tree, _, _: &FocusEntered| choose(tree))
    });
    let line = format!("{}  ·  {}", portrait_line(build), PERMANENT.to_lowercase());
    column()
        .child(
            grid(columns)
                .with(|grid| grid.gap = [Some(gap); 2])
                .children(faces),
        )
        .child(label(&line).style("Faint").wrap(Wrap::WordSmart))
}

/// A number in a column.
fn figure_in(text: &str, style: &str, width: f32) -> Element<Label> {
    label(text)
        .style(style)
        .text_align(Align::End)
        .min_width(u(width))
        .align_y(Align::Center)
}

fn name_in(name: &str) -> Element<Label> {
    label(name)
        .style("Item")
        .shrink_to(0.65)
        .ellipsis()
        .expand_x()
        .align_y(Align::Center)
}

fn abilities(build: &Build, width: f32) -> Element<Column> {
    let (is_narrow, is_wide) = (width < NARROW, width > WIDE);
    let view = build.view();
    let left = view.points_left;
    let rows = view.abilities.iter().zip(ABILITIES).enumerate();
    let rows = rows.map(|(at, (ability, name))| {
        let row = at as i32;
        let cost = match ability.raise_cost {
            Some(cost) if cost > 0 => cost.to_string(),
            _ => "\u{2013}".to_owned(),
        };
        let can = [ability.can_lower, ability.can_raise];
        let steps = stepper(name, row, (ability.score, false), can, move |tree, by| {
            change(tree, |creation| {
                creation.build.move_ability(at, by);
            });
        });
        let content = siloxide::prelude::row()
            .child(name_in(name))
            .child(figure_in(&signed(ability.modifier), "Second", 2.4))
            .child(steps.name(&format!("score {at}")))
            .child(figure_in(&cost, "Second", 2.4));
        line(row, content).min_height(u(if is_narrow || is_wide { 2.6 } else { 3.1 }))
    });
    let end = Align::End;
    let head = columns(&[
        (if is_narrow { "Mod." } else { "Modifier" }, 2.4, end),
        ("Score", STEPPER - 0.3, Align::Center),
        ("Cost", 2.9, Align::Center),
    ]);
    let points = points(&format!("Points left  {left} of {}", view.pool), left);
    let all = if is_wide {
        column().child(row().expand_x().child(points).child(head))
    } else {
        column().child(points).child(head)
    };
    all.children(rows.collect::<Vec<_>>())
}

/// What an ability is for, and what its next step would change.
fn about_ability(build: &Build, at: usize) -> String {
    let view = build.view();
    let (Some(ability), Some(name)) = (view.abilities.get(at), ABILITIES.get(at)) else {
        return String::new();
    };
    let score = ability.score;
    let skills = view.used_by.get(at).filter(|skills| !skills.is_empty());
    let skills = skills.map_or_else(|| "no skill".to_owned(), |skills| skills.join(", "));
    let mut text = format!(
        "{name} {score} ({})\nUsed by: {skills}.",
        signed(ability.modifier)
    );
    // The modifier changes with every even score.
    let target = score + 2 - score.rem_euclid(2);
    if target <= 20 {
        let after = build.with_ability(at, target - score);
        let now = sheet(&view.sheet);
        let then = sheet(&after.sheet);
        let moved = now.iter().zip(then).filter(|(now, then)| now.1 != then.1);
        let mut moved: Vec<String> = moved
            .map(|(now, then)| format!("{} {}", now.0, signed(then.1 - now.1)))
            .collect();
        let points = after.skill_points - view.skill_points;
        if points != 0 {
            moved.push(format!("Skill points {}", signed(points)));
        }
        let moved = if moved.is_empty() {
            "skills that use it gain +1".to_owned()
        } else {
            moved.join(", ")
        };
        text += &format!("\nAt {target}: {moved}.");
    }
    text
}

/// What a rank costs and how many there can be, said once for all skills of a kind.
fn terms(skills: &[&Skill]) -> String {
    let Some(first) = skills.first() else {
        return String::new();
    };
    let points = if first.cost == 1 { "point" } else { "points" };
    format!("{} {points} a rank, up to {}", first.cost, first.max_rank)
}

fn skills(build: &Build, width: f32) -> Element<Column> {
    let is_narrow = width < NARROW;
    // Where the character makes room for it, they stand beside each other.
    let beside = if width > WIDE { 2 } else { 1 };
    let view = build.view();
    let left = view.skill_points_left;
    let mut list = column().gap(u(0.25)).expand_x();
    for (is_own, title) in [(true, "Class skills"), (false, "Cross-class skills")] {
        let own = view.skills.iter();
        let own: Vec<_> = own.filter(|skill| skill.is_of_class == is_own).collect();
        if own.is_empty() {
            continue;
        }
        let head = row()
            .expand_x()
            .child(section_title(title).expand_x())
            .child(label(&terms(&own)).style("Caption").align_y(Align::End));
        list = list.child(head);
        let lines = own.iter().map(|skill| skill_line(build, skill, is_narrow));
        list = list.child(
            grid(beside)
                .gap(u(0.4), u(0.25))
                .expand_x()
                .children(lines.collect::<Vec<_>>()),
        );
    }
    let head = columns(&[
        ("Ranks", STEPPER, Align::Center),
        ("Total", 2.9, Align::End),
    ]);
    let mut all = column().child(points(
        &format!("Skill points left  {left} of {}", view.skill_points),
        left,
    ));
    if beside == 1 {
        all = all.child(head);
    }
    all.child(list)
}

fn skill_line(build: &Build, skill: &Skill, is_narrow: bool) -> Element<Panel> {
    let row = skill.row;
    let ability = skill.key_ability.min(ABILITIES.len() - 1);
    let can = [build.can_remove_rank(row), build.can_add_rank(row)];
    let ranks = (skill.ranks, false);
    let steps = stepper(&skill.name, row, ranks, can, move |tree, by| {
        change(tree, |creation| {
            creation.build.move_skill(row, by);
        });
    });
    let total = figure_in(&signed(skill.total), "Strong", 2.4)
        .tooltip(&format!("Ranks plus the {} modifier", ABILITIES[ability]));
    let content = siloxide::prelude::row()
        .child(name_in(&skill.name))
        .child(steps.name(&format!("ranks {row}")))
        .child(total);
    line(row, content).min_height(u(if is_narrow { 2.4 } else { 2.7 }))
}

/// The feats as a board on which one sees what leads to what.
fn feats(tree: &Tree, build: &Build, [width, height]: [f32; 2]) -> Element<Column> {
    let view = build.view();
    let nodes = build.feat_growth().into_iter().map(|(growth, name, icon)| {
        let row = growth.row;
        let is_granted = |row: i32| view.granted_feats.iter().any(|feat| feat.row == row);
        let (standing, note) = if is_granted(row) {
            (Standing::Held, "comes with your class".to_owned())
        } else if build.has_feat(row) {
            (Standing::Chosen, String::new())
        } else {
            match view.feat(row) {
                Some(feat) if feat.refusal.is_empty() => (Standing::Open, String::new()),
                Some(feat) => (Standing::Later, feat.refusal.clone()),
                None => {
                    let name = |row: i32| Some(build.about_feat(row).0);
                    (
                        Standing::Later,
                        lineage::missing(&growth, 1, is_granted, name),
                    )
                }
            }
        };
        Node {
            growth,
            name: list_name(&name),
            icon: icon_file(tree, &icon),
            standing,
            note,
        }
    });
    let group = Group {
        title: String::new(),
        tint: COLORS.line,
        nodes: nodes.collect(),
    };
    let space = lineage::Room {
        width,
        height,
        columns: lineage::columns_in(width),
    };
    let refusals: BTreeMap<i32, String> = group
        .nodes
        .iter()
        .filter(|node| node.standing == Standing::Later)
        .map(|node| (node.growth.row, format!("{} {}.", node.name, node.note)))
        .collect();
    let act = move |tree: &mut Tree, row: i32| {
        change(tree, |creation| match refusals.get(&row) {
            Some(refused) => refused.clone_into(&mut creation.note),
            None => {
                creation.note.clear();
                creation.build.pick_feat(row);
            }
        });
    };
    column().child(lineage::group(tree, &group, space, act, look_at))
}

/// How many feats were chosen of those that can be, and what the colours of the board mean.
pub fn feats_head(build: &Build, is_tight: bool) -> Element<Row> {
    let view = build.view();
    let (taken, most) = (view.chosen_feats.len(), view.feat_picks.max(0) as usize);
    let color = if taken < most {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let count = label(&format!("{taken} / {most}"))
        .style("Name")
        .ink(color)
        .name("points");
    let mut all = row().gap(u(1.0));
    if !is_tight {
        all = all.child(lineage::key());
    }
    all.child(label("Chosen").style("Second").align_y(Align::Center))
        .child(count)
}

fn name(build: &Build) -> Element<Column> {
    let (first, last) = build.name();
    let mut rows = column().gap(0.6 * SIZE);
    for (is_last, name, title) in [(false, first, "First name"), (true, last, "Last name")] {
        let field = line_edit()
            .text(name)
            .name(if is_last { "last" } else { "first" })
            .label(title)
            .max_length(LONGEST_NAME)
            .expand_x()
            .min_size(8.0 * SIZE, 2.2 * SIZE)
            .on_change(move |tree, _, text| type_name(tree, is_last, text));
        let what = if is_last { "last" } else { "first" };
        let roll = button("Roll")
            .style("Choice")
            .name(&format!("roll {what}"))
            .tooltip(&format!("Draw a {what} name from the game's name lists"))
            .min_size(4.2 * SIZE, 2.2 * SIZE)
            .on_press(move |tree, _| change(tree, |creation| creation.build.roll_name(is_last)));
        rows = rows.child(
            column()
                .gap(0.2 * SIZE)
                .child(label(title).style("Caption"))
                .child(row().gap(0.5 * SIZE).child(field).child(roll)),
        );
    }
    let full = follow(
        |tree| get(tree, |creation| creation.build.full_name()),
        |_, name| {
            let name = if name.is_empty() {
                "(no name yet)"
            } else {
                name
            };
            label(name).style("Name").name("full name")
        },
    );
    column()
        .child(rows)
        .child(separator(Axis::X))
        .child(heading("Shown in conversations as"))
        .child(full)
        .child(label(PERMANENT).style("Faint"))
}

/// Take over what is typed. The fields stay as they are, so this does not count as a change of the section.
fn type_name(tree: &mut Tree, is_last: bool, text: &str) {
    if let Some(creation) = tree.resource_mut::<Creation>() {
        let (first, last) = creation.build.name();
        let (first, last) = if is_last {
            (first.to_owned(), text.to_owned())
        } else {
            (text.to_owned(), last.to_owned())
        };
        creation.build.set_name(&first, &last);
        creation.typed += 1;
    }
}

fn summary(build: &Build) -> Element<Column> {
    let view = build.view();
    let or_none = |list: Vec<String>| {
        if list.is_empty() {
            "none".to_owned()
        } else {
            list.join(", ")
        }
    };
    let line = |title: &str, value: &str, section: Option<Section>, is_final: bool| {
        let value = label(value)
            .style(if is_final { "Strong" } else { "Ordinary" })
            .wrap(Wrap::WordSmart)
            .expand_x();
        let all = row()
            .gap(0.5 * SIZE)
            .child(label(title).style("Faint").min_width(5.6 * SIZE))
            .child(value);
        match section {
            None => all,
            Some(section) => all.child(
                button("Edit")
                    .style("SmallButton")
                    .name(&format!("edit {}", section.title()))
                    .label(&format!("Edit {}", section.title()))
                    .min_size(4.0 * SIZE, 1.9 * SIZE)
                    .align_y(Align::Start)
                    .on_press(move |tree, _| {
                        go_to(tree, section);
                        focus_section(tree);
                    }),
            ),
        }
    };
    let gender = if build.gender() == FEMALE {
        "Female"
    } else {
        "Male"
    };
    let name = build.full_name();
    let name = if name.is_empty() { "(no name)" } else { &name };
    let scores = SHORT.iter().zip(build.scores());
    let scores: Vec<String> = scores
        .map(|(name, score)| format!("{name}\u{a0}{score}"))
        .collect();
    let skills = view.skills.iter().filter(|skill| skill.ranks > 0);
    let skills = skills.map(|skill| format!("{}\u{a0}{}", skill.name, skill.ranks));
    let mut skills = or_none(skills.collect());
    if view.skill_points_left > 0 {
        skills += &format!("  ({} unspent)", view.skill_points_left);
    }
    let feats = view.chosen_feats.iter().map(|row| {
        let feat = view.feat(*row);
        feat.map_or_else(|| format!("feat {row}"), |feat| list_name(&feat.name))
    });
    let feats = format!(
        "{}  (+{} granted)",
        or_none(feats.collect()),
        view.granted_feats.len()
    );
    column()
        .child(heading(PERMANENT))
        .child(line("Class", build.class_name(), None, true))
        .child(line("Gender", gender, None, true))
        .child(line(
            "Portrait",
            &portrait_line(build),
            Some(Section::Appearance),
            true,
        ))
        .child(line("Name", name, Some(Section::Name), true))
        .child(separator(Axis::X))
        .child(heading("Build"))
        .child(line(
            "Abilities",
            &scores.join("  "),
            Some(Section::Abilities),
            false,
        ))
        .child(line("Skills", &skills, Some(Section::Skills), false))
        .child(line("Feats", &feats, Some(Section::Feats), false))
}

/// The colour of a difference.
#[must_use]
pub fn color_of(difference: i32) -> Color {
    if difference > 0 {
        crate::ui::theme::COLORS.better
    } else {
        COLORS.worse
    }
}
