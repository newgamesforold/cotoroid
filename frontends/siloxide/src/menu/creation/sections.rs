// SPDX-License-Identifier: GPL-3.0-or-later
//! What each section of the editor has to choose from.

use siloxide::prelude::*;
use siloxide::ui::{FocusEntered, MouseEntered};

use super::build::{Build, FEMALE, Section};
use super::parts::{self, PERMANENT, Standing, list_name, signed, summary_of, tidy};
use super::view::{Feat, Sheet, View};
use super::{Creation, change, focus_section, get, go_to, icon};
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
pub fn help(section: Section, view: &View) -> String {
    match section {
        Section::Appearance => {
            "Your portrait picks your face and your body build for the class. It cannot be changed later.".to_owned()
        }
        Section::Abilities => format!(
            "Spend your ability points. Every two points of a score raise its modifier; each row shows what the next \
             point costs. Intelligence sets your skill points.  {} points in all.",
            view.pool
        ),
        Section::Skills => "Spend your skill points. Class skills are cheaper and go higher than cross-class skills. \
                            Points you leave unspent carry over to your next level."
            .to_owned(),
        Section::Feats => "Your class grants the feats listed first. Pick from the list below; a greyed feat says what \
                           it needs."
            .to_owned(),
        Section::Name => {
            "The name conversations use. A die draws one from the game's own name lists.".to_owned()
        }
        Section::Summary => {
            "Your whole build. Class, gender, portrait and name cannot be changed later.".to_owned()
        }
    }
}

/// What there is to choose, in a column of this width.
pub fn content(tree: &mut Tree, width: f32) -> Element<Margin> {
    let mut beside_bar = margin(0.0).expand_x();
    beside_bar = beside_bar.with(|margin| margin.0.right = 0.6 * SIZE);
    let Some(creation) = tree.resource::<Creation>() else {
        return beside_bar;
    };
    let (section, build) = (creation.section, &creation.build);
    let all = match section {
        Section::Appearance => appearance(tree, build, width),
        Section::Abilities => abilities(build, width < NARROW),
        Section::Skills => skills(build, width < NARROW),
        Section::Feats => feats(tree, build),
        Section::Name => name(build),
        Section::Summary => summary(build),
    };
    // The bar of what can be scrolled has its own room.
    beside_bar.child(all.gap(0.4 * SIZE).expand_x())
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
    let look = move |tree: &mut Tree| {
        if let Some(creation) = tree.resource_mut::<Creation>() {
            creation.looked_at.insert(creation.section, row);
        }
    };
    widget
        .on(move |tree, _, _: &MouseEntered| look(tree))
        .on(move |tree, _, _: &FocusEntered| look(tree))
}

/// A small button with a sign on it.
fn step(name: &str, by: i32, row: i32, is_possible: bool) -> Element<Button> {
    let (sign, way) = if by > 0 {
        ("+", "raise")
    } else {
        ("−", "lower")
    };
    let own = button(sign)
        .style("Choice")
        .name(&format!("{way} {row}"))
        .label(&format!("{way} {name}"))
        .tooltip(&format!("{}{} {name}", way[..1].to_uppercase(), &way[1..]))
        .min_size(SIZE * 2.2, SIZE * 2.0)
        .align_y(Align::Center)
        .disabled(!is_possible);
    explaining(own, row)
}

fn points(text: &str, left: i32) -> Element<Label> {
    let style = match left {
        ..0 => "Error",
        0 => "Ordinary",
        _ => "Strong",
    };
    label(text).style(style).name("points")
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
        .child(label(&line).style("Faint"))
}

/// A name with something small under it, and at its right the numbers and buttons. Where there is little room the name
/// has a line of its own.
fn figures_row(name: &str, about: &str, parts: Vec<Child>, is_narrow: bool) -> Element<Column> {
    let name = label(name).ellipsis();
    let label_of = |about: &str| label(about).style("Faint");
    let numbers = row().gap(0.4 * SIZE).children(parts);
    if is_narrow {
        let above = row()
            .gap(0.4 * SIZE)
            .child(name.expand_x())
            .child(label_of(about).align_y(Align::Center));
        let below = row().align_x(Align::End).child(numbers);
        return column()
            .gap(0.1 * SIZE)
            .expand_x()
            .child(above)
            .child(below);
    }
    let words = column()
        .gap(0.0)
        .expand_x()
        .align_y(Align::Center)
        .child(name)
        .child(label_of(about).ellipsis());
    column()
        .expand_x()
        .child(row().gap(0.5 * SIZE).child(words).child(numbers))
}

/// A number in a column of such a row.
fn figure_in(text: &str, style: &str, width: f32) -> Element<Label> {
    label(text)
        .style(style)
        .text_align(Align::End)
        .min_width(width * SIZE)
        .align_y(Align::Center)
}

fn abilities(build: &Build, is_narrow: bool) -> Element<Column> {
    let view = build.view();
    let left = view.points_left;
    let rows = view.abilities.iter().zip(ABILITIES).enumerate();
    let rows = rows.map(|(at, (ability, name))| {
        let row = at as i32;
        let next = match ability.raise_cost {
            Some(cost) if cost > 0 => format!("next point costs {cost}"),
            _ => "at its highest".to_owned(),
        };
        let press = move |by| {
            move |tree: &mut Tree, _| {
                change(tree, |creation| {
                    creation.build.move_ability(at, by);
                });
            }
        };
        let score = figure_in(&ability.score.to_string(), "Name", 1.8);
        let parts: Vec<Child> = vec![
            score.name(&format!("score {at}")).into(),
            figure_in(&format!("({})", signed(ability.modifier)), "Faint", 2.2).into(),
            step(name, -1, row, ability.can_lower)
                .on_press(press(-1))
                .into(),
            step(name, 1, row, ability.can_raise)
                .on_press(press(1))
                .into(),
        ];
        figures_row(name, &next, parts, is_narrow)
    });
    column()
        .child(points(
            &format!("Points left  {left} of {}", view.pool),
            left,
        ))
        .children(rows.collect::<Vec<_>>())
        .child(separator(Axis::X))
        .child(detail(|creation, row| {
            let at = row.and_then(|row| usize::try_from(row).ok());
            about_ability(&creation.build, at.unwrap_or_default())
        }))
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

fn skills(build: &Build, is_narrow: bool) -> Element<Column> {
    let view = build.view();
    let left = view.skill_points_left;
    let rows = view.skills.iter().map(|skill| {
        let row = skill.row;
        let kind = if skill.is_of_class {
            "class".to_owned()
        } else {
            format!("cost {}", skill.cost)
        };
        let ability = skill.key_ability.min(ABILITIES.len() - 1);
        let press = move |by| {
            move |tree: &mut Tree, _| {
                change(tree, |creation| {
                    creation.build.move_skill(row, by);
                });
            }
        };
        let ranks = figure_in(
            &format!("{} / {}", skill.ranks, skill.max_rank),
            "Ordinary",
            2.8,
        );
        let total = figure_in(&format!("= {}", signed(skill.total)), "Strong", 2.4)
            .tooltip(&format!("Ranks plus the {} modifier", ABILITIES[ability]));
        let parts: Vec<Child> = vec![
            ranks.name(&format!("ranks {row}")).into(),
            step(&skill.name, -1, row, build.can_remove_rank(row))
                .on_press(press(-1))
                .into(),
            step(&skill.name, 1, row, build.can_add_rank(row))
                .on_press(press(1))
                .into(),
            total.into(),
        ];
        let about = format!("{} · {kind}", SHORT[ability]);
        figures_row(&skill.name, &about, parts, is_narrow)
    });
    column()
        .child(points(
            &format!("Skill points left  {left} of {}", view.skill_points),
            left,
        ))
        .children(rows.collect::<Vec<_>>())
        .child(separator(Axis::X))
        .child(detail(|creation, row| {
            let view = creation.build.view();
            let own = row.and_then(|row| view.skill(row));
            let skill = own.or_else(|| view.skills.first());
            skill.map_or_else(String::new, |skill| {
                format!("{}\n{}", skill.name, tidy(&skill.description))
            })
        }))
}

fn feats(tree: &Tree, build: &Build) -> Element<Column> {
    let view = build.view();
    let sign = |feat: &Feat| icon(tree, &feat.icon).map(|(sign, _)| sign);
    let granted = view.granted_feats.iter().map(|feat| {
        let name = list_name(&feat.name);
        let row = parts::feat(&name, "", sign(feat), Standing::Granted);
        explaining(row, feat.row).name(&format!("granted {}", feat.row))
    });
    let picks = if view.feat_picks <= 1 {
        "Your pick".to_owned()
    } else {
        format!("Your picks ({})", view.feat_picks)
    };
    let open = view.feats.iter().map(|feat| {
        let row = feat.row;
        let (standing, below) = if build.has_feat(row) {
            (Standing::Chosen, summary_of(&feat.description))
        } else if feat.refusal.is_empty() {
            (Standing::Open, summary_of(&feat.description))
        } else {
            (Standing::Refused, feat.refusal.as_str())
        };
        let name = list_name(&feat.name);
        let refused = (standing == Standing::Refused).then(|| format!("{name}: {}", feat.refusal));
        let own = parts::feat(&name, below, sign(feat), standing)
            .name(&format!("feat {row}"))
            .tooltip(&feat.refusal)
            .on_press(move |tree, _| {
                change(tree, |creation| match &refused {
                    Some(refused) => refused.clone_into(&mut creation.note),
                    None => {
                        creation.build.pick_feat(row);
                    }
                });
            });
        explaining(own, row)
    });
    column()
        .child(heading("Granted by your class"))
        .children(granted.collect::<Vec<_>>())
        .child(heading(&picks))
        .children(open.collect::<Vec<_>>())
        .child(separator(Axis::X))
        .child(detail(|creation, row| {
            let view = creation.build.view();
            let all = || view.feats.iter().chain(&view.granted_feats);
            let of = |row: i32| all().find(|feat| feat.row == row);
            let own = row.and_then(of);
            let chosen = || view.chosen_feats.first().and_then(|row| of(*row));
            own.or_else(chosen).map_or_else(String::new, |feat| {
                let text = format!("{}\n{}", feat.name, tidy(&feat.description));
                format!("{text}\n{}", feat.refusal).trim().to_owned()
            })
        }))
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
