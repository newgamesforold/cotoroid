// SPDX-License-Identifier: GPL-3.0-or-later
//! When the game stops by itself in a fight: the rules of `combat_pause.gd`.

use std::collections::BTreeSet;

use cotoroid_frontend::stepper::{CombatNotice, CombatRow};

use crate::ui::choices::Pauses;

/// Someone with less than this share of their health is low, until they have the second one again.
const LOW: [f32; 2] = [0.25, 0.4];

/// What happened up to now, as far as it matters.
#[derive(Debug, Default)]
pub struct AutoPause {
    /// An enemy was seen while a conversation or a scene went on.
    waits: bool,
    low: BTreeSet<Option<usize>>,
    last_target: Option<usize>,
    had_something: bool,
    last_round: Option<u64>,
}

impl AutoPause {
    /// Why the game should stop now, if it should. `is_busy` is while the player could not do anything anyway.
    pub fn update(
        &mut self,
        pauses: Pauses,
        notices: &[CombatNotice],
        rows: &[CombatRow],
        is_busy: bool,
        is_dead: impl Fn(usize) -> bool,
    ) -> Option<String> {
        let mut why = None;
        let mut stop = |is_wanted: bool, text: &str| {
            if is_wanted && why.is_none() {
                why = Some(text.to_owned());
            }
        };
        for notice in notices {
            match notice.kind {
                "enemy_sighted" if notice.encounter_start && pauses.enemy_seen => self.waits = true,
                "order_failed" if !is_busy => stop(pauses.order_failed, "Order failed"),
                _ => {}
            }
        }
        if is_busy {
            return why;
        }
        if std::mem::take(&mut self.waits) {
            stop(!rows.iter().any(|row| row.in_combat), "Enemy sighted");
        }
        for row in rows {
            let share = row.hp as f32 / row.max_hp.max(1) as f32;
            if row.alive && share < LOW[0] {
                if self.low.insert(row.entity) {
                    let who = if row.name.is_empty() {
                        "A party member"
                    } else {
                        &row.name
                    };
                    stop(pauses.member_low, &format!("{who} is low"));
                }
            } else if share >= LOW[1] {
                self.low.remove(&row.entity);
            }
        }
        let Some(leader) = rows.iter().find(|row| row.leader) else {
            return why;
        };
        let attack = leader.current.as_ref().filter(|now| now.kind == "attack");
        if let Some(target) = attack.and_then(|now| now.target) {
            self.last_target = Some(target);
        } else if self.last_target.is_some_and(is_dead) {
            self.last_target = None;
            stop(pauses.target_dead, "Target down");
        }
        if leader.current.is_some() || !leader.orders.is_empty() {
            self.had_something = true;
        } else if leader.in_combat && std::mem::take(&mut self.had_something) {
            stop(pauses.nothing_to_do, "Nothing queued");
        }
        let round = leader.round.as_ref().map(|round| round.start);
        if round.is_some() && round != self.last_round {
            stop(pauses.every_round, "New round");
        }
        self.last_round = round;
        why
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Pauses = Pauses {
        enemy_seen: true,
        order_failed: true,
        member_low: true,
        target_dead: true,
        nothing_to_do: true,
        every_round: true,
    };

    fn row(hp: i32, in_combat: bool) -> CombatRow {
        CombatRow {
            entity: Some(0),
            leader: true,
            player: true,
            alive: true,
            tag: String::new(),
            name: "Ann".to_owned(),
            hp,
            max_hp: 100,
            fp: 0,
            max_fp: 0,
            in_combat,
            current: None,
            resumes: None,
            round: None,
            orders: Vec::new(),
            next_free_item: None,
            tick: 0,
        }
    }

    fn notice(kind: &'static str) -> CombatNotice {
        CombatNotice {
            kind,
            tick: 0,
            hostile: 1,
            observer: 0,
            actor: 0,
            action: -1,
            reason: String::new(),
            encounter_start: true,
        }
    }

    #[test]
    fn an_enemy_seen_in_a_conversation_stops_the_game_after_it() {
        let mut pause = AutoPause::default();
        let rows = [row(100, false)];
        let seen = [notice("enemy_sighted")];
        let nobody = |_| false;
        assert_eq!(pause.update(ALL, &seen, &rows, true, nobody), None);
        let why = pause.update(ALL, &[], &rows, false, nobody);
        assert_eq!(why.as_deref(), Some("Enemy sighted"));
        assert_eq!(pause.update(ALL, &[], &rows, false, nobody), None);
        // Whoever fights already knows.
        assert_eq!(
            pause.update(ALL, &seen, &[row(100, true)], false, nobody),
            None
        );
    }

    #[test]
    fn someone_is_low_only_once_until_they_are_better() {
        let mut pause = AutoPause::default();
        let mut tell = |hp| pause.update(ALL, &[], &[row(hp, false)], false, |_| false);
        assert_eq!(tell(30), None);
        assert_eq!(tell(24).as_deref(), Some("Ann is low"));
        assert_eq!(tell(20), None);
        assert_eq!(tell(35), None);
        assert_eq!(tell(24), None);
        assert_eq!(tell(40), None);
        assert_eq!(tell(24).as_deref(), Some("Ann is low"));
    }

    #[test]
    fn a_dead_target_and_nothing_left_to_do() {
        let mut pause = AutoPause::default();
        let mut fighting = row(100, true);
        fighting.current = Some(cotoroid_frontend::stepper::ActionRow {
            action: 1,
            kind: "attack",
            target: Some(3),
            power: None,
            mode: None,
            item: None,
            order: false,
            point: None,
        });
        assert_eq!(pause.update(ALL, &[], &[fighting], false, |_| false), None);
        let idle = [row(100, true)];
        let why = pause.update(ALL, &[], &idle, false, |index| index == 3);
        assert_eq!(why.as_deref(), Some("Target down"));
        let quiet = Pauses {
            target_dead: false,
            ..ALL
        };
        let mut pause = AutoPause {
            had_something: true,
            ..AutoPause::default()
        };
        let why = pause.update(quiet, &[], &idle, false, |_| true);
        assert_eq!(why.as_deref(), Some("Nothing queued"));
        assert_eq!(pause.update(quiet, &[], &idle, false, |_| true), None);
    }
}
