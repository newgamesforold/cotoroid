// SPDX-License-Identifier: GPL-3.0-or-later
//! The character sheet and the list of powers, as the core works them out.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{AttackMode, CharacterSheetView};
use siloxide::prelude::*;

use super::figure::{framed, look_of};
use super::hud::bar::{blocked_text, mode_label};
use super::hud::commands::{Armed, Use};
use super::hud::fight::with_fight;
use super::hud::menu::COMPUTER_USE;
use super::kit::{Ink, meter, stat, u};
use super::theme::COLORS;
use super::{Page, close_button, hud, icons, member, members, section_title, workspace};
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

pub fn screen() -> Element<Plain> {
    let who = framed(|tree| look_of(tree.resource::<Play>()?, member(tree)?, None));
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
    let experience = column().gap(u(0.2)).child(small(&experience)).child(meter(
        share,
        COLORS.highlight,
        u(0.45),
    ));

    let vitals = [
        stat(
            &format!("{} / {}", sheet.hit_points, sheet.max_hit_points),
            "Vitality",
            COLORS.vitality,
        ),
        stat(
            &format!("{} / {}", sheet.force_points, sheet.max_force_points),
            "Force",
            COLORS.force,
        ),
        stat(&sheet.defence.to_string(), "Defence", COLORS.text),
        stat(&signed(sheet.melee_attack_bonus), "Attack", COLORS.text),
    ];
    let attack = [
        ("Base", sheet.base_attack_bonus),
        ("Melee", sheet.melee_attack_bonus),
        ("Ranged", sheet.ranged_attack_bonus),
    ];
    let attack = attack.map(|(name, bonus)| stat(&signed(bonus), name, COLORS.text));
    let saves = ["Fortitude", "Reflex", "Will"].into_iter().zip(sheet.saves);
    let saves = saves.map(|(name, bonus)| stat(&signed(bonus), name, COLORS.text));

    let mut abilities = grid(3).gap(u(1.0), u(0.6));
    for (name, ability) in ABILITIES.into_iter().zip(&sheet.abilities) {
        let (now, base) = (ability.effective, ability.base);
        let color = match now.cmp(&base) {
            std::cmp::Ordering::Greater => COLORS.better,
            std::cmp::Ordering::Less => COLORS.worse,
            std::cmp::Ordering::Equal => COLORS.text,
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
        COLORS.label,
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

/// A power of whoever leads, on their page.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Power {
    spell: i32,
    name: String,
    icon: Option<String>,
    cost: i32,
    is_hostile: bool,
    is_affordable: bool,
    /// Why what they wear or hold does not let them.
    blocked: Option<&'static str>,
    about: String,
}

/// A way to attack that fits the weapon in hand.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Way {
    mode: AttackMode,
    rank: u8,
    icon: Option<String>,
    about: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Abilities {
    force: Option<(i32, i32)>,
    powers: Vec<Power>,
    ways: Vec<Way>,
}

fn known(tree: &Tree) -> Abilities {
    let Some(play) = tree.resource::<Play>() else {
        return Abilities::default();
    };
    let stepper = &play.stepper;
    let powers = stepper.leader_id().map(|leader| stepper.powers(leader));
    let powers = powers.into_iter().flatten().map(|power| Power {
        spell: power.spell,
        name: stepper.power_name(power.spell).unwrap_or(power.label),
        icon: stepper.power_icon_resref(power.spell),
        cost: power.cost,
        is_hostile: power.hostile,
        is_affordable: power.affordable,
        blocked: power.blocked.as_ref().map(blocked_text),
        about: stepper.power_description(power.spell).unwrap_or_default(),
    });
    let ways = stepper.attack_modes().into_iter().filter(|way| way.fits);
    let ways = ways.map(|way| Way {
        mode: way.mode,
        rank: way.rank,
        icon: stepper.mode_icon_resref(way.mode),
        about: stepper.feat_description(way.feat).unwrap_or_default(),
    });
    Abilities {
        force: stepper.leader_force_points(),
        powers: powers.collect(),
        ways: ways.collect(),
    }
}

/// Close the page and wait for a click that says on whom.
fn aim(tree: &mut Tree, what: Use, label: &str) {
    let label = label.to_owned();
    with_fight(tree, |fight, _, _| {
        fight.wake();
        fight.armed = Some(Armed {
            what,
            label,
            is_order: false,
        });
    });
    super::open(tree, None);
}

/// A line that does something when it is pressed.
fn choice(
    tree: &Tree,
    icon: Option<&str>,
    name: &str,
    side: Option<Element<Label>>,
) -> Element<ButtonBox> {
    let mut line = row().gap(8.0).expand_x();
    if let Some(icon) = icons::icon(tree, icon, 30.0) {
        line = line.child(icon);
    }
    let mut line = line.child(label(name).expand_x());
    if let Some(side) = side {
        line = line.child(side);
    }
    button_box(line)
        .style("Line")
        .name(name)
        .label(name)
        .expand_x()
}

fn power_line(tree: &Tree, power: &Power) -> Element<ButtonBox> {
    let side = match power.blocked {
        Some(why) => label(why).ink(COLORS.worse),
        None if !power.is_affordable => label(&format!("Force {}", power.cost)).ink(COLORS.worse),
        None => label(&format!("Force {}", power.cost)).style("Faint"),
    };
    let (spell, is_hostile, name) = (power.spell, power.is_hostile, power.name.clone());
    choice(tree, power.icon.as_deref(), &power.name, Some(side))
        .tooltip(&power.about)
        .disabled(!power.is_affordable || power.blocked.is_some())
        .on_press(move |tree, _| {
            if is_hostile {
                aim(tree, Use::Power(spell), &name);
                return;
            }
            with_fight(tree, |fight, play, _| {
                fight.wake();
                fight.send(&mut play.stepper, Use::Power(spell), None, false);
            });
            super::open(tree, None);
        })
}

/// The powers that whoever leads can use, the ways to attack with what they hold, and their skills.
pub fn abilities() -> Element<Plain> {
    let content = follow(known, |tree, known| {
        let mut all = column().gap(u(1.0)).expand_x();
        if let Some((now, most)) = known.force {
            let share = now as f32 / most.max(1) as f32;
            all = all.child(
                column()
                    .gap(u(0.2))
                    .child(label(&format!("Force {now} / {most}")).name("force"))
                    .child(meter(share, COLORS.force, u(0.45))),
            );
        }
        let list = |title: &str| column().gap(3.0).expand_x().child(section_title(title));
        let mut powers = list("Force powers");
        if known.powers.is_empty() {
            powers = powers.child(label("No powers known").style("Faint"));
        }
        powers = powers.children(known.powers.iter().map(|power| power_line(tree, power)));
        all = all.child(powers);
        if !known.ways.is_empty() {
            let ways = known.ways.iter().map(|way| {
                let mode = way.mode;
                let name = format!("{} (rank {})", mode_label(mode), way.rank);
                let said = name.clone();
                choice(tree, way.icon.as_deref(), &name, None)
                    .tooltip(&way.about)
                    .on_press(move |tree, _| aim(tree, Use::Mode(mode), &said))
            });
            all = all.child(list("Attack modes").children(ways));
        }
        let play = tree.resource::<Play>();
        let icon = play.and_then(|play| play.stepper.skill_icon_resref(COMPUTER_USE));
        let about = play.and_then(|play| play.stepper.skill_description(COMPUTER_USE));
        let skill = choice(tree, icon.as_deref(), "Computer Use", None)
            .tooltip(&about.unwrap_or_default())
            .on_press(|tree, _| aim(tree, Use::Skill(COMPUTER_USE), "Computer Use"));
        all = all.child(list("Skills").child(skill));
        Child::from(scroll_down().expand().child(all))
    });
    workspace(
        "Powers",
        row().expand_x().child(spacer()).child(close_button()),
        content.expand(),
    )
    .name("abilities")
}
