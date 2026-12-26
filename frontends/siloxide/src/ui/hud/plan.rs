// SPDX-License-Identifier: GPL-3.0-or-later
//! What the leader does in which order: the rules of `combat_markers.gd`.

use cotoroid_frontend::stepper::{ActionRow, CombatRow};
use cotoroid_protocol::ActionId;

/// The most orders that someone can have at once.
pub const MOST: usize = 4;

/// Something that the leader does, or is about to do.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// From 1, which is what the leader does now.
    pub number: usize,
    pub action: ActionRow,
    /// The player asked for it, and can take it back.
    pub is_order: bool,
}

/// Everything that the leader will do, as far as that is known.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sequence {
    pub steps: Vec<Step>,
    /// The attack that the leader goes back to after all orders.
    pub then: Option<ActionRow>,
}

fn is_plain(action: &ActionRow) -> bool {
    action.kind == "attack" && action.mode.is_none()
}

impl Sequence {
    #[must_use]
    pub fn of(row: &CombatRow) -> Self {
        let own = row
            .current
            .as_ref()
            .filter(|now| row.resumes.is_none() && now.kind == "attack" && !now.order);
        let standing = own.or(row.resumes.as_ref());
        let mut steps = Vec::new();
        if let Some(now) = &row.current {
            steps.push(Step {
                number: 1,
                action: *now,
                is_order: false,
            });
        }
        let mut number = 2;
        let mut has_plain = false;
        for (place, order) in row.orders.iter().enumerate() {
            if is_plain(order) && !has_plain {
                has_plain = true;
                // The leader goes back to this attack before beginning another one.
                if let Some(standing) = standing.filter(|_| place > 0 || own.is_none()) {
                    steps.push(Step {
                        number,
                        action: *standing,
                        is_order: false,
                    });
                    number += 1;
                }
            }
            steps.push(Step {
                number,
                action: *order,
                is_order: true,
            });
            number += 1;
        }
        let comes_back = row.resumes.is_some() || (own.is_some() && !row.orders.is_empty());
        Self {
            steps,
            then: standing.filter(|_| !has_plain && comes_back).cloned(),
        }
    }

    /// What is planned for whom, except for the leader's own person.
    #[must_use]
    pub fn targets(&self, leader: Option<usize>) -> Vec<Target> {
        let mut targets: Vec<Target> = Vec::new();
        let mut add = |action: &ActionRow, ring: Ring, step: Option<&Step>| {
            let Some(index) = action.target.filter(|index| Some(*index) != leader) else {
                return;
            };
            let steps = step.cloned().into_iter();
            match targets.iter_mut().find(|target| target.index == index) {
                Some(target) => target.steps.extend(steps),
                None => targets.push(Target {
                    index,
                    ring,
                    steps: steps.collect(),
                }),
            }
        };
        for step in &self.steps {
            let ring = if step.number == 1 {
                Ring::Now
            } else {
                Ring::Order
            };
            add(&step.action, ring, Some(step));
        }
        if let Some(then) = &self.then {
            add(then, Ring::Back, None);
        }
        targets
    }

    /// What is aimed at places instead of people.
    pub fn places(&self) -> impl Iterator<Item = (&Step, [f64; 3])> {
        self.steps
            .iter()
            .filter(|step| step.action.target.is_none())
            .filter_map(|step| Some((step, step.action.point?)))
    }
}

/// How a target is marked on the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    Now,
    Order,
    /// The leader goes back to it.
    Back,
}

/// Someone whom the plan is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub index: usize,
    pub ring: Ring,
    pub steps: Vec<Step>,
}

/// The action's number for the core.
#[must_use]
pub fn action_id(step: &Step) -> ActionId {
    ActionId(step.action.action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::AttackMode;

    fn action(action: u64, kind: &'static str, target: usize) -> ActionRow {
        ActionRow {
            action,
            kind,
            target: Some(target),
            power: None,
            mode: None,
            item: None,
            order: false,
            point: None,
        }
    }

    fn row(
        current: Option<ActionRow>,
        resumes: Option<ActionRow>,
        orders: Vec<ActionRow>,
    ) -> CombatRow {
        CombatRow {
            entity: Some(0),
            leader: true,
            player: true,
            alive: true,
            tag: String::new(),
            name: String::new(),
            hp: 1,
            max_hp: 1,
            fp: 0,
            max_fp: 0,
            in_combat: true,
            current,
            resumes,
            round: None,
            orders,
            next_free_item: None,
            tick: 0,
        }
    }

    fn numbers(sequence: &Sequence) -> Vec<(usize, u64, bool)> {
        let steps = sequence.steps.iter();
        steps
            .map(|step| (step.number, step.action.action, step.is_order))
            .collect()
    }

    #[test]
    fn the_attack_goes_on_after_the_orders() {
        let row = row(
            Some(action(1, "attack", 5)),
            None,
            vec![action(2, "cast", 6)],
        );
        let sequence = Sequence::of(&row);
        assert_eq!(numbers(&sequence), [(1, 1, false), (2, 2, true)]);
        assert_eq!(sequence.then.as_ref().map(|then| then.action), Some(1));
        let targets = sequence.targets(Some(0));
        assert_eq!(
            targets
                .iter()
                .map(|target| (target.index, target.ring))
                .collect::<Vec<_>>(),
            [(5, Ring::Now), (6, Ring::Order)]
        );
    }

    #[test]
    fn an_attack_on_someone_else_waits_until_the_standing_one_was_taken_up_again() {
        let mut flurry = action(3, "attack", 7);
        flurry.mode = Some(AttackMode::Flurry);
        let orders = vec![flurry, action(4, "attack", 8)];
        let sequence = Sequence::of(&row(Some(action(1, "attack", 5)), None, orders));
        assert_eq!(
            numbers(&sequence),
            [(1, 1, false), (2, 3, true), (3, 1, false), (4, 4, true)]
        );
        assert_eq!(sequence.then, None);
        // The first order may take the place of the attack at once.
        let sequence = Sequence::of(&row(
            Some(action(1, "attack", 5)),
            None,
            vec![action(4, "attack", 8)],
        ));
        assert_eq!(numbers(&sequence), [(1, 1, false), (2, 4, true)]);
    }

    #[test]
    fn a_target_that_the_leader_goes_back_to_is_marked_and_the_leader_is_not() {
        let mut cast = action(2, "cast", 0);
        cast.order = true;
        let sequence = Sequence::of(&row(Some(cast), Some(action(1, "attack", 5)), Vec::new()));
        let targets = sequence.targets(Some(0));
        assert_eq!(targets.len(), 1);
        assert_eq!((targets[0].index, targets[0].ring), (5, Ring::Back));
        assert!(targets[0].steps.is_empty());
    }
}
