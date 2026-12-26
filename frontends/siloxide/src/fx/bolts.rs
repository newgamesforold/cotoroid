// SPDX-License-Identifier: GPL-3.0-or-later
//! Which bolts fly for an attack, when, and how large they are. The core says when the damage lands; this says what is seen
//! until then.

use super::dice::Dice;
use super::scene::TICKS;

/// In metres per second. The core counts on the same speed.
pub const SPEED: f64 = 42.0;
/// How far a bolt that misses flies on, in metres.
pub const MISSED: f64 = 7.0;
/// How far behind the first bolt of a pair the second is, in ticks.
const SECOND: f64 = 5.0;
const FLIGHT: [f64; 2] = [2.0, 60.0];

/// How an attack ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Hit,
    Critical,
    Miss,
    Parry,
}

/// What the core says about the shots of an attack, in ticks.
#[derive(Debug, Clone, Copy)]
pub struct Volley<'a> {
    /// When the round began.
    pub start: f64,
    /// When the damage lands.
    pub hit: f64,
    pub outcome: Outcome,
    /// When each shot leaves the barrel. Empty if the clip does not say.
    pub shots: &'a [u64],
    /// The shot that the dice were rolled for.
    pub roll: Option<usize>,
    /// Whether each shot comes from the left hand.
    pub hands: &'a [bool],
}

/// A bolt that is going to fly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flight {
    pub launch: f64,
    /// When it is at its target or beside it.
    pub arrive: f64,
    /// When it is gone.
    pub end: f64,
    pub outcome: Outcome,
    /// How far beside the target it goes: to the side and up.
    pub beside: [f32; 2],
    /// Whether it comes from the left hand, if that is known.
    pub left: Option<bool>,
    /// It follows another one so closely that it makes no sound.
    pub second: bool,
}

/// How long a bolt takes over so many metres, in ticks.
#[must_use]
pub fn flight_ticks(metres: f64) -> f64 {
    (metres / SPEED * TICKS).clamp(FLIGHT[0], FLIGHT[1])
}

/// The bolts of an attack on someone who is so many metres away.
#[must_use]
pub fn plan(volley: &Volley<'_>, metres: f64, dice: &mut Dice) -> Vec<Flight> {
    let flight = flight_ticks(metres);
    let further = MISSED / SPEED * TICKS;
    let mut beside = |outcome| {
        let side = dice.sign();
        match outcome {
            Outcome::Miss => [side * dice.between(0.4, 0.8), dice.between(-0.2, 0.3)],
            _ => [0.0; 2],
        }
    };
    let after = |outcome| match outcome {
        Outcome::Miss => further,
        _ => 0.0,
    };
    if volley.shots.is_empty() {
        // So that it arrives when the damage lands, but never before the round.
        let launch = (volley.hit - flight).max(volley.start);
        if volley.hit - launch < 1.0 {
            return Vec::new();
        }
        let count = if volley.outcome == Outcome::Parry {
            1
        } else {
            2
        };
        let bolt = |n: u32| {
            let delay = SECOND * f64::from(n);
            Flight {
                launch: launch + delay,
                arrive: volley.hit + delay,
                end: volley.hit + delay + after(volley.outcome),
                outcome: volley.outcome,
                beside: beside(volley.outcome),
                left: None,
                second: n > 0,
            }
        };
        return (0..count).map(bolt).collect();
    }
    let hands_are_known = volley.hands.len() == volley.shots.len();
    let shots = volley.shots.iter().enumerate().filter_map(|(n, shot)| {
        let launch = (*shot as f64).max(volley.start);
        let is_roll = volley.roll == Some(n);
        // The others are for show and go past.
        let outcome = if is_roll {
            volley.outcome
        } else {
            Outcome::Miss
        };
        let arrive = if is_roll { volley.hit } else { launch + flight };
        (arrive - launch >= 1.0).then(|| Flight {
            launch,
            arrive,
            end: arrive + after(outcome),
            outcome,
            beside: beside(outcome),
            left: hands_are_known.then(|| volley.hands[n]),
            second: false,
        })
    });
    shots.collect()
}

/// Which part of a picture of a bolt is its bright bar and where its soft edge ends, across and along it, as shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    pub core: f32,
    pub edge: f32,
    pub long: f32,
}

/// The one of the usual blaster.
impl Default for Profile {
    fn default() -> Self {
        Self {
            core: 0.1875,
            edge: 0.328,
            long: 0.719,
        }
    }
}

impl Profile {
    /// Measure a picture whose columns go across the bolt. `brightness` is asked for each pixel.
    #[must_use]
    pub fn measure(
        width: usize,
        height: usize,
        brightness: impl Fn(usize, usize) -> f32,
    ) -> Option<Self> {
        let brightest = |values: &mut dyn Iterator<Item = f32>| values.fold(0.0_f32, f32::max);
        let columns: Vec<f32> = (0..width)
            .map(|x| brightest(&mut (0..height).map(|y| brightness(x, y))))
            .collect();
        let rows: Vec<f32> = (0..height)
            .map(|y| brightest(&mut (0..width).map(|x| brightness(x, y))))
            .collect();
        let peak = brightest(&mut columns.iter().copied());
        if peak <= 0.0 {
            return None;
        }
        let share = |values: &[f32], from: f32| {
            let count = values.iter().filter(|value| **value >= peak * from).count();
            count as f32 / values.len() as f32
        };
        Some(Self {
            core: share(&columns, HALF),
            edge: share(&columns, EDGE),
            long: share(&rows, EDGE),
        })
    }
}

const HALF: f32 = 0.5;
const EDGE: f32 = 0.1;
/// The size and the blur of the usual blaster's bolt, for a weapon whose model does not say.
pub const USUAL: [f32; 2] = [0.09, 0.01];
/// A blur of this length means that nobody set it.
const NO_BLUR: f32 = 10.0;

/// How long the square is that the original draws a bolt on.
#[must_use]
pub fn square_length(size: f32, blur: f32, is_blurred: bool) -> f32 {
    if !is_blurred {
        size
    } else if blur > 0.0 && blur < NO_BLUR {
        size + blur * SPEED as f32
    } else {
        size * 5.0
    }
}

/// The width of the bright bar, of all of it, and its length, in metres.
#[must_use]
pub fn sizes(width: f32, length: f32, profile: Profile) -> [f32; 3] {
    let core = (width * profile.core.clamp(0.02, 1.0)).max(0.004);
    let edge = (width * profile.edge.clamp(0.02, 1.0)).max(core * 1.2);
    [
        core,
        edge,
        (length * profile.long.clamp(0.05, 1.0)).max(edge),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volley(outcome: Outcome) -> Volley<'static> {
        Volley {
            start: 100.0,
            hit: 130.0,
            outcome,
            shots: &[],
            roll: None,
            hands: &[],
        }
    }

    #[test]
    fn an_ordinary_shot_is_two_bolts_that_arrive_with_the_damage() {
        let bolts = plan(&volley(Outcome::Hit), 10.5, &mut Dice::new(1));
        assert_eq!(bolts.len(), 2);
        assert_eq!((bolts[0].launch, bolts[0].arrive), (115.0, 130.0));
        assert_eq!((bolts[1].launch, bolts[1].end), (120.0, 135.0));
        assert!(bolts[1].second && bolts[0].beside == [0.0; 2]);
        // One is turned away, and one that misses goes on.
        assert_eq!(
            plan(&volley(Outcome::Parry), 10.5, &mut Dice::new(1)).len(),
            1
        );
        let missed = plan(&volley(Outcome::Miss), 10.5, &mut Dice::new(1));
        assert!(missed[0].beside[0].abs() >= 0.4);
        assert!((missed[0].end - missed[0].arrive - 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_salvo_has_a_bolt_for_each_shot_and_only_one_of_them_counts() {
        let volley = Volley {
            shots: &[104, 110, 129, 130],
            roll: Some(1),
            hands: &[false, true, false, true],
            ..volley(Outcome::Critical)
        };
        let bolts = plan(&volley, 21.0, &mut Dice::new(3));
        assert_eq!(bolts.len(), 4);
        let counts: Vec<_> = bolts.iter().map(|bolt| bolt.outcome).collect();
        assert_eq!(counts[1], Outcome::Critical);
        assert_eq!(
            counts.iter().filter(|one| **one == Outcome::Miss).count(),
            3
        );
        assert_eq!(bolts[1].arrive, 130.0);
        assert_eq!(bolts[0].arrive, 134.0);
        assert_eq!(bolts[1].left, Some(true));
        // A shot in the tick of the damage is not seen.
        let late = Volley {
            shots: &[130],
            roll: Some(0),
            ..volley
        };
        assert!(plan(&late, 21.0, &mut Dice::new(3)).is_empty());
    }

    #[test]
    fn a_bolt_is_as_large_as_its_picture_makes_it() {
        let length = square_length(USUAL[0], USUAL[1], true);
        assert!((length - 0.51).abs() < 1e-5);
        let [core, edge, long] = sizes(USUAL[0], length, Profile::default());
        assert!((core - 0.0169).abs() < 1e-3 && edge > core * 1.2 && (long - 0.367).abs() < 1e-3);
        // A bar in the middle four of sixteen columns, which fades over two more at each side.
        let bright = |x: usize, y: usize| match (x, y) {
            (6..=9, 2..=13) => 1.0,
            (4..=11, _) => 0.2,
            _ => 0.0,
        };
        let profile = Profile::measure(16, 16, bright);
        let expected = Profile {
            core: 0.25,
            edge: 0.5,
            long: 1.0,
        };
        assert_eq!(profile, Some(expected));
        assert_eq!(Profile::measure(4, 4, |_, _| 0.0), None);
    }
}
