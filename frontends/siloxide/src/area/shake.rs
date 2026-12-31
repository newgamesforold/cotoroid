// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts let the picture shake, with a pattern from `rumble.2da`. The original shakes the gamepad with it; here it is the camera.

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_frontend::cues::row_cells;
use cotoroid_protocol::{CoreEvent, PresentationChange};
use cotoroid_resources::ResourceType;
use siloxide::asset::Curve;
use siloxide::prelude::*;
use siloxide::world::{Director3d, Shake, ShakeId};

use crate::play::Play;

/// How far the camera turns at most, in radians, and how often to and fro in a second. It only turns: that moves the whole picture
/// alike. A camera that is moved instead shakes who stands before it, such as in a conversation, while the walls behind stand still.
const FURTHEST: f32 = 0.008;
const FREQUENCY: f32 = 7.0;
/// Not more than this at once.
const MOST: usize = 8;
/// What a script never stops ends by itself after so many seconds.
const LONGEST: f32 = 60.0;
const MOST_POINTS: usize = 16;

/// How strong a motor is over time, in seconds and from 0 to 1.
type Points = Vec<(f32, f32)>;

/// One row of the table.
#[derive(Debug, Clone, PartialEq)]
struct Pattern {
    repeats: bool,
    seconds: f32,
    /// What is stronger of both motors, over the pattern's whole time from 0 to 1.
    strength: Points,
}

fn motor(row: &BTreeMap<String, String>, side: char) -> Points {
    let number = |name: String| row.get(&name)?.parse::<f32>().ok();
    let count = number(format!("{side}samples")).unwrap_or(0.0).max(0.0) as usize;
    let mut points: Points = (1..=count.min(MOST_POINTS))
        .filter_map(|index| {
            let strength = number(format!("{side}magnitude{index}"))?;
            let time = number(format!("{side}time{index}"))?;
            Some((time, strength.clamp(0.0, 1.0)))
        })
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

fn at(points: &Points, time: f32) -> f32 {
    let is_over = points.last().is_none_or(|last| time > last.0);
    if is_over {
        0.0
    } else {
        Curve::linear(points.iter().copied()).sample(time)
    }
}

impl Pattern {
    fn of(row: &BTreeMap<String, String>) -> Option<Self> {
        let motors = [motor(row, 'l'), motor(row, 'r')];
        let mut times: Vec<f32> = motors.iter().flatten().map(|point| point.0).collect();
        times.sort_by(f32::total_cmp);
        times.dedup();
        let seconds = times.last().copied().filter(|seconds| *seconds > 0.0)?;
        let strongest = |time: f32| at(&motors[0], time).max(at(&motors[1], time));
        Some(Self {
            repeats: row.get("looping").is_some_and(|value| value != "0"),
            seconds,
            strength: times
                .into_iter()
                .map(|time| (time / seconds, strongest(time)))
                .collect(),
        })
    }

    fn read(play: &Play, row: i32) -> Option<Self> {
        let bytes = play.audio.read("rumble", ResourceType::TwoDa).ok()??;
        let table = TwoDa::parse(&bytes).ok()?;
        let row = usize::try_from(row).ok()?;
        Self::of(&row_cells(&table, row).into_iter().collect())
    }
}

/// What shakes the camera now.
#[derive(Debug, Default)]
pub struct Shakes {
    on: Vec<(i32, ShakeId, f32)>,
}

impl Shakes {
    /// Hear what happened in this frame.
    pub fn listen(&mut self, tree: &mut Tree, camera: NodeId, play: &Play, delta: f32) {
        let Some(director) = tree.get_mut::<Director3d>(camera) else {
            return;
        };
        self.on.retain_mut(|(_, id, left)| {
            *left -= delta;
            if *left <= 0.0 {
                director.stop_shake(*id, 0.0);
            }
            *left > 0.0
        });
        for event in &play.events {
            let CoreEvent::Presentation {
                change: PresentationChange::Rumble { pattern, start },
                ..
            } = event
            else {
                continue;
            };
            let same = self.on.iter().position(|on| on.0 == *pattern);
            let stops = same.or((*start && self.on.len() >= MOST).then_some(0));
            if let Some(stops) = stops {
                director.stop_shake(self.on.remove(stops).1, 0.0);
            }
            if !start {
                continue;
            }
            let Some(own) = Pattern::read(play, *pattern) else {
                log::warn!("rumble.2da has no pattern {pattern}");
                continue;
            };
            let id = director.shake(Shake {
                distance: 0.0,
                angle: FURTHEST,
                seconds: own.seconds,
                frequency: FREQUENCY,
                strength: Some(Curve::linear(own.strength)),
                repeats: own.repeats,
                pad: None,
            });
            let left = if own.repeats { LONGEST } else { own.seconds };
            self.on.push((*pattern, id, left));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stronger_motor_counts() {
        let row = [
            ("looping", "1"),
            ("lsamples", "2"),
            ("lmagnitude1", "0.5"),
            ("ltime1", "0"),
            ("lmagnitude2", "0.5"),
            ("ltime2", "1"),
            ("rsamples", "2"),
            ("rmagnitude1", "0"),
            ("rtime1", "0"),
            ("rmagnitude2", "3"),
            ("rtime2", "2"),
        ];
        let row = row.map(|(name, value)| (name.to_owned(), value.to_owned()));
        let pattern = Pattern::of(&row.into()).expect("it has points");
        assert!(pattern.repeats);
        assert_eq!(pattern.seconds, 2.0);
        assert_eq!(pattern.strength, [(0.0, 0.5), (0.5, 0.5), (1.0, 1.0)]);
        assert_eq!(Pattern::of(&BTreeMap::new()), None);
    }
}
