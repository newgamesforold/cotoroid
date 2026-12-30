// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that is drawn over the world.
//!
//! What is to be seen follows from the core ([`shown`]): a conversation, a store that a script opened, a box that was
//! searched. Only which page of their own things the player looks at is decided here ([`Screens`]). The widgets are built
//! again whenever what they show has changed (`follow`), so none of them has to be told.

pub mod backdrop;
pub mod character;
pub mod chart;
pub mod choices;
pub mod container;
pub mod figure;
pub mod figures;
pub mod galaxy;
pub mod glyphs;
pub mod goods;
pub(crate) mod hints;
pub mod hud;
pub mod icons;
pub mod inventory;
pub mod item_tip;
pub mod journal;
pub mod kit;
pub mod level_up;
pub mod map;
pub mod party;
pub mod pazaak;
pub mod saves;
pub mod store;
pub mod swoop;
pub mod talk;
pub mod theme;
pub mod tips;
pub mod workbench;

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CommandId, EntityId};
use siloxide::prelude::*;
use siloxide::ui::{Control, Grow, Widget};

use crate::area::View;
use crate::menu::{report, settings_page};
use crate::play::Play;
use crate::saving::Reading;
use theme::HEIGHT;

/// A page that the player opens and closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Pause,
    Save,
    Load,
    Inventory,
    Character,
    LevelUp,
    Abilities,
    Journal,
    Log,
    Map,
    Settings,
    Report,
    /// Who is in the party, and how they fight.
    Party,
    /// What stands on the action bar.
    Bar,
    /// The Force forms of the leader.
    Forms,
}

/// The pages that have a key of their own.
const KEYS: [(&str, Page); 7] = [
    ("open_inventory", Page::Inventory),
    ("open_character", Page::Character),
    ("open_journal", Page::Journal),
    ("open_abilities", Page::Abilities),
    ("open_log", Page::Log),
    ("open_map", Page::Map),
    ("open_party", Page::Party),
];

/// Why the core refused something, in words. Nothing if it did not.
type Excuse = fn(&Stepper, CommandId) -> String;

/// What the player looks at. A resource of the tree.
#[derive(Debug, Default)]
pub struct Screens {
    page: Option<Page>,
    /// Whose things the pages show: the leader's, unless someone else was chosen.
    pub member: Option<EntityId>,
    /// The last thing that did not work, for the foot of the page.
    pub message: String,
    /// It is something that worked instead.
    is_praise: bool,
    pub level_up: level_up::Choices,
    /// The level that the core was asked for, until it has answered.
    pub level_up_sent: Option<CommandId>,
    pub picks: party::Picks,
    pub pazaak: pazaak::Choices,
    pub bench: workbench::Bench,
    /// Something that the core was asked for, and how to say why it was refused, until it has answered.
    asked: Option<(CommandId, Excuse)>,
}

impl Screens {
    #[must_use]
    pub fn page(&self) -> Option<Page> {
        self.page
    }
}

/// What is over the world now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// The area is being read.
    Loading,
    /// Nothing but the game itself.
    World,
    Talk,
    Store,
    Container,
    PartySelection,
    GalaxyMap,
    Pazaak,
    Workbench,
    Swoop,
    /// A race or a turret game.
    Minigame,
    Over,
    Page(Page),
}

/// What is to be shown over the world.
#[must_use]
pub fn shown(tree: &Tree) -> Shown {
    let (Some(play), Some(screens)) = (tree.resource::<Play>(), tree.resource::<Screens>()) else {
        return Shown::Loading;
    };
    let stepper = &play.stepper;
    let is_reading = tree.resource::<Reading>().is_some();
    if is_reading || !tree.resource::<View>().is_some_and(|view| view.ready) {
        return Shown::Loading;
    }
    // A game that is over can still be exchanged for one that was saved.
    if let Some(page @ (Page::Load | Page::Pause)) = screens.page {
        return Shown::Page(page);
    }
    if stepper.player_dead() || stepper.game_ended() {
        Shown::Over
    } else if stepper.party_screen_open() {
        Shown::PartySelection
    } else if stepper.galaxy_map_open() {
        Shown::GalaxyMap
    } else if stepper.pazaak_open() {
        Shown::Pazaak
    } else if stepper.upgrade_screen_open() {
        Shown::Workbench
    } else if stepper.swoop_screen_open() {
        Shown::Swoop
    } else if stepper.minigame_open() {
        Shown::Minigame
    } else if stepper.dialogue_active() {
        Shown::Talk
    } else if stepper.store_shown().is_some() {
        Shown::Store
    } else if stepper.container_shown().is_some() {
        Shown::Container
    } else {
        screens.page.map_or(Shown::World, Shown::Page)
    }
}

/// The page that the player has opened, even if something else is before it.
#[must_use]
pub fn page(tree: &Tree) -> Option<Page> {
    tree.resource::<Screens>()?.page
}

/// Look at a page, or at none.
pub fn open(tree: &mut Tree, page: Option<Page>) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.page = page;
        screens.message.clear();
    }
    if page.is_none() {
        report::look_away(tree);
    }
    if page == Some(Page::Inventory) {
        inventory::begin(tree);
    }
    if let Some(play) = tree.resource_mut::<Play>() {
        // The world stands still meanwhile.
        play.stepper.set_inventory_open(page.is_some());
    }
}

/// Do something with the game that is being played.
pub fn with_play<R: Default>(tree: &mut Tree, act: impl FnOnce(&mut Play) -> R) -> R {
    tree.resource_mut::<Play>().map(act).unwrap_or_default()
}

/// Say so if the core refuses the command `id`, once it has answered.
fn ask(tree: &mut Tree, id: Option<CommandId>, excuse: Excuse) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.message.clear();
        screens.asked = id.map(|id| (id, excuse));
    }
}

fn listen(tree: &mut Tree) {
    let asked = tree.resource::<Screens>().and_then(|screens| screens.asked);
    let (Some((id, excuse)), Some(play)) = (asked, tree.resource::<Play>()) else {
        return;
    };
    if play.stepper.result(id).is_none() {
        return;
    }
    let why = excuse(&play.stepper, id);
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.asked = None;
    }
    if !why.is_empty() {
        complain(tree, why);
    }
}

/// Say why something did not work.
pub fn complain(tree: &mut Tree, why: impl std::fmt::Display) {
    let why = why.to_string();
    if !why.is_empty() {
        log::warn!("{why}");
    }
    if let Some(screens) = tree.resource_mut::<Screens>() {
        (screens.message, screens.is_praise) = (why, false);
    }
}

/// Say that something worked.
fn praise(tree: &mut Tree, what: String) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        (screens.message, screens.is_praise) = (what, true);
    }
}

/// Say nothing more at the foot of the page.
pub(crate) fn clear_message(tree: &mut Tree) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.message.clear();
    }
}

/// Whose things the pages show.
#[must_use]
pub fn member(tree: &Tree) -> Option<EntityId> {
    let play = tree.resource::<Play>()?;
    let chosen = tree.resource::<Screens>()?.member;
    let party = play.stepper.party_members();
    let is_here = |id: &EntityId| party.iter().any(|member| member.actor == *id);
    chosen.filter(is_here).or_else(|| play.stepper.leader_id())
}

/// Whether the page is about one of the party.
fn has_member(shown: Shown) -> bool {
    matches!(shown, Shown::Page(Page::Inventory | Page::Character))
}

/// Show the things of the next one in the party, or of the one before.
fn next_member(tree: &mut Tree, by: isize) {
    let now = member(tree);
    let party = tree.resource::<Play>();
    let party = party.map(|play| play.stepper.party_members());
    let party = party.unwrap_or_default();
    let Some(at) = party.iter().position(|one| Some(one.actor) == now) else {
        return;
    };
    let next = (at as isize + by).rem_euclid(party.len() as isize) as usize;
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.member = Some(party[next].actor);
    }
}

/// Give everything the looks of the game. Once is enough.
pub fn look(tree: &mut Tree, fonts: &mut Fonts) -> Result<(), BoxError> {
    tree.set_theme(theme::theme(fonts)?);
    tree.set_design_height(Some(HEIGHT));
    backdrop::install(tree);
    Ok(())
}

/// Add the interface over the world.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    icons::install(tree);
    tree.insert_resource(choices::Choices::default());
    tree.insert_resource(Screens::default());
    let root = tree.add(
        parent,
        plain().name("interface").fill().mouse(MouseFilter::Ignore),
    );
    tree.attach(root, Interface::default());
    hud::spawn(tree, root);
    tree.add(
        root,
        follow(shown, |tree, shown| {
            // What is right below a `Follow` has no place of its own, and pages have one.
            plain()
                .mouse(MouseFilter::Ignore)
                .child(screen(tree, *shown))
        })
        .fill()
        .mouse(MouseFilter::Ignore),
    );
}

fn screen(tree: &mut Tree, shown: Shown) -> Child {
    match shown {
        // `menu::loading` covers everything then.
        Shown::Loading | Shown::World => plain().untouchable().into(),
        Shown::Talk => talk::panel().into(),
        Shown::Store => store::screen(tree).into(),
        Shown::Container => container::screen(tree).into(),
        Shown::PartySelection => party::screen(tree).into(),
        Shown::GalaxyMap => galaxy::screen(tree).into(),
        Shown::Pazaak => pazaak::screen().into(),
        Shown::Workbench => workbench::screen(tree).into(),
        Shown::Swoop => swoop::screen().into(),
        Shown::Minigame => crate::minigame::hud::screen().into(),
        Shown::Over => saves::over(tree).into(),
        Shown::Page(page) => match page {
            Page::Pause => saves::pause(tree).into(),
            Page::Save => saves::save(tree).into(),
            Page::Load => saves::load(tree).into(),
            Page::Inventory => inventory::screen(tree).into(),
            Page::Character => character::screen().into(),
            Page::LevelUp => level_up::screen(tree).into(),
            Page::Abilities => character::abilities().into(),
            Page::Journal => journal::screen().into(),
            Page::Log => journal::log().into(),
            Page::Map => map::screen(tree).into(),
            Page::Settings => settings_page::screen(tree).into(),
            Page::Report => report::screen().into(),
            Page::Party => party::manage().into(),
            Page::Bar => hud::picker::screen().into(),
            Page::Forms => hud::forms::screen().into(),
        },
    }
}

/// Opens and closes the pages with their keys.
#[derive(Debug, Default)]
struct Interface {
    /// What the settings said when they were last looked at.
    chosen: Option<choices::Choices>,
    /// The menu opens in this frame, after the picture for a report was taken in the one before.
    pauses: bool,
    /// Escape was pressed and nothing over the page has used it.
    closes: bool,
}

impl Interface {
    /// What the player sets while a game goes on holds from then on.
    fn follow_settings(&mut self, tree: &mut Tree) {
        let chosen = choices::Choices::read(tree);
        if self.chosen.as_ref() != Some(&chosen) {
            tree.insert_resource(chosen.clone());
            self.chosen = Some(chosen);
        }
    }
}

impl Behavior for Interface {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        // Tab would otherwise lead from one widget to the next. With Shift it goes back.
        let mut plain = event.clone();
        let mut by = 1;
        if let InputEvent::Key { modifiers, .. } = &mut plain
            && std::mem::take(&mut modifiers.shift)
        {
            by = -1;
        }
        let input = tree.resource::<Input>();
        let Some(turn) = input.and_then(|input| input.actions.matches("next_party_member", &plain))
        else {
            return false;
        };
        if !has_member(shown(tree)) {
            return false;
        }
        if turn.pressed && !turn.repeat {
            next_member(tree, by);
        }
        true
    }

    /// The one place where Escape closes a page. It does not arrive here if a dialog or an open
    /// list has closed with it, or a wait for a key or a button has taken it.
    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let input = tree.resource::<Input>();
        let close = input.and_then(|input| input.actions.matches("close_panel", event));
        self.closes |= close.is_some_and(|close| close.pressed && !close.repeat);
        false
    }

    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let closes = std::mem::take(&mut self.closes);
        galaxy::watch(tree, node, delta);
        self.follow_settings(tree);
        level_up::finish(tree);
        workbench::finish(tree);
        pazaak::watch(tree);
        listen(tree);
        icons::update(tree);
        figure::update(tree, delta);
        map::finish(tree);
        inventory::update(tree);
        store::finish(tree);
        if crate::story::holds_keys(tree) {
            return;
        }
        // Escape has closed that already, and does nothing else then.
        let left_menu = hud::menu::take_closed(tree);
        let shown = shown(tree);
        // What was open when a conversation began does not come back after it.
        let page = tree.resource::<Screens>().and_then(Screens::page);
        if page.is_some() && !matches!(shown, Shown::Page(_) | Shown::Loading) {
            open(tree, None);
        }
        let may_pause = matches!(shown, Shown::World | Shown::Minigame);
        if std::mem::take(&mut self.pauses) && may_pause {
            open(tree, Some(Page::Pause));
            return;
        }
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        let opened = KEYS
            .iter()
            .find(|(key, _)| input.actions.pressed(key))
            .map(|(_, page)| *page);
        let (saves, loads) = (
            input.actions.pressed("quick_save"),
            input.actions.pressed("quick_load"),
        );
        let takes_all = input.actions.pressed("loot_take_all");
        let (edits, forms) = (
            input.actions.pressed("open_bar_picker"),
            input.actions.pressed("open_forms"),
        );
        let digit =
            (0..hud::bar::SLOTS).find(|place| input.actions.pressed(&crate::keys::slot(*place)));
        let pressed = |name| input.actions.pressed(name);
        let goes_back = pressed("inventory_prev_member");
        let tabs =
            isize::from(pressed("inventory_next_tab")) - isize::from(pressed("inventory_prev_tab"));
        match shown {
            shown if goes_back && has_member(shown) => next_member(tree, -1),
            Shown::Page(Page::Inventory) if tabs != 0 => inventory::step_tab(tree, tabs),
            Shown::World if closes && left_menu => {}
            // What was to be used on someone is put down first.
            Shown::World if closes && hud::fight::disarm(tree) => {}
            Shown::World | Shown::Minigame if closes => {
                report::look(tree);
                self.pauses = true;
            }
            Shown::World if opened == Some(Page::Map) => {
                map::visit(tree);
            }
            Shown::World if opened.is_some() => open(tree, opened),
            Shown::World if edits => hud::picker::open(tree),
            Shown::World if forms => hud::forms::open(tree),
            Shown::World if saves => saves::quick_save(tree),
            Shown::World | Shown::Talk | Shown::Over if loads => saves::quick_load(tree),
            Shown::Page(Page::Load) if closes => saves::browse::step_back(tree),
            Shown::Page(Page::Report) if closes => report::step_back(tree),
            Shown::Page(Page::Bar) if closes && hud::picker::put_down(tree) => {}
            Shown::Page(Page::Bar) if digit.is_some() => {
                hud::picker::press_digit(tree, digit.unwrap_or_default());
            }
            Shown::Page(Page::Bar) if edits => open(tree, None),
            Shown::Page(Page::Forms) if forms => open(tree, None),
            // From the pack one comes back to what is worn.
            Shown::Page(Page::Inventory) if closes && inventory::back(tree) => {}
            Shown::Page(page) if closes => open(tree, before(page)),
            Shown::Page(page) if opened == Some(page) => open(tree, None),
            // Something may be being typed there.
            Shown::Page(Page::Save | Page::Load | Page::Settings | Page::Report) => {}
            Shown::Page(_) if opened == Some(Page::Map) => {
                map::visit(tree);
            }
            Shown::Page(_) if opened.is_some() => open(tree, opened),
            Shown::Container if closes => {
                with_play(tree, |play| _ = play.stepper.close_container())
            }
            Shown::Container if takes_all => with_play(tree, |play| {
                _ = play.stepper.take_all();
                _ = play.stepper.close_container();
            }),
            Shown::Pazaak if closes => pazaak::think_again(tree),
            Shown::GalaxyMap if closes => galaxy::cancel(tree),
            Shown::Workbench if closes => workbench::close(tree),
            Shown::Swoop if closes => swoop::close(tree),
            Shown::Store if closes => with_play(tree, |play| _ = play.stepper.close_store()),
            _ => {}
        }
    }
}

/// Where one is after leaving a page.
fn before(page: Page) -> Option<Page> {
    match page {
        Page::Save | Page::Load | Page::Settings | Page::Report => Some(Page::Pause),
        Page::LevelUp => Some(Page::Character),
        _ => None,
    }
}

/// A page that covers the world: a [`sheet`] in front of the grid, which takes the clicks beside it.
pub(crate) fn workspace(
    title: &str,
    beside: impl Into<Child>,
    content: impl Into<Child>,
) -> Element<Plain> {
    plain()
        .fill()
        .mouse(MouseFilter::Stop)
        .draw(backdrop::draw)
        .child(sheet(title, beside, content))
}

/// The framed part of a page: a title, what belongs beside it, the content and a foot.
pub(crate) fn sheet(
    title: &str,
    beside: impl Into<Child>,
    content: impl Into<Child>,
) -> Element<Panel> {
    let head = row()
        .gap(16.0)
        .child(label(title).uppercase().style("Heading"))
        .child(row().expand_x().align_y(Align::Center).child(beside));
    let content = margin(0.0).expand().child(content);
    framed(panel().style("Frame").name("sheet"), 40.0)
        .mouse(MouseFilter::Stop)
        .child(
            column()
                .gap(12.0)
                .child(head)
                .child(separator(Axis::X))
                .child(content)
                .child(message_line())
                .child(hints::foot()),
        )
}

/// Fill the window less a margin, but no wider than 16:9, in the middle: a wider window has room at the sides then, and no
/// stretched page. The rule is that of `workspace_rect` in `ui_kit.gd`.
pub(crate) fn framed<W: Widget>(page: Element<W>, margin: f32) -> Element<W> {
    page.place(Place::Full, margin)
        .grow(Grow::Both, Grow::End)
        // At once as well: the behaviour first runs in the next frame, and the page would be seen wide until then.
        .then(move |tree, node| Framed { margin }.keep(tree, node))
        .behavior(Framed { margin })
}

/// The widest that a page gets in a window of this height.
fn widest(height: f32, margin: f32) -> f32 {
    (height - 2.0 * margin).max(0.0) * 16.0 / 9.0
}

/// Keeps a page to its shape, also when the window or the size of the interface changes.
#[derive(Debug)]
struct Framed {
    margin: f32,
}

impl Framed {
    fn keep(&self, tree: &mut Tree, node: NodeId) {
        let most = widest(tree.ui_size().y, self.margin);
        let has = tree.get::<Control>(node).map(|control| control.max_size.x);
        // To change a control costs a new layout, even if it is as it was.
        if has != Some(most)
            && let Some(control) = tree.control(node)
        {
            control.max_size.x = most;
        }
    }
}

impl Behavior for Framed {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        self.keep(tree, node);
    }
}

/// The last thing that did not work, for the foot of a page.
pub(crate) fn message_line() -> Element<Follow> {
    follow(
        |tree| {
            let screens = tree.resource::<Screens>();
            screens.map(|screens| (screens.message.clone(), screens.is_praise))
        },
        |_, message| {
            let (message, is_praise) = message.clone().unwrap_or_default();
            if message.is_empty() {
                return Child::from(plain().untouchable());
            }
            label(&message)
                .style(if is_praise { "Good" } else { "Error" })
                .wrap(Wrap::WordSmart)
                .expand_x()
                .into()
        },
    )
}

/// A framed box in the middle, in front of a darkened world.
pub(crate) fn modal(style: &str, width: f32, content: Element<Column>) -> Element<Center> {
    center()
        .fill()
        .mouse(MouseFilter::Stop)
        .draw(|_, _, painter| {
            let everything = painter.rect();
            painter
                .canvas
                .fill_rect(everything, Color::rgba(0, 0, 0, 150));
        })
        .child(
            panel()
                .style(style)
                .min_width(width)
                .child(content.child(hints::in_box())),
        )
}

/// A button that closes the page.
fn close_button() -> Element<Button> {
    button("Close")
        .style("Choice")
        .on_press(|tree, _| open(tree, None))
}

/// The party, to choose whose things are shown.
fn members() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let chosen = member(tree);
            let party = play.stepper.party_members().into_iter();
            let names = party.map(|member| {
                (
                    member.actor,
                    hud::name_of(play, member.actor),
                    chosen == Some(member.actor),
                )
            });
            Some(names.collect::<Vec<_>>())
        },
        |_, party| {
            row()
                .gap(6.0)
                .children(party.iter().flatten().map(|(id, name, is_chosen)| {
                    let id = *id;
                    button(name)
                        .style("Line")
                        .toggle()
                        .on_if(*is_chosen)
                        .name(name)
                        .on_press(move |tree, _| {
                            if let Some(screens) = tree.resource_mut::<Screens>() {
                                screens.member = Some(id);
                            }
                        })
                }))
        },
    )
}

/// A small heading over a part of a page.
fn section_title(text: &str) -> Element<Label> {
    label(text).uppercase().style("Subheading")
}
