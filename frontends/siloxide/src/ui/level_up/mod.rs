// SPDX-License-Identifier: GPL-3.0-or-later
//! A new level (`level_up_screen.gd`): what may be chosen is what the core offers, and it decides whether the choice holds.

mod draft;
mod help;
mod pages;

use cotoroid_frontend::stepper::{level_up_refusal_sentence, row_display};
use cotoroid_protocol::{EntityId, LevelUpChoices, LevelUpClassView, LevelUpOptionsView};
use siloxide::prelude::*;

pub use self::draft::Choices;
use self::draft::{Step, offered, picks, power_picks, steps};
use self::help::Topic;
use self::pages::{Form, first_topic};
use super::backdrop::{self, Bay};
use super::bay::{Around, Frame, GAP, Put, Spot, around};
use super::kit::{Ink, stat, u};
use super::page;
use super::theme::COLORS;
use super::{Page, Screens, complain, hud, member, open, people, praise, section_title, with_play};
use crate::menu::Program;
use crate::play::Play;

const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];
const SAVES: [&str; 3] = ["Fortitude", "Reflex", "Will"];

/// What is told about below the list. A resource of the tree while the screen is there.
#[derive(Debug, Default)]
struct Told(Option<Topic>);

#[derive(Debug, Clone, PartialEq)]
struct Offer {
    member: EntityId,
    options: Result<LevelUpOptionsView, String>,
    choices: Choices,
    /// The core has not answered yet.
    is_sent: bool,
}

fn offer(tree: &Tree) -> Option<Offer> {
    let member = member(tree)?;
    let screens = tree.resource::<Screens>()?;
    let options = tree.resource::<Play>()?.stepper.level_up_options(member);
    let offers_new = tree
        .resource::<Program>()
        .is_some_and(|program| program.options.level_up_new_classes);
    Some(Offer {
        member,
        options: options
            .map(|options| offered(options, offers_new))
            .map_err(|why| level_up_refusal_sentence(why).to_owned()),
        choices: screens.level_up.clone(),
        is_sent: screens.level_up_sent.is_some(),
    })
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.level_up = Choices::default();
    }
    tree.insert_resource(Told::default());
    // Where there is little room, the lists have the whole page.
    let behind = backdrop::with_bay(|tree| {
        let frame = Frame::of(tree.ui_size());
        let shift = if frame.is_tight() { frame.aside() } else { 0.0 };
        Bay {
            shift,
            ..Bay::EMPTY
        }
    });
    let shown = |tree: &Tree| (offer(tree), Frame::of(tree.ui_size()).is_tight());
    let content = follow(
        |tree| {
            let frame = Frame::of(tree.ui_size());
            (offer(tree), frame.is_tight(), frame.is_narrow())
        },
        |tree, (offer, is_tight, is_narrow)| {
            let Some(offer) = offer else {
                return Child::from(refusal("Nobody is here."));
            };
            match &offer.options {
                Ok(options) => {
                    let room = Room {
                        is_tight: *is_tight,
                        is_narrow: *is_narrow,
                    };
                    form(tree, offer, options, room)
                }
                Err(why) => refusal(why).into(),
            }
        },
    );
    let body = around()
        .put(&people::whole(), people::by_room(figure_of))
        .put(&people::whole(), content);
    let beside = row()
        .gap(u(1.0))
        .expand_x()
        .child(follow(shown, |_, (offer, is_tight)| {
            way(offer.as_ref(), *is_tight)
        }))
        .child(spacer())
        .child(hud::page_button("Cancel", Page::Character));
    page::page("Level up", beside, behind, body).name("level up")
}

/// Whoever gets the level, if there is room for them.
fn figure_of(_: &mut Tree, is_tight: bool) -> Element<Around> {
    if is_tight {
        return around();
    }
    around().put(&people::standing(), people::body(member))
}

/// Why there is nothing to choose, on its own panel.
fn refusal(why: &str) -> Element<Around> {
    let spot = people::left(0, 3);
    let words = label(why).style("Error").wrap(Wrap::WordSmart);
    around().put(&spot, spot.panel("Sheet", people::pad(), words))
}

fn change(tree: &mut Tree, act: impl FnOnce(&mut Choices)) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        act(&mut screens.level_up);
        screens.message.clear();
    }
}

fn explain(tree: &mut Tree, topic: Topic) {
    if let Some(told) = tree.resource_mut::<Told>() {
        told.0 = Some(topic);
    }
}

/// Where one is among the steps.
fn place(choices: &Choices, steps: &[Step]) -> usize {
    let at = steps.iter().position(|step| Some(*step) == choices.step);
    at.unwrap_or_default()
}

/// The steps beside the title, with where one is. Where there is little room, only that one.
fn way(offer: Option<&Offer>, is_tight: bool) -> Element<Row> {
    let all = row().gap(u(0.4)).align_y(Align::Center);
    let Some((options, choices)) =
        offer.and_then(|offer| Some((offer.options.as_ref().ok()?, &offer.choices)))
    else {
        return all;
    };
    let Some(class) = choices.class(options) else {
        return all;
    };
    let steps = steps(options, class);
    let now = place(choices, &steps);
    if is_tight {
        let words = format!("Step {} of {}: {}", now + 1, steps.len(), steps[now].name());
        return all.child(label(&words).style("Second"));
    }
    all.children(steps.iter().enumerate().map(|(at, step)| {
        let color = match at.cmp(&now) {
            std::cmp::Ordering::Less => COLORS.text,
            std::cmp::Ordering::Equal => COLORS.highlight,
            std::cmp::Ordering::Greater => COLORS.text_2,
        };
        let words = label(&format!("{}  {}", at + 1, step.name())).ink(color);
        // Only where one is has a box around it.
        if at == now {
            Child::from(panel().style("Chosen").child(margin(u(0.2)).child(words)))
        } else {
            margin(u(0.5)).child(words).into()
        }
    }))
}

/// Where the parts of the page are.
struct Spots {
    list: Spot,
    gains: Spot,
    /// What the thing that is pointed at does. None where there is little room: it is below the gains then.
    help: Option<Spot>,
    foot: Spot,
}

/// How little room there is for the page.
#[derive(Debug, Clone, Copy)]
struct Room {
    is_tight: bool,
    /// The sides have no width for all that is beside each other in a wide window.
    is_narrow: bool,
}

/// How high the panel with the buttons is, with one line of them and with two, and how much of the right side the gains have
/// over the help.
const FOOT: [f32; 2] = [4.6, 7.4];
const GAINS: f32 = 0.66;

fn foot_height(frame: &Frame) -> f32 {
    u(FOOT[usize::from(frame.is_narrow() && !frame.is_tight())])
}

fn spots(is_tight: bool) -> Spots {
    let buttons = |frame: &Frame| frame.foot() - foot_height(frame);
    if is_tight {
        let across = |range: fn(&Frame) -> [f32; 2], is_right: bool, broad| {
            Spot::straight(move |frame| {
                let [top, bottom] = range(frame);
                let split = frame.left + (frame.right - frame.left) * 0.57;
                let [from, to] = if is_right {
                    [split, frame.right - frame.margin()]
                } else {
                    [frame.left + frame.margin(), split - u(GAP)]
                };
                Rect {
                    min: Vec2::new(from, top),
                    max: Vec2::new(to, bottom),
                }
            })
            .broad(broad)
        };
        return Spots {
            list: across(
                |frame| [frame.top(), frame.foot()],
                false,
                [true, false, false, true],
            ),
            gains: across(
                |frame| [frame.top(), frame.foot() - foot_height(frame) - u(GAP)],
                true,
                [false, true, false, false],
            ),
            help: None,
            foot: across(
                |frame| [frame.foot() - foot_height(frame), frame.foot()],
                true,
                [false, false, true, false],
            ),
        };
    }
    let split =
        move |frame: &Frame| frame.top() + (buttons(frame) - u(GAP) * 2.0 - frame.top()) * GAINS;
    Spots {
        list: people::left(1, 3),
        gains: people::right(move |frame| [frame.top(), split(frame)], [true, false]),
        help: Some(people::right(
            move |frame| [split(frame) + u(GAP), buttons(frame) - u(GAP)],
            [false, false],
        )),
        foot: people::right(move |frame| [buttons(frame), frame.foot()], [false, true]),
    }
}

fn form(tree: &mut Tree, offer: &Offer, options: &LevelUpOptionsView, room: Room) -> Child {
    let choices = &offer.choices;
    let Some(class) = choices.class(options) else {
        return refusal("No class can be taken.").into();
    };
    let steps = steps(options, class);
    let now = place(choices, &steps);
    let form = Form {
        tree,
        options,
        class,
        choices,
        is_narrow: room.is_narrow && !room.is_tight,
    };
    let step = steps[now];
    let is_tight = room.is_tight;
    let spots = spots(is_tight);
    let first = first_topic(form, step);
    let list = pages::page(form, step);
    let mut got = gains(form, &steps);
    let mut all = around().put(&spots.list, spots.list.panel("Sheet", people::pad(), list));
    if let Some(first) = first {
        match &spots.help {
            Some(at) => {
                all = all.put(
                    at,
                    at.panel("Sheet", people::pad(), told(first, step, true)),
                )
            }
            None => {
                got = got
                    .child(separator(Axis::X))
                    .child(told(first, step, false));
            }
        }
    }
    let gained = scroll_down().expand().child(people::beside_bar(got));
    all = all.put(
        &spots.gains,
        spots.gains.panel("Sheet", people::pad(), gained),
    );
    if !is_tight {
        let who = people::left(0, 0);
        all = all.put(&who, who.panel("Sheet", people::pad(), people::who(member)));
    }
    let lines = room.is_narrow && !is_tight;
    let foot = buttons(offer, options, class, &steps, now, lines);
    all.put(&spots.foot, spots.foot.panel("Sheet", people::pad(), foot))
        .into()
}

/// The way back and forth, and to take the level.
fn buttons(
    offer: &Offer,
    options: &LevelUpOptionsView,
    class: &LevelUpClassView,
    steps: &[Step],
    now: usize,
    two_lines: bool,
) -> Element<Column> {
    let choices = &offer.choices;
    let go = |name: &str, to: Option<Step>, style: &str| {
        button(name)
            .style(style)
            .min_width(u(5.0))
            .disabled(offer.is_sent || to.is_none())
            .on_press(move |tree, _| change(tree, |choices| choices.step = to))
    };
    let member = offer.member;
    let send = |name: &str, fills: bool, style: &str| {
        let command = choices.command(class, fills);
        button(name)
            .style(style)
            .min_width(u(5.0))
            .on_press(move |tree, _| take(tree, member, command.clone()))
    };
    let back = now.checked_sub(1).map(|at| steps[at]);
    let next = match steps.get(now + 1) {
        Some(next) => go("Next", Some(*next), "Primary"),
        None => {
            let why = choices.unspent(options, class);
            let confirm =
                send("Confirm", false, "Primary").disabled(offer.is_sent || why.is_some());
            match why {
                Some(why) => confirm.tooltip(why),
                None => confirm,
            }
        }
    };
    let fill = send("Auto-fill the rest", true, "Choice")
        .tooltip("Take the level, and let the game spend what is left")
        .disabled(offer.is_sent);
    let back = go("Back", back, "Choice");
    let line = row().gap(u(0.5)).expand_x();
    let all = column().gap(u(0.4)).expand().align_y(Align::Center);
    if two_lines {
        let line = line.child(back).child(spacer()).child(next);
        all.child(fill.expand_x()).child(line)
    } else {
        all.child(line.child(back).child(spacer()).child(fill).child(next))
    }
}

/// What the thing under the mouse does.
fn told(first: Topic, step: Step, scrolls: bool) -> Element<Follow> {
    let watch = move |tree: &Tree| {
        let topic = tree.resource::<Told>()?.0;
        let is_here = |topic: &Topic| {
            matches!(
                (topic, step),
                (Topic::Class(_), Step::Class)
                    | (Topic::Ability(_), Step::Ability)
                    | (Topic::Skill(_), Step::Skills)
                    | (Topic::Feat(_), Step::Feats)
                    | (Topic::Power(_), Step::Powers)
            )
        };
        let offer = offer(tree)?;
        help::help(
            &tree.resource::<Play>()?.stepper,
            offer.options.as_ref().ok()?,
            &offer.choices,
            topic.filter(is_here).unwrap_or(first),
        )
    };
    follow(watch, move |_, help| {
        let help = help.clone().unwrap_or_default();
        let wrapped = |text: &str| label(text).wrap(Wrap::WordSmart).expand_x();
        let mut words = column().gap(u(0.3)).expand_x();
        if !help.body.is_empty() {
            words = words.child(wrapped(&help.body));
        }
        let words = words.child(wrapped(&help.lines.join("\n")).style("Faint"));
        let words: Child = if scrolls {
            scroll_down()
                .expand()
                .child(people::beside_bar(words))
                .into()
        } else {
            words.into()
        };
        column()
            .gap(u(0.3))
            .expand()
            .child(label(&help.title).style("Name").ellipsis().expand_x())
            .child(words)
    })
    .name("help")
    .expand()
}

/// What the level gives by itself and what is still to be chosen.
fn gains(form: Form<'_>, steps: &[Step]) -> Element<Column> {
    let (options, class, choices) = (form.options, form.class, form.choices);
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();
    let signed = |number: i32| format!("{number:+}");
    let got = [
        (class.hit_points, "Vitality"),
        (class.force_points, "Force"),
        (class.attack_bonus, "Attack"),
    ];
    let mut words = column()
        .gap(u(0.5))
        .expand_x()
        .child(label(&format!("Level {}", options.new_level)).style("Name"))
        .child(small(&format!(
            "Now level {}. {}, class level {}.",
            options.level,
            row_display(&class.class),
            class.class_level
        )))
        .child(separator(Axis::X))
        .child(section_title("This level gives"))
        .child(
            row()
                .gap(u(1.0))
                .children(got.map(|(number, name)| stat(&signed(number), name, COLORS.better))),
        )
        .child(
            row().gap(u(1.0)).children(
                SAVES
                    .iter()
                    .zip(class.saves)
                    .map(|(name, number)| stat(&signed(number), name, COLORS.text)),
            ),
        )
        .child(separator(Axis::X))
        .child(section_title("Your picks"));
    let pick = |name: &str, value: String, is_open: bool| {
        let color = if is_open {
            COLORS.highlight
        } else {
            COLORS.text
        };
        row()
            .expand_x()
            .child(label(name).expand_x())
            .child(label(&value).ink(color))
    };
    for step in steps {
        let taken = |name, taken: usize, most: usize| {
            pick(name, format!("{taken} of {most}"), taken < most)
        };
        words = words.children(match step {
            Step::Ability => {
                let left = choices.ability_points(options);
                Some(pick("Ability points left", left.to_string(), left > 0))
            }
            Step::Skills => {
                let left = choices.skill_points(class);
                let words = format!("{left} of {}", class.skill_points);
                Some(pick("Skill points left", words, left > 0))
            }
            Step::Feats => Some(taken("Feats chosen", choices.feats.len(), picks(class))),
            Step::Powers => Some(taken(
                "Powers chosen",
                choices.powers.len(),
                power_picks(class),
            )),
            Step::Class | Step::Summary => None,
        });
    }
    if steps.len() == 1 {
        words = words.child(small("Nothing to choose at this level."));
    }
    if !class.granted_feats.is_empty() {
        let feats = class.granted_feats.iter().map(row_display);
        words = words
            .child(separator(Axis::X))
            .child(section_title("Granted by the class"))
            .children(feats.map(|feat| label(&feat).wrap(Wrap::WordSmart).expand_x()));
    }
    words
}

fn take(tree: &mut Tree, member: EntityId, choices: LevelUpChoices) {
    let id = with_play(tree, |play| Some(play.stepper.level_up(member, choices)));
    if let (Some(id), Some(screens)) = (id, tree.resource_mut::<Screens>()) {
        screens.level_up_sent = Some(id);
        screens.message.clear();
    }
}

/// See what became of the level that was asked for.
pub fn finish(tree: &mut Tree) {
    use cotoroid_frontend::stepper::LevelUpOutcome;
    let Some(id) = tree
        .resource::<Screens>()
        .and_then(|screens| screens.level_up_sent)
    else {
        return;
    };
    let outcome = tree
        .resource::<Play>()
        .map(|play| play.stepper.level_up_outcome(id));
    match outcome {
        None | Some(LevelUpOutcome::Pending) => return,
        Some(LevelUpOutcome::Taken) => taken(tree),
        Some(other) => complain(tree, other.sentence()),
    }
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.level_up_sent = None;
    }
}

/// Go on with the next level if there is one, or back to the sheet.
fn taken(tree: &mut Tree) {
    let sheet = member(tree).and_then(|member| {
        let stepper = &tree.resource::<Play>()?.stepper;
        let level = stepper.character_sheet(member)?.level;
        stepper.level_up_options(member).is_ok().then_some(level)
    });
    let Some(level) = sheet else {
        open(tree, Some(Page::Character));
        return;
    };
    change(tree, |choices| *choices = Choices::default());
    praise(
        tree,
        format!("Level {level} reached. Another level is waiting."),
    );
}
