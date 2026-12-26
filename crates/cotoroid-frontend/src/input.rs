// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free input adapters: held keys (or a stick) plus the camera's yaw
//! become `Steer` requests (ADR-0013 decisions 4 and 8, ADR-0015 decision 3,
//! ADR-0017 decision 6).
//!
//! An adapter only reports what the player holds and turns it into a heading
//! and a gait. It never decides an outcome: the core accepts or rejects the
//! resulting `Steer`, and the camera's yaw is used here and then dropped (a
//! command carries no camera fact, ADR-0013 decision 4).
//!
//! * [`gait_for`] is the one place that maps "a direction is held" and "the
//!   walk modifier is held" to a [`Gait`]. High confidence: the original runs by default and walks while
//!   the walk modifier is held; it is a hold, not a toggle.
//! * [`ClassicKeyboard`] is the original-style adapter: W/S forward and back,
//!   Z/C strafe, A/D rotate the camera, B walks (the `WALKMODIFY` row; Phase 5
//!   reads `keymap.2da` instead of [`CLASSIC_BINDINGS`]). High confidence:
//!   the original has no click-to-move, so the table binds no floor
//!   click to anything.
//! * [`StickAdapter`] is a second, minimal scheme (a stick vector) so the
//!   growth rule of ADR-0013 decision 8 can be tested: both adapters produce
//!   the same `Steer` commands for the same intent.
//! * [`SteerFilter`] sends a `Steer` only when the heading (quantised to 1/1024
//!   turn) or the gait changes, and a single `Stop` when everything is
//!   released.
//! * [`ClassicController`] bundles the keyboard and the filter for the
//!   GDExtension class.
//!
//! # Camera yaw
//!
//! `yaw` is the orbit camera's yaw in radians about Godot +Y, as
//! `frontends/godot/scripts/module.gd` uses it: the camera sits at
//! `target + (sin yaw, ., cos yaw) * distance` and looks at the target, so
//! the camera's ground forward is `(-sin yaw, -cos yaw)` in Godot `(x, z)`
//! and its ground right is `(cos yaw, -sin yaw)`. At yaw 0 "forward" is
//! Godot -Z.

// Frontend code: the camera yaw is a presentation float (ADR-0006 limits the
// transcendental ban to simulation code; `clippy.toml` names frontends as
// allowed to opt out).
#![allow(clippy::disallowed_methods)]

use cotoroid_protocol::{
    Affordance, ControlView, CoreCommand, DefaultAction, EntityId, Facing, Gait, LockView,
    PlayContext, QueueMode,
};

use crate::stepper::heading_from_frontend_dir;

/// Heading quantisation of [`SteerFilter`]: the facing shifted right by this
/// many bits, i.e. 1/1024 turn (64 facing units).
pub const HEADING_QUANTUM_SHIFT: u32 = 6;

/// The gait for the held state of an input scheme: no direction held is
/// `Stop`, a direction alone is `Run`, a direction with the walk modifier is
/// `Walk`.
///
/// High confidence: in the original W runs and holding B walks. It is a
/// hold, so releasing the modifier while a direction is still held gives
/// `Run` again; the modifier alone does nothing.
#[must_use]
pub const fn gait_for(direction_held: bool, walk_modifier_held: bool) -> Gait {
    match (direction_held, walk_modifier_held) {
        (false, _) => Gait::Stop,
        (true, false) => Gait::Run,
        (true, true) => Gait::Walk,
    }
}

/// What the player asks the leader to do, in the vocabulary of the original's
/// key map (not a core command).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InputAction {
    /// Move along the camera's forward.
    MoveForward,
    /// Move along the camera's back.
    MoveBack,
    /// Strafe to the camera's left.
    StrafeLeft,
    /// Strafe to the camera's right.
    StrafeRight,
    /// Rotate the camera to the left (presentation only).
    CameraRotateLeft,
    /// Rotate the camera to the right (presentation only).
    CameraRotateRight,
    /// Hold to walk instead of run (`WALKMODIFY`).
    WalkModifier,
}

impl InputAction {
    /// The action named by the frontend's key map (`frontends/godot/scripts/keymap.gd`),
    /// if any. The names are the key map's action names; no key is
    /// known here.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        ACTION_NAMES
            .iter()
            .find_map(|(n, a)| (*n == name.trim()).then_some(*a))
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The key map's action names for the held movement actions (`keymap.gd`).
pub const ACTION_NAMES: &[(&str, InputAction)] = &[
    ("move_forward", InputAction::MoveForward),
    ("move_back", InputAction::MoveBack),
    ("strafe_left", InputAction::StrafeLeft),
    ("strafe_right", InputAction::StrafeRight),
    ("camera_rotate_left", InputAction::CameraRotateLeft),
    ("camera_rotate_right", InputAction::CameraRotateRight),
    ("walk", InputAction::WalkModifier),
];

/// Where a binding's input comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputSource {
    /// A keyboard key, by the name Godot's `OS.get_keycode_string` gives it
    /// (compared without regard to case).
    Key(&'static str),
    /// A left click on the floor. The original has no click-to-move:
    /// no Classic binding may use this.
    FloorClick,
    /// A left click on an object the frontend picked: the Classic way to
    /// act on it ([`object_click`], `Interact`, ADR-0020). It is not a
    /// held-key binding, so it is not in [`CLASSIC_BINDINGS`].
    ObjectClick,
}

/// One row of a binding table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBinding {
    /// The input.
    pub input: InputSource,
    /// What it does.
    pub action: InputAction,
}

const fn key(name: &'static str, action: InputAction) -> InputBinding {
    InputBinding {
        input: InputSource::Key(name),
        action,
    }
}

/// The Classic key layout (the original's defaults as the references report
/// them: reone `player.cpp`, KotOR.js `KeyMapper.ts`; B is the
/// `WALKMODIFY` row of PC patch 1.02). Phase 5 replaces this table with the
/// rows of `keymap.2da`. It contains no floor click.
pub const CLASSIC_BINDINGS: &[InputBinding] = &[
    key("W", InputAction::MoveForward),
    key("S", InputAction::MoveBack),
    key("Z", InputAction::StrafeLeft),
    key("C", InputAction::StrafeRight),
    key("A", InputAction::CameraRotateLeft),
    key("D", InputAction::CameraRotateRight),
    key("B", InputAction::WalkModifier),
];

/// The Classic action of a key name (case-insensitive), if bound.
#[must_use]
pub fn classic_action(key_name: &str) -> Option<InputAction> {
    CLASSIC_BINDINGS.iter().find_map(|b| match b.input {
        InputSource::Key(k) if k.eq_ignore_ascii_case(key_name.trim()) => Some(b.action),
        _ => None,
    })
}

/// The ground direction in Godot `(x, z)` of `forward` and `right` camera
/// axes (`+1`/`-1`/analogue) for a camera with the given yaw (module docs).
#[must_use]
pub fn camera_ground_dir(forward: f64, right: f64, yaw: f64) -> [f64; 2] {
    let (s, c) = (yaw.sin(), yaw.cos());
    [forward * -s + right * c, forward * -c + right * -s]
}

/// A requested `Steer`: a world heading and a gait (`Stop` only comes out of
/// [`SteerFilter`], never out of an adapter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteerRequest {
    /// The world-space heading in the core's facing unit.
    pub heading: Facing,
    /// `Walk`, `Run` or `Stop`.
    pub gait: Gait,
}

/// The original-style keyboard: tracks which actions are held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClassicKeyboard {
    held: u8,
}

impl ClassicKeyboard {
    /// Nothing held.
    #[must_use]
    pub const fn new() -> Self {
        Self { held: 0 }
    }

    /// Sets whether `action` is held.
    pub fn set(&mut self, action: InputAction, held: bool) {
        if held {
            self.held |= action.bit();
        } else {
            self.held &= !action.bit();
        }
    }

    /// Whether `action` is held.
    #[must_use]
    pub const fn is_held(&self, action: InputAction) -> bool {
        self.held & action.bit() != 0
    }

    /// Reports a key press or release by name. Returns whether the key is
    /// bound (an unbound key changes nothing).
    pub fn key_event(&mut self, key_name: &str, pressed: bool) -> bool {
        match classic_action(key_name) {
            Some(action) => {
                self.set(action, pressed);
                true
            }
            None => false,
        }
    }

    /// Reports a press or release of the action named `action_name` (the
    /// frontend key map's name, [`ACTION_NAMES`]). Returns whether the name is
    /// a movement action. The frontend maps keys to names; this is the Modern
    /// way in, and [`ClassicKeyboard::key_event`] stays for the Classic table.
    pub fn action_event(&mut self, action_name: &str, pressed: bool) -> bool {
        match InputAction::from_name(action_name) {
            Some(action) => {
                self.set(action, pressed);
                true
            }
            None => false,
        }
    }

    /// Releases everything (focus lost).
    pub fn release_all(&mut self) {
        self.held = 0;
    }

    /// `+1` while only "rotate left" (A) is held (the orbit camera's yaw
    /// increases), `-1` while only "rotate right" (D) is held, else `0`.
    #[must_use]
    pub fn camera_yaw_sign(&self) -> i8 {
        i8::from(self.is_held(InputAction::CameraRotateLeft))
            - i8::from(self.is_held(InputAction::CameraRotateRight))
    }

    /// The steer the held keys ask for with the camera at `yaw`, or `None`
    /// when no (net) direction is held. Opposite keys cancel.
    #[must_use]
    pub fn request(&self, yaw: f64) -> Option<SteerRequest> {
        let axis = |plus: InputAction, minus: InputAction| {
            f64::from(i8::from(self.is_held(plus)) - i8::from(self.is_held(minus)))
        };
        let forward = axis(InputAction::MoveForward, InputAction::MoveBack);
        let right = axis(InputAction::StrafeRight, InputAction::StrafeLeft);
        if forward == 0.0 && right == 0.0 {
            return None;
        }
        let heading = heading_from_frontend_dir(camera_ground_dir(forward, right, yaw))?;
        Some(SteerRequest {
            heading,
            gait: gait_for(true, self.is_held(InputAction::WalkModifier)),
        })
    }
}

/// A second, minimal scheme: a stick (or touch pad) vector. Its magnitude
/// chooses the gait; the thresholds are the frontend's choice (not yet confirmed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickAdapter {
    /// Magnitudes at or below this are "nothing held".
    pub deadzone: f64,
    /// Magnitudes below this walk; at or above it run.
    pub walk_below: f64,
}

impl Default for StickAdapter {
    fn default() -> Self {
        Self {
            deadzone: 0.2,
            walk_below: 0.6,
        }
    }
}

impl StickAdapter {
    /// The steer a stick vector `[right, forward]` (each about `-1..=1`) asks
    /// for with the camera at `yaw`, or `None` inside the dead zone or for a
    /// non-finite vector.
    #[must_use]
    pub fn request(&self, stick: [f64; 2], yaw: f64) -> Option<SteerRequest> {
        let [right, forward] = stick;
        let magnitude = right.hypot(forward);
        if !magnitude.is_finite() || magnitude <= self.deadzone {
            return None;
        }
        let heading = heading_from_frontend_dir(camera_ground_dir(forward, right, yaw))?;
        Some(SteerRequest {
            heading,
            gait: gait_for(true, magnitude < self.walk_below),
        })
    }
}

/// Sends a `Steer` only when something changed: the heading quantised to
/// 1/1024 turn ([`HEADING_QUANTUM_SHIFT`]) or the gait. When nothing is held
/// any more it sends one `Stop` (heading 0), then nothing until something is
/// held again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SteerFilter {
    /// The quantised heading and gait last sent (`None` after a `Stop`).
    sent: Option<(u16, Gait)>,
    /// Send the next held intent even if it equals the last one.
    resend: bool,
}

impl SteerFilter {
    /// A filter that has sent nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sent: None,
            resend: false,
        }
    }

    /// Feeds the adapter's current request (or `None` when nothing is held)
    /// and returns the steer to send, if any.
    pub fn update(&mut self, wanted: Option<SteerRequest>) -> Option<SteerRequest> {
        match wanted {
            None => {
                self.resend = false;
                self.sent.take().map(|_| SteerRequest {
                    heading: Facing(0),
                    gait: Gait::Stop,
                })
            }
            Some(req) => {
                let key = (req.heading.0 >> HEADING_QUANTUM_SHIFT, req.gait);
                if self.sent == Some(key) && !self.resend {
                    None
                } else {
                    self.sent = Some(key);
                    self.resend = false;
                    Some(req)
                }
            }
        }
    }

    /// Makes the next held intent be sent again (for example after the
    /// control state changed and the core may have dropped the steer). A
    /// release still sends its `Stop`.
    pub fn invalidate(&mut self) {
        self.resend = true;
    }
}

/// Whether the world input context is suspended: the core's play context is
/// not free play (a conversation owns the player's input, ADR-0014 decision 1
/// and ADR-0018). The frontend is allowed to be stricter than the core, never
/// more permissive.
#[must_use]
pub fn world_input_suspended(control: &ControlView) -> bool {
    !matches!(control.context, PlayContext::World)
}

/// The Classic keyboard plus its filter: what the GDExtension class holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassicController {
    keyboard: ClassicKeyboard,
    filter: SteerFilter,
    locks: Vec<LockView>,
}

impl ClassicController {
    /// Reassert held input after restoring a world (ADR-0031).
    pub fn invalidate(&mut self) {
        // The restored world may contain a steer this controller never sent.
        // Even with no key held, its first poll must therefore send Stop.
        self.filter.sent = Some((0, Gait::Stop));
        self.filter.invalidate();
    }
    /// A controller with nothing held.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reports a key press or release by name; returns whether it is bound.
    pub fn key_event(&mut self, key_name: &str, pressed: bool) -> bool {
        self.keyboard.key_event(key_name, pressed)
    }

    /// Reports a press or release of a named movement action; returns whether
    /// it is one. See [`ClassicKeyboard::action_event`].
    pub fn action_event(&mut self, action_name: &str, pressed: bool) -> bool {
        self.keyboard.action_event(action_name, pressed)
    }

    /// Releases every key.
    pub fn release_all(&mut self) {
        self.keyboard.release_all();
    }

    /// See [`ClassicKeyboard::camera_yaw_sign`].
    #[must_use]
    pub fn camera_yaw_sign(&self) -> i8 {
        self.keyboard.camera_yaw_sign()
    }

    /// The steer to send now, if any, for the camera at `yaw` and the core's
    /// latest control state. A change of the active locks makes the filter
    /// resend the held intent once (a steer a lock rejected, or ended, comes
    /// back when the lock goes).
    ///
    /// While the core's play context is not `World` (a conversation, ADR-0018)
    /// the world input context is suspended (ADR-0014 decision 1): held keys
    /// make no new `Steer`. The one thing still sent is a `Stop` for a steer
    /// this controller started before the context changed (the core already
    /// ended it, so the `Stop` changes nothing; it only resets the filter).
    /// Keys held across the end of the conversation steer again afterwards.
    pub fn poll(&mut self, yaw: f64, control: &ControlView) -> Option<SteerRequest> {
        if control.locks != self.locks {
            self.locks.clone_from(&control.locks);
            self.filter.invalidate();
        }
        if world_input_suspended(control) {
            return self.filter.update(None);
        }
        self.filter.update(self.keyboard.request(yaw))
    }

    /// [`Self::poll`], except that while the world clock is held (the
    /// tactical pause, a menu or a screen) nothing is sent and nothing is
    /// recorded as sent. The core refuses a `Steer` while paused
    /// (`NotWhilePaused`, [`CoreCommand::admissible_while_paused`]), so a
    /// release or press made during the pause must reach the core on the
    /// first poll after it ends; otherwise a key let go while paused leaves
    /// the old steer running until it is pressed and released again.
    ///
    /// A screen that also leaves the `World` play context (party selection,
    /// galaxy map) is polled as before: the core ended the steer when the
    /// context changed, so the filter is reset and a key held through it
    /// steers again afterwards.
    pub fn poll_unless_held(
        &mut self,
        yaw: f64,
        control: &ControlView,
        clock_held: bool,
    ) -> Option<SteerRequest> {
        if clock_held && !world_input_suspended(control) {
            return None;
        }
        self.poll(yaw, control)
    }
}

// ---- interaction adapters (ADR-0020, ADR-0013 decision 8) -----------------

/// The Classic object click: the object the frontend picked under the
/// cursor becomes `Interact` of the leader, replacing its queue (clicking an object makes the leader walk up and act; the
/// references clear the leader's actions). Picking is presentation; the
/// core validates. `None` without a leader.
#[must_use]
pub fn object_click(control: &ControlView, target: EntityId) -> Option<CoreCommand> {
    Some(CoreCommand::Interact {
        actor: control.leader?,
        target,
        queue: QueueMode::Replace,
    })
}

/// The Classic left click on an object, with the core's affordances
/// (ADR-0022): when the object's default action is
/// [`DefaultAction::Attack`] (a hostile), the click sends `Attack` of the
/// leader, replacing its queue; otherwise it is [`object_click`]'s
/// `Interact`. The frontend decides nothing: hostility and the default
/// action come from the core's query, and the core validates the command.
#[must_use]
pub fn click_command(
    control: &ControlView,
    affordances: &[Affordance],
    target: EntityId,
) -> Option<CoreCommand> {
    let attack = affordances
        .iter()
        .any(|a| a.target == target && a.action == Some(DefaultAction::Attack));
    if attack {
        Some(CoreCommand::Attack {
            actor: control.leader?,
            target,
            queue: QueueMode::Replace,
        })
    } else {
        object_click(control, target)
    }
}

/// A modern contextual interact key (a second scheme for the growth rule):
/// the nearest available entry of the core's affordance set (the set is in
/// the core's canonical order, nearest first) becomes the same command the
/// object click sends (`Interact`, or `Attack` for a hostile). It narrows
/// the set and never widens it (ADR-0016 decision 3). `None` without a
/// leader or an available entry.
#[must_use]
pub fn contextual_interact(
    control: &ControlView,
    affordances: &[Affordance],
) -> Option<CoreCommand> {
    let target = affordances.iter().find(|a| a.unavailable.is_none())?.target;
    click_command(control, affordances, target)
}

/// Whether the hover highlight may be drawn on `target`: only for an entry
/// of the affordance set that is available now.
#[must_use]
pub fn hover_highlight(affordances: &[Affordance], target: EntityId) -> bool {
    affordances
        .iter()
        .any(|a| a.target == target && a.unavailable.is_none())
}

/// What a combat action key (bar slot, Enter) acts on:
/// the hovered valid target first, else the selected one, else the leader's
/// current attack target. Each candidate is `Some` only when the caller found
/// it valid for the action (the core's attackable set), so a hostile-only
/// action is never aimed at a friend. `select` is true when the hovered
/// entity was taken and is not already the selection: the caller then makes it
/// the selected target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionTarget {
    /// The entity index the action goes to.
    pub index: usize,
    /// The hovered entity became the target and should be selected.
    pub select: bool,
}

/// See [`ActionTarget`].
#[must_use]
pub fn action_target(
    hovered: Option<usize>,
    selected: Option<usize>,
    current: Option<usize>,
) -> Option<ActionTarget> {
    if let Some(index) = hovered {
        return Some(ActionTarget {
            index,
            select: selected != Some(index),
        });
    }
    selected.or(current).map(|index| ActionTarget {
        index,
        select: false,
    })
}

/// One hit-point bar to draw over a hostile creature (a design addition).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HpBar {
    /// The creature's entity index.
    pub index: usize,
    /// Current hit points (at least 0).
    pub hp: i32,
    /// Maximum hit points (at least 1).
    pub max_hp: i32,
    /// The creature is in combat.
    pub in_combat: bool,
}

/// Whether a hostile creature's bar shows: it is in combat, hurt, or hovered.
/// Dead creatures never show one.
#[must_use]
pub fn hp_bar_shows(bar: &HpBar, hovered: bool) -> bool {
    bar.hp > 0 && (bar.in_combat || bar.hp < bar.max_hp || hovered)
}

/// The bar of a creature from its status and whether the leader regards it as
/// hostile; `None` for a non-hostile, dead or sheet-less creature.
#[must_use]
pub fn hp_bar_of(
    index: usize,
    hostile: Option<bool>,
    alive: bool,
    hp: i32,
    max_hp: i32,
    in_combat: bool,
) -> Option<HpBar> {
    (hostile == Some(true) && alive && max_hp > 0).then(|| HpBar {
        index,
        hp: hp.clamp(0, max_hp),
        max_hp,
        in_combat,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn action_target_prefers_the_hovered_then_selected_then_current() {
        let t = |index, select| Some(ActionTarget { index, select });
        assert_eq!(action_target(Some(4), Some(2), Some(1)), t(4, true));
        assert_eq!(action_target(Some(2), Some(2), Some(1)), t(2, false));
        assert_eq!(action_target(Some(4), None, None), t(4, true));
        assert_eq!(action_target(None, Some(2), Some(1)), t(2, false));
        assert_eq!(action_target(None, None, Some(1)), t(1, false));
        assert_eq!(action_target(None, None, None), None);
    }

    #[test]
    fn hp_bar_only_for_living_hostiles_and_shows_when_hurt_engaged_or_hovered() {
        assert!(hp_bar_of(1, Some(false), true, 5, 10, true).is_none());
        assert!(hp_bar_of(1, None, true, 5, 10, true).is_none());
        assert!(hp_bar_of(1, Some(true), false, 5, 10, true).is_none());
        assert!(hp_bar_of(1, Some(true), true, 5, 0, true).is_none());
        let full = hp_bar_of(1, Some(true), true, 10, 10, false).unwrap();
        assert!(!hp_bar_shows(&full, false));
        assert!(hp_bar_shows(&full, true));
        let hurt = hp_bar_of(1, Some(true), true, 4, 10, false).unwrap();
        assert!(hp_bar_shows(&hurt, false));
        let engaged = hp_bar_of(1, Some(true), true, 10, 10, true).unwrap();
        assert!(hp_bar_shows(&engaged, false));
        let dead = hp_bar_of(1, Some(true), true, -3, 10, true).unwrap();
        assert_eq!(dead.hp, 0);
        assert!(!hp_bar_shows(&dead, true));
    }

    use std::f64::consts::{FRAC_PI_2, PI};

    use cotoroid_protocol::{CameraOwner, CommandClass, EntityId, LockKind, ScriptObject};

    use super::*;

    fn press(k: &mut ClassicKeyboard, keys: &str) {
        for ch in keys.chars() {
            assert!(k.key_event(&ch.to_string(), true), "{ch}");
        }
    }

    fn release(k: &mut ClassicKeyboard, keys: &str) {
        for ch in keys.chars() {
            assert!(k.key_event(&ch.to_string(), false), "{ch}");
        }
    }

    fn control(locks: Vec<LockView>) -> ControlView {
        ControlView {
            leader: Some(EntityId::new(0, 0)),
            party: vec![EntityId::new(0, 0)],
            solo: false,
            context: PlayContext::World,
            locks,
            camera: CameraOwner::Player,
        }
    }

    #[test]
    fn gait_table() {
        assert_eq!(gait_for(false, false), Gait::Stop);
        assert_eq!(gait_for(false, true), Gait::Stop, "the modifier alone");
        assert_eq!(gait_for(true, false), Gait::Run);
        assert_eq!(gait_for(true, true), Gait::Walk);
    }

    /// High confidence: W runs, holding B walks, and it is a hold, not
    /// a toggle.
    #[test]
    fn gait_mapping_runs_by_default_and_walks_only_while_the_modifier_is_held() {
        let mut keys = ClassicKeyboard::new();
        let mut filter = SteerFilter::new();
        let mut step = |keys: &ClassicKeyboard| filter.update(keys.request(0.0));

        // Nothing held: nothing to send.
        assert_eq!(step(&keys), None);
        // The modifier alone is not a direction.
        press(&mut keys, "B");
        assert_eq!(step(&keys), None);
        release(&mut keys, "B");
        // A direction alone runs.
        press(&mut keys, "W");
        let run = step(&keys).expect("W sends a steer");
        assert_eq!(run.gait, Gait::Run);
        assert_eq!(run.heading, Facing(0));
        assert_eq!(step(&keys), None, "held, unchanged: nothing is re-sent");
        // Direction and modifier walk, along the same heading.
        press(&mut keys, "B");
        assert_eq!(
            step(&keys),
            Some(SteerRequest {
                gait: Gait::Walk,
                ..run
            })
        );
        assert_eq!(step(&keys), None);
        // Releasing the modifier runs again (a hold, not a toggle), with the
        // SAME heading.
        release(&mut keys, "B");
        assert_eq!(step(&keys), Some(run));
        // Pressing and releasing it again repeats the cycle.
        press(&mut keys, "B");
        assert_eq!(step(&keys).map(|r| r.gait), Some(Gait::Walk));
        release(&mut keys, "B");
        assert_eq!(step(&keys), Some(run));
        // No direction: one Stop, then nothing.
        release(&mut keys, "W");
        let stop = step(&keys).expect("releasing every direction sends Stop");
        assert_eq!(stop.gait, Gait::Stop);
        assert_eq!(step(&keys), None);
        assert_eq!(step(&keys), None);
    }

    /// High confidence: the original has no click-to-move, so the
    /// Classic table binds no floor click (and no object click, which is the
    /// later `Interact`, not a move) to anything.
    #[test]
    fn classic_adapter_has_no_floor_click_binding() {
        assert!(!CLASSIC_BINDINGS.is_empty());
        for b in CLASSIC_BINDINGS {
            assert!(
                matches!(b.input, InputSource::Key(_)),
                "{b:?}: Classic binds keys only"
            );
            assert_ne!(b.input, InputSource::FloorClick, "{b:?}");
            // No action of the vocabulary is a movement command by click:
            // every action is a held key state.
        }
        // Every key is bound once, and every action has a key.
        let mut keys: Vec<&str> = CLASSIC_BINDINGS
            .iter()
            .filter_map(|b| match b.input {
                InputSource::Key(k) => Some(k),
                _ => None,
            })
            .collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), CLASSIC_BINDINGS.len());
        for action in [
            InputAction::MoveForward,
            InputAction::MoveBack,
            InputAction::StrafeLeft,
            InputAction::StrafeRight,
            InputAction::CameraRotateLeft,
            InputAction::CameraRotateRight,
            InputAction::WalkModifier,
        ] {
            assert!(
                CLASSIC_BINDINGS.iter().any(|b| b.action == action),
                "{action:?}"
            );
        }
    }

    #[test]
    fn classic_layout_is_wasd_zc_ab() {
        for (name, action) in [
            ("W", InputAction::MoveForward),
            ("s", InputAction::MoveBack),
            ("Z", InputAction::StrafeLeft),
            ("c", InputAction::StrafeRight),
            ("A", InputAction::CameraRotateLeft),
            ("D", InputAction::CameraRotateRight),
            ("B", InputAction::WalkModifier),
        ] {
            assert_eq!(classic_action(name), Some(action), "{name}");
        }
        assert_eq!(classic_action("Q"), None);
        assert_eq!(classic_action("Escape"), None);
        assert_eq!(classic_action(""), None);
        let mut keys = ClassicKeyboard::new();
        assert!(!keys.key_event("Q", true));
        assert_eq!(keys, ClassicKeyboard::new());
    }

    #[test]
    fn the_key_map_names_hold_movement_actions_whatever_the_key() {
        // The frontend's key map owns the keys; this side knows names.
        for (name, action) in ACTION_NAMES {
            assert_eq!(InputAction::from_name(name), Some(*action), "{name}");
        }
        assert_eq!(InputAction::from_name("open_journal"), None);
        assert_eq!(InputAction::from_name(""), None);
        let mut keys = ClassicKeyboard::new();
        assert!(keys.action_event("move_forward", true));
        assert!(keys.action_event("walk", true));
        assert!(keys.is_held(InputAction::MoveForward));
        let request = keys.request(0.0).expect("a direction is held");
        assert_eq!(request.gait, Gait::Walk);
        assert!(keys.action_event("camera_rotate_left", true));
        assert_eq!(keys.camera_yaw_sign(), 1);
        assert!(keys.action_event("walk", false));
        assert_eq!(keys.request(0.0).map(|r| r.gait), Some(Gait::Run));
        let before = keys;
        assert!(!keys.action_event("quick_save", true));
        assert_eq!(keys, before);
        // The same actions drive the controller.
        let mut c = ClassicController::new();
        assert!(c.action_event("strafe_right", true));
        assert!(!c.action_event("W", true));
    }

    #[test]
    fn movement_is_relative_to_the_camera_yaw() {
        let mut keys = ClassicKeyboard::new();
        press(&mut keys, "W");
        let heading = |yaw: f64| keys.request(yaw).map(|r| r.heading.0);
        // Yaw 0: the camera looks along Godot -Z.
        assert_eq!(heading(0.0), Some(0));
        // A quarter turn about +Y: the camera sits on +X and looks along -X.
        assert_eq!(heading(FRAC_PI_2), Some(16_384));
        assert_eq!(heading(PI), Some(32_768));
        assert_eq!(heading(-FRAC_PI_2), Some(49_152));
        // Strafing C is the camera's right, S its back.
        release(&mut keys, "W");
        press(&mut keys, "C");
        assert_eq!(keys.request(0.0).map(|r| r.heading.0), Some(49_152));
        assert_eq!(keys.request(FRAC_PI_2).map(|r| r.heading.0), Some(0));
        release(&mut keys, "C");
        press(&mut keys, "Z");
        assert_eq!(keys.request(0.0).map(|r| r.heading.0), Some(16_384));
        release(&mut keys, "Z");
        press(&mut keys, "S");
        assert_eq!(keys.request(0.0).map(|r| r.heading.0), Some(32_768));
        // A diagonal is the odd eighth between its axes.
        press(&mut keys, "C");
        assert_eq!(keys.request(0.0).map(|r| r.heading.0), Some(40_960));
    }

    #[test]
    fn opposite_keys_cancel_and_camera_keys_do_not_steer() {
        let mut keys = ClassicKeyboard::new();
        press(&mut keys, "WS");
        assert_eq!(keys.request(0.3), None);
        press(&mut keys, "CZ");
        assert_eq!(keys.request(0.3), None);
        release(&mut keys, "WSCZ");
        press(&mut keys, "A");
        assert_eq!(keys.request(0.0), None);
        assert_eq!(keys.camera_yaw_sign(), 1);
        press(&mut keys, "D");
        assert_eq!(keys.camera_yaw_sign(), 0);
        release(&mut keys, "A");
        assert_eq!(keys.camera_yaw_sign(), -1);
        keys.release_all();
        assert_eq!(keys, ClassicKeyboard::new());
    }

    #[test]
    fn filter_quantises_the_heading_to_a_1024th_of_a_turn() {
        let mut f = SteerFilter::new();
        let req = |h: u16| {
            Some(SteerRequest {
                heading: Facing(h),
                gait: Gait::Run,
            })
        };
        assert!(f.update(req(1_000)).is_some());
        // Same 64-unit bucket (960..1024): nothing to send.
        assert_eq!(f.update(req(960)), None);
        assert_eq!(f.update(req(1_023)), None);
        // The next bucket sends the new heading itself.
        assert_eq!(f.update(req(1_024)), req(1_024));
        assert_eq!(f.update(req(1_024)), None);
        // A gait change at the same heading sends.
        let walk = Some(SteerRequest {
            heading: Facing(1_024),
            gait: Gait::Walk,
        });
        assert_eq!(f.update(walk), walk);
    }

    #[test]
    fn filter_invalidate_resends_the_held_intent_and_still_stops() {
        let mut f = SteerFilter::new();
        let run = Some(SteerRequest {
            heading: Facing(5_000),
            gait: Gait::Run,
        });
        assert_eq!(f.update(run), run);
        f.invalidate();
        assert_eq!(f.update(run), run, "resent once");
        assert_eq!(f.update(run), None);
        // An invalidated filter still sends the Stop on release.
        f.invalidate();
        assert_eq!(f.update(None).map(|r| r.gait), Some(Gait::Stop));
        assert_eq!(f.update(None), None);
        // Nothing sent, nothing to stop, even when invalidated.
        f.invalidate();
        assert_eq!(f.update(None), None);
    }

    #[test]
    fn controller_resends_when_the_locks_change() {
        let mut c = ClassicController::new();
        assert!(c.key_event("W", true));
        let free = control(vec![]);
        let locked = control(vec![LockView {
            kind: LockKind::NoClicks,
            blocks: vec![CommandClass::Movement, CommandClass::Interaction],
        }]);
        assert!(c.poll(0.0, &free).is_some());
        assert_eq!(c.poll(0.0, &free), None);
        // A lock appears: one resend (the core answers it), then quiet.
        assert!(c.poll(0.0, &locked).is_some());
        assert_eq!(c.poll(0.0, &locked), None);
        // The lock goes: one resend so the held key moves again.
        assert!(c.poll(0.0, &free).is_some());
        assert_eq!(c.poll(0.0, &free), None);
        assert!(c.key_event("W", false));
        assert_eq!(c.poll(0.0, &free).map(|r| r.gait), Some(Gait::Stop));
        assert_eq!(c.camera_yaw_sign(), 0);
    }

    #[test]
    fn restore_reasserts_held_input_or_stops_a_saved_steer() {
        let free = control(vec![]);
        let mut c = ClassicController::new();
        c.invalidate();
        assert_eq!(c.poll(0.0, &free).map(|r| r.gait), Some(Gait::Stop));
        assert_eq!(c.poll(0.0, &free), None);
        c.key_event("W", true);
        assert_eq!(c.poll(0.0, &free).map(|r| r.gait), Some(Gait::Run));
        assert_eq!(c.poll(0.0, &free), None);
        c.invalidate();
        assert_eq!(c.poll(0.0, &free).map(|r| r.gait), Some(Gait::Run));
        assert_eq!(c.poll(0.0, &free), None);
    }

    fn in_conversation() -> ControlView {
        ControlView {
            context: PlayContext::Conversation {
                owner: ScriptObject::Entity(EntityId::new(1, 0)),
                speaker: None,
            },
            camera: CameraOwner::Content,
            ..control(vec![])
        }
    }

    /// ADR-0014 decision 1 / ADR-0018: in a Conversation context the world
    /// input context is suspended, so held keys make no `Steer`; releasing
    /// them can still send the one `Stop`.
    #[test]
    fn conversation_context_suspends_the_world_input() {
        assert!(!world_input_suspended(&control(vec![])));
        assert!(world_input_suspended(&in_conversation()));
        let mut c = ClassicController::new();
        let talk = in_conversation();
        // Keys pressed inside the conversation steer nothing, however often
        // the controller is polled.
        assert!(c.key_event("W", true));
        assert!(c.key_event("B", true));
        for _ in 0..3 {
            assert_eq!(c.poll(0.0, &talk), None);
        }
        // The conversation ends with W still held: the held key steers again.
        let steer = c
            .poll(0.0, &control(vec![]))
            .expect("steers after the talk");
        assert_eq!((steer.heading, steer.gait), (Facing(0), Gait::Walk));
        // A conversation starts mid-walk: the controller sends a Stop (the
        // core had already ended the steer) and then nothing, even though W
        // is still held.
        assert_eq!(c.poll(0.0, &talk).map(|r| r.gait), Some(Gait::Stop));
        assert_eq!(c.poll(0.0, &talk), None);
        assert!(c.key_event("W", false));
        assert_eq!(c.poll(0.0, &control(vec![])), None);
    }

    /// A key released while the clock is held (tactical pause or a menu)
    /// stops the leader as soon as the clock runs again: the core refuses
    /// the `Stop` while paused, so the controller must not count it as sent.
    #[test]
    fn a_release_during_a_pause_stops_after_the_pause() {
        let free = control(vec![]);
        let mut c = ClassicController::new();
        c.key_event("W", true);
        assert_eq!(
            c.poll_unless_held(0.0, &free, false).map(|r| r.gait),
            Some(Gait::Run)
        );
        // Paused: W is let go; nothing is sent however often it polls.
        c.key_event("W", false);
        for _ in 0..3 {
            assert_eq!(c.poll_unless_held(0.0, &free, true), None);
        }
        // Unpaused: the Stop goes out once.
        assert_eq!(
            c.poll_unless_held(0.0, &free, false).map(|r| r.gait),
            Some(Gait::Stop)
        );
        assert_eq!(c.poll_unless_held(0.0, &free, false), None);
        // A key pressed during the pause steers once it ends.
        c.key_event("W", true);
        assert_eq!(c.poll_unless_held(0.0, &free, true), None);
        assert_eq!(
            c.poll_unless_held(0.0, &free, false).map(|r| r.gait),
            Some(Gait::Run)
        );
        // A menu that releases every key (pause menu, map) stops too.
        c.release_all();
        assert_eq!(c.poll_unless_held(0.0, &free, true), None);
        assert_eq!(
            c.poll_unless_held(0.0, &free, false).map(|r| r.gait),
            Some(Gait::Stop)
        );
    }

    #[test]
    fn stick_uses_deadzone_and_threshold() {
        let stick = StickAdapter::default();
        assert_eq!(stick.request([0.0, 0.1], 0.0), None, "dead zone");
        assert_eq!(stick.request([0.0, 0.2], 0.0), None, "at the dead zone");
        assert_eq!(stick.request([f64::NAN, 1.0], 0.0), None);
        let walk = stick.request([0.0, 0.5], 0.0).unwrap();
        assert_eq!((walk.heading, walk.gait), (Facing(0), Gait::Walk));
        let run = stick.request([0.0, 1.0], 0.0).unwrap();
        assert_eq!((run.heading, run.gait), (Facing(0), Gait::Run));
        let custom = StickAdapter {
            deadzone: 0.0,
            walk_below: 2.0,
        };
        assert_eq!(
            custom
                .request([1.0, 0.0], 0.0)
                .map(|r| (r.heading.0, r.gait)),
            Some((49_152, Gait::Walk))
        );
    }
}
