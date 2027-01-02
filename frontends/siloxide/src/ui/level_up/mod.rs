// SPDX-License-Identifier: GPL-3.0-or-later
//! A new level (`level_up_screen.gd`): what may be chosen is what the core offers, and it decides whether the choice holds.

mod board;
mod draft;
mod help;
mod pages;

pub(crate) use help::packed;

use cotoroid_frontend::stepper::{level_up_refusal_sentence, row_display};
use cotoroid_protocol::{EntityId, LevelUpChoices, LevelUpClassView, LevelUpOptionsView};
use siloxide::prelude::*;

pub use self::draft::Choices;
use self::draft::{Step, offered, steps};
use self::help::Topic;
use self::pages::{Form, first_topic};
use super::backdrop::{self, Bay};
use super::bay::{Around, Frame, GAP, Put, Spot, around};
use super::character::well;
use super::kit::{Ink, u};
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
    // A list that needs all of the page has it, and where there is little room every one does.
    let behind = backdrop::with_bay(|tree| {
        let frame = Frame::of(tree.ui_size());
        let shift = if frame.is_tight() || is_board(tree) {
            frame.gone()
        } else {
            0.0
        };
        Bay {
            shift,
            ..Bay::EMPTY
        }
    });
    let shown = |tree: &Tree| (offer(tree), Frame::of(tree.ui_size()).is_tight());
    let content = follow(
        |tree| {
            let size = tree.ui_size();
            (offer(tree), size)
        },
        |tree, (offer, size)| {
            let Some(offer) = offer else {
                return Child::from(refusal("Nobody is here."));
            };
            match &offer.options {
                Ok(options) => form(tree, offer, options, *size),
                Err(why) => refusal(why).into(),
            }
        },
    );
    let figure = follow(
        |tree| Frame::of(tree.ui_size()).is_tight() || is_board(tree),
        |_, is_gone| {
            if *is_gone {
                return around();
            }
            around()
                .put(&people::standing(), people::body(member))
                .put(&people::title(), people::who(member))
        },
    );
    let body = around()
        .put(&people::whole(), figure)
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

/// Whether the step is one that needs all of the page: what leads to what has to be seen at once.
fn is_board(tree: &Tree) -> bool {
    let now = offer(tree).and_then(|offer| {
        let options = offer.options.as_ref().ok()?;
        let steps = steps(options, offer.choices.class(options)?);
        steps.get(place(&offer.choices, &steps)).copied()
    });
    matches!(now, Some(Step::Feats | Step::Powers))
}

/// Why there is nothing to choose, on its own panel.
fn refusal(why: &str) -> Element<Around> {
    let spot = people::left(0, 2);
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
    /// What the level gives. A board has no room for it.
    gains: Option<Spot>,
    /// What the thing that is pointed at does. None where there is little room: it is below the gains then.
    help: Option<Spot>,
    foot: Spot,
}

/// How high the panel with the buttons is, with one line of them and with two, how high the help is over them, and how high
/// that and the buttons are below a board.
const FOOT: [f32; 2] = [4.6, 7.4];
const HELP: [f32; 2] = [16.0, 23.6];
const BELOW: [f32; 2] = [9.4, 7.6];
/// How wide the buttons are below a board.
const BUTTONS: f32 = 25.0;

fn foot_height(frame: &Frame) -> f32 {
    u(FOOT[usize::from(frame.is_narrow() && !frame.is_tight())])
}

/// A panel of a page without a bay. `range` says where it is.
pub(crate) fn flat(range: impl Fn(&Frame) -> [f32; 4] + 'static, broad: [bool; 4]) -> Spot {
    Spot::straight(move |frame| {
        let [left, top, right, bottom] = range(frame);
        Rect {
            min: Vec2::new(left, top),
            max: Vec2::new(right, bottom),
        }
    })
    .broad(broad)
}

/// The board over all of the width, and below it the help and the buttons.
fn board_spots() -> Spots {
    let split = |frame: &Frame| {
        let high = BELOW[usize::from(frame.is_tight())];
        let across = frame.right - frame.margin() - u(BUTTONS);
        (frame.foot() - u(high), across)
    };
    let (none, edge) = (false, true);
    Spots {
        list: flat(
            move |frame| {
                let (below, _) = split(frame);
                let (left, right) = (frame.left + frame.margin(), frame.right - frame.margin());
                [left, frame.top(), right, below - u(GAP)]
            },
            [edge, edge, none, none],
        ),
        gains: None,
        help: Some(flat(
            move |frame| {
                let (below, across) = split(frame);
                [
                    frame.left + frame.margin(),
                    below,
                    across - u(GAP),
                    frame.foot(),
                ]
            },
            [none, none, none, edge],
        )),
        foot: flat(
            move |frame| {
                let (below, across) = split(frame);
                [across, below, frame.right - frame.margin(), frame.foot()]
            },
            [none, none, edge, none],
        ),
    }
}

fn spots(is_tight: bool, help: f32) -> Spots {
    let buttons = |frame: &Frame| frame.foot() - foot_height(frame);
    if is_tight {
        let split = |frame: &Frame| frame.left + (frame.right - frame.left) * 0.57;
        let right = move |frame: &Frame, [top, bottom]: [f32; 2]| {
            [split(frame), top, frame.right - frame.margin(), bottom]
        };
        return Spots {
            list: flat(
                move |frame| {
                    let (left, right) = (frame.left + frame.margin(), split(frame) - u(GAP));
                    [left, frame.top(), right, frame.foot()]
                },
                [true, false, false, true],
            ),
            gains: Some(flat(
                move |frame| right(frame, [frame.top(), buttons(frame) - u(GAP)]),
                [false, true, false, false],
            )),
            help: None,
            foot: flat(
                move |frame| right(frame, [buttons(frame), frame.foot()]),
                [false, false, true, false],
            ),
        };
    }
    // Without anything to tell about, all of it is for what the level gives.
    let split = move |frame: &Frame| buttons(frame) - u(help);
    Spots {
        list: people::left(0, 2),
        gains: Some(people::right(
            move |frame| [frame.top(), split(frame) - u(GAP)],
            [true, false],
        )),
        help: Some(people::right(
            move |frame| [split(frame), buttons(frame) - u(GAP)],
            [false, false],
        )),
        foot: people::right(move |frame| [buttons(frame), frame.foot()], [false, true]),
    }
}

fn form(tree: &mut Tree, offer: &Offer, options: &LevelUpOptionsView, window: Vec2) -> Child {
    let choices = &offer.choices;
    let Some(class) = choices.class(options) else {
        return refusal("No class can be taken.").into();
    };
    let steps = steps(options, class);
    let now = place(choices, &steps);
    let step = steps[now];
    let frame = Frame::of(window);
    let (is_tight, is_board) = (frame.is_tight(), matches!(step, Step::Feats | Step::Powers));
    let spots = if is_board {
        board_spots()
    } else {
        let help = match step {
            Step::Summary => 0.0,
            // A skill has more to be told, and the level less beside it.
            Step::Skills => GAP + HELP[1],
            _ => GAP + HELP[0],
        };
        spots(is_tight, help)
    };
    let lost: f32 = spots.list.lost(window).iter().sum();
    let form = Form {
        tree,
        options,
        class,
        choices,
        is_tight,
        // Without the bar for what has no room.
        width: spots.list.place(window).size().x - lost - 2.0 * people::pad() - u(0.9),
        // Under the title with its line, and the gaps between them.
        height: spots.list.place(window).size().y - 2.0 * people::pad() - u(4.2),
    };
    let first = first_topic(form, step);
    let list = pages::page(form, step);
    // What the class gives is told again in the summary, so that it may be left out where there is no room.
    let has_grants = step == Step::Summary || !is_tight && step != Step::Skills;
    let mut got = gains(form, &steps, has_grants);
    let mut all = around().put(&spots.list, spots.list.panel("Sheet", people::pad(), list));
    if let Some(first) = first {
        match &spots.help {
            Some(at) => {
                all = all.put(
                    at,
                    at.panel("Sheet", people::pad(), told(first, step, true, is_board)),
                )
            }
            None => {
                got = got
                    .child(separator(Axis::X))
                    .child(told(first, step, false, false));
            }
        }
    }
    if let Some(at) = &spots.gains {
        let gained = scroll_down().expand().child(got);
        all = all.put(at, at.panel("Sheet", people::pad(), gained));
    }
    let lines = is_board || frame.is_narrow() && !is_tight;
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
fn told(first: Topic, step: Step, scrolls: bool, is_flat: bool) -> Element<Follow> {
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
        let mut help = help.clone().unwrap_or_default();
        // A flat panel is wide, and has no height for a list of short lines.
        if is_flat {
            help.body = help::packed(&help.body);
            help.lines = vec![help.lines.join("  ")];
        }
        let wrapped = |text: &str| label(text).wrap(Wrap::WordSmart).expand_x();
        let mut words = column().gap(u(0.3)).expand_x();
        if !help.body.is_empty() {
            words = words.child(wrapped(&help.body));
        }
        let words = words.child(wrapped(&help.lines.join("\n")).style("Faint"));
        let words: Child = if scrolls {
            scroll_down().expand().child(words).into()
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

/// What the level gives by itself.
fn gains(form: Form<'_>, steps: &[Step], has_grants: bool) -> Element<Column> {
    let (options, class) = (form.options, form.class);
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();
    let got = [
        ("Vitality", class.hit_points),
        ("Fortitude", class.saves[0]),
        ("Force", class.force_points),
        ("Reflex", class.saves[1]),
        ("Attack", class.attack_bonus),
        ("Will", class.saves[2]),
    ];
    let got = got.map(|(name, number)| {
        let color = if number > 0 {
            COLORS.better
        } else {
            COLORS.text_2
        };
        row()
            .expand_x()
            .stretch(1.0)
            .child(
                label(name)
                    .style("Second")
                    .expand_x()
                    .align_y(Align::Center),
            )
            .child(label(&format!("{number:+}")).style("Figure").ink(color))
    });
    let mut words = column()
        .gap(u(0.5))
        .expand_x()
        .child(label(&format!("Level {}", options.new_level)).style("Row"))
        .child(small(&format!(
            "Now level {}. {}, class level {}.",
            options.level,
            row_display(&class.class),
            class.class_level
        )))
        .child(separator(Axis::X))
        .child(grid(2).gap(u(1.6), u(0.1)).expand_x().children(got));
    if steps.len() == 1 {
        words = words.child(small("Nothing to choose at this level."));
    }
    if has_grants && !class.granted_feats.is_empty() {
        let stepper = form.tree.resource::<Play>().map(|play| &play.stepper);
        let feats = class.granted_feats.iter().map(|feat| {
            let icon = stepper.and_then(|stepper| stepper.feat_icon_resref(feat.row));
            let name = label(&row_display(feat)).wrap(Wrap::WordSmart).expand_x();
            row()
                .gap(u(0.5))
                .expand_x()
                .child(well(form.tree, icon.as_deref(), u(2.0)))
                .child(name.align_y(Align::Center))
        });
        words = words
            .child(separator(Axis::X))
            .child(section_title("Given by the class"))
            .children(feats);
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
