// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pages that list things have in common, such as the pack and a store: the kinds to choose from, the names of the
//! columns, a row, and the card with what is worn beside what would be.

use siloxide::prelude::*;
use siloxide::ui::{Control, Direction, LongList};

use super::bay::{self, Side, Spot};
use super::figures::{Turn, brief, dice_text, number};
use super::goods::{Class, TABS, Tab};
use super::icons;
use super::inventory::Thing;
use super::item_tip::About;
use super::kit::{Ink, row_box, u};
use super::theme::COLORS;

/// How high a row is, and how wide the picture at its start.
pub const HIGH: f32 = 3.9;
pub const PICTURE: f32 = 3.5;

/// The places of a list beside the bay that has moved out of its way: what is above it, the list and the card. Where there
/// is little room, the list gets all of the height, and the card stands beside it.
#[must_use]
pub fn beside_the_bay(is_tight: bool) -> [Spot; 3] {
    const SHARES: [f32; 3] = [7.2, 25.0, 10.2];
    const TIGHT: [f32; 2] = [6.8, 20.0];
    let spot = |at: usize, broad: [bool; 4]| {
        Spot::beside(Side::Right, move |frame| {
            let [mut left, mut right] = [0.0, frame.right - frame.margin()];
            let [top, bottom] = if frame.is_tight() {
                frame.part(&TIGHT, at.min(1))
            } else {
                frame.part(&SHARES, at)
            };
            let split = frame.left + (frame.right - frame.left) * 0.6;
            match at {
                1 if frame.is_tight() => right = split - u(bay::GAP),
                2 if frame.is_tight() => left = split,
                _ => {}
            }
            Rect {
                min: Vec2::new(left, top),
                max: Vec2::new(right, bottom),
            }
        })
        .radius(bay::CLOSE)
        .aside()
        .broad(broad)
    };
    [
        spot(0, [is_tight, true, false, false]),
        spot(1, [false, false, false, is_tight]),
        spot(2, [false, false, true, false]),
    ]
}

/// The kinds of things, with how many there are of each. A kind of which there is nothing leads nowhere.
pub fn kinds(
    counts: [usize; TABS.len()],
    chosen: Tab,
    pick: impl Fn(&mut Tree, Tab) + Clone + 'static,
) -> Element<Flow> {
    let kinds = TABS.into_iter().zip(counts);
    let kinds = kinds.filter(|((tab, _), count)| *count > 0 || *tab == chosen);
    flow()
        .gap(u(0.4), u(0.3))
        .children(kinds.map(|((tab, name), count)| {
            let pick = pick.clone();
            button(&format!("{name}  {count}"))
                .style("SmallButton")
                .toggle()
                .on_if(tab == chosen)
                .name(name)
                .on_press(move |tree, _| pick(tree, tab))
        }))
}

/// The name of a column. Pressing it sorts by it, and a second time the other way round.
pub fn column_title(
    name: &str,
    is_on: bool,
    is_reversed: bool,
    press: impl Fn(&mut Tree) + 'static,
) -> Element<Button> {
    let arrow = match (is_on, is_reversed) {
        (false, _) => "",
        (true, false) => "  ▼",
        (true, true) => "  ▲",
    };
    button(&format!("{name}{arrow}"))
        .style("ColumnTitle")
        .toggle()
        .on_if(is_on)
        .name(&format!("sort by {name}"))
        .on_press(move |tree, _| press(tree))
}

/// The line of the names of the columns. `wide` is that of each, in units.
pub fn titles(
    name: Element<Button>,
    columns: impl IntoIterator<Item = (Element<Button>, f32)>,
) -> Element<Row> {
    let mut line = row()
        .gap(u(0.6))
        .child(plain().min_size(u(PICTURE), 0.0))
        .child(name.align_x(Align::Start).expand_x());
    for (title, wide) in columns {
        line = line.child(row().min_width(u(wide)).child(title));
    }
    // The bar beside the rows.
    line.child(plain().min_size(u(0.35), 0.0))
}

/// What stands in a column of a row.
pub fn cell(text: &str, style: &str, wide: f32) -> Element<Label> {
    label(text)
        .style(style)
        .ellipsis()
        .min_width(u(wide))
        .align_y(Align::Center)
}

/// By how much something is better than what is worn, with an arrow and in words.
pub fn difference(gain: i32) -> (String, Turn) {
    let by = number(f64::from(gain.abs()) / 10.0);
    match gain {
        0 => ("Same".to_owned(), Turn::Same),
        1.. => (format!("▲ {by} more"), Turn::Better),
        _ => (format!("▼ {by} less"), Turn::Worse),
    }
}

/// The column that says how something compares.
pub fn change_cell(gain: Option<i32>, wide: f32) -> Element<Label> {
    let (text, turn) = gain.map(difference).unwrap_or_default();
    cell(&text, "Ordinary", wide).ink(color(turn))
}

#[must_use]
pub fn color(turn: Turn) -> Color {
    match turn {
        Turn::Better => COLORS.better,
        Turn::Same => COLORS.text_2,
        Turn::Worse => COLORS.worse,
    }
}

/// A row of a list of things: its picture, its name with something small under it, and what stands in the columns.
pub fn row_of(
    tree: &Tree,
    icon: Option<&str>,
    title: &str,
    below: &str,
    cells: Vec<Element<Label>>,
    is_on: bool,
) -> Element<ButtonBox> {
    let side = u(PICTURE - 0.3);
    let picture: Child = match icons::icon(tree, icon, side) {
        Some(picture) => center().min_size(u(PICTURE), 0.0).child(picture).into(),
        None => plain().min_size(u(PICTURE), 0.0).untouchable().into(),
    };
    let mut names = column().expand_x().align_y(Align::Center).child(
        label(title)
            .style(if is_on { "GoldStrong" } else { "Strong" })
            .ellipsis(),
    );
    if !below.is_empty() {
        names = names.child(label(below).style("Faint").ellipsis());
    }
    let content = row()
        .gap(u(0.6))
        .child(picture)
        .child(names)
        .children(cells);
    row_box(margin(u(0.2)).child(content), is_on, false)
        .min_height(u(HIGH))
        .label(title)
        .expand_x()
}

/// What can be done with the thing that is chosen in the list above. With the arrows and a gamepad one gets here from the row
/// with the right one, or by pressing the row, and back to that row with the left one or up.
#[must_use]
pub fn deeds_of(deeds: Element<Column>) -> Element<Column> {
    deeds.name(DEEDS).behavior(Bridge { row: None })
}

const DEEDS: &str = "deeds";

/// The row was pressed: on to what can be done with it.
pub fn to_deeds(tree: &mut Tree) {
    let deeds = tree.find_anywhere(tree.root(), DEEDS);
    // Whoever clicks on it sees the buttons, and has no use for the focus.
    if tree.is_focus_shown()
        && let Some(first) = deeds.and_then(|deeds| first_open(tree, deeds))
    {
        tree.grab_focus(first);
    }
}

fn first_open(tree: &Tree, deeds: NodeId) -> Option<NodeId> {
    let takes = |node: &NodeId| {
        let control = tree.get::<Control>(*node);
        control.is_some_and(|control| control.focus == FocusMode::All && !control.disabled)
    };
    let mut all = tree.descendants(deeds).into_iter();
    all.find(|node| takes(node) && tree.is_shown(*node))
}

/// Leads the focus from a row to the deeds and back, wherever the two stand.
#[derive(Debug)]
struct Bridge {
    /// The row that the focus was on last.
    row: Option<NodeId>,
}

impl Behavior for Bridge {
    fn process(&mut self, tree: &mut Tree, deeds: NodeId, _: f32) {
        let Some(focused) = tree.focused() else {
            return;
        };
        let is_in = |tree: &Tree, wanted: &dyn Fn(NodeId) -> bool| {
            std::iter::successors(Some(focused), |node| tree.parent(*node)).any(wanted)
        };
        if is_in(tree, &|node| node == deeds) {
            let row = self.row.filter(|row| tree.is_shown(*row));
            lead(tree, focused, Direction::Left, row);
            if first_open(tree, deeds) == Some(focused) {
                lead(tree, focused, Direction::Up, row);
            }
        } else if is_in(tree, &|node| tree.get::<LongList>(node).is_some()) {
            self.row = Some(focused);
            let first = first_open(tree, deeds);
            lead(tree, focused, Direction::Right, first);
        }
    }
}

fn lead(tree: &mut Tree, from: NodeId, way: Direction, to: Option<NodeId>) {
    let has = tree
        .get::<Control>(from)
        .and_then(|control| control.neighbors[way as usize]);
    // To change a control costs a new layout, even if it is as it was.
    if has != to
        && let Some(control) = tree.control(from)
    {
        control.neighbors[way as usize] = to;
    }
}

/// What is told under the name of a thing: what its column does not say already.
#[must_use]
pub fn below_name(thing: &Thing, tab: Tab) -> String {
    if tab == Tab::Weapons {
        let hands = if thing.takes_both_hands {
            "Both hands"
        } else {
            "One hand"
        };
        return format!("{hands}, critical {}", thing.critical);
    }
    if !thing.worth.is_empty() {
        let what = if thing.good.class() == Class::Weapon {
            "damage"
        } else {
            "defence"
        };
        return format!("{} {what}", thing.worth);
    }
    String::new()
}

/// Words of a card, in as many lines as they need.
pub fn text(words: &str) -> Element<Label> {
    label(words).wrap(Wrap::WordSmart).expand_x()
}

/// What a thing is and does, in words. `places` is where it is or could be.
pub fn told(about: &About, places: &str) -> Element<Column> {
    let mut words = column()
        .gap(u(0.25))
        .expand_x()
        .child(text(&about.title).style("Item").name("title"));
    if let Some(dice) = dice_text(&about.facts) {
        words = words.child(text(&dice).style("Second"));
    }
    if !places.is_empty() {
        words = words.child(text(places).style("Faint"));
    }
    for property in &about.properties {
        words = words.child(text(&property.text).ink(match property.turn {
            Turn::Better => COLORS.better,
            Turn::Same => COLORS.text,
            Turn::Worse => COLORS.worse,
        }));
    }
    if !about.blocks.is_empty() {
        words = words.child(text(&about.blocks).ink(COLORS.worse));
    }
    if !about.text.is_empty() {
        words = words.child(text(&about.text).style("Second"));
    }
    words
}

/// The numbers of what is worn beside those with the thing, line by line.
pub fn comparison(about: &About) -> Element<Grid> {
    let has_worn = !about.now.is_empty();
    let head = |words: &str| label(words).style("Caption");
    let mut table = grid(if has_worn { 4 } else { 2 }).gap(u(1.0), u(0.15));
    if has_worn {
        table = table
            .child(plain())
            .child(head("Now"))
            .child(head("With this"))
            .child(plain());
    }
    for fact in brief(&about.facts) {
        table = table.child(label(fact.brief()).style("Second"));
        if has_worn {
            let now = about.now.iter().find(|now| now.name == fact.name);
            let now = now.map_or("", |now| now.short.as_str());
            table = table.child(label(now).style("Ordinary"));
        }
        table = table.child(label(&fact.short).style("Strong"));
        if has_worn {
            let sign = match fact.turn {
                Turn::Better => "▲ ",
                Turn::Same => "",
                Turn::Worse => "▼ ",
            };
            let change = label(&format!("{sign}{}", fact.change)).name("change");
            table = table.child(change.ink(color(fact.turn)));
        }
    }
    table
}

/// The main button, with what it does under its name.
pub fn main_button(name: &str, below: &str) -> Element<ButtonBox> {
    let ink = || Style::default().text(COLORS.on_highlight);
    let mut words = column().child(
        label(name)
            .style("Item")
            .look(ink())
            .text_align(Align::Center),
    );
    if !below.is_empty() {
        words = words.child(
            label(below)
                .style("Faint")
                .look(ink())
                .wrap(Wrap::Word)
                .max_lines(2)
                .text_align(Align::Center),
        );
    }
    button_box(words).style("Primary").name(name).label(name)
}
