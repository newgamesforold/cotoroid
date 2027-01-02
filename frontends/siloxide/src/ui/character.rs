// SPDX-License-Identifier: GPL-3.0-or-later
//! The character sheet, as the core works it out: what they are like at the left of the bay, what they can do at the right,
//! and they themselves in it, with their name over them and the side of the Force they lean to under their feet.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::CharacterSheetView;
use siloxide::canvas::{Outline, Turn};
use siloxide::prelude::*;

use super::bay::{Around, Frame, GAP, Put, Spot, around};
use super::kit::{Ink, letters, meter, u};
use super::theme::COLORS;
use super::{Page, close_button, hud, icons, member, page, people, section_title};
use crate::play::Play;

const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

const SAVES: [(&str, &str); 3] = [
    (
        "Fortitude",
        "Against what harms the body: poison, paralysis, stunning blows, knockdowns, and powers such as Affliction.",
    ),
    (
        "Reflex",
        "Against blasts, such as those of grenades and mines. A success takes half of the damage.",
    ),
    (
        "Will",
        "Against what attacks the mind: fear, confusion, sleep, stun and slowing, and sonic grenades.",
    ),
];

/// How large the picture of a class is.
const BADGE: f32 = 3.0;
/// How high the panel with the figures of a fight is, and the one with the skills.
const COMBAT: f32 = 15.3;
const SKILLS: f32 = 17.6;
/// How wide the numbers at the end of a line are.
const NUMBER: f32 = 3.6;

fn sheet(tree: &Tree) -> Option<CharacterSheetView> {
    tree.resource::<Play>()?
        .stepper
        .character_sheet(member(tree)?)
}

pub fn screen() -> Element<Plain> {
    let body = around().put(&people::whole(), people::by_room(parts));
    let beside = row().expand_x().child(spacer()).child(close_button());
    page::page("Character", beside, people::behind(member), body).name("character")
}

/// Something of the sheet, or that there is none.
fn part(build: fn(&Tree, &CharacterSheetView) -> Child) -> Element<Follow> {
    follow(sheet, move |tree, sheet| match sheet {
        Some(sheet) => build(tree, sheet),
        None => label("This character has no sheet.").style("Faint").into(),
    })
    .expand()
}

/// Where a part of the right side is: the figures of a fight, the skills, and effects with the level that is waiting. Where
/// there is little room, the first two are one list over the height of both.
fn spot(at: usize, is_tight: bool) -> Spot {
    let broad = [at == 0, at == 2];
    people::right(
        move |frame| {
            if is_tight {
                let split = frame.part(&people::LEFT_TIGHT, 2)[0];
                return if at == 2 {
                    [split, frame.foot()]
                } else {
                    [frame.top(), split - u(GAP)]
                };
            }
            let skills = frame.top() + u(COMBAT + GAP);
            let foot = skills + u(SKILLS + GAP);
            match at {
                0 => [frame.top(), skills - u(GAP)],
                1 => [skills, foot - u(GAP)],
                _ => [foot, frame.foot()],
            }
        },
        broad,
    )
}

fn parts(_: &mut Tree, is_tight: bool) -> Element<Around> {
    let (about, party, foot) = (people::left(0, 1), people::left(2, 2), spot(2, is_tight));
    let all = around()
        .put(&people::standing_on_scale(), people::body(member))
        .put(&people::scale(), people::alignment(member))
        .put(&people::title(), people::who(member))
        .put(&people::bars(), people::vitals(member))
        .put(&about, about.panel("Sheet", people::pad(), part(identity)))
        .put(&party, party.panel("Sheet", people::pad(), people::party()))
        .put(&foot, foot.panel("Sheet", people::pad(), part(standing)));
    let (first, second) = (spot(0, is_tight), spot(1, is_tight));
    if is_tight {
        return all.put(&first, first.panel("Sheet", people::pad(), part(in_one)));
    }
    let fight = part(|_, sheet| combat(sheet).into());
    let skilled = part(|_, sheet| skills(sheet).into());
    all.put(
        &first,
        first.panel("Sheet", people::pad(), fight).name("combat"),
    )
    .put(
        &second,
        second.panel("Sheet", people::pad(), skilled).name("skills"),
    )
}

/// A picture in a small frame. The frame alone if there is none.
pub fn well(tree: &Tree, icon: Option<&str>, side: f32) -> Element<Panel> {
    let frame = panel()
        .style("Badge")
        .min_size(side, side)
        .align_y(Align::Center)
        .untouchable();
    match icons::icon(tree, icon, side - 4.0) {
        Some(icon) => frame.child(icon),
        None => frame,
    }
}

/// A number at the end of a line.
fn number(text: &str, style: &str, width: f32) -> Element<Label> {
    label(text)
        .style(style)
        .min_width(u(width))
        .text_align(Align::End)
        .align_y(Align::Center)
}

/// The title of a list, and what the numbers in it are.
fn head(title: &str, columns: &[(&str, f32)]) -> Element<Row> {
    let columns = columns
        .iter()
        .map(|(name, width)| number(name, "Caption", *width).align_y(Align::End));
    row()
        .gap(u(0.5))
        .expand_x()
        .child(section_title(title).expand_x())
        .children(columns)
}

/// Green for what is higher than usual, and red for what is lower.
fn ink(change: i32) -> Color {
    match change {
        1.. => COLORS.better,
        0 => COLORS.text,
        _ => COLORS.worse,
    }
}

/// Who they are like: experience and the six abilities.
fn identity(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    let play = tree.resource::<Play>();
    let frame = Frame::of(tree.ui_size());
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();

    let mut top = row().gap(u(0.6)).expand_x();
    for class in &sheet.classes {
        let icon = play.and_then(|play| play.stepper.class_icon_resref(class.class.row));
        // The content names pictures that it does not have.
        if let Some(icon) = icons::known(tree, icon.as_deref()) {
            top = top.child(well(tree, Some(&icon), u(BADGE)).name("class picture"));
        }
    }
    let (experience, share) = match sheet.next_level_experience {
        Some(next) => (
            format!("{} of {next}", sheet.experience),
            sheet.experience as f32 / next.max(1) as f32,
        ),
        None => (format!("{} (highest level)", sheet.experience), 1.0),
    };
    let experience = row()
        .expand_x()
        .child(section_title("Experience").expand_x())
        .child(label(&experience).style("Second").align_y(Align::End));
    let top = top.child(
        column()
            .gap(u(0.3))
            .expand_x()
            .align_y(Align::Center)
            .child(experience)
            .child(meter(share, COLORS.label, u(0.4))),
    );

    let columns = [("Base", NUMBER), ("Modifier", 4.6), ("Score", NUMBER)];
    // Where the panel has no width for it, the base is told by the tip alone.
    let shown = if frame.is_narrow() {
        &columns[1..]
    } else {
        &columns[..]
    };
    let mut abilities = column()
        .gap(u(if frame.is_tight() { 0.1 } else { 1.05 }))
        .expand_x()
        .child(head("Abilities", shown));
    for (name, ability) in ABILITIES.into_iter().zip(&sheet.abilities) {
        let (now, base) = (ability.effective, ability.base);
        let mut line = row().gap(u(0.5)).expand_x().child(
            label(name)
                .style(if frame.is_tight() { "Ordinary" } else { "Row" })
                .ellipsis()
                .expand_x()
                .align_y(Align::Center),
        );
        if !frame.is_narrow() {
            line = line.child(number(&base.to_string(), "Second", NUMBER));
        }
        let line = line
            .child(number(&format!("{:+}", ability.modifier), "Second", 4.6))
            .child(number(&now.to_string(), "Figure", NUMBER).ink(ink(now - base)));
        abilities = abilities.child(if now == base {
            line
        } else {
            let change = now - base;
            line.tooltip(&format!(
                "{name}: base {base}, {change:+} from items and effects"
            ))
            .mouse(MouseFilter::Pass)
        });
    }
    let mut words = column()
        .gap(u(if frame.is_tight() { 0.4 } else { 1.2 }))
        .expand_x()
        .child(top)
        .child(abilities);
    let mastery = sheet.mastery.map(|mastery| mastery.word());
    if let Some(text) = mastery.and_then(hud::alignment::mastery) {
        words = words.child(small(text));
    }
    if let Some(form) = sheet.forms.as_ref().map(hud::forms::sheet_line) {
        words = words.child(small(&form).name("form"));
    }
    scroll_down().expand().child(words).into()
}

/// Defence on a shield, the ways to attack beside it, and the saving throws below.
fn combat(sheet: &CharacterSheetView) -> Element<Column> {
    let defence = sheet.defence.to_string();
    let shield = plain()
        .min_size(u(5.4), u(6.2))
        .label(&format!("Defence {defence}"))
        .tooltip("Defence: an attack hits if its roll and bonus reach this number.")
        .mouse(MouseFilter::Pass)
        .draw(move |_, _, painter| {
            let Rect { min, max } = painter.rect();
            let (middle, wide) = ((min.x + max.x) / 2.0, max.x - min.x);
            let shape = Outline::new(Vec2::new(middle, min.y))
                .line_to(Vec2::new(max.x, min.y + wide * 0.13))
                .arc_to(Vec2::new(middle, max.y), wide * 1.35, Turn::Clockwise)
                .arc_to(
                    Vec2::new(min.x, min.y + wide * 0.13),
                    wide * 1.35,
                    Turn::Clockwise,
                );
            painter.canvas.fill_outline(&shape, COLORS.key);
            painter.canvas.stroke_outline(&shape, u(0.16), COLORS.line);
            let mut write = |from: f32, high: f32, text: &str, style: &str| {
                let letters = letters(painter, style);
                let line = Rect {
                    min: Vec2::new(min.x, min.y + u(from)),
                    max: Vec2::new(max.x, min.y + u(from + high)),
                };
                painter.text_in(line, text, letters, Align::Center);
            };
            write(0.75, 1.3, "Defence", "Mark");
            write(1.9, 2.6, &defence, "Heading");
        });
    let attacks = [
        (
            "Melee",
            sheet.melee_attack_bonus,
            "What is added to the roll of an attack with a melee weapon",
        ),
        (
            "Ranged",
            sheet.ranged_attack_bonus,
            "What is added to the roll of an attack with a ranged weapon",
        ),
        (
            "Base",
            sheet.base_attack_bonus,
            "What the classes and their levels give to every attack. It is part of the other two",
        ),
    ];
    let attacks = attacks
        .into_iter()
        .enumerate()
        .map(|(at, (name, bonus, about))| {
            let style = if at == 2 { "Second" } else { "Figure" };
            row()
                .expand_x()
                .tooltip(&format!("{name}: {about}."))
                .mouse(MouseFilter::Pass)
                .child(
                    label(name)
                        .style(if at == 2 { "Second" } else { "Ordinary" })
                        .expand_x()
                        .align_y(Align::Center),
                )
                .child(number(&format!("{bonus:+}"), style, NUMBER))
        });
    let attacks = column()
        .gap(u(0.1))
        .expand_x()
        .child(head("Attack", &[("Bonus", NUMBER)]))
        .children(attacks);
    let saves = SAVES.into_iter().zip(sheet.saves);
    let saves = saves.map(|((name, about), bonus)| {
        let bonus = format!("{bonus:+}");
        let words = column()
            .child(
                label(name)
                    .style("Caption")
                    .shrink_to(0.75)
                    .ellipsis()
                    .text_align(Align::Center),
            )
            .child(label(&bonus).style("Figure").text_align(Align::Center));
        panel()
            .style("Entry")
            .expand_x()
            .stretch(1.0)
            .label(&format!("{name} {bonus}"))
            .tooltip(&format!("{name}: {about}"))
            .mouse(MouseFilter::Pass)
            .child(words)
    });
    column()
        .gap(u(0.45))
        .expand_x()
        .child(row().gap(u(1.0)).expand_x().child(shield).child(attacks))
        .child(section_title("Saving throws"))
        .child(row().gap(u(0.4)).expand_x().children(saves))
}

/// All skills, with what makes up each: the ranks that were bought, what the ability and items add, and the sum.
fn skills(sheet: &CharacterSheetView) -> Element<Column> {
    let columns = [("Ranks", NUMBER), ("Bonus", NUMBER), ("Total", NUMBER)];
    let lines = sheet.skills.iter().map(|skill| {
        let name = row_display(&skill.skill);
        let bonus = skill.value - skill.ranks;
        row()
            .gap(u(0.5))
            .expand_x()
            .tooltip(&format!(
                "{name}: {} ranks, {bonus:+} from its ability, items and effects",
                skill.ranks
            ))
            .mouse(MouseFilter::Pass)
            .child(label(&name).ellipsis().expand_x().align_y(Align::Center))
            .child(number(&skill.ranks.to_string(), "Second", NUMBER))
            .child(number(&format!("{bonus:+}"), "Second", NUMBER))
            .child(number(&skill.value.to_string(), "Item", NUMBER))
    });
    let all = column()
        .gap(u(0.15))
        .expand_x()
        .child(head("Skills", &columns));
    if sheet.skills.is_empty() {
        return all.child(label("No skills").style("Faint"));
    }
    all.children(lines)
}

/// The effects that are on them.
fn effects(tree: &Tree, sheet: &CharacterSheetView) -> Element<Follow> {
    let play = tree.resource::<Play>();
    effects_of(play.and_then(|play| play.stepper.index_of(sheet.actor)))
}

/// The effects and the way to a level that is waiting. Where there is little room the effects are in the lists.
fn standing(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    let level_up = match sheet.pending_level {
        Some(level) => {
            hud::page_button(&format!("Level up to level {level}"), Page::LevelUp).style("Primary")
        }
        None => button("No level waiting").style("Choice").disabled(true),
    };
    let level_up = level_up.name("Level up").expand_x();
    let all = column().gap(u(0.4)).expand();
    if Frame::of(tree.ui_size()).is_tight() {
        return all.align_y(Align::Center).child(level_up).into();
    }
    all.child(section_title("Effects"))
        .child(scroll_down().expand().child(effects(tree, sheet)))
        .child(level_up)
        .into()
}

fn effects_of(index: Option<usize>) -> Element<Follow> {
    let watch = move |tree: &Tree| {
        let play = tree.resource::<Play>()?;
        Some(hud::effects::looks(&play.stepper.active_effects(index?)))
    };
    follow(watch, move |tree, looks| {
        let looks = looks.as_deref().unwrap_or_default();
        let (Some(index), false) = (index, looks.is_empty()) else {
            return Child::from(label("None").style("Faint"));
        };
        let icons: Vec<_> = looks
            .iter()
            .enumerate()
            .map(|(place, look)| hud::effects::icon(tree, index, place, look))
            .collect();
        flow().gap(4.0, 4.0).children(icons).into()
    })
}

/// The figures of a fight, the skills and the effects below each other, where they have no panels of their own.
fn in_one(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    let all = column()
        .gap(u(0.9))
        .expand_x()
        .child(combat(sheet))
        .child(skills(sheet))
        .child(section_title("Effects"))
        .child(effects(tree, sheet));
    scroll_down().expand().child(all).into()
}
