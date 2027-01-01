// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the powers: the ways to attack, the Force powers and the feats of someone in the party, in a list at the left of
//! the bay. What the one under the mouse or the focus does is told at the right of it.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::AttackMode;
use siloxide::prelude::*;

use super::bay::{Around, Put, around};
use super::hud::bar::{blocked_text, mode_label};
use super::hud::commands::{Armed, Use};
use super::hud::fight::with_fight;
use super::kit::{Ink, u};
use super::theme::COLORS;
use super::{close_button, icons, member, page, people, section_title};
use crate::play::Play;

/// Something that can be read about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct About {
    name: String,
    icon: Option<String>,
    /// What it costs and which side it is on.
    terms: String,
    text: String,
}

/// What was pointed at last, to tell of it. A resource of the tree.
#[derive(Debug, Default)]
struct Pointed(Option<About>);

/// A power of whoever it is about.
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

/// A feat that works by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Feat {
    name: String,
    icon: Option<String>,
    about: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Abilities {
    /// Whoever it is about does what the player says.
    is_leader: bool,
    powers: Vec<(Power, Side)>,
    ways: Vec<Way>,
    feats: Vec<Feat>,
}

/// The side of the Force that a power is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Light,
    Dark,
    Neither,
}

impl Side {
    fn of(word: &str) -> Self {
        match word {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Neither,
        }
    }

    fn color(self) -> Color {
        match self {
            Self::Light => COLORS.light_side,
            Self::Dark => COLORS.dark_side,
            Self::Neither => COLORS.text_2,
        }
    }

    const fn words(self) -> &'static str {
        match self {
            Self::Light => "Light side",
            Self::Dark => "Dark side",
            Self::Neither => "Universal",
        }
    }
}

fn known(tree: &Tree) -> Abilities {
    let (Some(play), Some(whose)) = (tree.resource::<Play>(), member(tree)) else {
        return Abilities::default();
    };
    let stepper = &play.stepper;
    let is_leader = stepper.leader_id() == Some(whose);
    let powers = stepper.powers(whose).into_iter().map(|power| {
        let side = Side::of(stepper.spell_side(i64::from(power.spell)));
        let power = Power {
            spell: power.spell,
            name: stepper.power_name(power.spell).unwrap_or(power.label),
            icon: stepper.power_icon_resref(power.spell),
            cost: power.cost,
            is_hostile: power.hostile,
            is_affordable: power.affordable,
            blocked: power.blocked.as_ref().map(blocked_text),
            about: stepper.power_description(power.spell).unwrap_or_default(),
        };
        (power, side)
    });
    // The core tells the ways to attack only of whoever leads.
    let ways = is_leader.then(|| stepper.attack_modes());
    let ways = ways.into_iter().flatten().filter(|way| way.fits);
    let ways = ways.map(|way| Way {
        mode: way.mode,
        rank: way.rank,
        icon: stepper.mode_icon_resref(way.mode),
        about: stepper.feat_description(way.feat).unwrap_or_default(),
    });
    let sheet = stepper.character_sheet(whose);
    // What has no picture is a note of the game to itself.
    let feats = sheet.iter().flat_map(|sheet| &sheet.feats);
    let feats = feats.filter_map(|feat| {
        let icon = icons::known(tree, stepper.feat_icon_resref(feat.row).as_deref())?;
        Some(Feat {
            name: row_display(feat),
            icon: Some(icon),
            about: stepper.feat_description(feat.row).unwrap_or_default(),
        })
    });
    Abilities {
        is_leader,
        powers: powers.collect(),
        ways: ways.collect(),
        feats: feats.collect(),
    }
}

/// Have whoever the page is about lead, so that they are the one who does it.
fn lead(tree: &mut Tree) {
    let whose = member(tree);
    super::with_play(tree, |play| {
        let index = whose.and_then(|whose| play.stepper.index_of(whose));
        if let Some(index) = index {
            _ = play.stepper.set_leader(index);
        }
    });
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

/// A line that tells what it does while it is pointed at. `mark` is the colour of its side.
fn choice(
    tree: &Tree,
    about: About,
    below: Option<&str>,
    side: Option<Element<Label>>,
    mark: Option<Color>,
) -> Element<ButtonBox> {
    let mut line = row().gap(u(0.6)).expand_x();
    if let Some(icon) = icons::icon(tree, about.icon.as_deref(), u(2.0)) {
        line = line.child(icon);
    }
    let words = column()
        .expand_x()
        .align_y(Align::Center)
        .child(label(&about.name).ellipsis());
    let words = match below {
        Some(why) => words.child(label(why).style("SmallError").ellipsis()),
        None => words,
    };
    let mut line = line.child(words);
    if let Some(side) = side {
        line = line.child(side.align_y(Align::Center));
    }
    let name = about.name.clone();
    let again = about.clone();
    button_box(line)
        .style("Line")
        .name(&name)
        .label(&name)
        .expand_x()
        .draw(move |_, _, painter| {
            if let Some(color) = mark {
                let room = painter.rect();
                let edge = Rect {
                    min: room.min,
                    max: Vec2::new(room.min.x + u(0.22), room.max.y),
                };
                painter.canvas.fill_rect(edge, color);
            }
        })
        .on(move |tree, _, _: &MouseEntered| point(tree, &about))
        .on(move |tree, _, _: &FocusEntered| point(tree, &again))
}

fn point(tree: &mut Tree, at: &About) {
    if let Some(pointed) = tree.resource_mut::<Pointed>() {
        pointed.0 = Some(at.clone());
    }
}

fn about_power((power, side): &(Power, Side)) -> About {
    About {
        name: power.name.clone(),
        icon: power.icon.clone(),
        terms: format!("{}, Force cost {}", side.words(), power.cost),
        text: power.about.clone(),
    }
}

fn power_line(tree: &Tree, own: &(Power, Side), is_leader: bool) -> Element<ButtonBox> {
    let (power, side) = own;
    let cost = label(&power.cost.to_string()).style("Strong");
    let cost = if power.is_affordable {
        cost
    } else {
        cost.ink(COLORS.worse)
    };
    let (spell, is_hostile, name) = (power.spell, power.is_hostile, power.name.clone());
    let why_not = match power.blocked {
        Some(why) => Some(why),
        None => (!power.is_affordable).then_some("Too little Force"),
    };
    // One that cannot be cast now can still be read about, also without a mouse.
    let faint = Color::WHITE.with_alpha(if why_not.is_some() { 170 } else { 255 });
    let mark = (*side != Side::Neither).then(|| side.color());
    choice(tree, about_power(own), why_not, Some(cost), mark)
        .tint(faint)
        .on_press(move |tree, _| {
            if let Some(why) = why_not {
                super::complain(tree, format!("{why}."));
                return;
            }
            if !is_leader {
                lead(tree);
            }
            if is_hostile || !is_leader {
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

/// The ways to attack, the Force powers with what each costs, and the feats.
fn list() -> Element<Follow> {
    follow(known, |tree, known| {
        let part = |head: Element<Row>| column().gap(u(0.25)).expand_x().child(head);
        let title = |title: &str| row().expand_x().child(section_title(title).expand_x());
        let mut all = column().gap(u(1.0)).expand_x();
        if !known.ways.is_empty() {
            let ways = known.ways.iter().map(|way| {
                let mode = way.mode;
                let name = format!("{} (rank {})", mode_label(mode), way.rank);
                let about = About {
                    name: name.clone(),
                    icon: way.icon.clone(),
                    terms: "A way to attack with what is in hand".to_owned(),
                    text: way.about.clone(),
                };
                choice(tree, about, None, None, None)
                    .on_press(move |tree, _| aim(tree, Use::Mode(mode), &name))
            });
            all = all.child(part(title("Attack modes")).children(ways));
        }
        let mut head = title("Force powers");
        if !known.powers.is_empty() {
            let cost = label("Force cost").style("Caption").align_y(Align::End);
            head = head.child(cost).child(plain().min_size(u(0.7), 0.0));
        }
        let powers = known.powers.iter();
        let powers = powers.map(|power| power_line(tree, power, known.is_leader));
        let mut own = part(head).children(powers);
        if known.powers.is_empty() {
            own = own.child(label("No powers known").style("Faint"));
        }
        all = all.child(own);
        if !known.feats.is_empty() {
            let feats = known.feats.iter().map(|feat| {
                let about = About {
                    name: feat.name.clone(),
                    icon: feat.icon.clone(),
                    terms: "Feat".to_owned(),
                    text: feat.about.clone(),
                };
                choice(tree, about, None, None, None)
            });
            all = all.child(part(title("Feats")).children(feats));
        }
        Child::from(scroll_down().expand().child(all))
    })
    .expand()
}

/// What the thing that is pointed at does, or the first thing while nothing is.
fn told() -> Element<Follow> {
    follow(
        |tree| {
            let pointed = tree.resource::<Pointed>().and_then(|told| told.0.clone());
            pointed.or_else(|| known(tree).powers.first().map(about_power))
        },
        |tree, told| {
            let Some(about) = told else {
                let hint = "Point at something to read what it does.";
                return Child::from(label(hint).style("Second").wrap(Wrap::WordSmart));
            };
            let words = column()
                .gap(u(0.2))
                .expand_x()
                .align_y(Align::Center)
                .child(
                    label(&about.name)
                        .style("Row")
                        .wrap(Wrap::WordSmart)
                        .max_lines(2),
                )
                .child(
                    label(&about.terms)
                        .style("Caption")
                        .wrap(Wrap::WordSmart)
                        .expand_x(),
                );
            let mut head = row().gap(u(0.8)).expand_x();
            if let Some(icon) = icons::icon(tree, about.icon.as_deref(), u(4.0)) {
                head = head.child(icon);
            }
            let text = label(tidy(&about.text).trim())
                .style("Second")
                .wrap(Wrap::WordSmart)
                .expand_x();
            column()
                .gap(u(0.7))
                .expand()
                .child(head.child(words))
                .child(separator(Axis::X))
                .child(scroll_down().expand().child(text))
                .into()
        },
    )
    .expand()
}

/// A text of the game with at most one empty line between two others.
fn tidy(text: &str) -> String {
    let mut text = text.replace('\r', "");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text
}

fn parts(_: &mut Tree, _: bool) -> Element<Around> {
    let (own, party) = (people::left(0, 1), people::left(2, 2));
    let about = people::right(|frame| [frame.top(), frame.foot()], [true, true]);
    around()
        .put(&people::standing_on_scale(), people::body(member))
        .put(&people::scale(), people::alignment(member))
        .put(&people::title(), people::who(member))
        .put(&people::bars(), people::vitals(member))
        .put(&own, own.panel("Sheet", people::pad(), list()))
        .put(&party, party.panel("Sheet", people::pad(), people::party()))
        .put(
            &about,
            about.panel("Sheet", people::pad(), told()).name("about"),
        )
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    tree.insert_resource(Pointed::default());
    let body = around().put(&people::whole(), people::by_room(parts));
    let beside = row().expand_x().child(spacer()).child(close_button());
    page::page("Powers", beside, people::behind(member), body).name("abilities")
}
