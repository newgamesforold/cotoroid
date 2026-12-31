// SPDX-License-Identifier: GPL-3.0-or-later
//! What is over the world while one plays: the party, whom one looks at, what one can do in a fight and what happened.

pub mod alignment;
pub mod bar;
mod barks;
pub mod commands;
pub mod effects;
mod exits;
pub mod fight;
pub mod forms;
pub mod fps;
mod frames;
pub mod hints;
mod marks;
pub mod menu;
pub mod minimap;
mod news;
pub mod pause;
pub mod picker;
pub mod plan;
pub mod quick;
pub mod slots;
pub mod soft;
mod strip;
mod target;

pub use marks::floating_name;

use cotoroid_frontend::stepper::{ActionRow, Stepper};
use cotoroid_protocol::EntityId;
use siloxide::input::{Modifiers, MouseButton};
use siloxide::prelude::*;

use crate::ui::kit::Ink;
use siloxide::tree::NodeId as Node;

use super::chart::Chart;
use super::theme::{ERROR, GOLD, SIZE, TEXT, WARN};
use super::{Page, Shown, kit, open, shown};
use crate::area::View;
use crate::keys;
use crate::menu::aim;
use crate::play::Play;
use bar::Bars;
use commands::Use;
use fight::{Fight, with_fight};
pub(crate) use news::tell;

/// How much of the height each bar takes above and below a scene.
pub const BAR: f32 = 0.12;
/// How far everything is from the edges of the window.
const MARGIN: f32 = 0.6 * SIZE;
/// How far below the top the news are.
const NEWS: f32 = 12.5 * SIZE;
/// The right button is only held to look around if the mouse moves further than this, in pixels.
const CLICK: f32 = 4.0;

/// What is called an object on the screen. Something without a name has none: its tag is not for players.
#[must_use]
pub fn name_at(stepper: &Stepper, index: usize) -> Option<String> {
    let id = stepper.entity_id(index)?;
    let sheet = stepper.character_sheet(id).and_then(|sheet| sheet.name);
    let name = sheet
        .filter(|name| !name.is_empty())
        .or_else(|| stepper.placeable_name(id))?;
    let tag = stepper
        .entity_descriptor(index)
        .and_then(|entity| entity.tag.as_deref());
    (!name.is_empty() && tag != Some(name.as_str())).then_some(name)
}

/// The name of someone in the party.
#[must_use]
pub fn name_of(play: &Play, id: EntityId) -> String {
    let sheet = play
        .stepper
        .character_sheet(id)
        .and_then(|sheet| sheet.name);
    sheet
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Unnamed".to_owned())
}

/// The name of the picture of someone's face.
#[must_use]
pub fn portrait(play: &Play, index: usize) -> Option<String> {
    let (template, looks, is_player) = play.stepper.portrait_source(index)?;
    let usual = play.portrait(template, looks, is_player)?;
    let stage = play.stepper.dark_stage(index);
    let dark = play
        .audio
        .dark_looks()
        .portrait(&usual, stage)
        .map(str::to_owned);
    Some(dark.unwrap_or(usual))
}

/// A part of the interface that comes and goes with a fight.
#[derive(Debug)]
struct Fading {
    /// Moved to the left where it would lie on the things at the right.
    keeps_clear: bool,
    /// It is only there in a fight.
    fades: bool,
}

/// The node with the things that are quickly at hand. A resource of the tree.
#[derive(Debug, Clone, Copy)]
struct ThingsNode(Node);

/// The node of all of this. A resource of the tree.
#[derive(Debug, Clone, Copy)]
struct HudNode(Node);

impl Behavior for Fading {
    fn process(&mut self, tree: &mut Tree, node: Node, _: f32) {
        let presence = tree.resource::<Fight>().map_or(0.0, |fight| fight.presence);
        let mut by = 0.0;
        if self.keeps_clear {
            let things = tree.resource::<ThingsNode>().map(|things| things.0);
            let taken = things.map_or(0.0, |things| tree.min_size(things).x);
            by = aside(tree.ui_size().x, tree.min_size(node).x, taken);
        }
        let shown = if self.fades { presence } else { 1.0 };
        // Whom one fights is shown among the words, which the colour of a scene does not cover.
        let seen = 1.0 - f32::from(fade_color(tree).a) / 255.0;
        let tint = Color::WHITE.with_alpha((shown * seen * 255.0) as u8);
        tree.shift(node, Vec2::X * by, tint);
    }
}

/// How far the bar has to go to the left so that the things at the right have room. It never leaves the window.
fn aside(room: f32, bar: f32, things: f32) -> f32 {
    let left = (room - bar) / 2.0;
    let over = left + bar + MARGIN - (room - MARGIN - things);
    if things <= 0.0 || over <= 0.0 {
        return 0.0;
    }
    (-over).max(MARGIN - left).min(0.0)
}

/// Both corners at one place, from which something grows.
fn point(x: f32, y: f32) -> Rect {
    Rect {
        min: Vec2::new(x, y),
        max: Vec2::new(x, y),
    }
}

/// The file with what the player put on the bars.
const BARS: &str = "action_bars.json";

/// Over the world, below the pages.
pub fn spawn(tree: &mut Tree, parent: Node) -> Node {
    tree.insert_resource(Fight::default());
    if tree.resource::<Bars>().is_none() {
        // Without a folder of the player's own, such as in a test, the bars are forgotten.
        let folders = tree.resource::<siloxide::app::Folders>();
        let file = folders.map(|folders| folders.config.join(BARS));
        tree.insert_resource(Bars::open(file));
    }
    tree.insert_resource(Chart::default());
    tree.insert_resource(news::News::default());
    // What was told once is not told again in the next game.
    if tree.resource::<hints::ControlHint>().is_none() {
        tree.insert_resource(hints::ControlHint::default());
    }
    let hud = tree.add(
        parent,
        plain().name("hud").fill().mouse(MouseFilter::Ignore),
    );
    // The bars of a scene are below everything.
    tree.add(hud, plain().fill().untouchable().draw(draw_bars));
    tree.add(hud, marks::marks());
    let frames = only_in_play(frames::party).place(Place::TopLeft, MARGIN);
    tree.add(hud, frames);
    let map = minimap::small_map().control(|control| {
        control.anchors = point(1.0, 0.0);
        control.offsets = point(-MARGIN, 3.6 * SIZE);
        control.grow = [Grow::Start, Grow::End];
    });
    tree.add(hud, map);
    let below = |share: f32, element: Element<Follow>| {
        element.control(|control| {
            control.anchors = point(0.5, share);
            control.grow = [Grow::Both, Grow::End];
        })
    };
    tree.add(hud, below(80.0 / 480.0, exits::sign()));
    let things = only_in_play(slots::things).place(Place::BottomRight, MARGIN);
    let things = tree.add(hud, things);
    tree.insert_resource(ThingsNode(things));
    let bar = column()
        .gap(SIZE * 0.6)
        .mouse(MouseFilter::Ignore)
        .behavior(Fading {
            keeps_clear: true,
            fades: true,
        })
        .child(strip::strip().align_x(Align::Center))
        .child(slots::bar().align_x(Align::Center));
    let hint = hints::line().align_x(Align::Center).behavior(Fading {
        keeps_clear: true,
        fades: false,
    });
    let bottom = column()
        .gap(SIZE * 0.25)
        .mouse(MouseFilter::Ignore)
        .place(Place::Bottom, MARGIN)
        .child(bar)
        .child(hint);
    tree.add(hud, bottom);
    tree.add(hud, plain().fill().untouchable().draw(draw_cue));
    tree.add(hud, effects::examined());
    // The colour that a scene fades to covers what is shown of the game. What is told in words stays above it.
    tree.add(
        hud,
        plain().name("fade").fill().untouchable().draw(draw_fade),
    );
    let top = column()
        .gap(SIZE * 0.4)
        .mouse(MouseFilter::Ignore)
        .place(Place::Top, MARGIN)
        .child(target::panel_of().align_x(Align::Center).behavior(Fading {
            keeps_clear: false,
            fades: true,
        }))
        .child(paused().align_x(Align::Center))
        .child(sayings().align_x(Align::Center));
    tree.add(hud, top);
    let news = below(0.0, news::lines()).control(|control| {
        control.offsets = point(0.0, NEWS);
    });
    tree.add(hud, news);
    let left = MARGIN + 16.3 * SIZE;
    let bark = barks::bubble().at(left, 4.0 * SIZE, 0.0, 0.0);
    tree.add(hud, bark);
    tree.attach(hud, Hud::default());
    tree.insert_resource(HudNode(hud));
    hud
}

/// Which of the slots of the bar are powers.
pub(crate) fn powers_on_bar(tree: &Tree) -> Vec<bool> {
    let slots = tree.resource::<Fight>().map(|fight| fight.slots.as_slice());
    let is_power = |slot: &bar::Slot| matches!(slot.deed, Some(bar::Deed::Power(_)));
    slots.unwrap_or_default().iter().map(is_power).collect()
}

/// The bars above and below a scene.
fn draw_bars(tree: &Tree, _: Node, painter: &mut Painter<'_>) {
    painter.redraw_in(0.0);
    if tree.resource::<View>().is_none_or(|view| !view.letterbox) {
        return;
    }
    let everything = painter.rect();
    let high = everything.size().y * BAR;
    let Rect { min, max } = everything;
    let (above, below) = (
        Vec2::new(max.x, min.y + high),
        Vec2::new(min.x, max.y - high),
    );
    painter
        .canvas
        .fill_rect(Rect { min, max: above }, Color::BLACK);
    painter
        .canvas
        .fill_rect(Rect { min: below, max }, Color::BLACK);
}

/// The colour that a scene fades to, as far as it has.
fn fade_color(tree: &Tree) -> Color {
    let Some(play) = tree.resource::<Play>() else {
        return Color::BLACK.with_alpha(0);
    };
    let fade = play.stepper.snapshot().presentation.fade;
    let part = |share: u16| (u32::from(share.min(1000)) * 255 / 1000) as u8;
    let [r, g, b] = fade.colour.map(part);
    Color::rgba(r, g, b, part(fade.alpha_permille))
}

fn draw_fade(tree: &Tree, _: Node, painter: &mut Painter<'_>) {
    painter.redraw_in(0.0);
    let color = fade_color(tree);
    if color.a > 0 {
        painter.canvas.fill_rect(painter.rect(), color);
    }
}

/// What a deed did to the leader's side of the Force, below the middle of the picture.
fn draw_cue(tree: &Tree, _: Node, painter: &mut Painter<'_>) {
    let cue = tree
        .resource::<Fight>()
        .and_then(|fight| fight.cue.as_ref());
    painter.redraw_in(if cue.is_some() { 0.0 } else { 0.1 });
    let Some(cue) = cue else { return };
    let size = painter.size();
    let share = (cue.left / 0.5).clamp(0.0, 1.0);
    let alpha = (share * 255.0) as u8;
    let mut style = kit::letters(painter, "Name");
    style.size = SIZE * 1.2;
    style.color = GOLD.with_alpha(alpha);
    let style = style.with_outline(2.0, Color::BLACK.with_alpha(alpha));
    let room = Rect::from_center(size * Vec2::new(0.5, 0.72), Vec2::new(size.x, SIZE * 2.0));
    painter.text_in(room, &cue.text, style, Align::Center);
}

/// A part of the interface that is only there while the player plays.
fn only_in_play(part: impl Fn() -> Element<Follow> + 'static) -> Element<Follow> {
    follow(
        |tree| {
            tree.resource::<Fight>()
                .is_some_and(|fight| fight.is_played)
        },
        move |_, is_shown| {
            if *is_shown {
                Child::from(part())
            } else {
                plain().untouchable().into()
            }
        },
    )
    .mouse(MouseFilter::Ignore)
}

/// Works out what is to be seen, and listens for the keys and clicks of a fight.
#[derive(Debug, Default)]
struct Hud {
    /// Where the right button went down, on whom.
    pressed: Option<(Vec2, usize)>,
}

impl Behavior for Hud {
    fn process(&mut self, tree: &mut Tree, hud: Node, delta: f32) {
        barks::update(tree, delta);
        news::update(tree, delta);
        let is_played = shown(tree) == Shown::World;
        hints::update(tree, delta);
        if !is_played {
            // Another area is read, someone talks, or a page is open.
            menu::close(tree);
        }
        tree.with_resource::<Fight, _>(|fight, tree| {
            tree.with_resource::<Bars, _>(|bars, tree| {
                tree.with_resource::<Play, _>(|play, tree| {
                    fight.is_played = is_played;
                    fight.update(tree, play, bars, delta);
                });
            });
        });
        if tree
            .resource::<Fight>()
            .is_some_and(|fight| fight.is_played)
            && !crate::story::holds_keys(tree)
        {
            tree.with_resource::<Chart, _>(|chart, tree| {
                tree.with_resource::<Play, _>(|play, tree| chart.update(tree, play, delta, false));
            });
            self.keys(tree, hud);
        }
    }

    fn unhandled_input(&mut self, tree: &mut Tree, hud: Node, event: &InputEvent) -> bool {
        if tree
            .resource::<Fight>()
            .is_none_or(|fight| !fight.is_played)
        {
            return false;
        }
        match event {
            InputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: true,
                position,
                modifiers,
                ..
            } => {
                let at = in_pixels(tree, *position);
                click(tree, hud, at, *modifiers)
            }
            InputEvent::MouseButton {
                button: MouseButton::Right,
                pressed,
                position,
                ..
            } => {
                let hovered = menu::hovered(tree);
                if *pressed {
                    self.pressed = hovered.map(|index| (*position, index));
                } else if let Some((from, index)) = self.pressed.take()
                    && from.distance(*position) <= CLICK
                {
                    return menu::offer_attack(tree, hud, index, *position);
                }
                false
            }
            InputEvent::Wheel { delta, .. } => {
                let mouse = aim::pointer(tree);
                let at = mouse.map(|mouse| in_units(tree, mouse));
                at.is_some_and(|at| minimap::turn_wheel(tree, at, delta.y > 0.0))
            }
            _ => false,
        }
    }
}

/// A place that came with an event, in the pixels of the window: events have the units of the interface.
pub fn in_pixels(tree: &Tree, at: Vec2) -> Vec2 {
    at * tree.ui_scale()
}

/// A place in the window, given in pixels, in units of the interface.
pub(super) fn in_units(tree: &Tree, at: Vec2) -> Vec2 {
    let window = tree.resource::<Window>().map(Window::size);
    window.map_or(at, |window| at / window * tree.ui_size())
}

/// A click in the middle of the window, on what the player looks at there. Returns whether it did more than to use that.
pub fn click_middle(tree: &mut Tree, modifiers: Modifiers) -> bool {
    let is_played = tree
        .resource::<Fight>()
        .is_some_and(|fight| fight.is_played);
    let hud = tree.resource::<HudNode>().map(|hud| hud.0);
    let size = tree.resource::<Window>().map(Window::size);
    match hud.zip(size) {
        Some((hud, size)) if is_played => click(tree, hud, size / 2.0, modifiers),
        _ => false,
    }
}

/// A click on the world that is not only to go somewhere or to use something. Returns whether it was one.
fn click(tree: &mut Tree, hud: Node, at: Vec2, modifiers: Modifiers) -> bool {
    let is_order = modifiers.shift;
    let is_armed = tree
        .resource::<Fight>()
        .is_some_and(|fight| fight.armed.is_some());
    if is_armed {
        // It stays armed if there was nothing to use it on.
        fight::fire(tree, at, is_order);
        return true;
    }
    let Some(index) = menu::hovered(tree) else {
        return menu::offer_trap(tree, hud, at);
    };
    let place = in_units(tree, at);
    let is_enemy = tree
        .resource::<Play>()
        .is_some_and(|play| play.stepper.is_attackable(index));
    if is_enemy && modifiers.ctrl {
        return menu::offer_attack(tree, hud, index, place);
    }
    if is_enemy && is_order {
        let id = tree
            .resource::<Play>()
            .and_then(|play| play.stepper.entity_id(index));
        if let Some(view) = tree.resource_mut::<View>() {
            view.selected = id;
        }
        with_fight(tree, |fight, play, _| {
            fight.send(&mut play.stepper, Use::Attack, Some(index), true);
        });
        return true;
    }
    !is_enemy && menu::offer_locked(tree, hud, index, place)
}

impl Hud {
    fn keys(&self, tree: &mut Tree, _: Node) {
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        let pressed = |name: &str| input.actions.pressed(name);
        let is_order = input.modifiers().shift;
        let digit = (0..bar::SLOTS).find(|place| pressed(&keys::slot(*place)));
        let (next, previous) = (pressed("next_target"), pressed("previous_target"));
        let (clears_last, clears_all) = (pressed("clear_last_order"), pressed("clear_all_orders"));
        let (attacks, sneaks) = (pressed("attack_target"), pressed("toggle_stealth"));
        let pins = pressed("pin_action_bar");
        let fight = tree.resource::<Fight>();
        let kind = fight.and_then(|fight| {
            let kind = fight
                .kinds
                .iter()
                .find(|kind| kind.key.is_some_and(pressed));
            kind.cloned()
        });
        let slot = digit.and_then(|place| fight?.slots.get(place).cloned());
        if next || previous {
            fight::step_target(tree, if next { 1 } else { -1 });
        }
        if let Some(slot) = slot {
            fight::press(tree, &slot, is_order);
        }
        if let Some(kind) = kind {
            let is_aimed = tree.resource::<Fight>().is_some_and(|fight| {
                let armed = fight.armed.as_ref().map(|armed| armed.what);
                matches!(armed, Some(Use::Throw(item, _)) if item == kind.thing.item)
            });
            // The same key once more throws it at where the player points.
            if is_aimed {
                fight::confirm(tree, is_order);
            } else {
                fight::use_thing(tree, &kind, None, is_order);
            }
        }
        if attacks {
            fight::confirm(tree, is_order);
        }
        if clears_last || clears_all {
            fight::clear_order(tree, None, clears_all);
        }
        if sneaks {
            fight::toggle_stealth(tree);
        }
        if pins {
            with_fight(tree, |fight, play, _| {
                fight.is_pinned = !fight.is_pinned;
                play.stepper.set_weapons_drawn(fight.is_pinned);
            });
        }
    }
}

/// What to click on now, and what the player is told about the fight.
fn sayings() -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>().filter(|fight| fight.is_played)?;
            let armed = fight.armed.as_ref().map(|armed| {
                let on = if armed.what.takes_floor() {
                    "Click the floor"
                } else {
                    "Click a target"
                };
                format!("{on} for {} (Esc cancels)", armed.label)
            });
            let said = |saying: &Option<fight::Saying>| {
                let saying = saying.as_ref()?;
                Some((saying.text.clone(), saying.is_bad))
            };
            Some((armed, said(&fight.notice), said(&fight.toast)))
        },
        |_, said| {
            let (armed, notice, toast) = said.clone().unwrap_or_default();
            let mut lines = column().gap(4.0);
            let mut add = |text: &str, color: Color| {
                let words = label(text).style("Strong").ink(color).name("saying");
                let chip = panel().style("Chip").untouchable().child(words);
                lines = std::mem::replace(&mut lines, column()).child(chip.align_x(Align::Center));
            };
            if let Some(text) = &armed {
                add(text, TEXT);
            }
            if let Some((text, is_bad)) = &notice {
                add(text, if *is_bad { ERROR } else { TEXT });
            }
            if let Some((text, _)) = &toast {
                add(text, TEXT);
            }
            lines
        },
    )
    .untouchable()
}

fn paused() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let fight = tree.resource::<Fight>().filter(|fight| fight.is_played)?;
            let is_paused = play.stepper.tactical_pause();
            is_paused.then(|| {
                let key = slots::hint_text(tree, "tactical_pause");
                let why = fight.reason.as_ref().map(|reason| reason.text.clone());
                (key, why.unwrap_or_default())
            })
        },
        |_, paused| {
            let Some((key, why)) = paused else {
                return Child::from(plain().untouchable());
            };
            let mut words = column().gap(2.0).child(
                label(&format!("Paused  ({key})"))
                    .uppercase()
                    .style("Subheading")
                    .ink(WARN)
                    .name("paused")
                    .align_x(Align::Center),
            );
            if !why.is_empty() {
                words = words.child(label(why).style("Strong").align_x(Align::Center));
            }
            panel().style("Chip").untouchable().child(words).into()
        },
    )
    .untouchable()
}

/// The picture for something that is done.
pub(super) fn icon_of(stepper: &Stepper, action: &ActionRow) -> Option<String> {
    if let Some(item) = action.item {
        return stepper.item_icon_resref(item);
    }
    if let Some(power) = action.power {
        return stepper.power_icon_resref(power);
    }
    match action.mode {
        Some(mode) => stepper.mode_icon_resref(mode),
        None if action.kind == "attack" => stepper.leader_weapon_icon_resref(),
        None => None,
    }
}

/// Something that is done, in words: what, and on whom.
pub(super) fn line_of(play: &Play, action: &ActionRow) -> String {
    let stepper = &play.stepper;
    let what = if let Some(item) = action.item {
        stepper.mine_name(item)
    } else if let Some(power) = action.power {
        stepper
            .power_name(power)
            .unwrap_or_else(|| "Force power".to_owned())
    } else if let Some(mode) = action.mode {
        bar::mode_label(mode).to_owned()
    } else {
        let mut letters = action.kind.replace('_', " ");
        if let Some(first) = letters.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        letters
    };
    match action.target.and_then(|target| name_at(stepper, target)) {
        Some(who) => format!("{what} on {who}"),
        None => what,
    }
}

/// A button that opens a page.
pub(super) fn page_button(text: &str, page: Page) -> Element<Button> {
    button(text)
        .style("Choice")
        .on_press(move |tree, _| open(tree, Some(page)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_makes_room_for_what_is_at_the_right() {
        assert_eq!(aside(1000.0, 400.0, 0.0), 0.0);
        assert_eq!(aside(1000.0, 400.0, 100.0), 0.0);
        let by = aside(1000.0, 600.0, 250.0);
        assert!((by + 68.0).abs() < 1e-3, "{by}");
        // It does not leave the window.
        assert!((aside(1000.0, 900.0, 250.0) + 41.0).abs() < 1e-3);
    }
}
