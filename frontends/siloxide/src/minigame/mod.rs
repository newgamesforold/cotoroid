// SPDX-License-Identifier: GPL-3.0-or-later
//! The races and the turret games: ADR-0049, `specs/minigame.md`. The core decides everything that happens there. This shows it, and
//! hands the core what the player steers. The rules are those of `frontends/godot/scripts/minigame_view.gd`.

mod bursts;
mod clips;
mod course;
pub mod hud;
mod noises;
mod stage;

use std::cell::Cell;
use std::rc::Rc;

use cotoroid_protocol::{CoreEvent, MinigameKind, MinigameSceneView, MinigameView};
use glam::{Affine3A, Quat};
use siloxide::app::MouseMode;
use siloxide::input::PadAxis;
use siloxide::prelude::*;
use siloxide::world::{Director3d, Framing, Shot};

use crate::area::cast::Cast;
use crate::area::tiers::{Level, Tiers};
use crate::keys;
use crate::menu::pad::LOOK;
use crate::play::Play;
use crate::settings;
use crate::ui::Screens;
use bursts::Bursts;
use noises::Noises;
use stage::{CRAFT, Stage};

/// Sticks count from here on.
const DEAD_ZONE: f32 = 0.25;
/// All that one can steer, in the core's thousandths.
const FULL: f32 = 1000.0;

/// Where the camera is to be. The clips of this frame shake it afterwards.
type Wanted = Rc<Cell<Option<Framing>>>;

/// What is there while the core has a session.
#[derive(Debug)]
struct Session {
    /// Which game it is, and which of its sessions.
    serial: (u64, u64),
    scene: MinigameSceneView,
    /// `None` while its models are being read. The world waits then.
    stage: Option<Stage>,
    wanted: Wanted,
    /// The steering that was last sent.
    steer: i16,
    lean: f32,
    rush: f32,
    notices: hud::Notices,
    /// The far end of the picture before.
    far: Option<f32>,
}

#[derive(Debug, Default)]
struct Minigames {
    session: Option<Session>,
    bursts: Bursts,
    noises: Noises,
}

/// Show the races and turret games of the game that is being played.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<(), BoxError> {
    let node = tree.spawn(parent, "minigames");
    tree.attach(node, Minigames::default());
    Ok(())
}

/// Whether a game has begun whose models are still being read. Nothing goes on until then.
#[must_use]
pub fn is_loading(tree: &Tree) -> bool {
    tree.resource::<hud::Readout>()
        .is_some_and(|readout| readout.is_loading)
}

impl Behavior for Minigames {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        tree.with_resource(|play: &mut Play, tree| {
            let serial = (play.game, play.stepper.minigame_serial());
            let is_open = play.stepper.minigame_open();
            if self
                .session
                .as_ref()
                .is_some_and(|session| !is_open || session.serial != serial)
            {
                self.end(tree, play);
            }
            if !is_open {
                return;
            }
            if self.session.is_none() {
                self.begin(play, serial);
            }
            self.show(tree, play, delta);
        });
    }

    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let InputEvent::MouseMotion { delta, .. } = event else {
            return false;
        };
        if session.stage.is_none() || session.scene.kind != MinigameKind::Turret {
            return false;
        }
        let turn = *delta * settings::number(tree, "minigames.aim_sensitivity");
        if let Some(play) = tree.resource_mut::<Play>() {
            // Up first, then to the left.
            let turn = turn.as_dvec2();
            play.stepper.add_minigame_aim(-turn.y, -turn.x);
        }
        true
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        hud::remove(tree);
    }
}

impl Minigames {
    fn begin(&mut self, play: &Play, serial: (u64, u64)) {
        let Some(scene) = play.stepper.minigame_scene() else {
            return;
        };
        self.session = Some(Session {
            serial,
            scene,
            stage: None,
            wanted: Wanted::default(),
            steer: 0,
            lean: 0.0,
            rush: 0.0,
            notices: hud::Notices::default(),
            far: None,
        });
    }

    fn end(&mut self, tree: &mut Tree, play: &mut Play) {
        let Some(session) = self.session.take() else {
            return;
        };
        match session.stage {
            Some(stage) => stage.remove(tree),
            // Another game does not wait for the models of this one.
            None => play.stepper.set_inventory_open(false),
        }
        hud::remove(tree);
        capture(tree, false);
        let camera = tree.resource::<Cast>().map(|cast| cast.camera);
        if let (Some(camera), Some(far)) = (camera, session.far)
            && let Some(Camera3d(camera)) = tree.get_mut(camera)
        {
            camera.far = far;
        }
    }

    fn show(&mut self, tree: &mut Tree, play: &mut Play, delta: f32) {
        let Some(session) = &mut self.session else {
            return;
        };
        hide_people(tree);
        let Some(view) = play.stepper.minigame_view().cloned() else {
            return;
        };
        if session.stage.is_none() {
            if !stage::is_read(tree, &session.scene) || !can_be_drawn(tree) {
                play.stepper.set_inventory_open(true);
                hud::wait(tree);
                return;
            }
            let page = tree.resource::<Screens>().and_then(Screens::page);
            // A window with something to read that is up holds it still.
            let is_told = crate::story::tells(tree, crate::story::Part::Window);
            play.stepper.set_inventory_open(page.is_some() || is_told);
            session.stage = Stage::new(tree, &session.scene);
            session.take_camera(tree);
        }
        let Some(stage) = &mut session.stage else {
            return;
        };
        let held = play.stepper.clock_is_held();
        let seconds = if held { 0.0 } else { delta };
        stage.hold(tree, held);
        stage.begin_batch();
        for event in play.stepper.take_minigame_events() {
            tell(&mut session.notices, stage, &event);
            react(
                tree,
                play,
                stage,
                &event,
                (&mut self.bursts, &mut self.noises),
                &session.scene,
            );
        }
        stage.end_batch(tree);

        let is_race = view.kind == MinigameKind::Race;
        session.lean = if is_race {
            course::lean(session.lean, session.steer, seconds)
        } else {
            0.0
        };
        let blur = view.speed_blur_milli.filter(|_| has_effects(tree));
        session.rush = course::rush(session.rush, blur, seconds);
        let aim = if is_race {
            Quat::IDENTITY
        } else {
            course::aim(&view.craft)
        };
        let share = play.stepper.alpha().clamp(0.0, 1.0) as f32;
        stage.place(tree, &view, share, (session.lean, aim), seconds);
        session.aim_camera(tree, &view, share, aim);
        let steers = !held && !crate::story::holds_keys(tree);
        capture(tree, steers && !is_race);
        if steers {
            session.steer = send(tree, play);
            if !is_race {
                turn_with_sticks(tree, play, delta);
            }
        }
        hud::update(tree, &mut session.notices, &view, delta, seconds);
    }
}

impl Session {
    /// From now on the camera is where this says.
    fn take_camera(&mut self, tree: &mut Tree) {
        let (Some(stage), Some(cast)) = (&self.stage, tree.resource::<Cast>()) else {
            return;
        };
        let camera = cast.camera;
        self.far = tree.get::<Camera3d>(camera).map(|camera| camera.0.far);
        let (wanted, moved) = (Rc::clone(&self.wanted), Rc::clone(&stage.moved));
        let shot = Shot::own(move |tree, _| {
            let framing = wanted.get()?;
            if tree.comfort().less_motion {
                return Some(framing);
            }
            // The content's own clips shake the camera and pull it back.
            let own = Affine3A::from_rotation_translation(framing.rotation, framing.place);
            let (_, rotation, place) = (own * moved.get()).to_scale_rotation_translation();
            Some(Framing {
                place,
                rotation,
                ..framing
            })
        });
        if let Some(director) = tree.get_mut::<Director3d>(camera) {
            director.cut(shot);
        }
    }

    fn aim_camera(&self, tree: &mut Tree, view: &MinigameView, share: f32, aim: Quat) {
        let Some(stage) = &self.stage else { return };
        let craft = course::Mover::Follower(CRAFT);
        let place = stage.ways.place(craft, share).unwrap_or_default();
        let turn = course::turn(view.craft.rotation_q30);
        let framing = if view.kind == MinigameKind::Turret {
            course::turret(place, turn, aim, stage.eye)
        } else {
            course::chase(place, turn)
        };
        self.wanted.set(Some(Framing {
            fov_y: Some(course::fov(self.scene.camera_view_angle_milli, self.rush)),
            ..framing
        }));
        let Some(camera) = tree.resource::<Cast>().map(|cast| cast.camera) else {
            return;
        };
        if let Some(Camera3d(camera)) = tree.get_mut(camera) {
            let metres = |millimetres: i64| millimetres as f32 / 1000.0;
            if view.kind == MinigameKind::Turret {
                camera.near = metres(view.clip_mm.0).max(0.01);
            }
            // The skies of races are far away.
            camera.far = metres(view.clip_mm.1).max(self.far.unwrap_or_default());
        }
    }
}

/// Whether the player wants more than the original had: sparks, explosions, a red flash and a wider view at speed.
fn has_effects(tree: &Tree) -> bool {
    Tiers::read(tree).at_least(Level::Low)
}

/// Whether all that has been read can be drawn at once, so that nothing halts the first moments.
fn can_be_drawn(tree: &mut Tree) -> bool {
    let Some(screen) = tree.resource::<Cast>().map(|cast| cast.screen) else {
        return false;
    };
    tree.prepare_screen(screen).unwrap_or_else(|error| {
        log::error!("could not prepare the picture: {error}");
        0
    }) == 0
}

/// Nobody else is there while a race goes on.
fn hide_people(tree: &mut Tree) {
    let people: Vec<NodeId> = tree
        .resource::<Cast>()
        .map(|cast| cast.members.iter().map(|member| member.holder).collect())
        .unwrap_or_default();
    for person in people {
        tree.set_visible(person, false);
    }
}

/// The mouse turns the guns, and must not leave the window or meet its edge.
fn capture(tree: &mut Tree, captured: bool) {
    let mode = if captured {
        MouseMode::Captured
    } else {
        MouseMode::Free
    };
    if let Some(window) = tree.resource_mut::<Window>()
        && window.mouse_mode() != mode
        && (captured || window.mouse_mode() == MouseMode::Captured)
    {
        window.set_mouse_mode(mode);
    }
}

/// Hand the core what is held of the keys and the gamepad. Returns the steering.
fn send(tree: &Tree, play: &mut Play) -> i16 {
    let Some(input) = tree.resource::<Input>() else {
        return 0;
    };
    let held = |name: &str| input.actions.down(name);
    let key = |name: &str| if held(name) { FULL } else { 0.0 };
    let stick = input.pads().next().map_or(0.0, |(pad, _)| {
        let tilt = input.pad_axis(pad, PadAxis::LeftX);
        if tilt.abs() < DEAD_ZONE { 0.0 } else { tilt }
    });
    let steer = key(keys::STEER_RIGHT) - key(keys::STEER_LEFT) + (stick * FULL).round();
    let steer = steer.clamp(-FULL, FULL) as i16;
    let (fire, jump) = (held(keys::FIRE), held(keys::JUMP));
    play.stepper.set_minigame_input(steer, fire, jump);
    steer
}

/// Either stick turns the guns of a turret, as fast as the right one turns the camera elsewhere.
fn turn_with_sticks(tree: &Tree, play: &mut Play, delta: f32) {
    let Some(input) = tree.resource::<Input>() else {
        return;
    };
    let Some((pad, _)) = input.pads().next() else {
        return;
    };
    let stick = |x, y| Vec2::new(input.pad_axis(pad, x), input.pad_axis(pad, y));
    let left = stick(PadAxis::LeftX, PadAxis::LeftY);
    let right = stick(PadAxis::RightX, PadAxis::RightY);
    let most = if left.length() > right.length() {
        left
    } else {
        right
    };
    if most.length() <= DEAD_ZONE {
        return;
    }
    let pixels = most * most.length() * LOOK * delta;
    let turn = (pixels * settings::number(tree, "minigames.aim_sensitivity")).as_dvec2();
    play.stepper.add_minigame_aim(-turn.y, -turn.x);
}

/// Tell the player what they should know of an event.
fn tell(notices: &mut hud::Notices, stage: &Stage, event: &CoreEvent) {
    match event {
        CoreEvent::MinigameDamaged {
            follower: CRAFT,
            change,
            ..
        } if *change < 0 => {
            notices.tell(format!("Hit  {change}"));
            notices.flash();
        }
        CoreEvent::MinigameFollowerDied {
            follower: CRAFT, ..
        } => {
            notices.tell("Craft destroyed".to_owned());
        }
        // The pads of a race end each time they are used, which is no news.
        CoreEvent::MinigameFollowerDied { follower, .. } if stage.has_guns(*follower) => {
            notices.tell("Fighter down".to_owned());
        }
        _ => {}
    }
}

/// Show and play what an event of the core brings with it.
fn react(
    tree: &mut Tree,
    play: &mut Play,
    stage: &mut Stage,
    event: &CoreEvent,
    (bursts, noises): (&mut Bursts, &mut Noises),
    scene: &MinigameSceneView,
) {
    match event {
        CoreEvent::MinigameShot { shooter, bank, .. } => {
            stage.fire(tree, *shooter, *bank);
            let sound = stage.bank(*shooter, *bank).map(|bank| &bank.fire_sound);
            if let (Some(sound), Some(at)) = (sound, stage.place_of(tree, *shooter)) {
                noises.play(tree, play, sound, at);
            }
        }
        CoreEvent::MinigameBulletEnded { bullet, hit, .. } => {
            let Some((at, shooter, bank)) = stage.end_bullet(tree, *bullet) else {
                return;
            };
            if hit.is_some() {
                if let Some(bank) = stage.bank(shooter, bank) {
                    noises.play(tree, play, &bank.collision_sound, at);
                }
                bursts.hit(tree, stage.node(), at);
            }
        }
        CoreEvent::MinigameDamaged {
            follower, change, ..
        } if *change < 0 => stage.play(tree, *follower, "damage", false),
        CoreEvent::MinigameFollowerDied { follower, .. } => {
            let Some(at) = stage.place_of(tree, *follower) else {
                return;
            };
            stage.die(tree, *follower);
            let mut followers = scene.followers.iter();
            let Some(own) = followers.find(|own| own.index == *follower) else {
                return;
            };
            let mut sounds = own.sounds.iter();
            if let Some((_, sound)) = sounds.find(|(name, _)| name == "Death") {
                noises.play(tree, play, sound, at);
            }
            if !own.banks.is_empty() {
                bursts.explosion(tree, stage.node(), at, own.radius_mm);
            }
        }
        CoreEvent::MinigameAnimation {
            follower,
            animation,
            looping,
            ..
        } => stage.play(tree, *follower, animation, *looping != 0),
        CoreEvent::MinigameAnimationRemoved {
            follower,
            animation,
            ..
        } => stage.stop(tree, *follower, animation),
        _ => {}
    }
}
