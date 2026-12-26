// SPDX-License-Identifier: GPL-3.0-or-later
//! The character sheet and the list of powers, as the core works them out.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{CharacterSheetView, QueueMode};
use siloxide::prelude::*;

use super::{
    Page, close_button, complain, fact, hud, icons, member, members, section_title, with_play,
    workspace,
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

fn sheet(tree: &Tree) -> Option<CharacterSheetView> {
    tree.resource::<Play>()?
        .stepper
        .character_sheet(member(tree)?)
}

fn signed(number: i32) -> String {
    format!("{number:+}")
}

pub fn screen() -> Element<Panel> {
    let content = follow(sheet, |tree, sheet| match sheet {
        Some(sheet) => Child::from(
            row()
                .gap(20.0)
                .expand()
                .child(figures(tree, sheet))
                .child(lists(sheet)),
        ),
        None => label("Nobody is here.").into(),
    });
    let beside = row()
        .gap(12.0)
        .expand_x()
        .child(members())
        .child(spacer())
        .child(close_button());
    workspace("Character", beside, content.expand()).name("character")
}

fn figures(tree: &Tree, sheet: &CharacterSheetView) -> Element<Column> {
    let play = tree.resource::<Play>();
    let portrait = play.and_then(|play| hud::portrait(play, play.stepper.index_of(sheet.actor)?));
    let mut who = row().gap(12.0);
    if let Some((picture, _)) = icons::find(tree, portrait.as_deref()) {
        who = who.child(siloxide::ui::picture(picture, Vec2::splat(84.0)));
    }
    let classes: Vec<String> = sheet
        .classes
        .iter()
        .map(|class| format!("{} {}", row_display(&class.class), class.level))
        .collect();
    let name = sheet
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Unnamed");
    let who = who.child(
        column()
            .align_y(Align::Center)
            .child(label(name).style("Name").name("name"))
            .child(label(&classes.join(", ")).style("Faint")),
    );
    let experience = match sheet.next_level_experience {
        Some(next) => format!("{} / {next}", sheet.experience),
        None => sheet.experience.to_string(),
    };
    let mut figures = column()
        .gap(5.0)
        .min_width(400.0)
        .child(who)
        .child(fact("Experience", &experience))
        .child(fact(
            "Vitality",
            &format!("{} / {}", sheet.hit_points, sheet.max_hit_points),
        ))
        .child(hud::health_bar(sheet.hit_points, sheet.max_hit_points));
    if sheet.max_force_points > 0 {
        figures = figures.child(fact(
            "Force",
            &format!("{} / {}", sheet.force_points, sheet.max_force_points),
        ));
    }
    figures = figures
        .child(fact("Defence", &sheet.defence.to_string()))
        .child(fact("Attack, melee", &signed(sheet.melee_attack_bonus)))
        .child(fact("Attack, ranged", &signed(sheet.ranged_attack_bonus)));
    let saves = ["Fortitude", "Reflex", "Will"].into_iter().zip(sheet.saves);
    figures = figures.children(saves.map(|(name, bonus)| fact(name, &signed(bonus))));
    figures = figures
        .child(fact("Alignment", &sheet.alignment.to_string()))
        .child(section_title("Abilities"));
    let abilities = ABILITIES.into_iter().zip(&sheet.abilities);
    figures = figures.children(abilities.map(|(name, ability)| {
        fact(
            name,
            &format!("{}  ({})", ability.effective, signed(ability.modifier)),
        )
    }));
    if sheet.pending_level.is_some() {
        figures = figures.child(hud::page_button("Level up", Page::LevelUp).style("Primary"));
    }
    figures
}

fn lists(sheet: &CharacterSheetView) -> Element<Row> {
    let list = |title: &str, lines: Vec<Child>| {
        let list = column().gap(2.0).expand_x().children(lines);
        column()
            .gap(6.0)
            .expand()
            .child(section_title(title))
            .child(scroll_down().expand().child(list))
    };
    let skills = sheet
        .skills
        .iter()
        .map(|skill| fact(&row_display(&skill.skill), &signed(skill.value)).into());
    let feats = sheet
        .feats
        .iter()
        .map(|feat| label(&row_display(feat)).into());
    let powers = sheet
        .powers
        .iter()
        .map(|power| fact(&row_display(&power.spell), &power.cost.to_string()).into());
    let mut lists = row()
        .gap(16.0)
        .expand()
        .child(list("Skills", skills.collect()))
        .child(list("Feats", feats.collect()));
    if !sheet.powers.is_empty() {
        lists = lists.child(list("Powers", powers.collect()));
    }
    lists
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
                if let Some((picture, _)) = icons::find(tree, power.icon.as_deref()) {
                    line = line.child(siloxide::ui::picture(picture, Vec2::splat(30.0)));
                }
                let line = line
                    .child(label(&power.name).expand_x())
                    .child(label(&power.cost.to_string()).style("Faint"));
                button_box(line)
                    .style("Row")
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
