// SPDX-License-Identifier: GPL-3.0-or-later
// A mouth whose parts move each by itself: the curves that `../make_movement.py` made, as a clip of the head.
use std::collections::BTreeMap;
use std::path::Path;

use siloxide::app::{Headless, write_png};
use siloxide::asset::{Clip, TrackValues};
use siloxide::prelude::*;

/// How the clip of the curves is called.
pub const NAME: &str = "movement";
/// Seconds from one value of a curve to the next.
const STEP: f32 = 1.0 / 60.0;

/// A bone, whether it is its turn or its place, and a value for every step.
struct Curve {
    bone: String,
    is_turn: bool,
    values: Vec<[f32; 4]>,
}

/// The curves of one line: with all four ideas, and without each of them.
#[derive(Default)]
pub struct Moves([Vec<Curve>; 5]);

impl Moves {
    /// All lines of a file, by the name of the voice.
    pub fn read(file: &Path) -> std::io::Result<BTreeMap<String, Self>> {
        let mut found: BTreeMap<String, Self> = BTreeMap::new();
        for row in std::fs::read_to_string(file)?.lines() {
            let Some((name, variant, curve)) = curve(row) else {
                continue;
            };
            if let Some(curves) = found.entry(name).or_default().0.get_mut(variant) {
                curves.push(curve);
            }
        }
        Ok(found)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().any(Vec::is_empty)
    }

    /// The curves as a clip for a head with this `talk`. `amount` makes every movement away from the shut mouth larger or
    /// smaller; lips that meet still do, since the jaw and the lips change alike.
    pub fn clip(&self, talk: &Clip, without: usize, amount: f32) -> Option<Clip> {
        let mut tracks = Vec::new();
        for curve in &self.0[without] {
            let like = talk.tracks.iter().find(|track| {
                (track.target == curve.bone || track.target.ends_with(&format!("/{}", curve.bone)))
                    && if curve.is_turn {
                        matches!(track.values, TrackValues::Rotation(_))
                    } else {
                        matches!(track.values, TrackValues::Translation(_))
                    }
            })?;
            let mut own = like.clone();
            own.step = false;
            own.times = (0..curve.values.len()).map(|at| at as f32 * STEP).collect();
            own.values = if curve.is_turn {
                let rest = Quat::from_array(curve.values[0]).normalize();
                TrackValues::Rotation(
                    curve
                        .values
                        .iter()
                        .map(|value| {
                            rest * scaled(
                                rest.inverse() * Quat::from_array(*value).normalize(),
                                amount,
                            )
                        })
                        .collect(),
                )
            } else {
                let place = |[x, y, z, _]: [f32; 4]| Vec3::new(x, y, z);
                let rest = place(curve.values[0]);
                TrackValues::Translation(
                    curve
                        .values
                        .iter()
                        .map(|value| rest + (place(*value) - rest) * amount)
                        .collect(),
                )
            };
            tracks.push(own);
        }
        let duration = tracks.first()?.times.last().copied()?;
        Some(Clip {
            name: NAME.to_owned(),
            duration,
            tracks,
            ..Clip::default()
        })
    }
}

/// The same turn, by more or less.
fn scaled(turn: Quat, amount: f32) -> Quat {
    Quat::from_scaled_axis(turn.to_scaled_axis() * amount)
}

fn curve(row: &str) -> Option<(String, usize, Curve)> {
    let mut parts = row.split('\t');
    let (name, variant, bone, path, all) = (
        parts.next()?,
        parts.next()?.parse().ok()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    );
    let values = all
        .split('|')
        .map(|value| {
            let mut numbers = [0.0; 4];
            for (number, own) in numbers.iter_mut().zip(value.split(',')) {
                *number = own.parse().ok()?;
            }
            Some(numbers)
        })
        .collect::<Option<Vec<_>>>()?;
    Some((
        name.to_owned(),
        variant,
        Curve {
            bone: bone.to_owned(),
            is_turn: path == "rotation",
            values,
        },
    ))
}

/// Where the line is, for whoever takes pictures of it.
pub struct At(pub f32);

/// Pictures of a line of this length, 30 a second, named by the time in milliseconds.
pub fn pictures(
    config: Config,
    start: impl FnOnce(&mut Tree, &mut Fonts) -> Result<(), BoxError> + 'static,
    folder: &Path,
    length: f32,
) -> Result<(), BoxError> {
    std::fs::create_dir_all(folder)?;
    let mut game = Headless::new(config, |context| Game::new(context, Audio::silent(), start))?;
    let (mut frame, mut waited) = (0_u32, 0);
    loop {
        let at = game.app().tree.resource::<At>().map(|at| at.0);
        match at {
            Some(at) if at > length => return Ok(()),
            Some(at) => {
                frame += 1;
                if frame % 2 == 0 {
                    game.step()?;
                    write_png(
                        folder.join(format!("{:05.0}.png", at * 1000.0)),
                        &game.picture()?,
                    )?;
                } else {
                    game.step_undrawn()?;
                }
            }
            None => {
                // The models load on threads of their own.
                waited += 1;
                if waited > 6000 {
                    return Err("no faces after a minute".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                game.step()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siloxide::asset::Track;

    fn talk() -> Clip {
        let track = |target: &str, values| Track {
            target: target.to_owned(),
            times: vec![0.0],
            values,
            step: false,
        };
        Clip {
            tracks: vec![
                track("head/jaw", TrackValues::Rotation(vec![Quat::IDENTITY])),
                track("head/lip", TrackValues::Translation(vec![Vec3::ZERO])),
            ],
            ..Clip::default()
        }
    }

    #[test]
    fn curves_become_tracks_of_their_bones_and_the_amount_scales_them_from_the_shut_mouth() {
        let turn = Quat::from_rotation_x(-0.2)
            .to_array()
            .map(|own| own.to_string())
            .join(",");
        let rows = [
            format!("a\t0\tjaw\trotation\t0,0,0,1|{turn}"),
            "a\t0\tlip\ttranslation\t1,2,3|1,4,3".to_owned(),
        ];
        let mut moves = Moves::default();
        for row in &rows {
            moves.0[0].push(curve(row).expect("a curve").2);
        }
        let clip = moves.clip(&talk(), 0, 0.5).expect("a clip");
        assert!((clip.duration - STEP).abs() < 1e-6);
        let (TrackValues::Rotation(turns), TrackValues::Translation(places)) =
            (&clip.tracks[0].values, &clip.tracks[1].values)
        else {
            panic!("a turn and a place")
        };
        assert!(turns[1].angle_between(Quat::from_rotation_x(-0.1)) < 1e-3);
        assert_eq!(
            places,
            &[Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 3.0, 3.0)]
        );
        assert!(moves.is_empty(), "the four other ways are missing");
    }

    #[test]
    fn a_broken_row_is_no_curve() {
        for row in [
            "",
            "a\t0\tjaw\trotation",
            "a\tx\tjaw\trotation\t0,0,0,1",
            "a\t0\tjaw\trotation\t0,b,0,1",
        ] {
            assert!(curve(row).is_none(), "{row:?}");
        }
    }
}
