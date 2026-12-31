// SPDX-License-Identifier: GPL-3.0-or-later
//! Someone who plays with the mouse, the keys or a gamepad. What they do goes in as events of the window; what they know
//! of the game is only read.

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::ValueEnum;
use cotoroid_protocol::{CameraOwner, EntityId, EntityKind};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::settings;
use cotoroid_siloxide::story::film;
use cotoroid_siloxide::ui::{Page, Shown, hud, shown};
use siloxide::app::MouseMode;
use siloxide::input::{Modifiers, MouseButton, PadAxis, PadButton, PadId};
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::hands::{self, Change};
use crate::later::Later;
use crate::session::Session;

pub type Result<T = ()> = std::result::Result<T, BoxError>;

/// Loading takes no longer than this.
const PATIENCE: Duration = Duration::from_secs(60);
/// The interface does what it is asked within this.
const SOON: Duration = Duration::from_secs(5);
const PAD: PadId = PadId(0);

/// Why a step was not even begun: the area does not have what it is about. That is no failure, but no success either.
#[derive(Debug)]
pub struct NotRun(String);

impl NotRun {
    pub fn because(why: impl Into<String>) -> BoxError {
        Box::new(Self(why.into()))
    }
}

impl fmt::Display for NotRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for NotRun {}

/// What someone plays with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Style {
    /// The mouse turns the camera, and the middle of the picture points. This is what the game begins with.
    MouseLook,
    Gamepad,
    /// The mouse points.
    Cursor,
}

impl Style {
    pub const ALL: [Self; 3] = [Self::MouseLook, Self::Gamepad, Self::Cursor];

    pub fn name(self) -> &'static str {
        match self {
            Self::MouseLook => "mouse-look",
            Self::Gamepad => "gamepad",
            Self::Cursor => "cursor",
        }
    }

    /// The window. The interface is made for a height of 810 pixels, so none of these shows it as it is: a place in the
    /// window that is taken for one in the interface, or the other way round, is wrong.
    pub fn size(self) -> Vec2 {
        match self {
            Self::MouseLook => Vec2::new(1280.0, 720.0),
            Self::Gamepad => Vec2::new(1920.0, 1080.0),
            Self::Cursor => Vec2::new(1600.0, 1000.0),
        }
    }
}

/// An entry of the menu that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    pub is_disabled: bool,
    is_current: bool,
}

pub struct Player {
    pub robot: Robot,
    /// What is in the hand now.
    pub style: Style,
    /// What each step begins with, and what the player has changed in the settings.
    pub first: Style,
    pub change: Change,
    /// What the names of the pictures begin with.
    pub name: String,
    pub out: PathBuf,
    /// An area was begun already.
    pub has_begun: bool,
    /// It is in the names of the pictures.
    pub step: String,
    /// Something to know about a step that passed.
    pub note: String,
    /// The game goes on from one step to the next, instead of beginning anew.
    pub session: Option<Session>,
    /// It begins with a save.
    pub later: Option<Later>,
    pictures: usize,
    clock: Instant,
}

/// How far the mouse goes in one frame to bring a place to the middle that is so many pixels from it. No hand is quicker than the
/// longest of these: a jump past the place and an equal one back would go on for ever.
fn mouse_turn(off: Vec2) -> Vec2 {
    const LONGEST: f32 = 90.0;
    (off * 0.3).clamp_length_max(LONGEST)
}

impl Player {
    pub fn new(robot: Robot, style: Style, change: Change, out: PathBuf) -> Self {
        let mut player = Self {
            robot,
            style,
            first: style,
            change,
            name: change.of(style),
            out,
            has_begun: false,
            step: String::new(),
            note: String::new(),
            session: None,
            later: None,
            pictures: 0,
            clock: Instant::now(),
        };
        player.robot.patience = SOON;
        player
    }

    /// Begin a step. Its pictures are counted from the start.
    pub fn begin(&mut self, step: &str) {
        step.clone_into(&mut self.step);
        self.style = self.first;
        self.note.clear();
        self.clock = Instant::now();
        self.pictures = 0;
    }

    /// Write into the log of the step how far it has come, and how long that took on the clock and in the game.
    pub fn tell(&self, what: &str) {
        let clock = self.clock.elapsed().as_secs_f32();
        eprintln!("[{}] {clock:>6.1} s  {what}", self.step);
    }

    /// Keep a picture of what is there now, and return the name of its file.
    pub fn look(&mut self, what: &str) -> Result<String> {
        let file = format!("{}-{}-{}-{what}.png", self.name, self.step, self.pictures);
        self.robot.save_picture(self.out.join(&file))?;
        self.tell(what);
        self.pictures += 1;
        Ok(file)
    }

    pub fn play(&mut self) -> Result<&Play> {
        let play = self.robot.tree().resource::<Play>();
        play.ok_or_else(|| "there is no game".into())
    }

    /// The game to change it, which only `setup.rs` may do.
    pub fn play_mut(&mut self) -> Result<&mut Play> {
        let play = self.robot.tree().resource_mut::<Play>();
        play.ok_or_else(|| "there is no game".into())
    }

    pub fn shown(&mut self) -> Shown {
        shown(self.robot.tree())
    }

    /// The size of the window, in pixels.
    pub fn window(&mut self) -> Vec2 {
        self.robot.game().window().size()
    }

    /// Wait for the area.
    pub fn arrive(&mut self) -> Result {
        self.robot.patience = PATIENCE;
        let arrived = self.robot.wait_until("the area is there", |robot| {
            let tree = robot.tree();
            tree.resource::<View>().is_some_and(|view| view.ready) && !loading::is_covering(tree)
        });
        arrived?;
        self.robot.patience = SOON;
        Ok(())
    }

    /// Let the game go on, up to so many seconds of its own time, until something is so.
    pub fn until(
        &mut self,
        what: &str,
        seconds: f32,
        mut is_so: impl FnMut(&mut Self) -> Result<bool>,
    ) -> Result {
        let mut passed = 0.0;
        while !is_so(self)? {
            if self.shown() == Shown::Over {
                return Err(format!("the player died before it came true that {what}").into());
            }
            if passed > seconds {
                let refused = self.last_refusal()?;
                return Err(format!(
                    "within {seconds} s it did not come true that {what}{refused}"
                )
                .into());
            }
            self.go_on()?;
            self.robot.pass(0.1)?;
            passed += 0.1;
            if let Some(failure) = &self.play()?.failure {
                return Err(format!("the game failed: {failure}").into());
            }
        }
        Ok(())
    }

    /// Why the core refused the last thing it was asked, if it did.
    fn last_refusal(&mut self) -> Result<String> {
        let stepper = &self.play()?.stepper;
        let last = stepper.command_log().last().and_then(|(_, all)| all.last());
        let why = last.map_or_else(String::new, |last| stepper.command_reject_reason(last.id));
        Ok(if why.is_empty() {
            why
        } else {
            format!("; the core refused the last command: {why}")
        })
    }

    /// The clock stops by itself, such as when enemies come into sight.
    pub fn go_on(&mut self) -> Result {
        if self.shown() == Shown::World && self.play()?.stepper.tactical_pause() {
            let fight = self.robot.tree().resource::<hud::fight::Fight>();
            let why = fight.and_then(|fight| fight.reason.clone());
            self.tell(&format!("the clock stands ({why:?}) and is let go"));
            if self.style == Style::Gamepad {
                self.tap(PadButton::Back)?;
            } else {
                self.key("tactical_pause")?;
            }
        }
        Ok(())
    }

    /// Get past films, scenes, conversations and lessons, until the world has been the player's for a second.
    pub fn take_control(&mut self) -> Result {
        let (mut passed, mut free) = (0.0, 0.0);
        while passed < 120.0 {
            let is_film = film::is_showing(self.robot.tree());
            let now = self.shown();
            let play = self.play()?;
            if let Some(failure) = &play.failure {
                return Err(failure.clone().into());
            }
            let is_free = play.stepper.control().camera == CameraOwner::Player;
            let asks = play.stepper.dialogue_awaiting_reply();
            let count = play.stepper.dialogue().map_or(0, |talk| talk.replies.len());
            let leaves = self.session.is_some() && count > 0;
            if is_film || self.robot.sees("#message") {
                self.robot.press("Escape")?;
            } else if now == Shown::Talk {
                // An answer given at once is not taken.
                self.robot.pass(0.5)?;
                // The first answer lets a scene go on. In a long game someone may offer the next race, and the last answer declines.
                let answer = if leaves { count } else { 1 };
                // Space would stop the clock if the talk ended just now.
                self.key(&if asks {
                    format!("dialogue_reply_{answer}")
                } else {
                    "dialogue_continue".to_owned()
                })?;
            } else if now == Shown::PartySelection {
                self.robot.click("Confirm")?;
            } else if now == Shown::Store {
                // Some answers lead there.
                self.robot.click("Close")?;
            } else if now == Shown::Over {
                return Err("the player died on the way".into());
            }
            if now == Shown::World && is_free && !is_film {
                free += 0.25;
                if free > 1.0 {
                    return self.take_controls();
                }
            } else {
                free = 0.0;
            }
            self.go_on()?;
            self.robot.pass(0.25)?;
            passed += 0.25;
        }
        Err("the player never got control".into())
    }

    /// End a conversation, always with the last answer: that is the one with which one goes.
    pub fn take_leave(&mut self) -> Result {
        for _ in 0..60 {
            if self.shown() != Shown::Talk {
                return Ok(());
            }
            // An answer given at once is not taken.
            self.robot.pass(0.5)?;
            let stepper = &self.play()?.stepper;
            let count = stepper.dialogue().map_or(0, |talk| talk.replies.len());
            if stepper.dialogue_awaiting_reply() && count > 0 {
                self.key(&format!("dialogue_reply_{count}"))?;
            } else {
                self.key("dialogue_continue")?;
            }
            self.robot.pass(0.25)?;
        }
        Err("the conversation has no end".into())
    }

    /// Take what one plays with into the hand.
    pub fn take_controls(&mut self) -> Result {
        let result = self.take_in_hand();
        // The story of a later game may begin a talk in that very moment.
        if result.is_err() && self.later.is_some() && self.shown() != Shown::World {
            self.tell("the story goes on before the player does");
            return self.take_control();
        }
        result
    }

    fn take_in_hand(&mut self) -> Result {
        match self.style {
            Style::MouseLook => {
                self.touch(Style::MouseLook)?;
                // While the clock stands, the mouse is free.
                self.go_on()?;
                if settings::choice(self.robot.tree(), "controls.style") == "cursor" {
                    self.key("switch_control_style")?;
                    self.robot.expect("Mouse look controls")?;
                }
                self.wait_for_mouse(MouseMode::Captured)?;
            }
            Style::Cursor => {
                if settings::choice(self.robot.tree(), "controls.style") != "cursor" {
                    self.key("switch_control_style")?;
                    self.robot.expect("Cursor controls")?;
                }
                self.wait_for_mouse(MouseMode::Free)?;
            }
            Style::Gamepad => {
                self.touch(Style::Gamepad)?;
                self.robot
                    .wait_until("the gamepad points", |robot| aim::is_soft(robot.tree()))?;
            }
        }
        Ok(())
    }

    /// Take the mouse or the gamepad into the hand, whatever is shown, so that it is what was used last.
    fn touch(&mut self, style: Style) -> Result {
        let is_pad = style == Style::Gamepad;
        if self.robot.game().input().last_used().is_pad() == is_pad {
            return Ok(());
        }
        if is_pad {
            if self.robot.game().input().pads().next().is_none() {
                let name = "a gamepad".to_owned();
                let event = InputEvent::PadConnected { pad: PAD, name };
                self.robot.game().event(event);
            }
            // It does the least of all buttons.
            self.tap(PadButton::RightStick)?;
        } else {
            let from = self.robot.game().input().pointer();
            let from = from.unwrap_or(self.window() / 2.0);
            for far in [6.0, 14.0] {
                self.robot.game().move_mouse(from + Vec2::splat(far));
                self.robot.frame()?;
            }
        }
        self.robot.wait(0.1)?;
        if self.robot.game().input().last_used().is_pad() != is_pad {
            return Err(format!("{} is not taken for what is used", style.name()).into());
        }
        Ok(())
    }

    /// In the middle of something, go on with the mouse in place of the gamepad, or the other way round. Only in a run that does so.
    pub fn swap(&mut self) -> Result {
        if self.change != Change::Switching {
            return Ok(());
        }
        let next = match self.style {
            Style::Gamepad => Style::MouseLook,
            Style::MouseLook | Style::Cursor => Style::Gamepad,
        };
        self.touch(next)?;
        self.style = next;
        self.look(&format!("now-{}", next.name()))?;
        Ok(())
    }

    /// Press the key that does this in this run.
    pub fn key(&mut self, action: &str) -> Result {
        let key = hands::key(self.change, action);
        let key = key.ok_or_else(|| format!("the run knows no key for {action}"))?;
        self.robot.press(&key)?;
        Ok(())
    }

    /// Hold the key that does this in this run, or let it go.
    pub fn hold(&mut self, action: &str, is_down: bool) -> Result {
        let name = hands::key(self.change, action);
        let key = Key::ALL.iter().find(|key| Some(format!("{key:?}")) == name);
        let key = key.ok_or_else(|| format!("the run knows no key for {action}"))?;
        self.robot.hold(*key, is_down)?;
        Ok(())
    }

    /// Someone for whom up is down does the opposite with the mouse and the stick.
    fn turned(&self, by: Vec2) -> Vec2 {
        if self.change == Change::Inverted {
            by * Vec2::new(1.0, -1.0)
        } else {
            by
        }
    }

    fn wait_for_mouse(&mut self, mode: MouseMode) -> Result {
        let what = format!("the mouse is {mode:?}");
        self.robot
            .wait_until(&what, |robot| robot.game().window().mouse_mode() == mode)?;
        Ok(())
    }

    /// Press a button of the gamepad and let it go.
    pub fn tap(&mut self, button: PadButton) -> Result {
        for pressed in [true, false] {
            let pad = PAD;
            self.robot.game().event(InputEvent::PadButton {
                pad,
                button,
                pressed,
            });
            self.robot.frame()?.frame()?;
        }
        self.robot.wait(0.1)?;
        Ok(())
    }

    /// Move a stick or a trigger.
    pub fn push(&mut self, axis: PadAxis, value: f32) -> Result {
        let pad = PAD;
        self.robot
            .game()
            .event(InputEvent::PadAxis { pad, axis, value });
        self.robot.frame()?;
        Ok(())
    }

    /// Turn the camera for one frame, by about so many pixels of the picture.
    fn turn(&mut self, by: Vec2) -> Result {
        let by = self.turned(by);
        let has_pointer = self.has_pointer();
        match self.style {
            Style::MouseLook if !has_pointer => {
                let position = self.robot.game().input().pointer().unwrap_or_default();
                self.robot.game().event(InputEvent::MouseMotion {
                    position,
                    delta: mouse_turn(by),
                    modifiers: Modifiers::default(),
                });
            }
            Style::Gamepad => {
                // A thumb does not go back to the middle at once, and is slow when it is near.
                let value = |by: f32| match by.abs() {
                    far if far < 4.0 => 0.0,
                    far => (far / 300.0).clamp(0.3, 1.0).copysign(by),
                };
                self.push(PadAxis::RightX, value(by.x))?;
                self.push(PadAxis::RightY, value(by.y))?;
            }
            Style::Cursor | Style::MouseLook => {
                // Enough if it is somewhere in the picture.
                let far = by.x.abs() > self.window().x * 0.3;
                self.hold("camera_rotate_right", far && by.x > 0.0)?;
                self.hold("camera_rotate_left", far && by.x < 0.0)?;
            }
        }
        self.robot.frame()?;
        Ok(())
    }

    /// Turn the camera by so many radians to the right and down, or as far as a hand gets at once: with the mouse in one move, with a
    /// stick by holding it for as many frames as that takes.
    pub fn turn_by(&mut self, by: Vec2) -> Result {
        // What a pixel of the mouse comes to, and the stick at its end in a second, as the settings are at first.
        const PIXEL: f32 = 0.0035;
        const STICK: f32 = 700.0;
        /// Less than this, a stick does not count as moved.
        const LEAST: f32 = 0.27;
        let pixels = self.turned(by) / PIXEL;
        if self.style == Style::Gamepad {
            let most = STICK * self.robot.game().delta;
            let far = pixels.length().min(400.0);
            let frames = (far / most).ceil().max(1.0);
            let push = (far / frames / most).sqrt().max(LEAST);
            let stick = pixels.normalize_or_zero() * push;
            for (stick, frames) in [(stick, frames as u32), (Vec2::ZERO, 1)] {
                for (axis, value) in [(PadAxis::RightX, stick.x), (PadAxis::RightY, stick.y)] {
                    let pad = PAD;
                    let event = InputEvent::PadAxis { pad, axis, value };
                    self.robot.game().event(event);
                }
                for _ in 0..frames {
                    self.robot.game().step_undrawn()?;
                }
            }
        } else {
            let position = self.robot.game().input().pointer().unwrap_or_default();
            self.robot.game().event(InputEvent::MouseMotion {
                position,
                delta: pixels.clamp_length_max(500.0),
                modifiers: Modifiers::default(),
            });
        }
        Ok(())
    }

    /// Hold the right button of the mouse, or let it go.
    pub fn hold_right(&mut self, pressed: bool) -> Result {
        self.robot.game().mouse_button(MouseButton::Right, pressed);
        self.robot.frame()?;
        Ok(())
    }

    /// Turn the camera with the right button of the mouse held, by so many units of the interface.
    pub fn drag_view(&mut self, by: Vec2) -> Result {
        let (size, scale) = (self.window(), self.robot.tree().ui_scale());
        let from = size / 2.0;
        // No further than the edge of the window. Less than a few pixels would be a click.
        let mut by = (by * scale).clamp(-size * 0.45, size * 0.45);
        if by.length() < 12.0 {
            by = by.normalize_or(Vec2::X) * 12.0;
        }
        let game = self.robot.game();
        game.move_mouse(from);
        game.mouse_button(MouseButton::Right, true);
        game.step_undrawn()?;
        game.move_mouse(from + by);
        game.step_undrawn()?;
        game.mouse_button(MouseButton::Right, false);
        game.step_undrawn()?;
        Ok(())
    }

    /// Go on with something else in the hand, in the middle of the game. Nothing of this is drawn.
    pub fn use_style(&mut self, style: Style) -> Result {
        self.style = style;
        let at = self.window() / 2.0;
        for round in 0..60 {
            let tree = self.robot.tree();
            let is_soft = aim::is_soft(tree);
            let has_cursor = settings::choice(tree, "controls.style") == "cursor";
            let input = self.robot.game().input();
            let uses_pad = input.last_used().is_pad();
            let has_pad = input.pads().next().is_some();
            let is_there = match style {
                Style::Gamepad => uses_pad && is_soft,
                Style::MouseLook => !uses_pad && is_soft && !has_cursor,
                Style::Cursor => !uses_pad && !is_soft && has_cursor,
            };
            if is_there {
                return Ok(());
            }
            if style == Style::Gamepad && !uses_pad {
                if !has_pad {
                    let name = "a gamepad".to_owned();
                    let event = InputEvent::PadConnected { pad: PAD, name };
                    self.robot.game().event(event);
                }
                // To touch a stick is enough.
                for value in [0.6, 0.0] {
                    let (pad, axis) = (PAD, PadAxis::RightX);
                    let event = InputEvent::PadAxis { pad, axis, value };
                    self.robot.game().event(event);
                    self.robot.game().step_undrawn()?;
                }
            } else if style != Style::Gamepad && uses_pad {
                // Far enough that it is no trembling, which the game does not take for a hand on the mouse.
                self.robot
                    .game()
                    .move_mouse(at + Vec2::splat((round % 2) as f32 * 40.0));
            } else if style != Style::Gamepad && has_cursor != (style == Style::Cursor) {
                self.robot.game().tap(Key::F11);
            }
            self.robot.game().step_undrawn()?;
        }
        Err(format!("{} cannot be taken up", style.name()).into())
    }

    /// Where a place of the world is in the window, in pixels from the middle.
    pub fn off(&mut self, place: Vec3) -> Result<Vec2> {
        let size = self.window();
        let view = self.robot.tree().resource::<View>().ok_or("no area")?;
        let at = view.camera.project(place, size);
        // Behind the camera, either way is as good.
        Ok(at.map_or(Vec2::X * size.x, |at| at - size / 2.0))
    }

    /// Whether one points with the pointer. While the clock stands, the mouse does so in mouse look as well.
    fn has_pointer(&mut self) -> bool {
        self.style == Style::Cursor
            || (self.style == Style::MouseLook
                && self.robot.game().window().mouse_mode() == MouseMode::Free)
    }

    /// Look at a place, as near to the middle of the picture as the camera goes.
    pub fn look_at(&mut self, place: Vec3) -> Result {
        let has_pointer = self.has_pointer();
        let near = self.window().y * 0.015;
        let (mut still, mut before) = (0, Vec2::INFINITY);
        for _ in 0..900 {
            let off = self.off(place)?;
            let is_there = if has_pointer {
                off.x.abs() < self.window().x * 0.3
            } else {
                off.length() < near
            };
            // The camera does not go up or down for ever.
            let stands = off.x.abs() < near && off.distance(before) < 0.5;
            still = if is_there || stands { still + 1 } else { 0 };
            if still > 10 {
                break;
            }
            before = off;
            self.turn(off)?;
        }
        self.turn(Vec2::ZERO)?;
        self.robot.wait(0.2)?;
        if still <= 10 {
            return Err(format!("the camera does not turn to it: it is {before} off").into());
        }
        Ok(())
    }

    /// Point at a place on the floor.
    pub fn point_at_floor(&mut self, place: Vec3) -> Result {
        self.look_at(place)?;
        if self.has_pointer() {
            let at = self.off(place)? + self.window() / 2.0;
            self.robot.hover_at(at)?.frame()?.frame()?;
        }
        Ok(())
    }

    /// Where a thing is looked at.
    pub fn place(&mut self, index: usize) -> Result<Vec3> {
        let play = self.play()?;
        let high = match play.stepper.entity_kind(index) {
            Some(EntityKind::Creature | EntityKind::Player | EntityKind::Door) => 1.0,
            _ => 0.5,
        };
        Ok(play.position(index) + Vec3::Y * high)
    }

    /// Point at a thing, so that a click would mean it. Whoever walks is followed.
    pub fn point_at(&mut self, index: usize) -> Result {
        let mut result = Ok(());
        for _ in 0..5 {
            let begin = self.play()?.stepper.tick().0;
            result = self.point_once(index);
            // Where the camera could not get to it in all that time, it does not the next time either.
            let took = self.play()?.stepper.tick().0.saturating_sub(begin);
            if result.is_ok() || took > 600 {
                break;
            }
        }
        result
    }

    fn point_once(&mut self, index: usize) -> Result {
        let place = self.place(index)?;
        self.look_at(place)?;
        if self.has_pointer() {
            // Its middle first. Where the leader stands before that, or on it, one points beside them.
            let middle = [1.0, 1.4, 0.7, 0.4, 0.2, 0.1].map(|high| (0.0, high));
            let beside = [0.4, -0.4, 0.8, -0.8].map(|far| [(far, 1.0), (far, 0.2)]);
            for (far, high) in middle.into_iter().chain(beside.into_iter().flatten()) {
                let view = self.robot.tree().resource::<View>().ok_or("no area")?;
                let right = view.camera.transform.transform_vector3(Vec3::X);
                let feet = self.play()?.position(index);
                let at = self.off(feet + right * far + Vec3::Y * high)? + self.window() / 2.0;
                self.robot.hover_at(at)?.frame()?.frame()?;
                if self.hovers(index)? {
                    return Ok(());
                }
            }
        }
        let found = if self.has_pointer() {
            let view = self.robot.tree().resource::<View>();
            let hovered = view.and_then(|view| view.hovered);
            let stepper = &self.play()?.stepper;
            hovered.and_then(|id| stepper.index_of(id))
        } else {
            aim::target(self.robot.tree())
        };
        if found == Some(index) {
            return Ok(());
        }
        let play = self.play()?;
        let kind = found.and_then(|found| play.stepper.entity_kind(found));
        let kind = kind.map_or("nothing".to_owned(), |kind| format!("another {kind:?}"));
        let list = play.stepper.affordances();
        let id = play.stepper.entity_id(index);
        let own = list.iter().find(|one| Some(one.target) == id);
        let own = own.map(|one| (one.action, one.distance_mm, one.line_of_sight));
        // An enemy may have fallen meanwhile, and an open door is no use to anybody.
        let is_of_use = own.is_some_and(|(action, ..)| action.is_some());
        let why = format!("one looks at it but points at {kind}; the core says of it {own:?}");
        Err(if is_of_use {
            why.into()
        } else {
            NotRun::because(why)
        })
    }

    /// Point at this enemy. In the crowd of a later game another may stand before it, and then one of the others will do. Returns which.
    pub fn point_at_enemy(&mut self, enemy: usize, all: &[EntityId]) -> Result<usize> {
        let result = self.point_at(enemy);
        if result.is_err() && self.later.is_some() {
            for other in all {
                let other = self.play()?.stepper.index_of(*other);
                let Some(other) = other.filter(|other| *other != enemy) else {
                    continue;
                };
                if self.point_at(other).is_ok() {
                    return Ok(other);
                }
            }
        }
        result.map(|()| enemy)
    }

    fn hovers(&mut self, index: usize) -> Result<bool> {
        let hovered = self
            .robot
            .tree()
            .resource::<View>()
            .and_then(|view| view.hovered);
        Ok(self.play()?.stepper.entity_id(index) == hovered)
    }

    /// Click where one points: the left button, or the lower one of a gamepad.
    pub fn click(&mut self) -> Result {
        if self.style == Style::Gamepad {
            return self.tap(PadButton::South);
        }
        for pressed in [true, false] {
            self.robot.game().mouse_button(MouseButton::Left, pressed);
            self.robot.frame()?;
        }
        self.robot.wait(0.1)?;
        Ok(())
    }

    /// The entries of the menu over the world, the first of which is its title.
    pub fn menu(&mut self) -> Result<Vec<Entry>> {
        if !hud::menu::is_open(self.robot.tree()) {
            return Err("no menu has opened".into());
        }
        let tree = self.robot.tree();
        let menu = tree.focused().ok_or("the menu cannot be used")?;
        let entries: Vec<Entry> = tree
            .parts(menu, true)
            .into_iter()
            .map(|part| Entry {
                text: part.text,
                is_disabled: part.is_disabled,
                is_current: part.is_selected,
            })
            .collect();
        if entries.is_empty() {
            return Err("the menu is empty".into());
        }
        if self.style == Style::MouseLook {
            // One needs the pointer to choose.
            self.wait_for_mouse(MouseMode::Free)?;
        }
        Ok(entries)
    }

    /// Choose something from the menu over the world.
    pub fn choose(&mut self, text: &str) -> Result {
        if self.style != Style::Gamepad {
            self.robot.click(text)?;
        } else {
            for _ in 0..10 {
                let entries = self.menu()?;
                if entries.iter().any(|one| one.is_current && one.text == text) {
                    break;
                }
                self.tap(PadButton::DpadDown)?;
            }
            let entries = self.menu()?;
            if !entries.iter().any(|one| one.is_current && one.text == text) {
                return Err(format!("the gamepad does not get to {text}").into());
            }
            self.tap(PadButton::South)?;
        }
        self.robot.wait_until("the menu has closed", |robot| {
            !hud::menu::is_open(robot.tree())
        })?;
        Ok(())
    }

    /// Press something on a page: with the mouse, or by going there with the cross.
    pub fn press(&mut self, wanted: &str) -> Result {
        if self.style != Style::Gamepad {
            self.robot.click(wanted)?;
            return Ok(());
        }
        self.go_and_press(wanted, |player| Ok(player.robot.node(wanted)?))
    }

    /// Press a line of a long list. Only the lines in sight are there, so one goes through the list as a player does: with the
    /// wheel, or with the cross from line to line.
    pub fn press_line(&mut self, list: &str, name: &str) -> Result {
        // The same thing can be there more than once.
        let line = format!("{list} > #{name}[1]");
        for is_down in [true, false] {
            let mut before = None;
            for _ in 0..300 {
                if self.robot.sees(&line) {
                    return self.press(&line);
                }
                if self.style == Style::Gamepad {
                    if !self.is_in(list)? {
                        let first = self.first_in(list)?;
                        let first = format!("{list} > #{first}[1]");
                        // Pressed, it would lead on to what can be done with it.
                        self.cross_to(&first, |player| Ok(player.robot.node(&first)?))?;
                    }
                    let (down, up) = (PadButton::DpadDown, PadButton::DpadUp);
                    self.tap(if is_down { down } else { up })?;
                } else {
                    self.wheel_over(list, if is_down { 2.0 } else { -2.0 })?;
                }
                self.robot.pass(0.2)?;
                // At the end of the list nothing moves any more. From the first line the cross leaves it.
                let now = self.lines_of(list)?;
                if before.as_ref() == Some(&now)
                    || self.style == Style::Gamepad && !self.is_in(list)?
                {
                    break;
                }
                before = Some(now);
            }
        }
        self.press(&line)
    }

    /// Turn the wheel over a line of a list, whichever is in sight. Returns whether there is something that scrolls.
    fn wheel_over(&mut self, list: &str, lines: f32) -> Result<bool> {
        let part = self.robot.node(list)?;
        let tree = self.robot.tree();
        let scrolls = |node: &NodeId| {
            let mut above = tree.ancestors(*node);
            above.any(|above| tree.get::<Scroll>(above).is_some())
        };
        // What cannot be pressed now is a place for the mouse too.
        let mut lined = tree.descendants(part).into_iter().filter(scrolls);
        let Some(at) = lined.find_map(|node| tree.visible_rect(node)) else {
            return Ok(false);
        };
        let at = at.center();
        self.robot.hover_at(at)?;
        self.robot.game().wheel(at, Vec2::new(0.0, lines));
        Ok(true)
    }

    /// Go through a long list to both of its ends, and return what was in sight on the way.
    pub fn read_list(&mut self, list: &str) -> Result<BTreeSet<String>> {
        let mut seen = BTreeSet::new();
        for lines in [3.0, -3.0] {
            let mut before = None;
            for _ in 0..400 {
                let part = self.robot.node(list)?;
                let tree = self.robot.tree();
                let shown: Vec<_> = tree
                    .descendants(part)
                    .into_iter()
                    .filter(|node| tree.visible_rect(*node).is_some())
                    .map(|node| tree.name(node).to_owned())
                    .filter(|name| !name.is_empty())
                    .collect();
                seen.extend(shown);
                let now = self.lines_of(list)?;
                if before.as_ref() == Some(&now) {
                    break;
                }
                before = Some(now);
                if !self.wheel_over(list, lines)? {
                    break;
                }
                self.robot.wait(0.2)?;
            }
        }
        Ok(seen)
    }

    /// Whether this part of the page says so itself. The robot would look around it too, and find the button that was pressed.
    pub fn says(&mut self, part: &str, text: &str) -> Result<bool> {
        let part = self.robot.node(part)?;
        let tree = self.robot.tree();
        let says = |node: NodeId| {
            let own = tree.get::<Label>(node);
            own.is_some_and(|own| own.text.trim() == text.trim()) && tree.rect(node).is_some()
        };
        Ok(says(part) || tree.descendants(part).into_iter().any(says))
    }

    /// The gamepad is on something in this part of the page.
    fn is_in(&mut self, part: &str) -> Result<bool> {
        let part = self.robot.node(part)?;
        let tree = self.robot.tree();
        let focused = tree.focused();
        Ok(focused.is_some_and(|node| tree.ancestors(node).any(|above| above == part)))
    }

    /// What the gamepad is on, and which lines of a list are there and where.
    fn lines_of(&mut self, list: &str) -> Result<Vec<(Option<NodeId>, i32)>> {
        let list = self.robot.node(list)?;
        let tree = self.robot.tree();
        let mut all = vec![(tree.focused(), 0)];
        for node in tree.descendants(list) {
            let place = tree.window_rect(node).map(|rect| rect.center().y as i32);
            all.extend(place.map(|place| (Some(node), place)));
        }
        Ok(all)
    }

    /// The first of all things below a part of a page that are called so and can be pressed.
    fn first_below(&mut self, part: &str, called: Option<&str>) -> Result<Option<NodeId>> {
        let part = self.robot.node(part)?;
        let tree = self.robot.tree();
        let is_it = |node: &NodeId| {
            let control = tree.get::<Control>(*node);
            let takes = control.is_some_and(|one| one.focus == FocusMode::All && !one.disabled);
            let is_so = || called.is_none() || tree.label_of(*node).as_deref() == called;
            takes && tree.can_reach(*node) && is_so()
        };
        Ok(tree.descendants(part).into_iter().find(is_it))
    }

    /// Press the first of all things below a part of a page that are called so and can be pressed. Returns whether there is one.
    pub fn press_below(&mut self, part: &str, called: Option<&str>) -> Result<bool> {
        let Some(node) = self.first_below(part, called)? else {
            return Ok(false);
        };
        if self.style == Style::Gamepad {
            let name = called.unwrap_or("it");
            self.go_and_press(name, |player| {
                let found = player.first_below(part, called)?;
                found.ok_or_else(|| format!("{name} is gone").into())
            })?;
            return Ok(true);
        }
        let tree = self.robot.tree();
        let seen = tree.visible_rect(node).ok_or("it is out of sight")?;
        self.robot.click_at(MouseButton::Left, seen.center())?;
        Ok(true)
    }

    /// Go somewhere with the cross, and press it.
    fn go_and_press(
        &mut self,
        wanted: &str,
        find: impl FnMut(&mut Self) -> Result<NodeId>,
    ) -> Result {
        self.cross_to(wanted, find)?;
        self.tap(PadButton::South)
    }

    /// Go somewhere with the cross. A page may be built anew on the way, so what is wanted is looked for each time.
    fn cross_to(
        &mut self,
        wanted: &str,
        mut find: impl FnMut(&mut Self) -> Result<NodeId>,
    ) -> Result {
        // What was tried from where, and where it led, so as not to go round in circles.
        let mut tried: Vec<(Option<NodeId>, PadButton, Option<NodeId>)> = Vec::new();
        for _ in 0..80 {
            let node = find(self)?;
            let tree = self.robot.tree();
            let focused = tree.focused();
            if focused == Some(node) {
                // The focus also goes where nobody sees it.
                if tree.visible_rect(node).is_none() {
                    return Err(format!("{wanted} is out of sight").into());
                }
                return Ok(());
            }
            let to = tree.window_rect(node).ok_or("it is not shown")?.center();
            let from = focused.and_then(|focused| tree.window_rect(focused));
            let by = from.map_or(Vec2::Y, |from| to - from.center());
            let (up, down) = (PadButton::DpadUp, PadButton::DpadDown);
            let (left, right) = (PadButton::DpadLeft, PadButton::DpadRight);
            let tall = if by.y > 0.0 { [down, up] } else { [up, down] };
            let wide = if by.x > 0.0 {
                [right, left]
            } else {
                [left, right]
            };
            // Nobody goes through a list to leave it: that chooses another line.
            let list = |node| {
                let mut above = tree.ancestors(node);
                above.find(|above| tree.get::<Scroll>(*above).is_some())
            };
            let own = focused.and_then(list);
            let leaves = own.is_some() && own != list(node);
            let ways = if leaves || by.y.abs() < 8.0 {
                [wide[0], tall[0], tall[1], wide[1]]
            } else {
                [tall[0], wide[0], wide[1], tall[1]]
            };
            let Some(way) = untried(&tried, focused, ways) else {
                break;
            };
            self.tap(way)?;
            let led = self.robot.tree().focused();
            tried.retain(|one| (one.0, one.1) != (focused, way));
            tried.push((focused, way, led));
        }
        Err(format!("the gamepad does not get to {wanted}").into())
    }

    /// The name of the first thing in a part of a page that can be pressed.
    pub fn first_in(&mut self, wanted: &str) -> Result<String> {
        let list = self.robot.node(wanted)?;
        let tree = self.robot.tree();
        let is_one = |node: &NodeId| {
            let control = tree.get::<Control>(*node);
            let takes = control.is_some_and(|one| one.focus == FocusMode::All && !one.disabled);
            takes && tree.can_reach(*node) && !tree.name(*node).is_empty()
        };
        let first = tree.descendants(list).into_iter().find(is_one);
        let first = first.ok_or_else(|| format!("nothing in {wanted} can be pressed"))?;
        Ok(tree.name(first).to_owned())
    }

    /// Look at a page, and check that everything on it that can be pressed is in the window or in a part that scrolls.
    pub fn whole(&mut self, what: &str) -> Result {
        let file = self.look(what)?;
        let tree = self.robot.tree();
        let mut cut = Vec::new();
        for (node, control) in tree.iter::<Control>() {
            let takes = control.focus == FocusMode::All && !control.disabled;
            let mut above = tree.ancestors(node);
            if !takes
                || !tree.can_reach(node)
                || above.any(|above| tree.get::<Scroll>(above).is_some())
            {
                continue;
            }
            let Some(whole) = tree.window_rect(node).map(|rect| rect.size()) else {
                continue;
            };
            let seen = tree.visible_rect(node);
            let seen = seen.map_or(Vec2::ZERO, |rect| rect.size());
            if (whole - seen).max_element() > 2.0 {
                cut.push(tree.label_of(node).unwrap_or_default());
            }
        }
        if cut.is_empty() {
            return Ok(());
        }
        Err(format!("cut off on {file}: {}", cut.join(", ")).into())
    }

    /// Open a page: with its key, or by going through all of them with the shoulder buttons.
    pub fn open(&mut self, page: Page) -> Result {
        let mut result = self.open_once(page);
        // In a later game, people begin to speak in more places, and maybe right then.
        for _ in 0..3 {
            if result.is_ok() || self.later.is_none() || self.shown() != Shown::Talk {
                break;
            }
            self.take_control()?;
            result = self.open_once(page);
        }
        result
    }

    fn open_once(&mut self, page: Page) -> Result {
        let before = (
            self.shown(),
            cotoroid_siloxide::story::holds_keys(self.robot.tree()),
        );
        if self.style == Style::Gamepad {
            self.tap(PadButton::Start)?;
            for _ in 0..8 {
                if self.shown() == Shown::Page(page) {
                    break;
                }
                self.tap(PadButton::RightShoulder)?;
            }
        } else {
            self.key(match page {
                Page::Inventory => "open_inventory",
                Page::Character => "open_character",
                Page::Party => "open_party",
                Page::Map => "open_map",
                Page::Journal => "open_journal",
                _ => return Err(format!("the run knows no key for {page:?}").into()),
            })?;
        }
        self.robot.wait(0.3)?;
        if self.shown() != Shown::Page(page) {
            let now = self.shown();
            let why = format!("{page:?} does not open: {now:?} is there, and before {before:?}");
            return Err(why.into());
        }
        Ok(())
    }

    /// One step back: Escape, or the button to the right.
    pub fn back(&mut self) -> Result {
        if self.style == Style::Gamepad {
            self.tap(PadButton::East)?;
        } else {
            self.robot.press("Escape")?;
        }
        self.robot.wait(0.2)?;
        Ok(())
    }

    /// Go back until the world is there again.
    pub fn close(&mut self) -> Result {
        for _ in 0..3 {
            if self.shown() == Shown::World {
                return Ok(());
            }
            self.back()?;
        }
        match self.shown() {
            Shown::World => Ok(()),
            // The page is closed, and the story of a later game goes on.
            Shown::Talk if self.later.is_some() => self.take_control(),
            other => Err(format!("{other:?} does not close").into()),
        }
    }

    /// Stop the clock.
    pub fn pause_clock(&mut self) -> Result {
        if self.style == Style::Gamepad {
            self.tap(PadButton::Back)?;
        } else {
            self.key("tactical_pause")?;
        }
        self.robot.wait(0.1)?;
        if !self.play()?.stepper.tactical_pause() {
            return Err("the clock does not stop".into());
        }
        Ok(())
    }

    /// Let the next of the party lead.
    pub fn next_leader(&mut self) -> Result {
        if self.style == Style::Gamepad {
            self.tap(PadButton::North)?;
        } else {
            self.key("next_party_member")?;
        }
        self.robot.wait(0.8)?;
        Ok(())
    }

    pub fn is_film(&mut self) -> bool {
        film::is_showing(self.robot.tree())
    }

    /// Take up what one plays with, for a race or a turret.
    pub fn take_up(&mut self) -> Result {
        self.touch(self.style)
    }

    /// Steer to the right or to the left, or straight on.
    pub fn steer(&mut self, right: Option<bool>) -> Result {
        if self.style == Style::Gamepad {
            let value = right.map_or(0.0, |right| if right { 1.0 } else { -1.0 });
            return self.push(PadAxis::LeftX, value);
        }
        self.robot.hold(Key::KeyD, right == Some(true))?;
        self.robot.hold(Key::KeyA, right == Some(false))?;
        Ok(())
    }

    /// Hold the trigger, or let it go: Space, the mouse, or the lower button.
    pub fn fire(&mut self, pressed: bool) -> Result {
        match self.style {
            Style::Cursor => _ = self.robot.hold(Key::Space, pressed)?,
            Style::MouseLook => {
                self.robot.game().mouse_button(MouseButton::Left, pressed);
                self.robot.frame()?;
            }
            Style::Gamepad => {
                let (pad, button) = (PAD, PadButton::South);
                self.robot.game().event(InputEvent::PadButton {
                    pad,
                    button,
                    pressed,
                });
                self.robot.frame()?;
            }
        }
        Ok(())
    }

    /// Move the mouse, whatever it does just now.
    pub fn move_by(&mut self, by: Vec2) -> Result {
        let position = self.robot.game().input().pointer().unwrap_or_default();
        self.robot.game().event(InputEvent::MouseMotion {
            position,
            delta: by,
            modifiers: Modifiers::default(),
        });
        self.robot.frame()?;
        Ok(())
    }

    /// Let go of whatever is held, after something went wrong.
    pub fn let_go(&mut self) -> Result {
        if self.style == Style::Gamepad {
            for axis in [
                PadAxis::LeftX,
                PadAxis::LeftY,
                PadAxis::RightX,
                PadAxis::RightY,
                PadAxis::LeftTrigger,
            ] {
                self.push(axis, 0.0)?;
            }
        }
        for action in [
            "camera_rotate_right",
            "camera_rotate_left",
            "move_forward",
            "move_back",
        ] {
            self.hold(action, false)?;
        }
        self.robot.frame()?;
        Ok(())
    }

    /// Walk to a place, straight on, with the camera turned there. It ends sooner if something is so. Returns whether it was.
    pub fn go_to(&mut self, place: Vec3, mut ends: impl FnMut(&mut Self) -> bool) -> Result<bool> {
        let level = |place: Vec3| Vec2::new(place.x, place.z);
        let far = |player: &mut Self| -> Result<f32> {
            Ok(level(player.stands()?).distance(level(place)))
        };
        if far(self)? < 0.7 {
            return Ok(ends(self));
        }
        let is_pad = self.style == Style::Gamepad;
        let (mut least, mut waited) = (f32::INFINITY, 0.0);
        let mut result = Err("nobody gets there on foot".into());
        while waited < 4.0 {
            if ends(self) {
                result = Ok(true);
                break;
            }
            let now = far(self)?;
            if now < 0.7 {
                result = Ok(false);
                break;
            }
            if now < least - 0.1 {
                (least, waited) = (now, 0.0);
            }
            self.go_on()?;
            // Only to the side, unless the picture looks down steeply, such as after something on the floor was looked at.
            let to = level(place) - level(self.stands()?);
            let view = self.robot.tree().resource::<View>().ok_or("no area")?;
            let way = view.camera.transform.transform_vector3(Vec3::NEG_Z);
            let right = level(view.camera.transform.transform_vector3(Vec3::X));
            // Not where it is in the picture: from straight above, what is behind is there as well.
            let ahead = Vec2::new(right.y, -right.x);
            let angle = to.dot(right).atan2(to.dot(ahead));
            let mut aside = (angle / 0.8).clamp(-1.0, 1.0) * self.window().x * 0.5;
            let up = if way.y < -0.5 {
                self.window().y * 0.1
            } else {
                0.0
            };
            let is_ahead = aside.abs() < self.window().x * 0.12;
            // The keys of the cursor only turn when something is far to the side, and here it has to be ahead.
            if self.has_pointer() {
                aside *= 3.0;
            }
            self.turn(Vec2::new(aside, -up))?;
            if is_ahead {
                if is_pad {
                    self.push(PadAxis::LeftY, -1.0)?;
                } else {
                    self.hold("move_forward", true)?;
                }
            } else if is_pad {
                self.push(PadAxis::LeftY, 0.0)?;
            } else {
                self.hold("move_forward", false)?;
            }
            self.robot.pass(0.05)?;
            waited += 0.05;
        }
        self.let_go()?;
        result
    }

    /// Go to the side for a moment, away from what one is stuck at.
    pub fn step_aside(&mut self, right: bool) -> Result {
        let key = if right { "strafe_right" } else { "strafe_left" };
        for is_down in [true, false] {
            if self.style == Style::Gamepad {
                let far = if right { 1.0 } else { -1.0 };
                self.push(PadAxis::LeftX, if is_down { far } else { 0.0 })?;
            } else {
                self.hold(key, is_down)?;
            }
            self.robot.pass(0.5)?;
        }
        Ok(())
    }

    /// Go back for a moment, out of what one has walked into.
    pub fn step_back(&mut self) -> Result {
        for is_down in [true, false] {
            if self.style == Style::Gamepad {
                self.push(PadAxis::LeftY, if is_down { 1.0 } else { 0.0 })?;
            } else {
                self.hold("move_back", is_down)?;
            }
            self.robot.pass(1.0)?;
        }
        Ok(())
    }

    /// Walk ahead or back for a moment, whichever is free. Returns how far that was.
    pub fn walk(&mut self) -> Result<f32> {
        let from = self.stands()?;
        let mut far = 0.0f32;
        for back in [false, true] {
            if self.style == Style::Gamepad {
                self.push(PadAxis::LeftY, if back { 1.0 } else { -1.0 })?;
                self.robot.wait(1.0)?;
                self.push(PadAxis::LeftY, 0.0)?;
            } else {
                let key = if back { "move_back" } else { "move_forward" };
                self.hold(key, true)?;
                self.robot.wait(1.0)?;
                self.hold(key, false)?;
            }
            self.robot.wait(0.3)?;
            far = from.distance(self.stands()?);
            if far > 1.0 {
                break;
            }
        }
        Ok(far)
    }

    /// Where the leader stands.
    pub fn stands(&mut self) -> Result<Vec3> {
        let play = self.play()?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        Ok(play.position(leader))
    }
}

/// What to press next: a way that was not tried from here, or else the first step to the nearest place that has one.
fn untried<T: Copy + PartialEq>(
    tried: &[(T, PadButton, T)],
    here: T,
    ways: [PadButton; 4],
) -> Option<PadButton> {
    let new = |from: T| {
        let mut ways = ways.into_iter();
        ways.find(|way| !tried.iter().any(|one| (one.0, one.1) == (from, *way)))
    };
    if let Some(way) = new(here) {
        return Some(way);
    }
    let mut seen = vec![here];
    let from_here = tried.iter().filter(|one| one.0 == here);
    let mut next: std::collections::VecDeque<_> = from_here.map(|one| (one.2, one.1)).collect();
    while let Some((place, first)) = next.pop_front() {
        if seen.contains(&place) {
            continue;
        }
        if new(place).is_some() {
            return Some(first);
        }
        seen.push(place);
        let further = tried.iter().filter(|one| one.0 == place);
        next.extend(further.map(|one| (one.2, first)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cross_goes_back_to_where_a_way_was_not_tried() {
        use PadButton::{DpadDown, DpadLeft, DpadRight, DpadUp};
        let ways = [DpadLeft, DpadUp, DpadDown, DpadRight];
        assert_eq!(untried(&[], 1, ways), Some(DpadLeft));
        // Everything was tried from 1, and nothing but one way from 2, to the right of it.
        let mut tried = vec![
            (1, DpadLeft, 1),
            (1, DpadUp, 1),
            (1, DpadDown, 1),
            (1, DpadRight, 2),
            (2, DpadLeft, 1),
        ];
        assert_eq!(untried(&tried, 1, ways), Some(DpadRight));
        assert_eq!(untried(&tried, 2, ways), Some(DpadUp));
        tried.extend([DpadUp, DpadDown, DpadRight].map(|way| (2, way, 2)));
        assert_eq!(untried(&tried, 1, ways), None);
    }

    #[test]
    fn one_frame_of_the_mouse_does_not_skip_what_the_picture_shows() {
        // Radians for a pixel of the mouse, and the picture: its width, and what it shows to one side of the middle.
        const PIXEL: f32 = 0.0035;
        const WIDTH: f32 = 1280.0;
        let side = (27.5_f32.to_radians().tan() * 16.0 / 9.0).atan();
        for far in [WIDTH / 2.0, WIDTH, WIDTH * 20.0] {
            for off in [Vec2::X, Vec2::NEG_X, Vec2::ONE] {
                let turn = mouse_turn(off * far);
                assert!(turn.length() * PIXEL < side, "{turn} for {far}");
                assert!(turn.dot(off) > 0.0);
            }
        }
        // Near the middle it is as careful as before.
        assert!(mouse_turn(Vec2::X * 100.0).distance(Vec2::X * 30.0) < 0.001);
    }
}
