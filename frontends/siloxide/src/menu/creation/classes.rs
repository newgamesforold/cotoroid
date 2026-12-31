// SPDX-License-Identifier: GPL-3.0-or-later
//! The first step: the classes side by side, with what each is about.

use siloxide::prelude::*;
use siloxide::ui::Style;

use super::build::{FEMALE, MALE};
use super::view::{Class, View};
use super::{Creation, change, customise, get, parts, point_at, stage, start};
use crate::menu::pad::uses_pad;
use crate::ui::theme::{COLORS, SIZE};

const HELP: &str = "Choose a class. Each one shows its own build.";
/// On the way to a class only the cross is left for the classes, so the button to change one has a button of its own.
const PAD_CUSTOMISES: &str = "Y  Customise";
const LINE: &str = "Your class also opens some conversation choices.";
/// How much someone who is not pointed at is dimmed and shrunk, and in how many seconds that comes.
const DIMMED: [f32; 3] = [0.42, 0.47, 0.56];
const SHRUNK: f32 = 0.9;
const EASE: f32 = 0.32;
/// How strong the light under someone is, pointed at or not.
const LAMPS: [f32; 2] = [1.0, 0.32];

/// Where everything is, in a window of this size.
#[derive(Debug, Clone, Copy)]
struct Layout {
    margin: f32,
    side: f32,
    top: f32,
    figure: Vec2,
    spread: f32,
}

impl Layout {
    fn of(size: Vec2) -> Self {
        let margin = size.y * 0.03;
        let top = margin + SIZE * 3.2;
        let height = (size.y * 0.6 - top) / 1.06;
        let width = (size.x * 0.25).min(height * 0.58);
        Self {
            margin,
            side: (size.x * 0.025).max(margin),
            top,
            figure: Vec2::new(width, height),
            spread: (size.x * 0.27).min(width * 1.25),
        }
    }

    /// The middle of one of so many people.
    fn middle(&self, size: Vec2, at: usize, count: usize) -> f32 {
        size.x * 0.5 + (at as f32 - (count as f32 - 1.0) * 0.5) * self.spread
    }
}

/// The classes, the one pointed at, man or woman, how often something was changed, and whether a gamepad was used last.
type Seen = (Vec<Class>, usize, i32, u64, bool);

fn text(tree: &Tree) -> Option<Seen> {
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

pub fn page(tree: &mut Tree, size: Vec2) -> Element<Plain> {
    let layout = Layout::of(size);
    let rows = get(tree, |creation| {
        let classes = creation.build.view().classes.iter();
        classes.map(|class| class.row).collect::<Vec<_>>()
    });
    let count = rows.len();
    // The view goes on a little below the light, so that nothing of it is cut off.
    let tall = layout.figure.y * 1.12;
    let mut all = plain().mouse(MouseFilter::Ignore);
    for (at, row) in rows.iter().enumerate() {
        let left = layout.middle(size, at, count) - layout.figure.x * 0.5;
        all = all.child(
            stage::figure(Some(*row))
                .at(left, layout.top, layout.figure.x, tall)
                .control(|control| control.pivot = Vec2::new(0.5, 1.0))
                .behavior(Stand { at, share: None }),
        );
    }
    let lamps = (0..count).map(|at| {
        let place = Vec2::new(
            layout.middle(size, at, count),
            layout.top + tall * (1.0 - 0.075),
        );
        (place, layout.figure.x * 0.34)
    });
    let lamps: Vec<(Vec2, f32)> = lamps.collect();
    all.behavior(Lamps { lamps }).child(
        follow(text, move |tree, seen| {
            words(tree, size, layout, seen.as_ref())
        })
        .fill()
        .mouse(MouseFilter::Ignore),
    )
}

/// Everything that is written, and the buttons.
fn words(tree: &mut Tree, size: Vec2, layout: Layout, seen: Option<&Seen>) -> Element<Plain> {
    let all = plain().mouse(MouseFilter::Ignore);
    let Some((classes, pointed, gender, _, is_pad)) = seen else {
        return all;
    };
    let Layout { margin, side, .. } = layout;
    let wide = SIZE * 6.5;
    let genders = row()
        .gap(0.0)
        .at(
            size.x - side - wide * 2.0,
            margin + SIZE * 0.4,
            wide * 2.0,
            SIZE * 2.4,
        )
        .children([(FEMALE, "Female"), (MALE, "Male")].map(|(own, name)| {
            button(name)
                .style("Choice")
                .name(name)
                .toggle()
                .on_if(own == *gender)
                // Enter still begins after a click here.
                .focus(FocusMode::None)
                .min_size(wide, SIZE * 2.4)
                .on_press(move |tree, _| change(tree, |creation| creation.build.set_gender(own)))
        }));
    let mut all = all
        .child(
            label("New character")
                .style("Heading")
                .at(side, margin, size.x * 0.5, SIZE * 2.6),
        )
        .child(
            label(HELP)
                .style("Faint")
                .at(side, margin + SIZE * 2.5, size.x * 0.5, SIZE * 1.6),
        )
        .child(genders);

    let under = layout.figure.y * 1.06;
    for (at, class) in classes.iter().enumerate() {
        let left = layout.middle(size, at, classes.len()) - layout.spread * 0.5;
        let is_pointed = at == *pointed;
        all = all.child(card(class, at, is_pointed, under, layout.spread).at(
            left,
            layout.top,
            layout.spread,
            under + SIZE * 5.3,
        ));
    }

    let bar = SIZE * 2.5;
    let bottom = size.y - margin - SIZE * 2.6;
    if let Some(class) = classes.get(*pointed) {
        let width = (size.x * 0.62).max(SIZE * 24.6);
        let width = width.min(size.x - side * 2.0).min(size.y * 1.25);
        let top = layout.top + under + SIZE * 5.5;
        all = all.child(about(class).at(
            (size.x - width) * 0.5,
            top,
            width,
            (bottom - top - margin * 0.4).max(SIZE * 4.0),
        ));
    }

    let (begin, issue) = beginning(tree);
    let wide = SIZE * 9.0;
    let first = size.x - side - wide * 1.45;
    let is_ready = issue.is_empty();
    let hint = if *is_pad {
        format!("B  Back    D-pad  Class    {PAD_CUSTOMISES}    Start  {begin}")
    } else {
        format!("Esc  Back    Left / Right  Class    Enter  {begin}")
    };
    all.child(
        label(&hint)
            .style("Faint")
            .name("keys")
            .at(side, bottom, size.x * 0.45, bar),
    )
    .child(
        label(&issue)
            .name("issue")
            .style("SmallError")
            .wrap(Wrap::WordSmart)
            .text_align(Align::End)
            .at(
                size.x * 0.3,
                bottom - SIZE * 2.6,
                size.x * 0.7 - side,
                SIZE * 2.4,
            ),
    )
    .child(
        button("Customise")
            .style("Choice")
            .disabled(classes.is_empty())
            .on_press(|tree, _| customise(tree))
            .at(first - wide - SIZE * 0.8, bottom, wide, bar),
    )
    .child(
        button(&begin)
            .name("start")
            .style("Primary")
            .disabled(!is_ready)
            .on_press(|tree, _| start(tree))
            .then(|tree, node| {
                // Only at first: whoever has moved on to another button stays there.
                tree.defer(move |tree| {
                    if tree.focused().is_none() {
                        tree.grab_focus(node);
                    }
                });
            })
            .at(first, bottom, wide * 1.45, bar),
    )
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

/// The name of a class under the one who shows it, and its numbers. All of it can be pressed.
fn card(class: &Class, at: usize, is_pointed: bool, under: f32, width: f32) -> Element<ButtonBox> {
    let color = if is_pointed {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let feats = class.granted_feats;
    let numbers = format!(
        "Vitality {} per level  ·  {feats} starting {}\nSkill points {} to start, then {} per level",
        class.hit_die,
        if feats == 1 { "feat" } else { "feats" },
        class.skill_points,
        class.skill_points_per_level,
    );
    let faint = if is_pointed {
        COLORS.text
    } else {
        COLORS.text_2.with_alpha(178)
    };
    let name = label(&class.name)
        .style("Heading")
        .look(Style::new().text(color).size(SIZE * 1.45))
        .text_align(Align::Center)
        .at(0.0, under + SIZE * 0.1, width, SIZE * 2.2);
    let numbers = label(&numbers)
        .style("Faint")
        .look(Style::new().text(faint))
        .text_align(Align::Center)
        .at(0.0, under + SIZE * 2.2, width, SIZE * 3.0);
    button_box(
        plain()
            .mouse(MouseFilter::Ignore)
            .child(name)
            .child(numbers),
    )
    .style("Bare")
    .name(&format!("class {}", class.row))
    .label(&class.name)
    .focus(FocusMode::None)
    .on_press(move |tree, _| point_at(tree, at))
}

/// What the game says about a class.
fn about(class: &Class) -> Element<Panel> {
    let text = label(&parts::tidy(&class.description))
        .wrap(Wrap::WordSmart)
        .expand_x();
    let foot = row()
        .child(label(LINE).style("Faint").ellipsis().expand_x())
        .child(label(parts::PERMANENT).style("SmallGold"));
    let content = column()
        .gap(0.4 * SIZE)
        .child(scroll_down().child(text).name(&class.label).expand())
        .child(foot);
    panel().child(content).style("Card")
}

/// Whoever is pointed at steps forward.
#[derive(Debug)]
struct Stand {
    at: usize,
    /// How far forward they are, from 0 to 1.
    share: Option<f32>,
}

impl Behavior for Stand {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let is_pointed = get(tree, |creation| creation.pointed == self.at);
        let wanted = f32::from(u8::from(is_pointed));
        let step = delta / EASE;
        let share = match self.share {
            Some(share) if share == wanted => return,
            Some(share) => share + (wanted - share).clamp(-step, step),
            None => wanted,
        };
        self.share = Some(share);
        let left = 1.0 - share;
        let eased = 1.0 - left * left * left;
        let [red, green, blue] = DIMMED.map(|part| ((part + (1.0 - part) * eased) * 255.0) as u8);
        if let Some(control) = tree.control(node) {
            control.scale = Vec2::splat(SHRUNK + (1.0 - SHRUNK) * eased);
            control.tint = Color::rgb(red, green, blue);
        }
    }
}

/// Has the room light the floor under everyone.
#[derive(Debug)]
struct Lamps {
    lamps: Vec<(Vec2, f32)>,
}

impl Behavior for Lamps {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        if let Some(creation) = tree.resource_mut::<Creation>() {
            let mut lamps = [[0.0; 4]; 4];
            let all = self.lamps.iter().enumerate();
            for (lamp, (at, (place, width))) in lamps.iter_mut().zip(all) {
                let energy = LAMPS[usize::from(at != creation.pointed)];
                *lamp = [place.x, place.y, *width, energy];
            }
            creation.stage.lamps = lamps;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_has_room_in_every_window() {
        for size in [Vec2::new(1440.0, 810.0), Vec2::new(1080.0, 810.0)] {
            let layout = Layout::of(size);
            let edge = layout.middle(size, 2, 3) + layout.figure.x * 0.5;
            assert!(edge <= size.x, "{size}: {layout:?}");
            assert!(layout.top + layout.figure.y * 1.06 <= size.y * 0.61);
        }
    }
}
