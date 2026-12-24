// SPDX-License-Identifier: GPL-3.0-or-later

//! **Preview-only.** The cast bench's calls (`smoke/cast_bench.tscn`): teach
//! the leader every Force power, mark the world, and put the marked world
//! back before each cast so one power plays on a loop. A second
//! `#[godot_api]` block. Nothing in the game calls these.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::stepper::Stepper;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Teaches the leader every Force power of the profile and fills its
    /// Force points to `force_points`. Returns how many powers were new.
    #[func]
    fn bench_teach_all_powers(&mut self, force_points: i64) -> i64 {
        let points = i32::try_from(force_points.clamp(0, i64::from(i32::MAX))).unwrap_or(0);
        self.stepper.as_mut().map_or(0, |s| {
            i64::try_from(s.bench_teach_all_powers(points)).unwrap_or(i64::MAX)
        })
    }

    /// Gives the leader a lightsaber from the profile's item templates, in
    /// the right hand (the saber throws need one). Returns the template's
    /// name, "" when none could be held.
    #[func]
    fn bench_arm_lightsaber(&mut self) -> GString {
        self.stepper.as_mut().map_or_else(GString::new, |s| {
            GString::from(s.bench_arm_lightsaber().as_str())
        })
    }

    /// Makes entity `index` stop acting on its own (no script reactions, an
    /// empty queue): the effects board's cast target. Returns whether it was
    /// a scripted entity.
    #[func]
    fn bench_make_inert(&mut self, index: i64) -> bool {
        let (Some(s), Ok(index)) = (self.stepper.as_mut(), usize::try_from(index)) else {
            return false;
        };
        s.bench_make_inert(index)
    }

    /// Plays the recorded playtest run in folder `dir` from now on
    /// (`Stepper::play_recorded_run`). Returns the number of its commands, or
    /// -1 with the reason in the log.
    #[func]
    fn play_recorded_run(&mut self, dir: GString) -> i64 {
        let dir = std::path::PathBuf::from(dir.to_string());
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| e.to_string());
        let run = read("header.json")
            .and_then(|h| serde_json::from_str::<serde_json::Value>(&h).map_err(|e| e.to_string()))
            .map(|h| h["scenario"]["reseed"].as_u64())
            .and_then(|reseed| Ok((reseed, read("commands.jsonl")?)))
            .and_then(|(reseed, commands)| {
                let stepper = self.stepper.as_mut().ok_or("no world")?;
                stepper
                    .play_recorded_run(&commands, reseed)
                    .map_err(|e| e.to_string())
            });
        match run {
            Ok(count) => i64::try_from(count).unwrap_or(i64::MAX),
            Err(e) => {
                godot_error!("CotoroidWorld: the recorded run cannot be played: {e}");
                -1
            }
        }
    }

    /// Whether the last command of the recorded run is more than five seconds
    /// of play behind.
    #[func]
    fn recorded_run_over(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::recorded_run_over)
    }

    /// How many commands of the recorded run the core has refused.
    #[func]
    fn recorded_run_rejected(&self) -> i64 {
        self.stepper.as_ref().map_or(0, |s| {
            i64::try_from(s.recorded_run_rejected()).unwrap_or(i64::MAX)
        })
    }

    /// The conversation shot on screen (`Stepper::conversation_shot_name`).
    #[func]
    fn conversation_shot_name(&self) -> GString {
        self.stepper.as_ref().map_or_else(GString::new, |s| {
            GString::from(s.conversation_shot_name().as_str())
        })
    }

    /// Keeps a copy of the world as it is now. Returns whether there was one.
    #[func]
    fn bench_mark(&mut self) -> bool {
        self.bench_mark = self.stepper.as_ref().map(|s| Box::new(s.bench_mark()));
        self.bench_mark.is_some()
    }

    /// Puts back the world `bench_mark` kept (the clock goes back with it).
    /// Returns false when nothing was marked.
    #[func]
    fn bench_reset(&mut self) -> bool {
        let (Some(mark), Some(stepper)) = (self.bench_mark.as_ref(), self.stepper.as_mut()) else {
            return false;
        };
        stepper.bench_restore((**mark).clone());
        self.classic.invalidate();
        true
    }
}
