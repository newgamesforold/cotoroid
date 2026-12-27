// SPDX-License-Identifier: GPL-3.0-or-later
//! The character sheet and the list of powers, as the core works them out.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{CharacterSheetView, QueueMode};
use siloxide::prelude::*;

use super::figure::{framed, look_of};
use super::kit::{meter, stat, u};
use super::theme::{CYAN, ERROR, FP, GOLD, GOOD, HP, TEXT};
use super::{
    Page, close_button, complain, hud, icons, member, members, section_title, with_play, workspace,
};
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
const BADGE: f32 = 3.2;
const WELL: f32 = 2.0;

fn sheet(tree: &Tree) -> Option<CharacterSheetView> {
    tree.resource::<Play>()?
        .stepper
        .character_sheet(member(tree)?)
}

pub fn screen() -> Element<Panel> {
    let who = framed(0.0, |tree| {
        look_of(tree.resource::<Play>()?, member(tree)?, None)
    });
    let part = |build: fn(&mut Tree, &CharacterSheetView) -> Child| {
        follow(sheet, move |tree, sheet| match sheet {
            Some(sheet) => build(tree, sheet),
            None => label("This character has no sheet.").style("Faint").into(),
        })
        .expand()
    };
    let content = row()
        .gap(u(1.0))
        .expand()
        .child(part(identity).stretch(1.15))
        .child(who.expand().stretch(0.8).min_size(u(8.0), 0.0))
        .child(part(lists));
    let beside = row()
        .gap(12.0)
        .expand_x()
        .child(members())
        .child(spacer())
        .child(close_button());
    workspace("Character", beside, content).name("character")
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

fn group(title: &str, stats: impl IntoIterator<Item = Element<Column>>) -> Element<Column> {
    column()
        .gap(u(0.4))
        .expand_x()
        .child(section_title(title))
        .child(row().gap(u(1.0)).children(stats))
}

/// Who it is, and all of their numbers.
fn identity(tree: &mut Tree, sheet: &CharacterSheetView) -> Child {
    let tree = &*tree;
    let play = tree.resource::<Play>();
    let signed = |number: i32| format!("{number:+}");
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();

    let classes: Vec<String> = sheet
        .classes
        .iter()
        .map(|class| format!("{} {}", row_display(&class.class), class.level))
        .collect();
    let name = sheet.name.as_deref().filter(|name| !name.trim().is_empty());
    let name = name.unwrap_or("Unnamed");
    let mut head = row().gap(u(0.8));
    for class in &sheet.classes {
        let icon = play.and_then(|play| play.stepper.class_icon_resref(class.class.row));
        // The content names pictures that it does not have.
        if let Some(icon) = icons::known(tree, icon.as_deref()) {
            head = head.child(well(tree, Some(&icon), u(BADGE)).name("class picture"));
        }
    }
    let class_line = label(&classes.join(" / ")).wrap(Wrap::WordSmart).expand_x();
    let head = head.child(
        column()
            .expand_x()
            .child(label(name).style("Name").name("name"))
            .child(
                row()
                    .gap(u(0.8))
                    .child(class_line)
                    .child(label(&format!("Level {}", sheet.level)).style("Faint")),
            ),
    );

    let (experience, share) = match sheet.next_level_experience {
        Some(next) => (
            format!(
                "Experience {} of {next} for the next level",
                sheet.experience
            ),
            sheet.experience as f32 / next.max(1) as f32,
        ),
        None => (
            format!("Experience {} (highest level)", sheet.experience),
            1.0,
        ),
    };
    let experience =
        column()
            .gap(u(0.2))
            .child(small(&experience))
            .child(meter(share, GOLD, u(0.45)));

    let vitals = [
        stat(
            &format!("{} / {}", sheet.hit_points, sheet.max_hit_points),
            "Vitality",
            HP,
        ),
        stat(
            &format!("{} / {}", sheet.force_points, sheet.max_force_points),
            "Force",
            FP,
        ),
        stat(&sheet.defence.to_string(), "Defence", TEXT),
        stat(&signed(sheet.melee_attack_bonus), "Attack", TEXT),
    ];
    let attack = [
        ("Base", sheet.base_attack_bonus),
        ("Melee", sheet.melee_attack_bonus),
        ("Ranged", sheet.ranged_attack_bonus),
    ];
    let attack = attack.map(|(name, bonus)| stat(&signed(bonus), name, TEXT));
    let saves = ["Fortitude", "Reflex", "Will"].into_iter().zip(sheet.saves);
    let saves = saves.map(|(name, bonus)| stat(&signed(bonus), name, TEXT));

    let mut abilities = grid(3).gap(u(1.0), u(0.6));
    for (name, ability) in ABILITIES.into_iter().zip(&sheet.abilities) {
        let (now, base) = (ability.effective, ability.base);
        let color = match now.cmp(&base) {
            std::cmp::Ordering::Greater => GOOD,
            std::cmp::Ordering::Less => ERROR,
            std::cmp::Ordering::Equal => TEXT,
        };
        let mut detail = format!("modifier {}", signed(ability.modifier));
        if now != base {
            detail += &format!("  ·  base {base}");
        }
        abilities = abilities.child(stat(&now.to_string(), name, color).child(small(&detail)));
    }

    let alignment = format!("Alignment {} (0 dark, 100 light)", sheet.alignment);
    let mut alignment = column().gap(u(0.2)).child(small(&alignment)).child(meter(
        sheet.alignment as f32 / 100.0,
        CYAN,
        u(0.45),
    ));
    let mastery = sheet.mastery.map(|mastery| mastery.word());
    if let Some(text) = mastery.and_then(hud::alignment::mastery) {
        alignment = alignment.child(small(text));
    }

    let mut words = column()
        .gap(u(0.9))
        .expand_x()
        .child(head)
        .child(experience);
    if let Some(level) = sheet.pending_level {
        let text = format!("Level up available: level {level} is waiting");
        words = words.child(label(&text).style("Good").wrap(Wrap::WordSmart).expand_x());
    }
    words = words
        .child(group("Vitals", vitals))
        .child(
            row()
                .gap(u(1.5))
                .child(group("Attack bonus", attack))
                .child(group("Saves", saves)),
        )
        .child(
            column()
                .gap(u(0.4))
                .child(section_title("Abilities"))
                .child(abilities),
        )
        .child(alignment);
    if let Some(form) = sheet.forms.as_ref().map(hud::forms::sheet_line) {
        words = words.child(small(&form).name("form"));
    }
    let index = play.and_then(|play| play.stepper.index_of(sheet.actor));
    words = words.child(
        column()
            .gap(u(0.4))
            .child(section_title("Effects"))
            .child(effects_of(index)),
    );
    let level_up = match sheet.pending_level {
        Some(level) => hud::page_button(&format!("Level up (to level {level})"), Page::LevelUp)
            .style("Primary"),
        None => button("Level up (no level waiting)")
            .style("Choice")
            .disabled(true),
    };
    panel()
        .style("Card")
        .expand()
        .child(
            column()
                .gap(u(0.6))
                .expand()
                .child(scroll_down().expand().child(words))
                .child(level_up.name("Level up").expand_x()),
        )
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
fn lists(tree: &mut Tree, sheet: &CharacterSheetView) -> Child {
    let tree = &*tree;
    let Some(play) = tree.resource::<Play>() else {
        return plain().into();
    };
    let stepper = &play.stepper;
    let list = |title: &str, none: &str, lines: Vec<Element<Panel>>| {
        let list = column()
            .gap(u(0.25))
            .expand_x()
            .child(section_title(&format!("{title} ({})", lines.len())));
        if lines.is_empty() {
            list.child(label(none).style("Faint"))
        } else {
            list.children(lines)
        }
    };
    let skills = sheet.skills.iter().map(|skill| {
        let icon = stepper.skill_icon_resref(skill.skill.row);
        let ranks = format!("ranks {}  ·  total", skill.ranks);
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
    let all = column()
        .gap(u(1.0))
        .expand_x()
        .child(list("Skills", "No skills", skills.collect()))
        .child(list("Feats", "No feats", feats.collect()))
        .child(list("Force powers", "No Force powers", powers.collect()));
    scroll_down().expand().child(all).into()
}

/// The powers that whoever leads can use.
pub fn abilities() -> Element<Panel> {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Power {
        spell: i32,
        name: String,
        icon: Option<String>,
        cost: i32,
        is_hostile: bool,
        can: bool,
        about: String,
    }
    let powers = |tree: &Tree| {
        let Some(play) = tree.resource::<Play>() else {
            return Vec::new();
        };
        let stepper = &play.stepper;
        let powers = stepper
            .leader_id()
            .map(|leader| stepper.powers(leader))
            .unwrap_or_default()
            .into_iter();
        powers
            .map(|power| Power {
                spell: power.spell,
                name: stepper.power_name(power.spell).unwrap_or(power.label),
                icon: stepper.power_icon_resref(power.spell),
                cost: power.cost,
                is_hostile: power.hostile,
                can: power.affordable && power.blocked.is_none(),
                about: stepper.power_description(power.spell).unwrap_or_default(),
            })
            .collect()
    };
    let content = follow(powers, |tree, powers| {
        if powers.is_empty() {
            return Child::from(label("Whoever leads knows no powers.").style("Faint"));
        }
        let rows: Vec<_> = powers
            .iter()
            .map(|power| {
                let (spell, is_hostile) = (power.spell, power.is_hostile);
                let mut line = row().gap(8.0).expand_x();
                if let Some(icon) = icons::icon(tree, power.icon.as_deref(), 30.0) {
                    line = line.child(icon);
                }
                let line = line
                    .child(label(&power.name).expand_x())
                    .child(label(&power.cost.to_string()).style("Faint"));
                button_box(line)
                    .style("Line")
                    .name(&power.name)
                    .label(&power.name)
                    .tooltip(&power.about)
                    .expand_x()
                    .disabled(!power.can)
                    .on_press(move |tree, _| {
                        if is_hostile {
                            complain(
                                tree,
                                "That needs an enemy: use it from the bar while you look at one.",
                            );
                            return;
                        }
                        let cast = |play: &mut Play| {
                            Some(
                                play.stepper
                                    .cast_power_queued(spell, None, QueueMode::Replace),
                            )
                        };
                        match with_play(tree, cast) {
                            Some(Err(error)) => complain(tree, format!("{error:?}")),
                            _ => super::open(tree, None),
                        }
                    })
            })
            .collect();
        scroll_down()
            .expand()
            .child(column().gap(3.0).expand_x().children(rows))
            .into()
    });
    workspace(
        "Powers",
        row().expand_x().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("abilities")
}
