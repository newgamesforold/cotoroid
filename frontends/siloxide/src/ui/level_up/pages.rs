// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps on the way to a new level: the class, an ability, skills, feats, powers, and all of it once more.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{LevelUpClassView, LevelUpOptionsView, LevelUpSkillView};
use siloxide::prelude::*;

use super::board::{feats, powers};
use super::draft::{Choices, Step};
use super::help::Topic;
use super::{ABILITIES, change, explain};
use crate::play::Play;
use crate::ui::arrows::{arrow, between};
use crate::ui::character::well;
use crate::ui::kit::{stat, u};
use crate::ui::lineage;
use crate::ui::theme::COLORS;
use crate::ui::{icons, section_title};

/// The side of the pictures in the lists.
const WELL: f32 = 2.0;

/// All that a step is made of.
#[derive(Clone, Copy)]
pub struct Form<'a> {
    pub tree: &'a Tree,
    pub options: &'a LevelUpOptionsView,
    pub class: &'a LevelUpClassView,
    pub choices: &'a Choices,
    /// There is little room, so that all of it is closer together.
    pub is_tight: bool,
    /// How wide and how high the list is.
    pub width: f32,
    pub height: f32,
}

pub fn page(form: Form<'_>, step: Step) -> Element<Column> {
    match step {
        Step::Class => classes(form),
        Step::Ability => abilities(form),
        Step::Skills => skills(form),
        Step::Feats => feats(form),
        Step::Powers => powers(form),
        Step::Summary => summary(form),
    }
}

/// What there is to say about it first: the first thing that it lists.
pub fn first_topic(form: Form<'_>, step: Step) -> Option<Topic> {
    let class = form.class;
    match step {
        Step::Class => Some(Topic::Class(class.class.row)),
        Step::Ability => Some(Topic::Ability(0)),
        Step::Skills => {
            let own = class.skills.iter().find(|skill| skill.class_skill);
            let first = own.or_else(|| class.skills.first())?;
            Some(Topic::Skill(first.skill.row))
        }
        Step::Feats => Some(Topic::Feat(class.feats.first()?.feat.row)),
        Step::Powers => Some(Topic::Power(class.powers.first()?.row)),
        Step::Summary => None,
    }
}

pub(super) fn small(text: &str) -> Element<Label> {
    label(text).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

/// The title of a step and what it is about, a number beside it, and the list below. A board has a key to its signs there.
pub(super) fn sheet(
    title: &str,
    about: &str,
    number: Option<(String, String, bool)>,
    is_board: bool,
    list: Element<Column>,
) -> Element<Column> {
    let words = column()
        .gap(u(0.15))
        .expand_x()
        .child(label(title).style("Name"))
        .child(small(about));
    let mut head = row().gap(u(1.0)).expand_x().child(words);
    if is_board {
        head = head.child(lineage::key());
    }
    if let Some((number, name, is_open)) = number {
        let color = if is_open {
            COLORS.highlight
        } else {
            COLORS.text
        };
        let count = center().child(stat(&number, &name, color));
        head = head.child(count.name("count"));
    }
    column()
        .gap(u(0.5))
        .expand()
        .child(head)
        .child(separator(Axis::X))
        .child(scroll_down().expand().child(list.expand_x()))
}

/// Tell about something while the mouse or the keyboard is on it.
fn explains<W: Widget>(row: Element<W>, topic: Topic) -> Element<W> {
    row.on(move |tree, _, _: &MouseEntered| explain(tree, topic))
}

fn line(is_chosen: bool, content: Element<Row>) -> Element<Panel> {
    panel()
        .style(if is_chosen { "Chosen" } else { "Entry" })
        .expand_x()
        .child(content.gap(u(0.5)).expand_x())
}

/// A number with an arrow that takes a point away and one that adds one.
fn stepper(
    name: &str,
    (number, is_changed): (i32, bool),
    can: [bool; 2],
    act: impl Fn(&mut Tree, bool) + Copy + 'static,
) -> Element<Row> {
    let step = |is_more: bool| {
        let said = format!("{name} {}", if is_more { "more" } else { "less" });
        arrow(is_more)
            .label(&said)
            .name(&said)
            .disabled(!can[usize::from(is_more)])
            .on_press(move |tree, _| act(tree, is_more))
    };
    between(step(false), &number.to_string(), is_changed, step(true))
}

fn classes(form: Form<'_>) -> Element<Column> {
    let own = form.class.class.row;
    let rows = form.options.classes.iter().map(|class| {
        let row_id = class.class.row;
        let words = format!(
            "{}   class level {}, held {}",
            row_display(&class.class),
            class.class_level,
            class.held_levels
        );
        let play = form.tree.resource::<Play>();
        let icon = play.and_then(|play| play.stepper.class_icon_resref(row_id));
        let choice = button(&words)
            .style("Line")
            .text_align(Align::Start)
            .wrap(Wrap::WordSmart)
            .expand_x()
            .toggle()
            .on_if(row_id == own)
            .on_press(move |tree, _| change(tree, |choices| choices.take_class(row_id)));
        let all = row()
            .gap(u(0.5))
            .expand_x()
            .child(well(form.tree, icon.as_deref(), u(WELL)))
            .child(choice);
        explains(all.mouse(MouseFilter::Pass), Topic::Class(row_id))
    });
    sheet(
        "Class",
        "Take this level in which class?",
        None,
        false,
        column().gap(u(0.25)).children(rows),
    )
}

fn abilities(form: Form<'_>) -> Element<Column> {
    let left = form.choices.ability_points(form.options);
    let rows = (0_u8..).zip(ABILITIES).zip(form.options.abilities);
    let rows = rows.map(|((place, name), base)| {
        let added = form.choices.ability(place);
        let now = base + added as i32;
        let modifier = (now - 10).div_euclid(2);
        let words = label(name)
            .style("Row")
            .ellipsis()
            .expand_x()
            .align_y(Align::Center);
        let modifier = label(&format!("{modifier:+}"))
            .style("Second")
            .min_width(u(2.2))
            .text_align(Align::End)
            .align_y(Align::Center);
        let can = [added > 0, left > 0];
        let steps = stepper(name, (now, added > 0), can, move |tree, up| {
            change(tree, |choices| choices.change_ability(place, up));
        });
        let content = row().child(words).child(modifier).child(steps);
        let high = if form.is_tight { 2.9 } else { 3.6 };
        let line = line(added > 0, content).min_height(u(high));
        explains(line, Topic::Ability(place))
    });
    let head = row()
        .gap(u(0.5))
        .expand_x()
        .child(spacer())
        .child(label("Modifier").style("Caption"))
        .child(
            label("Score")
                .style("Caption")
                .text_align(Align::Center)
                .min_width(u(9.7)),
        );
    sheet(
        "Ability point",
        "Raise one ability. It stays raised.",
        Some((left.to_string(), "Points left".to_owned(), left > 0)),
        false,
        column().gap(u(0.25)).child(head).children(rows),
    )
}

/// What a rank costs and how many there can be, said once for all skills of a kind. What differs among them is not said.
fn terms(skills: &[&LevelUpSkillView]) -> String {
    let Some(first) = skills.first() else {
        return String::new();
    };
    let mut words = Vec::new();
    if skills.iter().all(|skill| skill.cost == first.cost) {
        let points = if first.cost == 1 { "point" } else { "points" };
        words.push(format!("{} {points} a rank", first.cost));
    }
    if skills.iter().all(|skill| skill.max_rank == first.max_rank) {
        words.push(format!("up to {}", first.max_rank));
    }
    words.join(", ")
}

fn skills(form: Form<'_>) -> Element<Column> {
    let class = form.class;
    let left = form.choices.skill_points(class);
    let mut list = column();
    for (is_own, title) in [(true, "Class skills"), (false, "Cross-class skills")] {
        let own = class.skills.iter();
        let own: Vec<_> = own.filter(|skill| skill.class_skill == is_own).collect();
        if own.is_empty() {
            continue;
        }
        let head = row()
            .expand_x()
            .child(section_title(title).expand_x())
            .child(label(&terms(&own)).style("Caption").align_y(Align::End));
        let lines = own.into_iter().map(|skill| skill_line(form, skill));
        let lines = grid(if form.is_tight { 2 } else { 1 })
            .gap(u(0.3), u(0.25))
            .expand_x()
            .children(lines);
        list = list.child(head).child(lines);
    }
    let reset = button("Reset skills")
        .style("SmallButton")
        .align_x(Align::End)
        .disabled(form.choices.skills.is_empty())
        .on_press(|tree, _| change(tree, |choices| choices.skills.clear()));
    sheet(
        "Skills",
        "Points you leave unspent are kept for the next level.",
        Some((
            left.to_string(),
            format!("Points left of {}", class.skill_points),
            left > 0,
        )),
        false,
        list.gap(u(0.3)),
    )
    .child(reset)
}

fn skill_line(form: Form<'_>, skill: &LevelUpSkillView) -> Element<Panel> {
    let row_id = skill.skill.row;
    let added = form.choices.ranks(row_id);
    let name = row_display(&skill.skill);
    let play = form.tree.resource::<Play>();
    let icon = play.and_then(|play| play.stepper.skill_icon_resref(row_id));
    let can = [added > 0, form.choices.can_add_rank(form.class, skill)];
    let now = skill.ranks + added as i32;
    let steps = stepper(&name, (now, added > 0), can, move |tree, up| {
        change(tree, |choices| choices.change_rank(row_id, up));
    });
    let words = label(&name)
        .style("Item")
        .shrink_to(0.62)
        .ellipsis()
        .expand_x()
        .align_y(Align::Center);
    let mut content = row();
    if !form.is_tight {
        let picture = well(form.tree, icon.as_deref(), u(WELL));
        content = content.child(picture.align_y(Align::Center));
    }
    let content = content.child(words).child(steps);
    let high = if form.is_tight { 2.6 } else { 3.1 };
    let line = line(added > 0, content).min_height(u(high));
    explains(line, Topic::Skill(row_id))
}

/// All that was chosen, before it is sent.
fn summary(form: Form<'_>) -> Element<Column> {
    let (class, choices) = (form.class, form.choices);
    let stepper = form.tree.resource::<Play>().map(|play| &play.stepper);
    let mut list = column();
    if let Some(why) = choices.unspent(form.options, class) {
        let why = label(why).style("Gold").wrap(Wrap::WordSmart);
        list = list.child(why.expand_x().name("unspent"));
    }
    // What was chosen, each with its picture.
    let chosen = |icon: Option<String>, name: &str, more: &str| {
        let picture = well(form.tree, icon.as_deref(), u(WELL)).align_y(Align::Center);
        let name = label(name)
            .style("Strong")
            .wrap(Wrap::WordSmart)
            .max_lines(2)
            .shrink_to(0.8)
            .expand_x()
            .align_y(Align::Center);
        let mut all = row().gap(u(0.5)).expand_x();
        if icon.is_some() {
            all = all.child(picture);
        }
        all = all.child(name);
        if !more.is_empty() {
            all = all.child(label(more).style("Figure").align_y(Align::Center));
        }
        all
    };
    let mut parts = Vec::new();
    let mut section = |title: &str, left: i64, columns: usize, lines: Vec<Element<Row>>| {
        let mut head = row().expand_x().child(section_title(title).expand_x());
        if left > 0 {
            let words = format!("{left} left to spend");
            head = head.child(label(&words).style("SmallGold").align_y(Align::End));
        }
        let all = column().gap(u(0.35)).expand_x().child(head);
        parts.push(if lines.is_empty() {
            all.child(label("Nothing chosen").style("Faint"))
        } else {
            let lines = lines.into_iter().map(|own| line(false, own));
            all.child(
                grid(columns)
                    .gap(u(0.35), u(0.3))
                    .expand_x()
                    .children(lines),
            )
        });
    };
    let name = row_display(&class.class);
    let icon = stepper.and_then(|stepper| stepper.class_icon_resref(class.class.row));
    // The content names pictures that it does not have.
    let icon = icons::known(form.tree, icon.as_deref());
    let level = class.class_level.to_string();
    section(
        "Class and its level",
        0,
        1,
        vec![chosen(icon, &name, &level)],
    );
    if form.options.ability_points > 0 {
        let lines = choices.abilities.iter().filter_map(|(ability, points)| {
            let name = ABILITIES.get(usize::from(*ability))?;
            Some(chosen(None, name, &format!("+{points}")))
        });
        let left = choices.ability_points(form.options);
        section("Ability", i64::from(left), 1, lines.collect());
    }
    if class.skill_points > 0 {
        let lines = choices.skills.iter().filter_map(|(row, ranks)| {
            let skill = super::draft::skill(class, *row)?;
            let icon = stepper?.skill_icon_resref(*row).filter(|_| !form.is_tight);
            let name = row_display(&skill.skill);
            Some(chosen(icon, &name, &format!("+{ranks}")))
        });
        let lines: Vec<_> = lines.collect();
        let columns = if lines.len() > 3 { 2 } else { 1 };
        let left = choices.skill_points(class);
        section("Skills", i64::from(left), columns, lines);
    }
    let left = |most: usize, taken: usize| i64::try_from(most.saturating_sub(taken)).unwrap_or(0);
    let most = super::draft::picks(class);
    if most > 0 {
        let lines = choices.feats.iter().filter_map(|row| {
            let feat = super::draft::feat(class, *row)?;
            let icon = stepper?.feat_icon_resref(*row);
            Some(chosen(icon, &row_display(&feat.feat), ""))
        });
        section("Feats", left(most, choices.feats.len()), 1, lines.collect());
    }
    let most = super::draft::power_picks(class);
    if most > 0 {
        let own = class.powers.iter();
        let own = own.filter(|power| choices.powers.contains(&power.row));
        let lines = own.filter_map(|power| {
            let icon = stepper?.power_icon_resref(power.row);
            Some(chosen(icon, &row_display(power), ""))
        });
        section(
            "Force powers",
            left(most, choices.powers.len()),
            1,
            lines.collect(),
        );
    }
    sheet(
        "Summary",
        "Confirm takes these picks. Auto-fill the rest also lets the game spend what is left.",
        None,
        false,
        list.gap(u(1.0)).children(parts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::level_up::draft::tests::options;

    #[test]
    fn what_all_skills_of_a_kind_have_in_common_is_said_once() {
        let options = options();
        let mut skills = options.classes[0].skills.clone();
        assert_eq!(terms(&[&skills[0]]), "1 point a rank, up to 2");
        assert_eq!(terms(&[&skills[1]]), "2 points a rank, up to 2");
        skills[1].max_rank = 1;
        assert_eq!(terms(&[&skills[0], &skills[1]]), "");
        assert_eq!(terms(&[]), "");
    }
}
