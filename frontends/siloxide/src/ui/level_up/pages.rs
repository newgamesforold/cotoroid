// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps on the way to a new level: the class, an ability, skills, feats, powers, and all of it once more.

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{LevelUpClassView, LevelUpOptionsView, LevelUpSkillView};
use siloxide::prelude::*;

use super::draft::{Choices, Step, needs, picks, power_picks};
use super::help::Topic;
use super::{ABILITIES, change, explain};
use crate::play::Play;
use crate::ui::character::well;
use crate::ui::kit::{Ink, stat, u};
use crate::ui::people;
use crate::ui::section_title;
use crate::ui::theme::COLORS;

/// The side of the pictures in the lists.
const WELL: f32 = 2.0;

/// All that a step is made of.
#[derive(Clone, Copy)]
pub struct Form<'a> {
    pub tree: &'a Tree,
    pub options: &'a LevelUpOptionsView,
    pub class: &'a LevelUpClassView,
    pub choices: &'a Choices,
    /// The list is too narrow for a name and its buttons side by side.
    pub is_narrow: bool,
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

fn small(text: &str) -> Element<Label> {
    label(text).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

/// The title of a step and what it is about, a number beside it, and the list below.
fn sheet(
    title: &str,
    about: &str,
    number: Option<(String, String, bool)>,
    list: Element<Column>,
) -> Element<Column> {
    let words = column()
        .gap(u(0.15))
        .expand_x()
        .child(label(title).style("Name"))
        .child(small(about));
    let mut head = row().gap(u(1.0)).expand_x().child(words);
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
        .child(
            scroll_down()
                .expand()
                .child(people::beside_bar(list.gap(u(0.25)).expand_x())),
        )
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

/// Buttons that take a point away and add one.
fn stepper(
    name: &str,
    can: [bool; 2],
    act: impl Fn(&mut Tree, bool) + Copy + 'static,
) -> [Element<Button>; 2] {
    let step = |sign: &str, label: &str, can: bool, up: bool| {
        button(sign)
            .style("SmallButton")
            .label(&format!("{name} {label}"))
            .name(&format!("{name} {label}"))
            .min_size(u(2.6), u(2.0))
            .align_y(Align::Center)
            .disabled(!can)
            .on_press(move |tree, _| act(tree, up))
    };
    [
        step("\u{2212}", "less", can[0], false),
        step("+", "more", can[1], true),
    ]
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
        column().children(rows),
    )
}

fn abilities(form: Form<'_>) -> Element<Column> {
    let left = form.choices.ability_points(form.options);
    let rows = (0_u8..).zip(ABILITIES).zip(form.options.abilities);
    let rows = rows.map(|((place, name), base)| {
        let added = form.choices.ability(place);
        let value = plus(&base.to_string(), added);
        let words = label(name).expand_x().align_y(Align::Center);
        let buttons = stepper(name, [added > 0, left > 0], move |tree, up| {
            change(tree, |choices| choices.change_ability(place, up));
        });
        let number = number(&value, added, "Value");
        let content = if form.is_narrow {
            let under = row().expand_x().child(number.expand_x()).children(buttons);
            row().child(column().expand_x().child(words).child(under))
        } else {
            row().child(words).child(number).children(buttons)
        };
        explains(line(added > 0, content), Topic::Ability(place))
    });
    sheet(
        "Ability point",
        "Raise one ability. It stays raised.",
        Some((left.to_string(), "Points left".to_owned(), left > 0)),
        column().children(rows),
    )
}

fn plus(base: &str, added: u32) -> String {
    match added {
        0 => base.to_owned(),
        added => format!("{base} +{added}"),
    }
}

fn number(text: &str, added: u32, style: &str) -> Element<Label> {
    label(text)
        .style(style)
        .ink(if added > 0 {
            COLORS.highlight
        } else {
            COLORS.text
        })
        .min_width(u(5.0))
        .text_align(Align::End)
        .align_y(Align::Center)
}

fn skills(form: Form<'_>) -> Element<Column> {
    let class = form.class;
    let left = form.choices.skill_points(class);
    let mut list = column();
    for (is_own, title) in [(true, "Class skills"), (false, "Cross-class skills")] {
        let rows = class.skills.iter();
        let mut rows = rows
            .filter(|skill| skill.class_skill == is_own)
            .map(|skill| skill_line(form, skill))
            .peekable();
        if rows.peek().is_some() {
            list = list.child(section_title(title)).children(rows);
        }
    }
    let reset = button("Reset skills")
        .style("Choice")
        .align_x(Align::End)
        .disabled(form.choices.skills.is_empty())
        .on_press(|tree, _| change(tree, |choices| choices.skills.clear()));
    sheet(
        "Skills",
        "Class skills cost less and go higher than cross-class skills.",
        Some((
            left.to_string(),
            format!("Points left of {}", class.skill_points),
            left > 0,
        )),
        list,
    )
    .child(reset)
}

fn skill_line(form: Form<'_>, skill: &LevelUpSkillView) -> Element<Panel> {
    let row_id = skill.skill.row;
    let added = form.choices.ranks(row_id);
    let name = row_display(&skill.skill);
    let play = form.tree.resource::<Play>();
    let icon = play.and_then(|play| play.stepper.skill_icon_resref(row_id));
    let ranks = format!(
        "{} / {}",
        plus(&skill.ranks.to_string(), added),
        skill.max_rank
    );
    let can = [added > 0, form.choices.can_add_rank(form.class, skill)];
    let cost = label(&format!("costs {} per rank", skill.cost)).style("Faint");
    // Two lines, so that the buttons fit in a narrow list.
    let over = row()
        .expand_x()
        .child(label(&name).wrap(Wrap::WordSmart).expand_x())
        .child(number(&ranks, added, "Strong").min_width(u(3.0)));
    let under = row()
        .expand_x()
        .child(cost.wrap(Wrap::WordSmart).expand_x().align_y(Align::Center))
        .children(stepper(&name, can, move |tree, up| {
            change(tree, |choices| choices.change_rank(row_id, up));
        }));
    let words = column().expand_x().child(over).child(under);
    let content = row()
        .child(well(form.tree, icon.as_deref(), u(WELL)))
        .child(words);
    explains(line(added > 0, content), Topic::Skill(row_id))
}

/// Something that is taken or not, with its picture.
fn pick(
    form: Form<'_>,
    icon: Option<&str>,
    name: &str,
    is_chosen: bool,
    can: bool,
    act: impl Fn(&mut Tree) + 'static,
) -> Element<Panel> {
    let choice = check_box(name)
        .wrap(Wrap::WordSmart)
        .expand_x()
        .align_y(Align::Center)
        .on_if(is_chosen)
        .disabled(!is_chosen && !can)
        .on(move |tree, _, _: &Toggled| act(tree));
    let content = row().child(well(form.tree, icon, u(WELL))).child(choice);
    line(is_chosen, content)
}

fn feats(form: Form<'_>) -> Element<Column> {
    let class = form.class;
    let (taken, most) = (form.choices.feats.len(), picks(class));
    let play = form.tree.resource::<Play>();
    let mut list = column();
    let sheet_of = play.and_then(|play| play.stepper.character_sheet(form.options.actor));
    let known: Vec<String> = sheet_of
        .iter()
        .flat_map(|sheet| &sheet.feats)
        .map(row_display)
        .collect();
    if !known.is_empty() {
        list = list
            .child(section_title("Feats you already have"))
            .child(small(&known.join(", ")));
    }
    let rows = class.feats.iter().map(|feat| {
        let row_id = feat.feat.row;
        let mut name = row_display(&feat.feat);
        if feat.bonus && !feat.regular {
            name += "  (bonus feat)";
        } else if !feat.bonus && !feat.regular {
            let why = needs(class, feat);
            name += &format!("  ({})", why.unwrap_or_else(|| "not yet".to_owned()));
        }
        let icon = play.and_then(|play| play.stepper.feat_icon_resref(row_id));
        let is_chosen = form.choices.feats.contains(&row_id);
        let can = form.choices.can_take_feat(class, row_id);
        let of = class.clone();
        let line = pick(form, icon.as_deref(), &name, is_chosen, can, move |tree| {
            change(tree, |choices| choices.switch_feat(&of, row_id));
        });
        explains(line, Topic::Feat(row_id))
    });
    let [regular, bonus] = class.feat_picks;
    sheet(
        "Feats",
        &format!(
            "{regular} regular and {bonus} bonus picks. A feat that only a bonus pick takes says so."
        ),
        Some((
            format!("{taken} / {most}"),
            "Chosen".to_owned(),
            taken < most,
        )),
        list.children(rows),
    )
}

fn powers(form: Form<'_>) -> Element<Column> {
    let class = form.class;
    let (taken, most) = (form.choices.powers.len(), power_picks(class));
    let play = form.tree.resource::<Play>();
    let rows = class.powers.iter().map(|power| {
        let row_id = power.row;
        let icon = play.and_then(|play| play.stepper.power_icon_resref(row_id));
        let is_chosen = form.choices.powers.contains(&row_id);
        let can = form.choices.can_take_power(class, row_id);
        let of = class.clone();
        let name = row_display(power);
        let line = pick(form, icon.as_deref(), &name, is_chosen, can, move |tree| {
            change(tree, |choices| choices.switch_power(&of, row_id));
        });
        explains(line, Topic::Power(row_id))
    });
    sheet(
        "Force powers",
        "Choose the powers this level teaches.",
        Some((
            format!("{taken} / {most}"),
            "Chosen".to_owned(),
            taken < most,
        )),
        column().children(rows),
    )
}

/// All that was chosen, before it is sent.
fn summary(form: Form<'_>) -> Element<Column> {
    let (class, choices) = (form.class, form.choices);
    let mut list = column();
    if let Some(why) = choices.unspent(form.options, class) {
        let why = label(why).style("Gold").wrap(Wrap::WordSmart);
        list = list.child(why.expand_x().name("unspent"));
    }
    let mut parts = Vec::new();
    let mut section = |title: &str, note: Option<String>, lines: Vec<String>| {
        let head = row()
            .expand_x()
            .child(section_title(title).expand_x())
            .children(note.map(|note| label(&note).style("Faint")));
        let mut all = column().gap(u(0.25)).expand_x().child(head);
        if lines.is_empty() {
            all = all.child(label("None").style("Faint"));
        }
        let lines = lines.into_iter().map(|text| {
            let words = label(&text).wrap(Wrap::WordSmart).expand_x();
            line(false, row().child(words))
        });
        parts.push(all.children(lines));
    };
    let name = row_display(&class.class);
    section(
        "Class",
        None,
        vec![format!("{name}, class level {}", class.class_level)],
    );
    if form.options.ability_points > 0 {
        let lines = choices.abilities.iter().filter_map(|(ability, points)| {
            Some(format!(
                "{} +{points}",
                ABILITIES.get(usize::from(*ability))?
            ))
        });
        let left = choices.ability_points(form.options);
        section(
            "Ability point",
            Some(format!("Points left: {left}")),
            lines.collect(),
        );
    }
    let lines = choices.skills.iter().filter_map(|(row, ranks)| {
        let skill = super::draft::skill(class, *row)?;
        Some(format!("{} +{ranks}", row_display(&skill.skill)))
    });
    let left = choices.skill_points(class);
    section(
        "Skills",
        Some(format!("Points left: {left}")),
        lines.collect(),
    );
    let lines = choices.feats.iter();
    let lines = lines.filter_map(|row| Some(row_display(&super::draft::feat(class, *row)?.feat)));
    section("Feats", None, lines.collect());
    let powers = class.powers.iter();
    let lines = powers.filter(|power| choices.powers.contains(&power.row));
    section("Powers", None, lines.map(row_display).collect());
    if !class.granted_feats.is_empty() {
        let lines = class.granted_feats.iter().map(row_display);
        section("Granted", None, lines.collect());
    }
    sheet(
        "Summary",
        "Confirm takes exactly these picks. Auto-fill the rest also lets the game spend what is left.",
        None,
        list.children(parts),
    )
}
