// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays the clips that the core asks for.
//!
//! The core says what a body does: some names of clips to choose from, how fast, and for a gesture how long it has
//! been going on. What is decided here is only how one clip goes over into the next.

use cotoroid_frontend::stepper::{EntityAnimationState, StrideCycle};
use siloxide::asset::{AnimationPlayer, LoopMode, Play};

pub const TURN_LEFT: &str = "turnleft";
pub const TURN_RIGHT: &str = "turnright";

/// How far a gesture may be from the core's clock before it is put right, in seconds.
const DRIFT: f32 = 0.05;
/// How much slower or faster than drawn someone may walk.
const STRIDE_RATES: std::ops::RangeInclusive<f32> = 0.1..=4.0;

/// The longest blend out of a walk or run, in seconds. The body stands still at once then, and most people would take
/// a whole second to go over into standing.
const HALT: f32 = 0.25;

/// How long the slide from one pose to another takes, in seconds, and how long a clip can be that is only a pose.
const SLIDE: f32 = 2.0;
const POSE: f32 = 0.05;

/// The clips that a body and its head take.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub body: Option<String>,
    pub head: Option<String>,
    /// The model has none of the clips of the gesture, so what it does otherwise takes its place.
    pub rests: bool,
}

/// Choose from what the core offers. `turning` is a clip to turn on the spot with, if the body does that.
#[must_use]
pub fn choose(
    body: Option<&AnimationPlayer>,
    head: Option<&AnimationPlayer>,
    state: &EntityAnimationState,
    turning: Option<&str>,
) -> Choice {
    let first = |player: Option<&AnimationPlayer>, names: &[String]| {
        let player = player?;
        let names = turning.into_iter().chain(names.iter().map(String::as_str));
        names
            .into_iter()
            .find(|name| player.clip(name).is_some())
            .map(str::to_owned)
    };
    let knows = |player: &AnimationPlayer| {
        state
            .body_candidates
            .iter()
            .any(|name| player.clip(name).is_some())
    };
    let rests = state.serial != 0 && !body.or(head).is_some_and(knows);
    let (for_body, for_head) = if rests {
        (&state.rest_body_candidates, &state.rest_head_candidates)
    } else {
        (&state.body_candidates, &state.head_candidates)
    };
    Choice {
        body: first(body, for_body),
        head: first(head, for_head),
        rests,
    }
}

/// How fast a walk or run is played, so that the feet stay where they are put down.
#[must_use]
pub fn stride_rate(cycle: Option<StrideCycle>, length: f32, otherwise: f32) -> f32 {
    let Some(cycle) = cycle else { return otherwise };
    let (speed, distance) = (
        cycle.measured_mps as f32,
        cycle.cycle_m.unwrap_or(0.0) as f32,
    );
    if speed > 0.0 && distance > 0.0 && length > 0.0 {
        (speed * length / distance).clamp(*STRIDE_RATES.start(), *STRIDE_RATES.end())
    } else {
        otherwise
    }
}

/// What is asked of one player in one frame.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    pub clip: Option<&'a str>,
    /// The gesture it belongs to, or 0 for what goes on until something else does.
    pub serial: u64,
    pub looping: bool,
    pub speed: f32,
    pub elapsed: f32,
    pub held: bool,
    pub locomotion: bool,
    pub phase: f32,
    /// How long to blend into the clip, in seconds.
    pub blend: f32,
}

/// Remembers what a player was told last.
#[derive(Debug, Clone, Default)]
pub struct Driver {
    clip: Option<String>,
    serial: u64,
    looping: bool,
    locomotion: bool,
    /// Go over into the next clip without a blend.
    cut: bool,
}

/// Whether a clip is a loop of a single pose, such as one level of what is in a tank. Its author has it cut, but
/// a slide from one to the next is what one should see.
fn is_pose(player: &AnimationPlayer, name: &str) -> bool {
    name.starts_with("animloop") && player.clip(name).is_some_and(|clip| clip.duration <= POSE)
}

impl Driver {
    /// The next clip starts at once, without a blend.
    pub fn cut(&mut self) {
        self.cut = true;
        self.clip = None;
        self.locomotion = false;
    }

    #[must_use]
    pub fn clip(&self) -> Option<&str> {
        self.clip.as_deref()
    }

    /// Bring a player to what is wanted.
    pub fn drive(&mut self, player: &mut AnimationPlayer, wanted: &Wanted<'_>) {
        let Some((name, length)) = wanted
            .clip
            .and_then(|name| Some((name, player.clip(name)?.duration)))
        else {
            if self.clip.take().is_some() {
                player.stop();
                player.pause();
            }
            return;
        };
        let is_gesture = wanted.serial != 0;
        let is_same = self.clip.as_deref() == Some(name) && wanted.looping == self.looping;
        let starts = if is_gesture {
            wanted.serial != self.serial
        } else {
            !is_same || self.serial != 0
        };
        if starts {
            // From a walk to a run and back, the feet go on where they are.
            let in_step = wanted.locomotion && self.locomotion && !is_gesture;
            let mode = if wanted.looping {
                LoopMode::Loop
            } else {
                LoopMode::Once
            };
            let before = self.clip.as_deref();
            let halts = self.locomotion && !wanted.locomotion;
            if halts && let Some(stride) = before {
                // The body no longer moves, so the feet must not go on while the stride fades out. It was played, so it is known.
                let still = Play {
                    speed: 0.0,
                    ..Play::default()
                };
                _ = player.play_with(stride, still);
            }
            let fade = if std::mem::take(&mut self.cut) {
                0.0
            } else if before.is_some_and(|before| is_pose(player, before)) && is_pose(player, name)
            {
                SLIDE
            } else if halts {
                wanted.blend.min(HALT)
            } else {
                wanted.blend
            };
            // It is known, or its length would not have been found.
            _ = player.set_looping(name, mode);
            let how = Play {
                fade,
                in_step,
                ..Play::default()
            };
            _ = player.play_with(name, how);
            let turns = name == TURN_LEFT || name == TURN_RIGHT;
            let phase = if turns || wanted.locomotion {
                0.0
            } else {
                wanted.phase
            };
            if !in_step {
                player.seek(if is_gesture { 0.0 } else { phase * length });
            }
            self.clip = Some(name.to_owned());
        }
        player.set_speed(wanted.speed);
        if is_gesture {
            follow(player, wanted, length);
        } else if wanted.held {
            player.pause();
        } else {
            player.resume();
        }
        (self.serial, self.looping, self.locomotion) =
            (wanted.serial, wanted.looping, wanted.locomotion);
    }
}

/// Keep a gesture at the time that the core's clock says.
fn follow(player: &mut AnimationPlayer, wanted: &Wanted<'_>, length: f32) {
    if !wanted.looping && wanted.elapsed >= length {
        if player.is_playing() || player.position() != length {
            player.seek(length);
            player.pause();
        }
        return;
    }
    let repeats = wanted.looping && length > 0.0;
    let time = if repeats {
        wanted.elapsed.rem_euclid(length)
    } else {
        wanted.elapsed
    };
    let off = (player.position() - time).abs();
    let off = if repeats { off.min(length - off) } else { off };
    if wanted.held || off > DRIFT {
        player.seek(time);
    }
    if wanted.held {
        player.pause();
    } else {
        player.resume();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use siloxide::asset::{Clip, Model, ModelNode, Pose, Skeleton, Track, TrackValues};
    use siloxide::prelude::Vec3;

    use super::*;

    fn player(clips: &[(&str, f32)]) -> AnimationPlayer {
        let clips = clips.iter().map(|(name, duration)| {
            Arc::new(Clip {
                name: (*name).to_owned(),
                duration: *duration,
                ..Clip::default()
            })
        });
        AnimationPlayer::new(Arc::new(Skeleton::new(&Model::default())), clips)
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    const REST: Wanted<'_> = Wanted {
        clip: Some("pause1"),
        serial: 0,
        looping: true,
        speed: 1.0,
        elapsed: 0.0,
        held: false,
        locomotion: false,
        phase: 0.0,
        blend: 0.0,
    };

    #[test]
    fn takes_the_first_clip_that_the_model_has() {
        let body = player(&[("cpause1", 1.0), ("pause1", 1.0)]);
        let state = EntityAnimationState {
            body_candidates: names(&["tlknorm", "pause1", "cpause1"]),
            ..Default::default()
        };
        assert_eq!(
            choose(Some(&body), None, &state, None).body.as_deref(),
            Some("pause1")
        );
        assert_eq!(
            choose(Some(&body), None, &state, Some(TURN_LEFT))
                .body
                .as_deref(),
            Some("pause1")
        );
    }

    #[test]
    fn a_gesture_that_the_model_lacks_leaves_it_at_rest() {
        let body = player(&[("pause1", 1.0)]);
        let state = EntityAnimationState {
            serial: 3,
            body_candidates: names(&["tlklaugh"]),
            rest_body_candidates: names(&["pause1"]),
            ..Default::default()
        };
        let choice = choose(Some(&body), None, &state, None);
        assert_eq!(
            (choice.body.as_deref(), choice.rests),
            (Some("pause1"), true)
        );
    }

    #[test]
    fn a_change_from_walk_to_run_keeps_the_step() {
        let mut body = player(&[("walk", 2.0), ("run", 1.0)]);
        let mut driver = Driver::default();
        let walk = Wanted {
            clip: Some("walk"),
            locomotion: true,
            ..REST
        };
        driver.drive(&mut body, &walk);
        body.advance(0.5);
        driver.drive(
            &mut body,
            &Wanted {
                clip: Some("run"),
                ..walk
            },
        );
        assert!((body.position() - 0.25).abs() < 1e-4, "{}", body.position());
    }

    /// Someone with one foot, which a run moves ahead by 10 metres in a second, and which is at 0 otherwise.
    fn runner() -> (AnimationPlayer, Pose) {
        let foot = ModelNode {
            name: "foot".to_owned(),
            ..ModelNode::default()
        };
        let model = Model {
            nodes: vec![foot],
            roots: vec![0],
            ..Model::default()
        };
        let skeleton = Arc::new(Skeleton::new(&model));
        let clips = [("run", 10.0), ("pause1", 0.0), ("bow", 0.0)].map(|(name, far)| {
            Arc::new(Clip {
                name: name.to_owned(),
                duration: 1.0,
                tracks: vec![Track {
                    target: "foot".to_owned(),
                    times: vec![0.0, 1.0],
                    values: TrackValues::Translation(vec![Vec3::ZERO, Vec3::X * far]),
                    step: false,
                }],
                ..Clip::default()
            })
        });
        let player = AnimationPlayer::new(Arc::clone(&skeleton), clips);
        (player, Pose::new(skeleton))
    }

    #[test]
    fn the_feet_stop_with_the_body() {
        let bow = Wanted {
            clip: Some("bow"),
            serial: 1,
            looping: false,
            ..REST
        };
        for next in [REST, bow] {
            let (mut body, mut pose) = runner();
            let mut driver = Driver::default();
            let run = Wanted {
                clip: Some("run"),
                locomotion: true,
                ..REST
            };
            driver.drive(&mut body, &run);
            body.advance(0.5);
            // It takes a second to go over into standing, as with most people.
            let mut elapsed = 0.0;
            let mut before = 5.0;
            for _ in 0..30 {
                let next = Wanted {
                    blend: 1.0,
                    elapsed,
                    ..next
                };
                driver.drive(&mut body, &next);
                body.advance(0.01);
                elapsed += 0.01;
                body.apply(&mut pose);
                let foot = pose.global(0).translation.x;
                assert!(foot <= before + 1e-4, "the foot goes on to {foot}");
                before = foot;
            }
            assert!(before.abs() < 1e-4, "it still fades out: {before}");
            // The next run goes on at its own speed.
            driver.drive(&mut body, &run);
            body.advance(0.2);
            assert!((body.position() - 0.2).abs() < 1e-4);
        }
    }

    #[test]
    fn a_gesture_follows_the_clock_of_the_core() {
        let mut body = player(&[("bow", 2.0)]);
        let mut driver = Driver::default();
        let bow = Wanted {
            clip: Some("bow"),
            serial: 1,
            looping: false,
            elapsed: 0.7,
            ..REST
        };
        driver.drive(&mut body, &bow);
        assert!((body.position() - 0.7).abs() < 1e-4);
        driver.drive(
            &mut body,
            &Wanted {
                held: true,
                elapsed: 0.72,
                ..bow
            },
        );
        assert!((body.position() - 0.72).abs() < 1e-4 && !body.is_playing());
        driver.drive(
            &mut body,
            &Wanted {
                elapsed: 9.0,
                ..bow
            },
        );
        assert!((body.position() - 2.0).abs() < 1e-4 && !body.is_playing());
        // It stays there.
        body.advance(1.0);
        driver.drive(
            &mut body,
            &Wanted {
                elapsed: 10.0,
                ..bow
            },
        );
        assert!((body.position() - 2.0).abs() < 1e-4);
    }

    #[test]
    fn one_pose_slides_into_the_next() {
        let bone = ModelNode {
            name: "level".to_owned(),
            ..ModelNode::default()
        };
        let model = Model {
            nodes: vec![bone],
            roots: vec![0],
            ..Model::default()
        };
        let skeleton = Arc::new(Skeleton::new(&model));
        let pose_at = |name: &str, height: f32| {
            Arc::new(Clip {
                name: name.to_owned(),
                duration: 0.03,
                tracks: vec![Track {
                    target: "level".to_owned(),
                    times: vec![0.0],
                    values: TrackValues::Translation(vec![Vec3::Y * height]),
                    step: false,
                }],
                ..Clip::default()
            })
        };
        let clips = [pose_at("animloop01", 0.0), pose_at("animloop02", 1.0)];
        let mut tank = AnimationPlayer::new(Arc::clone(&skeleton), clips);
        let mut driver = Driver::default();
        for clip in ["animloop01", "animloop02"] {
            let clip = Some(clip);
            driver.drive(&mut tank, &Wanted { clip, ..REST });
        }
        let mut pose = Pose::new(skeleton);
        let mut height = |seconds: f32| {
            tank.advance(seconds);
            tank.apply(&mut pose);
            pose.global(0).translation.y
        };
        assert!((height(1.0) - 0.5).abs() < 1e-4);
        assert!((height(1.1) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_held_clock_stops_what_repeats() {
        let mut body = player(&[("pause1", 2.0)]);
        let mut driver = Driver::default();
        driver.drive(
            &mut body,
            &Wanted {
                phase: 0.25,
                ..REST
            },
        );
        assert!((body.position() - 0.5).abs() < 1e-4);
        driver.drive(&mut body, &Wanted { held: true, ..REST });
        body.advance(0.3);
        assert!((body.position() - 0.5).abs() < 1e-4);
        driver.drive(&mut body, &REST);
        body.advance(0.3);
        assert!((body.position() - 0.8).abs() < 1e-4);
    }

    #[test]
    fn the_stride_follows_the_ground() {
        let cycle = StrideCycle {
            measured_mps: 4.0,
            cycle_m: Some(2.0),
        };
        assert!((stride_rate(Some(cycle), 1.0, 1.0) - 2.0).abs() < 1e-6);
        assert!((stride_rate(None, 1.0, 0.7) - 0.7).abs() < 1e-6);
        let no_table = StrideCycle {
            measured_mps: 4.0,
            cycle_m: None,
        };
        assert!((stride_rate(Some(no_table), 1.0, 0.7) - 0.7).abs() < 1e-6);
    }
}
