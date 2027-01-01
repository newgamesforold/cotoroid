// SPDX-License-Identifier: GPL-3.0-or-later
//! The first step: the classes at the left, who shows the one that is pointed at in the bay, and what it is about at
//! the right.

use siloxide::prelude::*;
use siloxide::ui::Style;

use super::build::{FEMALE, MALE};
use super::view::{Class, View};
use super::{
    Creation, beside, change, customise, get, keys, parts, point_at, stage, standing, start,
};
use crate::menu::pad::uses_pad;
use crate::ui::bay::{Put, Side, around};
use crate::ui::kit::{row_box, u};
use crate::ui::page::between_strips;
use crate::ui::theme::COLORS;

const HELP: &str = "Choose a class. Each one shows its own build.";
/// On the way to a class only the cross is left for the classes, so the button to change one has a button of its own.
const PAD_CUSTOMISES: &str = "Customise";
const LINE: &str = "Your class also opens some conversation choices.";

/// The classes, the one pointed at, man or woman, how often something was changed, and whether a gamepad was used last.
type Seen = (Vec<Class>, usize, i32, u64, bool);

fn seen(tree: &Tree) -> Option<Seen> {
    let creation = tree.resource::<Creation>()?;
    let classes = creation.build.view().classes.clone();
    Some((
        classes,
        creation.pointed,
        creation.build.gender(),
        creation.changes,
        uses_pad(tree),
    ))
}

pub fn page() -> Element<Plain> {
    plain()
        .mouse(MouseFilter::Ignore)
        .child(follow(seen, |tree, seen| words(tree, seen.as_ref())).fill())
        // The character stays when something is chosen, and only its clothes change.
        .child(
            around()
                .put(&standing(), stage::figure(0.0))
                .fill()
                .mouse(MouseFilter::Ignore),
        )
}

/// Everything that is written, and the buttons.
fn words(tree: &mut Tree, seen: Option<&Seen>) -> Element<Plain> {
    let Some((classes, pointed, gender, _, is_pad)) = seen else {
        return plain();
    };
    let feats = get(tree, |creation| {
        let of = |class: &Class| View::of(creation.build.data(), &creation.as_class(class.row));
        let feats = classes.iter().map(|class| of(class).granted_feats.len());
        feats.collect::<Vec<_>>()
    });
    let (left, right) = (
        beside(Side::Left, &[1.0], 0),
        beside(Side::Right, &[1.0], 0),
    );
    let mut body = around().put(
        &left,
        left.panel("Sheet", u(0.7), list(classes, &feats, *pointed, *gender)),
    );
    if let Some(class) = classes.get(*pointed) {
        body = body.put(&right, right.panel("Sheet", u(0.7), about(class)));
    }
    let head = row()
        .gap(u(1.0))
        .align_y(Align::Center)
        .child(label("New character").style("Value").align_y(Align::Center))
        .child(
            label(HELP)
                .style("Faint")
                .align_y(Align::Center)
                .ellipsis()
                .expand_x(),
        );
    let page = between_strips(head, foot(tree, classes, *is_pad), plain(), body);
    plain().mouse(MouseFilter::Ignore).child(page)
}

/// Man or woman, and below that the classes.
fn list(classes: &[Class], feats: &[usize], pointed: usize, gender: i32) -> Element<Column> {
    let genders = row()
        .gap(u(0.4))
        .children([(FEMALE, "Female"), (MALE, "Male")].map(|(own, name)| {
            button(name)
                .style("Choice")
                .name(name)
                .toggle()
                .on_if(own == gender)
                // Enter still begins after a click here.
                .focus(FocusMode::None)
                .expand_x()
                .on_press(move |tree, _| change(tree, |creation| creation.build.set_gender(own)))
        }));
    let cards = classes
        .iter()
        .enumerate()
        .map(|(at, class)| card(class, feats[at], at, at == pointed));
    column()
        .gap(u(0.4))
        .child(genders)
        .child(separator(Axis::X))
        .child(
            scroll_down()
                .name("classes")
                .expand()
                .child(column().gap(u(0.4)).expand_x().children(cards)),
        )
}

/// The name of a class and its numbers. All of it can be pressed.
fn card(class: &Class, feats: usize, at: usize, is_pointed: bool) -> Element<ButtonBox> {
    let color = if is_pointed {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let numbers = format!(
        "Vitality {} per level\n{feats} starting {}\n{} skill points, then {} per level",
        class.hit_die,
        if feats == 1 { "feat" } else { "feats" },
        class.skill_points,
        class.skill_points_per_level,
    );
    let text = column()
        .gap(u(0.2))
        .expand_x()
        .child(
            label(&class.name)
                .style("Item")
                .look(Style::new().text(color)),
        )
        .child(label(&numbers).style("Faint").wrap(Wrap::WordSmart));
    let mut pad = margin(u(0.8)).untouchable();
    pad = pad.with(|margin| (margin.0.top, margin.0.bottom) = (u(0.6), u(0.6)));
    row_box(pad.child(text), is_pointed, false)
        .name(&format!("class {}", class.row))
        .label(&class.name)
        .focus(FocusMode::None)
        .on_press(move |tree, _| point_at(tree, at))
}

/// What the game says about a class.
fn about(class: &Class) -> Element<Column> {
    let text = label(&parts::tidy(&class.description))
        .wrap(Wrap::WordSmart)
        .style("Second")
        .expand_x();
    column()
        .gap(u(0.6))
        .child(label(&class.name).style("Heading").wrap(Wrap::WordSmart))
        .child(separator(Axis::X))
        .child(scroll_down().child(text).name(&class.label).expand())
        .child(separator(Axis::X))
        .child(label(LINE).style("Faint").wrap(Wrap::WordSmart))
        .child(label(parts::PERMANENT).style("Caption"))
}

/// The keys, why the character cannot be played, and the two buttons.
fn foot(tree: &mut Tree, classes: &[Class], is_pad: bool) -> Element<Row> {
    let (begin, issue) = beginning(tree);
    let is_ready = issue.is_empty();
    let hints = if is_pad {
        keys(&[
            ("B", "Back"),
            ("D-pad", "Class"),
            ("Y", PAD_CUSTOMISES),
            ("Start", &begin),
        ])
    } else {
        keys(&[
            ("Esc", "Back"),
            ("Left / Right", "Class"),
            ("Enter", &begin),
        ])
    };
    let customise = button("Customise")
        .style("Choice")
        .disabled(classes.is_empty())
        .min_width(u(9.0))
        .on_press(|tree, _| customise(tree));
    let start = button(&begin)
        .name("start")
        .style("Primary")
        .disabled(!is_ready)
        .min_width(u(13.0))
        .on_press(|tree, _| start(tree))
        .then(|tree, node| {
            // Only at first: whoever has moved on to another button stays there.
            tree.defer(move |tree| {
                if tree.focused().is_none() {
                    tree.grab_focus(node);
                }
            });
        });
    let issue = label(&issue)
        .name("issue")
        .style("SmallError")
        .wrap(Wrap::WordSmart)
        .max_lines(2)
        .text_align(Align::End)
        .align_y(Align::Center)
        .expand_x();
    row()
        .gap(u(0.8))
        .align_y(Align::Center)
        .child(hints)
        .child(issue)
        .child(customise)
        .child(start)
}

/// What the button to begin says, and why it cannot be pressed.
fn beginning(tree: &Tree) -> (String, String) {
    get(tree, |creation| {
        let build = &creation.build;
        let Some(class) = creation.pointed() else {
            let none = "This install offers no class to create.";
            return ("Start".to_owned(), none.to_owned());
        };
        let name = build.full_name();
        let is_own = build.is_any_custom() && class.row == build.class();
        let text = match (is_own, name.as_str()) {
            (true, "") => "Play".to_owned(),
            (true, name) => format!("Play as {name}"),
            (false, _) => format!("Start as {}", class.name),
        };
        let view = View::of(build.data(), &creation.as_class(class.row));
        (text, view.issues.first().cloned().unwrap_or_default())
    })
}
