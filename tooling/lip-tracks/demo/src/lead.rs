// SPDX-License-Identifier: GPL-3.0-or-later
// Looks for the lead a viewer likes best: how long before the voice the mouth moves. It starts with two leads far apart
// and brings them closer as the answers agree. Every answer only makes some leads likelier, so one slip does not spoil it.
// At the end the lead found is compared with that of the games' tracks.
use crate::blind::Chance;

/// The lead of the games' tracks, in milliseconds (`timing.py`).
pub const GAME: i32 = 130;
/// The leads that may be the best, a step apart. Below zero the mouth is late.
const LOWEST: i32 = -100;
const HIGHEST: i32 = 300;
const STEP: i32 = 10;
const COUNT: usize = ((HIGHEST - LOWEST) / STEP) as usize + 1;
/// How far apart the two leads of a question are. Closer ones cannot be told apart.
const WIDEST: i32 = 240;
const CLOSEST: i32 = 60;
/// How finely a viewer may tell leads apart, in milliseconds: which it is comes out of the answers too.
/// The last stands for one who sees no difference at all, so "no difference" every time does not make a lead the best.
const BLURS: [f64; 6] = [10.0, 20.0, 40.0, 80.0, 160.0, 320.0];
/// The search ends when four fifths of the belief lie this close together, but not before and not after so many answers.
const SETTLED: i32 = 50;
const FEWEST: usize = 16;
const MOST: usize = 40;
/// How often the lead found is compared with the games', if it is at least so far from it.
const CHECKS: usize = 10;
const APART: i32 = 30;

/// How likely each lead is to be the best, for each blur.
#[derive(Clone)]
pub struct Belief([[f64; BLURS.len()]; COUNT]);

impl Belief {
    pub fn new() -> Self {
        Self([[1.0 / (COUNT * BLURS.len()) as f64; BLURS.len()]; COUNT])
    }

    /// What the answer to two leads says: 0 or 1 for the better one, or none.
    pub fn learn(&mut self, leads: [i32; 2], picked: Option<usize>) {
        for (best, row) in self.0.iter_mut().enumerate() {
            let best = LOWEST + best as i32 * STEP;
            let nearer = f64::from((leads[1] - best).abs() - (leads[0] - best).abs());
            for (weight, blur) in row.iter_mut().zip(BLURS) {
                let chance = |by: f64| 1.0 / (1.0 + (-(by - blur) / blur).exp());
                let (first, second) = (chance(nearer), chance(-nearer));
                let fits = match picked {
                    Some(0) => first,
                    Some(_) => second,
                    None => 1.0 - first - second,
                };
                // One answer in ten may be a slip.
                *weight *= 0.9 * fits + 0.1 / 3.0;
            }
        }
        let sum: f64 = self.0.iter().flatten().sum();
        for weight in self.0.iter_mut().flatten() {
            *weight /= sum;
        }
    }

    /// The lead below which this part of the belief lies.
    pub fn at(&self, part: f64) -> i32 {
        let mut sum = 0.0;
        for (index, row) in self.0.iter().enumerate() {
            sum += row.iter().sum::<f64>();
            if sum >= part {
                return LOWEST + index as i32 * STEP;
            }
        }
        HIGHEST
    }

    pub fn spread(&self) -> i32 {
        self.at(0.9) - self.at(0.1)
    }
}

pub struct Search {
    pub belief: Belief,
    asked: usize,
    /// The lead found, once the search has ended.
    pub found: Option<i32>,
    checked: usize,
    /// How often the lead found was better than the games', worse, or neither.
    pub checks: [usize; 3],
}

impl Search {
    pub fn new() -> Self {
        Self {
            belief: Belief::new(),
            asked: 0,
            found: None,
            checked: 0,
            checks: [0; 3],
        }
    }

    pub fn is_settled(&self) -> bool {
        self.belief.spread() <= SETTLED
    }

    /// The speaker and the two leads to ask about next, the left one first. None when all is known.
    pub fn next(&self, chance: &mut Chance) -> Option<(usize, [i32; 2])> {
        if let Some(found) = self.found {
            if self.checked >= CHECKS || (found - GAME).abs() < APART {
                return None;
            }
            let is_turned = (self.checked / 2 + self.checked) % 2 == 1;
            return Some((
                self.checked % 2,
                if is_turned {
                    [GAME, found]
                } else {
                    [found, GAME]
                },
            ));
        }
        // As far apart as the best one is uncertain, about a place that is as likely as the belief says.
        let gap = self.belief.spread().clamp(CLOSEST, WIDEST) / (2 * STEP) * (2 * STEP);
        let middle = self
            .belief
            .at(chance.below(1000) as f64 / 1000.0)
            .clamp(LOWEST + gap / 2, HIGHEST - gap / 2);
        let leads = [middle - gap / 2, middle + gap / 2];
        Some((
            self.asked % 2,
            if chance.below(2) == 0 {
                leads
            } else {
                [leads[1], leads[0]]
            },
        ))
    }

    pub fn answer(&mut self, leads: [i32; 2], picked: Option<usize>) {
        if let Some(found) = self.found {
            self.checked += 1;
            self.checks[picked.map_or(2, |side| usize::from(leads[side] != found))] += 1;
            return;
        }
        self.belief.learn(leads, picked);
        self.asked += 1;
        if self.asked >= MOST || (self.asked >= FEWEST && self.is_settled()) {
            self.found = Some(self.belief.at(0.5));
        }
    }

    pub fn most(&self) -> usize {
        MOST + CHECKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A viewer who likes one lead best, sees no difference below `blur`, is unsure of what they see by up to twice
    /// that, and slips once in ten answers.
    fn view(best: i32, blur: i32, seed: u64) -> (Search, Vec<i32>) {
        let mut chance = Chance::new(seed);
        let (mut search, mut gaps) = (Search::new(), Vec::new());
        while let Some((_, leads)) = search.next(&mut chance) {
            if search.found.is_none() {
                gaps.push((leads[0] - leads[1]).abs());
            }
            let unsure = (chance.below(2 * blur as usize) + chance.below(2 * blur as usize)) as i32
                - 2 * blur;
            let nearer = (leads[1] - best).abs() - (leads[0] - best).abs() + unsure;
            let honest = if nearer.abs() < blur {
                None
            } else {
                Some(usize::from(nearer < 0))
            };
            let picked = if chance.below(10) == 0 {
                [Some(0), Some(1), None][chance.below(3)]
            } else {
                honest
            };
            search.answer(leads, picked);
        }
        (search, gaps)
    }

    #[test]
    fn the_search_starts_wide_narrows_and_finds_what_the_viewer_likes() {
        for (best, blur) in [
            (-40, 20),
            (0, 20),
            (60, 20),
            (130, 20),
            (200, 20),
            (0, 50),
            (60, 50),
            (130, 50),
        ] {
            let (mut off, mut count, mut last, mut settled) = (Vec::new(), 0, 0, 0);
            for seed in 1..=200 {
                let (search, gaps) = view(best, blur, seed * 7919);
                assert_eq!(gaps[0], WIDEST);
                off.push((search.found.unwrap() - best).abs());
                count += gaps.len();
                settled += usize::from(search.is_settled());
                last += gaps[gaps.len() - 1];
            }
            off.sort_unstable();
            println!(
                "settled {settled}; best {best}, blur {blur}: off by {} (half), {} (nine of ten); {} questions, last gap {}",
                off[100],
                off[180],
                count / 200,
                last / 200
            );
            assert!(
                off[100] <= 20 && off[180] <= 40,
                "{best} {blur}: {} {}",
                off[100],
                off[180]
            );
            assert!(last / 200 < WIDEST / 2);
        }
    }

    #[test]
    fn a_viewer_who_sees_no_difference_is_not_given_a_best_lead() {
        for seed in 1..=50 {
            let (mut chance, mut search) = (Chance::new(seed * 7919), Search::new());
            while let Some((_, leads)) = search.next(&mut chance).filter(|_| search.found.is_none())
            {
                search.answer(leads, None);
            }
            assert!(!search.is_settled());
        }
    }

    #[test]
    fn the_lead_found_is_compared_with_that_of_the_games_on_both_sides() {
        let mut search = Search {
            found: Some(60),
            ..Search::new()
        };
        let (mut chance, mut left, mut second) = (Chance::new(3), 0, 0);
        while let Some((speaker, leads)) = search.next(&mut chance) {
            left += usize::from(leads[0] == 60);
            second += speaker;
            search.answer(leads, Some(usize::from(leads[1] == 60)));
        }
        assert_eq!(
            (left, second, search.checks),
            (CHECKS / 2, CHECKS / 2, [CHECKS, 0, 0])
        );
        assert!(
            Search {
                found: Some(GAME + 10),
                ..Search::new()
            }
            .next(&mut chance)
            .is_none()
        );
    }
}
