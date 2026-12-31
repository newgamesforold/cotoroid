// SPDX-License-Identifier: GPL-3.0-or-later
//! What happened in the last round of a fight, one short line for each who did something.

use std::collections::VecDeque;

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{CoreEvent, DamageCause, EntityId};

use super::name_at;

/// The ticks of a round. What is older than that when something new happens is not told any more.
const ROUND: u64 = 180;
/// The most that is kept.
const MOST: usize = 24;

/// What came of what someone did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Came {
    /// Attacks on someone: how much each hit did, and how many missed.
    Blows {
        hits: Vec<i32>,
        misses: usize,
    },
    /// Damage that no attack did.
    Hurt(i32),
    Fell,
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Deed {
    tick: u64,
    actor: Option<EntityId>,
    target: EntityId,
    /// How the two are called. For the party that is the first name.
    names: [String; 2],
    /// Someone in the party did it.
    is_ours: bool,
    came: Came,
}

/// What happened lately, the oldest first. A resource of the tree.
#[derive(Debug, Default)]
pub struct Recent {
    deeds: VecDeque<Deed>,
    /// The game and the area of all this.
    serial: (u64, u64),
}

impl Recent {
    /// Hear what the core tells.
    pub fn hear(&mut self, stepper: &Stepper, serial: (u64, u64), events: &[CoreEvent]) {
        if self.serial != serial {
            *self = Self {
                serial,
                ..Self::default()
            };
        }
        let party = |id: EntityId| stepper.party_members().iter().any(|one| one.actor == id);
        let call = |id: EntityId| {
            let name = stepper.index_of(id).and_then(|at| name_at(stepper, at));
            match name {
                Some(name) if party(id) => {
                    let first = name.split_whitespace().next();
                    first.unwrap_or_default().to_owned()
                }
                Some(name) => name,
                None if party(id) => "Unnamed".to_owned(),
                None => "An enemy".to_owned(),
            }
        };
        for event in events {
            let (tick, actor, target, came) = match event {
                CoreEvent::AttackResolved {
                    tick,
                    attacker,
                    target,
                    hit,
                    damage,
                    ..
                } => {
                    let done = damage.as_ref().map_or(0, |damage| damage.total);
                    let came = Came::Blows {
                        hits: hit.then_some(done).into_iter().collect(),
                        misses: usize::from(!*hit),
                    };
                    (tick, Some(*attacker), *target, came)
                }
                CoreEvent::Damaged {
                    tick,
                    target,
                    source,
                    cause: DamageCause::Effect,
                    applied,
                    ..
                } if *applied > 0 => (tick, *source, *target, Came::Hurt(*applied)),
                CoreEvent::Died { tick, entity, .. } => (tick, None, *entity, Came::Fell),
                _ => continue,
            };
            let is_ours = actor.is_some_and(party);
            let names = [actor.map(call).unwrap_or_default(), call(target)];
            self.add(Deed {
                tick: tick.0,
                actor,
                target,
                names,
                is_ours,
                came,
            });
        }
    }

    fn add(&mut self, new: Deed) {
        self.deeds
            .retain(|deed| deed.tick + ROUND >= new.tick && deed.tick <= new.tick);
        let same = self.deeds.iter_mut().find(|deed| {
            (deed.actor, deed.target) == (new.actor, new.target)
                && std::mem::discriminant(&deed.came) == std::mem::discriminant(&new.came)
        });
        match (same.map(|deed| &mut deed.came), &new.came) {
            (Some(Came::Hurt(before)), Came::Hurt(more)) => *before += more,
            (
                Some(Came::Blows { hits, misses }),
                Came::Blows {
                    hits: more,
                    misses: missed,
                },
            ) => {
                hits.extend(more);
                *misses += missed;
            }
            (Some(_), _) => {}
            (None, _) => {
                if self.deeds.len() == MOST {
                    self.deeds.pop_front();
                }
                self.deeds.push_back(new);
            }
        }
    }

    /// The last of them in words, no more than so many.
    #[must_use]
    pub fn lines(&self, most: usize) -> Vec<String> {
        let skipped = self.deeds.len().saturating_sub(most);
        self.deeds.iter().skip(skipped).map(line).collect()
    }
}

/// Things in a row, such as "4, 5 and 6".
fn listed(things: &[i32]) -> String {
    let words: Vec<_> = things.iter().map(ToString::to_string).collect();
    match words.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

fn line(deed: &Deed) -> String {
    let [actor, target] = &deed.names;
    match &deed.came {
        Came::Fell => format!("{target} falls"),
        Came::Hurt(amount) => format!("{target} is hurt for {amount}"),
        Came::Blows { hits, .. } if hits.is_empty() => format!("{actor} misses {target}"),
        Came::Blows { hits, .. } if deed.is_ours => format!("{actor} hits for {}", listed(hits)),
        Came::Blows { hits, .. } => format!("{target} is hit for {}", listed(hits)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deed(tick: u64, who: [u32; 2], is_ours: bool, came: Came) -> Deed {
        let id = |number| EntityId::new(number, 0);
        let name = |number| if number == 1 { "Ann" } else { "Guard" }.to_owned();
        Deed {
            tick,
            actor: Some(id(who[0])),
            target: id(who[1]),
            names: who.map(name),
            is_ours,
            came,
        }
    }

    fn blow(hit: Option<i32>) -> Came {
        Came::Blows {
            hits: hit.into_iter().collect(),
            misses: usize::from(hit.is_none()),
        }
    }

    #[test]
    fn the_blows_of_a_round_are_one_line() {
        let mut recent = Recent::default();
        recent.add(deed(10, [1, 2], true, blow(Some(14))));
        recent.add(deed(10, [1, 2], true, blow(None)));
        recent.add(deed(10, [1, 2], true, blow(Some(19))));
        recent.add(deed(20, [2, 1], false, blow(Some(7))));
        assert_eq!(
            recent.lines(9),
            ["Ann hits for 14 and 19", "Ann is hit for 7"]
        );
        // The last ones are those that matter.
        assert_eq!(recent.lines(1), ["Ann is hit for 7"]);
        recent.add(deed(200, [2, 1], false, blow(None)));
        assert_eq!(recent.lines(9), ["Ann is hit for 7"]);
        recent.add(deed(400, [2, 1], false, blow(None)));
        assert_eq!(recent.lines(9), ["Guard misses Ann"]);
    }

    #[test]
    fn numbers_are_listed_as_one_would_say_them() {
        assert_eq!(listed(&[8]), "8");
        assert_eq!(listed(&[8, 7, 6]), "8, 7 and 6");
    }
}
