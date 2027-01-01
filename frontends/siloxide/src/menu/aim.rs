// SPDX-License-Identifier: GPL-3.0-or-later
//! Looking around with the mouse: the rules of `control_style.gd`. While one does, the mouse turns the camera and cannot be
//! seen. The middle of the picture points at things in its place, as it always does with a gamepad, and a dot marks it.

use cotoroid_frontend::input::click_command;
use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::EntityId;
use siloxide::app::{MouseMode, Window};
use siloxide::asset::Ray;
use siloxide::input::{Modifiers, MouseButton};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;

use crate::area::View;
use crate::area::orbit::stops;
use crate::play::Play;
use crate::settings;
use crate::ui::hud::{self, soft};
use crate::ui::theme::{COLORS, SIZE};
use crate::ui::{Shown, shown};

const STYLE: &str = "controls.style";
const MOUSE_LOOK: &str = "mouse_look";
/// How far the camera turns for a pixel of the mouse, in radians.
const TURN: f32 = 0.0035;
/// The camera looks past the leader then: so far to the right of the head and above it, in metres.
const SHOULDER: [f32; 2] = [0.6, 0.3];
/// How fast it goes there, in parts of the way a second.
const SHOULDER_RATE: f32 = 4.0;
/// How far from a wall it stays, in metres.
const WALL_ROOM: f32 = 0.2;
/// How far up the camera may look while the middle of the picture points, in radians.
pub const HIGHEST: f32 = 0.2;
/// Whoever was chosen with a key is let go of once the camera has turned so far, in radians.
const LET_GO: f32 = 0.6;

/// What the middle of the picture does. A resource of the tree.
#[derive(Debug, Default)]
pub struct Aim {
    /// Whether this may hold the mouse at all, whatever the settings say.
    is_allowed: bool,
    /// The mouse turns the camera now.
    holds_mouse: bool,
    /// The middle of the picture points.
    is_soft: bool,
    /// The player wants to see the pointer for now.
    is_freed: bool,
    shoulder: f32,
    target: Option<usize>,
    turned: Vec2,
    /// Whom the player chose with the keys for the next target, and how far the camera has turned since. They are meant until one looks
    /// away, though something else may be nearer to the middle.
    locked: Option<EntityId>,
    turned_since: f32,
}

/// Whether the middle of the picture points at things, and not the mouse.
pub fn is_soft(tree: &Tree) -> bool {
    tree.resource::<Aim>().is_some_and(|aim| aim.is_soft)
}

/// Whether the controls are those of mouse look, whether or not the mouse is held just now.
pub fn looks(tree: &Tree) -> bool {
    tree.resource::<Aim>().is_some_and(|aim| aim.is_allowed)
        && settings::choice(tree, STYLE) == MOUSE_LOOK
}

/// Whether the player asked for the pointer while they look around with the mouse.
pub fn is_freed(tree: &Tree) -> bool {
    tree.resource::<Aim>().is_some_and(|aim| aim.is_freed)
}

/// Whether the player is in another program. The pointer may cross the window on its way there, which means nothing.
fn is_away(tree: &Tree) -> bool {
    tree.resource::<Window>()
        .is_some_and(|window| !window.is_focused())
}

/// The point of the window, in pixels, with which the player points at the world: the mouse, or the middle in its place.
/// The mouse points at nothing while the player is in another program.
pub fn pointer(tree: &Tree) -> Option<Vec2> {
    if is_soft(tree) {
        return Some(tree.resource::<Window>()?.size() / 2.0);
    }
    if is_away(tree) {
        return None;
    }
    tree.resource::<Input>()?.pointer()
}

/// What it points at.
pub fn target(tree: &Tree) -> Option<usize> {
    tree.resource::<Aim>()?.target
}

/// Whom the player chose with a key, as long as they look there.
pub fn locked(tree: &Tree) -> Option<EntityId> {
    tree.resource::<Aim>()?.locked
}

/// Mean this one until the player looks elsewhere.
pub fn lock(tree: &mut Tree, target: Option<EntityId>) {
    if let Some(aim) = tree.resource_mut::<Aim>() {
        (aim.locked, aim.turned_since) = (target, 0.0);
    }
}

/// Turn the camera as far as so many pixels of the mouse would, with a sensitivity from the settings.
pub fn push(tree: &mut Tree, pixels: Vec2, sensitivity: &str) {
    let mut by = pixels * TURN * settings::speed(tree, sensitivity);
    if settings::is_on(tree, "controls.invert_look") {
        by.y = -by.y;
    }
    if let Some(aim) = tree.resource_mut::<Aim>() {
        aim.turned += by;
        aim.turned_since += by.x.abs() + by.y.abs();
        if aim.turned_since > LET_GO {
            aim.locked = None;
        }
    }
}

/// How far the camera is to be turned since this was asked last, in radians.
pub fn take_turn(tree: &mut Tree) -> Vec2 {
    let aim = tree.resource_mut::<Aim>();
    aim.map(|aim| std::mem::take(&mut aim.turned))
        .unwrap_or_default()
}

/// How far beside the leader's head the camera looks, if it looks along `yaw`. `area` is a node of the world.
pub fn shoulder(tree: &Tree, area: NodeId, stepper: &Stepper, head: Vec3, yaw: f32) -> Vec3 {
    let share = tree.resource::<Aim>().map_or(0.0, |aim| aim.shoulder);
    if share <= 0.0 {
        return Vec3::ZERO;
    }
    let [side, up] = SHOULDER;
    let to = (Vec3::new(yaw.cos(), 0.0, -yaw.sin()) * side + Vec3::Y * up) * share;
    let far = to.length();
    let ray = Ray::new(head, to / far);
    // Beside a wall it stays nearer.
    let mask = stops(tree, area, stepper, head, [head, head + to * 1.4]);
    let met = tree.cast_ray(area, &ray, far * 1.4, mask);
    let free = met.map_or(1.0, |met| {
        ((met.hit.distance - WALL_ROOM) / far).clamp(0.0, 1.0)
    });
    to * free
}

/// Do with someone what a click on them does when there is nothing to choose.
fn act_on(tree: &mut Tree, target: EntityId) {
    if let Some(view) = tree.resource_mut::<View>() {
        view.selected = Some(target);
    }
    let play = tree.resource_mut::<Play>();
    let Some(play) = play.filter(|play| play.takes_world_input()) else {
        return;
    };
    let control = play.stepper.control();
    let command = play
        .stepper
        .with_affordances(|list| click_command(control, list, target));
    if let Some(command) = command {
        play.stepper.queue(command);
    }
}

/// Click on whatever the middle of the picture points at: all that a click with the pointer does, this does too.
pub fn act(tree: &mut Tree, modifiers: Modifiers) {
    let play = tree.resource::<Play>();
    let Some(play) = play.filter(|play| play.takes_world_input()) else {
        return;
    };
    let found = soft::target(tree, play, target(tree));
    let found = found.and_then(|index| play.stepper.entity_id(index));
    if let Some(view) = tree.resource_mut::<View>() {
        view.hovered = found;
    }
    if hud::click_middle(tree, modifiers) {
        return;
    }
    if let Some(target) = found {
        act_on(tree, target);
    }
}

/// Let the settings decide whether the mouse is held, or never hold it.
pub fn allow(tree: &mut Tree, is_allowed: bool) {
    if let Some(aim) = tree.resource_mut::<Aim>() {
        aim.is_allowed = is_allowed;
    }
}

/// Look around with the mouse for as long as the program runs. `is_allowed` is whether the settings decide about it, and
/// else the mouse is never held.
pub fn spawn(tree: &mut Tree, parent: NodeId, is_allowed: bool) {
    tree.insert_resource(Aim {
        is_allowed,
        ..Aim::default()
    });
    let dot = plain()
        .name("reticle")
        .fill()
        .untouchable()
        .draw(|tree, _, painter| {
            let Some(aim) = tree.resource::<Aim>().filter(|aim| aim.is_soft) else {
                return;
            };
            if !settings::is_on(tree, "controls.show_reticle") {
                return;
            }
            let middle = painter.rect().center();
            let play = tree.resource::<Play>();
            let is_enemy = |target| play.is_some_and(|play| play.stepper.is_attackable(target));
            let (size, color) = match aim.target {
                None => (1.0, Color::WHITE.with_alpha(178)),
                Some(target) if is_enemy(target) => (1.5, COLORS.vitality),
                Some(_) => (1.5, COLORS.highlight),
            };
            let radius = (0.11 * SIZE).max(1.5) * size;
            let edge = Color::BLACK.with_alpha(115);
            painter.canvas.fill_circle(middle, radius + 1.0, edge);
            painter.canvas.fill_circle(middle, radius, color);
        });
    let dot = tree.add(parent, dot);
    tree.attach(dot, Looker::default());
}

#[derive(Debug, Default)]
struct Looker {
    /// The left button went down while the mouse was held, and is down still.
    is_down: bool,
}

impl Behavior for Looker {
    /// While the mouse is held, nothing of it is for the interface. While the player is in another program, its movements and its
    /// wheel are for nobody. Buttons are let through: those held are let go of just after the window has lost the focus.
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let is_movement = matches!(
            event,
            InputEvent::MouseMotion { .. } | InputEvent::Wheel { .. }
        );
        if is_movement && is_away(tree) {
            return true;
        }
        // A menu that this click has opened is not for the rest of it: letting go would choose what happens to be below the
        // pointer, which is free again.
        if let InputEvent::MouseButton {
            button: MouseButton::Left,
            pressed: false,
            ..
        } = event
            && std::mem::take(&mut self.is_down)
        {
            return true;
        }
        if !tree.resource::<Aim>().is_some_and(|aim| aim.holds_mouse) {
            return false;
        }
        match event {
            InputEvent::MouseMotion { delta, .. } => {
                push(tree, *delta, "controls.mouse_sensitivity");
                true
            }
            InputEvent::MouseButton {
                button,
                pressed,
                modifiers,
                ..
            } => {
                if *button == MouseButton::Left && *pressed {
                    self.is_down = true;
                    act(tree, *modifiers);
                }
                true
            }
            _ => false,
        }
    }

    fn process(&mut self, tree: &mut Tree, dot: NodeId, delta: f32) {
        let play = tree.resource::<Play>();
        let is_world = shown(tree) == Shown::World
            && !tree.is_modal()
            && play.is_some_and(Play::takes_world_input);
        let is_planning = play.is_some_and(|play| play.stepper.tactical_pause());
        let input = tree.resource::<Input>();
        let uses_pad = input.is_some_and(|input| input.last_used().is_pad());
        let pressed =
            |name: &str| is_world && input.is_some_and(|input| input.actions.pressed(name));
        // A menu over the world needs the pointer or the buttons, but the camera stays where it is for it.
        let is_asked = hud::menu::is_open(tree);
        let (frees, switches) = (pressed("free_cursor"), pressed("switch_control_style"));
        if switches {
            let looks = settings::choice(tree, STYLE) == MOUSE_LOOK;
            let (next, name) = if looks {
                ("cursor", "Cursor controls")
            } else {
                (MOUSE_LOOK, "Mouse look controls")
            };
            tree.set_setting(STYLE, next);
            hud::tell(tree, name);
        }
        let looks = settings::choice(tree, STYLE) == MOUSE_LOOK;
        let Some(aim) = tree.resource_mut::<Aim>() else {
            return;
        };
        let looks = looks && aim.is_allowed;
        let plans = looks && is_planning && !uses_pad;
        aim.is_freed = is_world && !switches && (aim.is_freed != (frees && looks && !plans));
        let would_hold = is_world && looks && !plans && !aim.is_freed;
        let would_point = is_world && !plans && (would_hold || uses_pad);
        aim.holds_mouse = would_hold && !is_asked;
        let was_soft = aim.is_soft;
        aim.is_soft = would_point && !is_asked;
        let (holds, is_soft, before) = (aim.holds_mouse, aim.is_soft, aim.target);
        if !plans {
            let step = SHOULDER_RATE * delta;
            aim.shoulder = if would_point {
                (aim.shoulder + step).min(1.0)
            } else {
                (aim.shoulder - step).max(0.0)
            };
        }
        let mode = if holds {
            MouseMode::Captured
        } else if is_soft {
            MouseMode::Hidden
        } else {
            MouseMode::Free
        };
        if let Some(window) = tree.resource_mut::<Window>()
            && window.mouse_mode() != mode
        {
            window.set_mouse_mode(mode);
        }
        let target = tree
            .resource::<Play>()
            .filter(|_| is_soft)
            .and_then(|play| soft::target(tree, play, before));
        let play = tree.resource::<Play>();
        let id = play
            .zip(target)
            .and_then(|(play, target)| play.stepper.entity_id(target));
        if let Some(aim) = tree.resource_mut::<Aim>() {
            aim.target = target;
            // They are gone or too far from the middle, or the mouse points again.
            aim.locked = aim.locked.filter(|locked| Some(*locked) == id);
        }
        if was_soft != is_soft || before != target {
            tree.redraw(dot);
        }
    }
}
