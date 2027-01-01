// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the powers: what whoever leads can use, the ways to attack with what they hold, and their skills. They
//! stand in the bay, and what the thing under the mouse or the focus does is told beside them.

use cotoroid_protocol::{AttackMode, EntityId};
use siloxide::prelude::*;

use super::bay::{Around, Put, around};
use super::hud::bar::{blocked_text, mode_label};
use super::hud::commands::{Armed, Use};
use super::hud::fight::with_fight;
use super::hud::menu::COMPUTER_USE;
use super::kit::{Ink, meter, share, u};
use super::theme::COLORS;
use super::{close_button, icons, page, people, section_title};
use crate::play::Play;

/// How the left side is shared out: who it is, what they can do without the Force and what a thing does.
const LEFT: [f32; 3] = [8.0, 16.7, 17.5];
const LEFT_TIGHT: [f32; 2] = [10.2, 32.4];

/// What was pointed at last, to tell of it. A resource of the tree.
#[derive(Debug, Default)]
struct Pointed(Option<(String, String)>);

/// A power of whoever leads.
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

fn leader(tree: &Tree) -> Option<EntityId> {
    tree.resource::<Play>()?.stepper.leader_id()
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

/// A line that does something when it is pressed, and tells what it does while it is pointed at.
fn choice(
    tree: &Tree,
    icon: Option<&str>,
    name: &str,
    about: &str,
    side: Option<Element<Label>>,
) -> Element<ButtonBox> {
    let mut line = row().gap(u(0.6)).expand_x();
    if let Some(icon) = icons::icon(tree, icon, u(2.0)) {
        line = line.child(icon);
    }
    let mut line = line.child(label(name).ellipsis().expand_x().align_y(Align::Center));
    if let Some(side) = side {
        line = line.child(side.align_y(Align::Center));
    }
    let told = (name.to_owned(), about.to_owned());
    let again = told.clone();
    button_box(line)
        .style("Line")
        .name(name)
        .label(name)
        .tooltip(about)
        .expand_x()
        .on(move |tree, _, _: &MouseEntered| point(tree, &told))
        .on(move |tree, _, _: &FocusEntered| point(tree, &again))
}

fn point(tree: &mut Tree, at: &(String, String)) {
    if let Some(pointed) = tree.resource_mut::<Pointed>() {
        pointed.0 = Some(at.clone());
    }
}

fn power_line(tree: &Tree, power: &Power) -> Element<ButtonBox> {
    let cost = format!("Costs {} Force", power.cost);
    let side = match power.blocked {
        Some(why) => label(why).ink(COLORS.worse),
        None if !power.is_affordable => label(&format!("{cost}, you have less")).ink(COLORS.worse),
        None => label(&cost).style("Faint"),
    };
    let (spell, is_hostile, name) = (power.spell, power.is_hostile, power.name.clone());
    let icon = power.icon.as_deref();
    let why_not = match power.blocked {
        Some(why) => Some(why.to_owned()),
        None => (!power.is_affordable).then(|| "There is too little Force for that".to_owned()),
    };
    // One that cannot be cast now can still be read about, also without a mouse.
    let faint = Color::WHITE.with_alpha(if why_not.is_some() { 150 } else { 255 });
    choice(tree, icon, &power.name, &power.about, Some(side))
        .tint(faint)
        .on_press(move |tree, _| {
            if let Some(why) = &why_not {
                super::complain(tree, format!("{why}."));
                return;
            }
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

/// The list of Force powers, with what is left of the Force over it.
fn powers() -> Element<Follow> {
    follow(known, |tree, known| {
        let mut head = row()
            .gap(u(0.6))
            .expand_x()
            .child(section_title("Force powers").expand_x());
        let mut all = column().gap(u(0.6)).expand();
        let force = known.force.filter(|(_, most)| *most > 0);
        let force = force.map(|(now, most)| {
            let words = label(&format!("Force {now} / {most}")).style("Item");
            head = std::mem::replace(&mut head, row()).child(words.name("force"));
            meter(share(now, most), COLORS.force, u(0.4))
        });
        all = all.child(head).children(force);
        let mut list = column().gap(u(0.25)).expand_x();
        if known.powers.is_empty() {
            list = list.child(label("No powers known").style("Faint"));
        }
        list = list.children(known.powers.iter().map(|power| power_line(tree, power)));
        let list = scroll_down().expand().child(list);
        Child::from(all.child(list))
    })
    .expand()
}

/// The ways to attack and the skills that are used by hand.
fn deeds() -> Element<Follow> {
    follow(known, |tree, known| {
        let list = |title: &str| column().gap(u(0.25)).expand_x().child(section_title(title));
        let mut all = column().gap(u(0.9)).expand_x();
        if !known.ways.is_empty() {
            let ways = known.ways.iter().map(|way| {
                let mode = way.mode;
                let name = format!("{} (rank {})", mode_label(mode), way.rank);
                let said = name.clone();
                choice(tree, way.icon.as_deref(), &name, &way.about, None)
                    .on_press(move |tree, _| aim(tree, Use::Mode(mode), &said))
            });
            all = all.child(list("Attack modes").children(ways));
        }
        let play = tree.resource::<Play>();
        let icon = play.and_then(|play| play.stepper.skill_icon_resref(COMPUTER_USE));
        let about = play.and_then(|play| play.stepper.skill_description(COMPUTER_USE));
        let about = about.unwrap_or_default();
        let skill = choice(tree, icon.as_deref(), "Computer Use", &about, None)
            .on_press(|tree, _| aim(tree, Use::Skill(COMPUTER_USE), "Computer Use"));
        all = all.child(list("Skills").child(skill));
        Child::from(scroll_down().expand().child(all))
    })
    .expand()
}

/// What the thing that is pointed at does, or the first thing while nothing is.
fn told() -> Element<Follow> {
    follow(
        |tree| {
            let pointed = tree.resource::<Pointed>().and_then(|told| told.0.clone());
            pointed.or_else(|| {
                let first = known(tree).powers.into_iter().next();
                first.map(|power| (power.name, power.about))
            })
        },
        |_, told| {
            let (name, about) = told.clone().unwrap_or_else(|| {
                let hint = "Point at something to read what it does.";
                (String::new(), hint.to_owned())
            });
            let about = label(&about)
                .style("Second")
                .wrap(Wrap::WordSmart)
                .expand_x();
            column()
                .gap(u(0.4))
                .expand()
                .child(label(&name).style("Item").ellipsis())
                .child(scroll_down().expand().child(about))
        },
    )
    .expand()
}

fn parts(_: &mut Tree, is_tight: bool) -> Element<Around> {
    let left = |at| people::left_of([&LEFT, &LEFT_TIGHT], at, at);
    let who = left(0);
    let own = left(1);
    let list = people::right(|frame| [frame.top(), frame.foot()], [true, true]);
    let all = around()
        .put(&people::standing(), people::body(leader))
        .put(&who, who.panel("Sheet", people::pad(), people::who(leader)))
        .put(&own, own.panel("Sheet", people::pad(), deeds()))
        .put(&list, list.panel("Sheet", people::pad(), powers()));
    // Where there is little room, what a thing does is told by the mouse alone.
    if is_tight {
        return all;
    }
    let about = left(2);
    all.put(
        &about,
        about.panel("Sheet", people::pad(), told()).name("about"),
    )
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    tree.insert_resource(Pointed::default());
    let body = around().put(&people::whole(), people::by_room(parts));
    let beside = row().expand_x().child(spacer()).child(close_button());
    page::page("Powers", beside, people::behind(leader), body).name("abilities")
}
