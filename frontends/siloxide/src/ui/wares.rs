// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pages that list things have in common, such as the pack and a store: the kinds to choose from, the names of the
//! columns, a row, and the card with what is worn beside what would be.

use cotoroid_core::items::WeaponFamily;
use siloxide::prelude::*;
use siloxide::ui::{Control, Direction, LongList};

use super::bay::{self, Side, Spot};
use super::figures::{Fact, Turn, brief, dice_text, number};
use super::goods::{Class, FAMILIES, Good, Order, Sieve, TABS, Tab, families};
use super::icons;
use super::inventory::Thing;
use super::item_tip::{About, blocks};
use super::kit::{Ink, row_box, u};
use super::theme::COLORS;

/// How high a row of two lines is, and how wide the picture at its start.
pub const HIGH: f32 = 3.9;
const PICTURE: f32 = 3.5;
/// The same for a row of one line, which is what a list has where there is room for its columns.
const LOW: f32 = 2.5;
const SMALL_PICTURE: f32 = 2.5;
/// How high the panel over a list is that has the kinds to choose from in it, beside 31.8 for it and the list.
pub const HEAD: f32 = 7.2;
/// Between two rows.
pub const BETWEEN: f32 = 0.2;

/// How much room a list has for what it says of each thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    #[default]
    Wide,
    /// The columns that matter least are left out.
    Narrow,
    /// A second line under the name says what the columns would.
    Tight,
}

impl Fit {
    #[must_use]
    pub fn of(frame: &bay::Frame) -> Self {
        if frame.is_tight() {
            Self::Tight
        } else if frame.is_narrow() {
            Self::Narrow
        } else {
            Self::Wide
        }
    }

    /// How high a row is, in units.
    #[must_use]
    pub fn high(self) -> f32 {
        if self == Self::Tight { HIGH } else { LOW }
    }

    fn picture(self) -> f32 {
        if self == Self::Tight {
            PICTURE
        } else {
            SMALL_PICTURE
        }
    }
}

/// What stands in a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    Hands,
    Damage,
    Average,
    Critical,
    Defence,
    Gain,
    Kind,
    /// What it does, in words, and the same with more room.
    Does,
    DoesFully,
}

impl Told {
    /// Its name, how wide it is in units, and what pressing it sorts by.
    #[must_use]
    pub const fn title(self) -> (&'static str, f32, Option<Order>) {
        match self {
            Self::Hands => ("Hands", 5.9, None),
            Self::Damage => ("Damage", 4.6, None),
            Self::Average => ("Average", 5.8, Some(Order::Worth)),
            Self::Critical => ("Critical", 5.6, None),
            Self::Defence => ("Defence", 6.0, Some(Order::Worth)),
            Self::Gain => ("Against now", 7.4, Some(Order::Gain)),
            Self::Kind => ("Kind", 6.4, Some(Order::Type)),
            Self::Does => ("What it does", 19.0, None),
            Self::DoesFully => ("What it does", 25.0, None),
        }
    }

    /// What it says of a thing.
    #[must_use]
    pub fn cell(self, thing: &Thing) -> Element<Label> {
        let wide = self.title().1;
        match self {
            Self::Hands => cell(thing.hands, "Second", wide),
            Self::Damage => cell(&thing.worth, "Second", wide),
            Self::Average => cell(&thing.average, "Strong", wide),
            Self::Critical => cell(&thing.critical, "Second", wide),
            Self::Defence => cell(&thing.worth, "Strong", wide),
            Self::Gain => change_cell(thing.good.gain, wide),
            // What else it is, the card says.
            Self::Kind => {
                let kind = thing.good.kind();
                cell(kind.split(',').next().unwrap_or_default(), "Second", wide)
            }
            Self::Does | Self::DoesFully => cell(&does(thing), "Second", wide),
        }
    }
}

/// Which columns there are for a kind of things.
#[must_use]
pub fn columns(tab: Tab, fit: Fit) -> Vec<Told> {
    use Told::*;
    match (tab, fit) {
        (Tab::Weapons, Fit::Wide) => vec![Hands, Damage, Average, Critical, Gain],
        (Tab::Weapons, Fit::Narrow) => vec![Damage, Average, Gain],
        (Tab::Weapons, Fit::Tight) => vec![Average, Gain],
        (Tab::Armour, _) => vec![Defence, Gain],
        (Tab::All, Fit::Wide) => vec![Kind, Does],
        (Tab::All, _) | (_, Fit::Tight) => vec![Kind],
        (_, Fit::Wide) => vec![DoesFully],
        (_, Fit::Narrow) => vec![Does],
    }
}

/// What a thing does, in one line.
fn does(thing: &Thing) -> String {
    let worth = match thing.good.class() {
        _ if thing.worth.is_empty() => String::new(),
        Class::Weapon => format!("{} damage", thing.worth),
        _ => format!("{} defence", thing.worth),
    };
    let parts = [worth, thing.does.clone()];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join("; ")
}

/// The places of a list beside the bay that has moved out of its way: what is above it, the list and the card. Where there
/// is little room, the list gets all of the height, and the card stands beside it. `head` is how high the first one is.
#[must_use]
pub fn beside_the_bay(is_tight: bool, head: f32) -> [Spot; 3] {
    let shares = [head, 31.8 - head, 10.6];
    let spot = |at: usize, broad: [bool; 4]| {
        Spot::beside(Side::Right, move |frame| {
            let [mut left, mut right] = [0.0, frame.right - frame.margin()];
            let [top, bottom] = if frame.is_tight() {
                frame.part(&[head - 0.2, 27.0 - head], at.min(1))
            } else {
                frame.part(&shares, at)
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

/// The places of the same three on a page without the bay that is not wide enough for a third column: the card is beside the list.
#[must_use]
pub fn without_the_bay() -> [Spot; 3] {
    let spot = |at: usize, broad: [bool; 4]| {
        Spot::straight(move |frame| {
            let [mut left, mut right] = [frame.left + frame.margin(), frame.right - frame.margin()];
            let [top, bottom] = frame.part(&[HEAD, 42.4 - HEAD], at.min(1));
            let split = left + (right - left) * 0.64;
            match at {
                1 => right = split - u(bay::GAP),
                2 => left = split,
                _ => {}
            }
            Rect {
                min: Vec2::new(left, top),
                max: Vec2::new(right, bottom),
            }
        })
        .broad(broad)
    };
    [
        spot(0, [true, true, false, false]),
        spot(1, [false, false, false, true]),
        spot(2, [false, false, true, false]),
    ]
}

/// The families of weapons that there are, with how many of each, and the one that is chosen.
pub type Families = (Vec<(WeaponFamily, usize)>, Option<WeaponFamily>);

/// The families of the weapons that there are, if weapons are what is looked at.
pub fn families_of<'a>(sieve: &Sieve, goods: impl Iterator<Item = &'a Good> + Clone) -> Families {
    if sieve.tab != Tab::Weapons {
        return Families::default();
    }
    let all = Sieve {
        tab: sieve.tab,
        slot: sieve.slot,
        ..Sieve::default()
    };
    let kept = goods.filter(|good| all.keeps(good));
    (families(kept, sieve.family), sieve.family)
}

fn family_name(family: WeaponFamily) -> &'static str {
    let mut names = FAMILIES.iter();
    names
        .find(|(own, _)| *own == family)
        .map_or("", |own| own.1)
}

/// The same kinds below each other, each with its number at the right. The families of weapons are below those.
pub fn kinds_below(
    counts: [usize; TABS.len()],
    chosen: Tab,
    (families, family): &Families,
    pick: impl Fn(&mut Tree, Tab) + Clone + 'static,
    pick_family: impl Fn(&mut Tree, Option<WeaponFamily>) + Clone + 'static,
) -> Element<siloxide::ui::Column> {
    let line = |name: &str, count: usize, is_on: bool, left: f32| {
        let style = if is_on { "GoldStrong" } else { "Strong" };
        let words = row()
            .child(label(name).style(style).expand_x())
            .child(label(&count.to_string()).style("Second"));
        let pad = Sides {
            left: u(left),
            ..Sides::symmetric(u(0.7), u(0.15))
        };
        let words = margin(0.0).with(move |margin| margin.0 = pad).child(words);
        row_box(words, is_on, false)
            .name(name)
            .label(&format!("{name}, {count}"))
    };
    let mut all = column().gap(u(0.2));
    for ((tab, name), count) in TABS.into_iter().zip(counts) {
        if count == 0 && tab != chosen {
            continue;
        }
        let is_on = tab == chosen && family.is_none();
        let pick = pick.clone();
        all = all.child(line(name, count, is_on, 0.7).on_press(move |tree, _| pick(tree, tab)));
        if tab != Tab::Weapons || tab != chosen {
            continue;
        }
        for (own, count) in families.iter().copied() {
            let pick = pick_family.clone();
            let is_on = *family == Some(own);
            let line = line(family_name(own), count, is_on, 1.9);
            all = all.child(line.on_press(move |tree, _| pick(tree, Some(own))));
        }
    }
    all
}

/// The families of weapons beside each other, with a way back to all of them.
pub fn families_beside(
    (families, family): &Families,
    pick: impl Fn(&mut Tree, Option<WeaponFamily>) + Clone + 'static,
) -> Element<Flow> {
    families_after("All", families, *family, pick)
}

/// The same as a part of the kinds: what leads back to everything, all weapons, and their families.
pub fn families_in_kinds(
    everything: usize,
    (families, family): &Families,
    back: impl Fn(&mut Tree) + 'static,
    pick: impl Fn(&mut Tree, Option<WeaponFamily>) + Clone + 'static,
) -> Element<Row> {
    let first = button(&format!("All  {everything}"))
        .style("SmallButton")
        .name("All")
        .on_press(move |tree, _| back(tree));
    row()
        .gap(u(0.4))
        .child(first)
        .child(families_after("Weapons", families, *family, pick).expand_x())
}

fn families_after(
    whole: &'static str,
    families: &[(WeaponFamily, usize)],
    family: Option<WeaponFamily>,
    pick: impl Fn(&mut Tree, Option<WeaponFamily>) + Clone + 'static,
) -> Element<Flow> {
    let all = families.iter().map(|(_, count)| count).sum();
    let each = families.iter().map(|(own, count)| (Some(*own), *count));
    let chips = std::iter::once((None, all)).chain(each);
    flow()
        .gap(u(0.4), u(0.3))
        .children(chips.map(|(own, count)| {
            let pick = pick.clone();
            let name = own.map_or(whole, family_name);
            button(&format!("{name}  {count}"))
                .style("SmallButton")
                .toggle()
                .on_if(own == family)
                .name(name)
                .on_press(move |tree, _| pick(tree, own))
        }))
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
    fit: Fit,
    has_bar: bool,
    name: Element<Button>,
    columns: impl IntoIterator<Item = (Child, f32)>,
) -> Element<Margin> {
    let mut line = row()
        .gap(u(0.6))
        .child(plain().min_size(u(fit.picture()), 0.0))
        .child(name.align_x(Align::Start).expand_x());
    for (title, wide) in columns {
        line = line.child(row().min_width(u(wide)).child(title));
    }
    // Each name stands over its column, beside which there may be the bar of the list.
    let beside = u(if has_bar { 1.35 } else { 0.2 });
    margin(0.0)
        .with(move |margin| margin.0.right = beside)
        .child(line)
}

/// Whether a list has more rows than are seen, and so a bar. `name` is that of what scrolls it.
#[must_use]
pub fn has_bar(tree: &Tree, name: &str) -> bool {
    let high = |node| tree.rect(node).map_or(0.0, |rect| rect.size().y);
    let Some(scroll) = tree.find_anywhere(tree.root(), name) else {
        return false;
    };
    let mut rows = tree.children(scroll).iter();
    rows.any(|rows| high(*rows) > high(scroll) + 0.5)
}

/// The names of these columns, of which some can be sorted by.
pub fn column_titles(
    columns: &[Told],
    sort: impl Fn(Order, &str) -> Element<Button>,
) -> Vec<(Child, f32)> {
    let titles = columns.iter().map(|column| {
        let (name, wide, order) = column.title();
        let title = match order {
            Some(order) => sort(order, name).into(),
            // Its words are where those of a button would be.
            None => margin(0.0)
                .with(|margin| margin.0 = Sides::symmetric(u(0.4), u(0.15)))
                .child(label(name).style("Caption"))
                .into(),
        };
        (title, wide)
    });
    titles.collect()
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
    fit: Fit,
    icon: Option<&str>,
    title: &str,
    below: &str,
    cells: Vec<Element<Label>>,
    is_on: bool,
) -> Element<ButtonBox> {
    let wide = u(fit.picture());
    let side = wide - u(0.3);
    let picture: Child = match icons::icon(tree, icon, side) {
        Some(picture) => center().min_size(wide, 0.0).child(picture).into(),
        None => plain().min_size(wide, 0.0).untouchable().into(),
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
    row_box(margin(u(0.1)).child(content), is_on, false)
        .min_height(u(fit.high()))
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

/// What is told under the name of a thing where the columns have no room for it.
#[must_use]
pub fn below_name(thing: &Thing, tab: Tab, fit: Fit) -> String {
    if fit != Fit::Tight {
        return String::new();
    }
    if tab == Tab::Weapons {
        return format!("{}  ·  {}  ·  {}", thing.worth, thing.hands, thing.critical);
    }
    does(thing)
}

/// Words of a card, in as many lines as they need.
pub fn text(words: &str) -> Element<Label> {
    label(words).wrap(Wrap::WordSmart).expand_x()
}

/// What a thing is and does, in words. `places` is where it is or could be.
pub fn told(about: &About, places: &str) -> Element<Column> {
    let mut words = column().gap(u(0.25)).expand_x();
    if !about.title.is_empty() {
        words = words.child(text(&about.title).style("Item").name("title"));
    }
    if let Some(dice) = dice_text(&about.facts) {
        words = words.child(text(&dice).style("Second"));
    }
    if !places.is_empty() {
        words = words.child(text(places).style("Faint"));
    }
    for effect in &about.effects {
        words = words.child(text(&effect.text).ink(match effect.turn {
            Turn::Better => COLORS.better,
            Turn::Same => COLORS.text,
            Turn::Worse => COLORS.worse,
        }));
    }
    if !about.blocks.is_empty() {
        let line = text(&blocks(&about.blocks, about.names_all)).ink(COLORS.worse);
        let all = about.blocks.join("\n");
        words = words.child(line.name("blocks").mouse(MouseFilter::Pass).tooltip(&all));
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
            .child(head("In use"))
            .child(head("With this"))
            .child(plain());
    }
    // An empty place is still one of the table.
    let change = |fact: &Fact| {
        let sign = match fact.turn {
            Turn::Better => "▲ ",
            Turn::Same => "",
            Turn::Worse => "▼ ",
        };
        let change = label(&format!("{sign}{}", fact.change)).name("change");
        change.ink(color(fact.turn))
    };
    for fact in brief(&about.facts) {
        let now = about.now.iter().find(|now| now.name == fact.name);
        let is_none = |fact: &Fact| fact.short == "0";
        if fact.name == "Attack" && is_none(fact) && now.is_none_or(is_none) {
            continue;
        }
        table = table.child(label(fact.brief()).style("Second"));
        if has_worn {
            let now = now.map_or("", |now| now.short.as_str());
            table = table.child(label(now).style("Ordinary"));
        }
        table = table.child(label(&fact.short).style("Strong"));
        let Some(average) = &fact.average else {
            if has_worn {
                table = table.child(change(fact));
            }
            continue;
        };
        // What a hit does on average is what is compared, so the difference is beside that.
        if has_worn {
            table = table.child(plain());
        }
        table = table.child(label("Average").style("Second"));
        if has_worn {
            let now = now.and_then(|now| now.average.as_deref());
            table = table.child(label(now.unwrap_or_default()).style("Ordinary"));
        }
        table = table.child(label(average).style("Strong"));
        if has_worn {
            table = table.child(change(fact));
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
                .balanced()
                .max_lines(2)
                .text_align(Align::Center),
        );
    }
    button_box(words).style("Primary").name(name).label(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_no_column_is_said_under_the_name() {
        let good = super::super::goods::Good {
            slots: 1 << cotoroid_core::items::slots::RIGHT_WEAPON,
            ..Default::default()
        };
        let sword = Thing {
            good,
            worth: "4–18".to_owned(),
            average: "11".to_owned(),
            critical: "19–20 ×2".to_owned(),
            hands: "Off hand",
            does: "Keen".to_owned(),
            ..Default::default()
        };
        let wide = columns(Tab::Weapons, Fit::Wide);
        for column in [Told::Hands, Told::Damage, Told::Average, Told::Critical] {
            assert!(wide.contains(&column));
        }
        assert_eq!(below_name(&sword, Tab::Weapons, Fit::Wide), "");
        let below = below_name(&sword, Tab::Weapons, Fit::Tight);
        assert_eq!(below, "4–18  ·  Off hand  ·  19–20 ×2");
        assert_eq!(does(&sword), "4–18 damage; Keen");
    }

    #[test]
    fn a_list_with_room_for_its_columns_has_lower_rows() {
        assert!(Fit::Wide.high() < 0.7 * Fit::Tight.high());
        assert_eq!(Fit::Narrow.high(), Fit::Wide.high());
    }
}
