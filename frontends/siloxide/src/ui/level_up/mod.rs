// SPDX-License-Identifier: GPL-3.0-or-later
//! A new level (`level_up_screen.gd`): what may be chosen is what the core offers, and it decides whether the choice holds.

mod draft;
mod help;
mod pages;

use cotoroid_frontend::stepper::{level_up_refusal_sentence, row_display};
use cotoroid_protocol::{EntityId, LevelUpChoices, LevelUpOptionsView};
use siloxide::prelude::*;

pub use self::draft::Choices;
use self::draft::{Step, offered, picks, power_picks, steps};
use self::help::Topic;
use self::pages::{Form, first_topic};
use super::figure::{framed, look_of};
use super::kit::{Ink, stat, u};
use super::theme::COLORS;
use super::{
    Page, Screens, complain, hud, member, open, praise, section_title, with_play, workspace,
};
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
    let content = follow(offer, |tree, offer| {
        let Some(offer) = offer else {
            return Child::from(label("Nobody is here."));
        };
        match &offer.options {
            Ok(options) => form(tree, offer, options),
            Err(why) => label(why).style("Error").into(),
        }
    });
    let beside = row()
        .gap(u(1.0))
        .expand_x()
        .child(follow(offer, |_, offer| way(offer.as_ref())))
        .child(spacer())
        .child(hud::page_button("Cancel", Page::Character));
    workspace("Level up", beside, content.expand()).name("level up")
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

/// The steps, in small frames beside the title.
fn way(offer: Option<&Offer>) -> Element<Row> {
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
    all.children(steps.iter().enumerate().map(|(at, step)| {
        let color = match at.cmp(&now) {
            std::cmp::Ordering::Less => COLORS.text,
            std::cmp::Ordering::Equal => COLORS.highlight,
            std::cmp::Ordering::Greater => COLORS.text_2,
        };
        let words = format!("{}  {}", at + 1, step.name());
        panel()
            .style(if at == now { "Chosen" } else { "Entry" })
            // Away from the corners that are cut off.
            .child(margin(u(0.3)).child(label(&words).style("Faint").ink(color)))
    }))
}

fn form(tree: &mut Tree, offer: &Offer, options: &LevelUpOptionsView) -> Child {
    let choices = &offer.choices;
    let Some(class) = choices.class(options) else {
        return label("No class can be taken.").style("Error").into();
    };
    let steps = steps(options, class);
    let now = place(choices, &steps);
    let form = Form {
        tree,
        options,
        class,
        choices,
    };
    let step = steps[now];
    let mut page = pages::page(form, step);
    if let Some(first) = first_topic(form, step) {
        page = page.child(separator(Axis::X)).child(told(first, step));
    }
    let left = panel().style("Card").expand().stretch(1.5).child(page);
    let sheets = row()
        .gap(u(1.0))
        .expand()
        .child(left)
        .child(gains(form, &steps, offer.member));

    let go = |name: &str, to: Option<Step>, style: &str| {
        button(name)
            .style(style)
            .min_width(u(8.0))
            .disabled(offer.is_sent || to.is_none())
            .on_press(move |tree, _| change(tree, |choices| choices.step = to))
    };
    let member = offer.member;
    let send = |name: &str, fills: bool, style: &str| {
        let command = choices.command(class, fills);
        button(name)
            .style(style)
            .min_width(u(8.0))
            .on_press(move |tree, _| take(tree, member, command.clone()))
    };
    let back = now.checked_sub(1).map(|at| steps[at]);
    let next = match steps.get(now + 1) {
        Some(next) => go("Next", Some(*next), "Primary"),
        None => send("Confirm", false, "Primary")
            .disabled(offer.is_sent || choices.unspent(options, class).is_some()),
    };
    let foot = row()
        .gap(u(0.5))
        .expand_x()
        .child(go("Back", back, "Choice"))
        .child(spacer())
        .child(send("Auto-fill the rest", true, "Choice").disabled(offer.is_sent))
        .child(next);
    column()
        .gap(u(0.8))
        .expand()
        .child(sheets)
        .child(foot)
        .into()
}

/// What the thing under the mouse does.
fn told(first: Topic, step: Step) -> Element<Follow> {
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
    follow(watch, |_, help| {
        let help = help.clone().unwrap_or_default();
        let wrapped = |text: &str| label(text).wrap(Wrap::WordSmart).expand_x();
        let mut words = column().gap(u(0.3)).expand_x();
        if !help.body.is_empty() {
            words = words.child(wrapped(&help.body));
        }
        let words = words.child(wrapped(&help.lines.join("\n")).style("Faint"));
        column()
            .gap(u(0.3))
            .expand_x()
            .child(label(&help.title).style("Name").ellipsis().expand_x())
            .child(
                scroll_down()
                    .min_size(0.0, u(8.5))
                    .max_height(u(8.5))
                    .expand_x()
                    .child(words),
            )
    })
    .name("help")
    .expand_x()
}

/// What the level gives by itself, what is still to be chosen, and who gets it.
fn gains(form: Form<'_>, steps: &[Step], member: EntityId) -> Element<Panel> {
    let (options, class, choices) = (form.options, form.class, form.choices);
    let small = |text: &str| label(text).style("Faint").wrap(Wrap::WordSmart).expand_x();
    let signed = |number: i32| format!("{number:+}");
    let got = [
        (class.hit_points, "Hit points"),
        (class.force_points, "Force points"),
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
    let who = framed(move |tree| look_of(tree.resource::<Play>()?, member, None));
    let content = row()
        .gap(u(1.0))
        .expand()
        .child(scroll_down().expand().child(words))
        .child(who.expand().stretch(0.7).min_size(u(7.0), 0.0));
    panel().style("Card").expand().child(content)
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
