// SPDX-License-Identifier: GPL-3.0-or-later
//! The character sheet, as the core works it out: who it is and what they are like at the left of the bay, what they can do
//! at the right, and they themselves in it.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::CharacterSheetView;
use siloxide::prelude::*;

use super::bay::{Around, Frame, Put, Spot, around};
use super::kit::{Ink, meter, stat, u};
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

/// How large the picture of a class is, and that beside something in a list.
const BADGE: f32 = 3.0;
const WELL: f32 = 2.0;
/// How high the panel with the figures of a fight is.
const COMBAT: f32 = 14.0;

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

/// The figures of a fight at the top of the right side.
fn combat_spot() -> Spot {
    people::right(
        |frame| [frame.top(), frame.top() + u(COMBAT)],
        [true, false],
    )
}

/// What is below those, down to the foot panel. Where there is little room it begins at the top and has them too.
fn lists_spot(is_tight: bool) -> Spot {
    people::right(
        move |frame| {
            let shares = if is_tight {
                &people::LEFT_TIGHT
            } else {
                &people::LEFT
            };
            let [foot, _] = frame.part(shares, shares.len() - 1);
            let top = if is_tight {
                frame.top()
            } else {
                frame.top() + u(COMBAT + super::bay::GAP)
            };
            [top, foot - u(super::bay::GAP)]
        },
        [is_tight, false],
    )
}

/// Effects and the level that is waiting, across from the party.
fn foot_spot() -> Spot {
    people::right(
        |frame| {
            let shares = if frame.is_tight() {
                &people::LEFT_TIGHT
            } else {
                &people::LEFT
            };
            frame.part(shares, shares.len() - 1)
        },
        [false, true],
    )
}

fn parts(_: &mut Tree, is_tight: bool) -> Element<Around> {
    let (who, about, party) = (people::left(0, 0), people::left(1, 2), people::left(3, 3));
    let (lists_at, foot) = (lists_spot(is_tight), foot_spot());
    let lists_part = part(if is_tight { all_lists } else { lists });
    let mut all = around()
        .put(&people::standing(), people::body(member))
        .put(&who, who.panel("Sheet", people::pad(), people::who(member)))
        .put(&people::bars(), people::vitals(member))
        .put(&about, about.panel("Sheet", people::pad(), part(identity)))
        .put(&party, party.panel("Sheet", people::pad(), people::party()))
        .put(
            &lists_at,
            lists_at.panel("Sheet", people::pad(), lists_part),
        )
        .put(&foot, foot.panel("Sheet", people::pad(), part(standing)));
    if !is_tight {
        let at = combat_spot();
        let figures = part(|_, sheet| combat(sheet, false).into());
        all = all.put(
            &at,
            at.panel("Sheet", people::pad(), figures).name("combat"),
        );
    }
    all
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

/// Who they are like: experience, the six abilities and which way they lean.
fn identity(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    let play = tree.resource::<Play>();
    let is_narrow = Frame::of(tree.ui_size()).is_narrow();
    let signed = |number: i32| format!("{number:+}");
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();

    let mut head = row().gap(u(0.6)).expand_x();
    for class in &sheet.classes {
        let icon = play.and_then(|play| play.stepper.class_icon_resref(class.class.row));
        // The content names pictures that it does not have.
        if let Some(icon) = icons::known(tree, icon.as_deref()) {
            head = head.child(well(tree, Some(&icon), u(BADGE)).name("class picture"));
        }
    }
    let (experience, share) = match sheet.next_level_experience {
        Some(next) => (
            format!("Experience {} of {next}", sheet.experience),
            sheet.experience as f32 / next.max(1) as f32,
        ),
        None => (
            format!("Experience {} (highest level)", sheet.experience),
            1.0,
        ),
    };
    let head = head.child(
        column()
            .gap(u(0.3))
            .expand_x()
            .align_y(Align::Center)
            .child(small(&experience))
            .child(meter(share, COLORS.label, u(0.4))),
    );

    let mut abilities = column().gap(u(0.25)).expand_x().child(
        row()
            .expand_x()
            .child(section_title("Abilities").expand_x())
            .child(
                label("Modifier")
                    .style("Caption")
                    .align_y(Align::End)
                    .min_width(u(4.0))
                    .text_align(Align::End),
            )
            .child(
                label("Score")
                    .style("Caption")
                    .align_y(Align::End)
                    .min_width(u(3.6))
                    .text_align(Align::End),
            ),
    );
    for (name, ability) in ABILITIES.into_iter().zip(&sheet.abilities) {
        let (now, base) = (ability.effective, ability.base);
        let color = match now.cmp(&base) {
            std::cmp::Ordering::Greater => COLORS.better,
            std::cmp::Ordering::Less => COLORS.worse,
            std::cmp::Ordering::Equal => COLORS.text,
        };
        // What equipment and effects change is told in words as well. Where the panel is narrow, those go below.
        let title = label(name).ellipsis().expand_x();
        let base = (now != base).then(|| label(&format!("base {base}")).style("Caption"));
        let words: Child = if is_narrow {
            let words = column().expand_x().align_y(Align::Center).child(title);
            words.children(base).into()
        } else {
            let words = row().gap(u(0.6)).expand_x().align_y(Align::Center);
            let base = base.map(|base| base.align_y(Align::Center));
            words
                .child(title.align_y(Align::Center))
                .children(base)
                .into()
        };
        let number = |text: &str, style: &str, width: f32| {
            label(text)
                .style(style)
                .min_width(u(width))
                .text_align(Align::End)
                .align_y(Align::Center)
        };
        let line = row()
            .gap(u(0.5))
            .expand_x()
            .child(words)
            .child(number(&signed(ability.modifier), "Second", 4.0))
            .child(number(&now.to_string(), "Item", 3.6).ink(color));
        abilities = abilities.child(line);
    }

    let mut alignment = column()
        .gap(u(0.3))
        .expand_x()
        .child(
            row()
                .expand_x()
                .child(section_title("Alignment").expand_x())
                .child(label(&sheet.alignment.to_string()).style("Item")),
        )
        .child(meter(sheet.alignment as f32 / 100.0, COLORS.label, u(0.4)))
        .child(
            row()
                .expand_x()
                .child(label("Dark side, 0").style("Caption").expand_x())
                .child(label("100, light side").style("Caption")),
        );
    let mastery = sheet.mastery.map(|mastery| mastery.word());
    if let Some(text) = mastery.and_then(hud::alignment::mastery) {
        alignment = alignment.child(small(text));
    }
    if let Some(form) = sheet.forms.as_ref().map(hud::forms::sheet_line) {
        alignment = alignment.child(small(&form).name("form"));
    }
    let words = column()
        .gap(u(0.9))
        .expand_x()
        .child(head)
        .child(abilities)
        .child(alignment);
    scroll_down()
        .expand()
        .child(people::beside_bar(words))
        .into()
}

/// Defence, attack and saving throws. Where there is little room the figures of an attack are two by two.
fn combat(sheet: &CharacterSheetView, is_tight: bool) -> Element<Column> {
    let signed = |number: i32| format!("{number:+}");
    let one = |value: String, name: &str| stat(&value, name, COLORS.text);
    let attack = grid(if is_tight { 2 } else { 4 })
        .gap(u(0.6), u(0.3))
        .expand_x()
        .child(one(sheet.defence.to_string(), "Defence"))
        .child(one(signed(sheet.base_attack_bonus), "Base attack"))
        .child(one(signed(sheet.melee_attack_bonus), "Melee"))
        .child(one(signed(sheet.ranged_attack_bonus), "Ranged"));
    let saves = ["Fortitude", "Reflex", "Will"].into_iter().zip(sheet.saves);
    let saves = saves.map(|(name, bonus)| one(signed(bonus), name));
    column()
        .gap(u(0.5))
        .expand_x()
        .child(section_title("Defence and attack"))
        .child(attack)
        .child(section_title("Saving throws"))
        .child(row().gap(u(0.6)).expand_x().children(saves))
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
        None => button("Level up (no level waiting)")
            .style("Choice")
            .disabled(true),
    };
    let level_up = level_up.name("Level up").expand_x();
    let all = column().gap(u(0.4)).expand();
    if Frame::of(tree.ui_size()).is_tight() {
        return all.align_y(Align::Center).child(level_up).into();
    }
    all.child(section_title("Effects"))
        .child(
            scroll_down()
                .expand()
                .child(people::beside_bar(effects(tree, sheet))),
        )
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

/// A line of the lists: a picture, a name, something small and a number.
fn entry(
    tree: &Tree,
    icon: Option<&str>,
    name: &str,
    detail: &str,
    number: &str,
) -> Element<Panel> {
    let mut line = row()
        .gap(u(0.6))
        .child(well(tree, icon, u(WELL)))
        .child(label(name).ellipsis().expand_x().align_y(Align::Center));
    if !detail.is_empty() {
        line = line.child(label(detail).style("Faint").align_y(Align::Center));
    }
    if !number.is_empty() {
        line = line.child(label(number).style("Strong").align_y(Align::Center));
    }
    panel().style("Entry").expand_x().child(line)
}

/// What they have learnt.
fn learnt(tree: &Tree, sheet: &CharacterSheetView, columns: usize) -> Element<Column> {
    let Some(play) = tree.resource::<Play>() else {
        return column();
    };
    let stepper = &play.stepper;
    let list = |title: &str, none: &str, columns: usize, lines: Vec<Element<Panel>>| {
        let mut head = row()
            .expand_x()
            .child(section_title(&format!("{title} ({})", lines.len())).expand_x());
        // The number of a skill is what one rolls with.
        if title == "Skills" {
            head = head.child(label("Total").style("Caption").align_y(Align::End));
        }
        let list = column().gap(u(0.25)).expand_x().child(head);
        if lines.is_empty() {
            list.child(label(none).style("Faint"))
        } else {
            list.child(
                grid(columns)
                    .gap(u(0.25), u(0.25))
                    .expand_x()
                    .children(lines),
            )
        }
    };
    let skills = sheet.skills.iter().map(|skill| {
        let icon = stepper.skill_icon_resref(skill.skill.row);
        let ranks = format!("ranks {}", skill.ranks);
        let name = row_display(&skill.skill);
        entry(
            tree,
            icon.as_deref(),
            &name,
            &ranks,
            &skill.value.to_string(),
        )
    });
    let feats = sheet.feats.iter().map(|feat| {
        let icon = stepper.feat_icon_resref(feat.row);
        entry(tree, icon.as_deref(), &row_display(feat), "", "")
    });
    let powers = sheet.powers.iter().map(|power| {
        let icon = stepper.power_icon_resref(power.spell.row);
        let cost = format!("Cost {}", power.cost);
        entry(tree, icon.as_deref(), &row_display(&power.spell), &cost, "")
    });
    column()
        .gap(u(0.9))
        .expand_x()
        .child(list("Skills", "No skills", 1, skills.collect()))
        .child(list("Feats", "No feats", columns, feats.collect()))
        .child(list(
            "Force powers",
            "No Force powers",
            columns,
            powers.collect(),
        ))
}

fn lists(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    scroll_down()
        .expand()
        .child(people::beside_bar(learnt(tree, sheet, 2)))
        .into()
}

/// The same with the figures of a fight before it, in one column.
fn all_lists(tree: &Tree, sheet: &CharacterSheetView) -> Child {
    let all = column()
        .gap(u(0.9))
        .expand_x()
        .child(combat(sheet, true))
        .child(section_title("Effects"))
        .child(effects(tree, sheet))
        .child(learnt(tree, sheet, 1));
    scroll_down().expand().child(people::beside_bar(all)).into()
}
