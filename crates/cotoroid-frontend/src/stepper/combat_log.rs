// SPDX-License-Identifier: GPL-3.0-or-later

//! A text log of what happened, for the HUD and the message log panel (a
//! debug aid for playtests). Presentation only: it formats the core's events
//! and reads hit points from the creature sheets; it decides nothing.
//!
//! * The HUD shows [`Stepper::combat_text`]: the hit points of everyone who
//!   fought and the last [`MAX_LINES`] combat lines (`AttackResolved`,
//!   `Damaged`, `Died`).
//! * The message log panel (key L) shows [`Stepper::message_log`]:
//!   the same combat lines plus what else the player is told: refused
//!   commands, experience and levels, item moves, equips and uses, trades,
//!   credits, journal changes, lock attempts and what scripts tell the
//!   player (`SendMessageToPC`), the latest [`MAX_HISTORY`] lines. One buffer feeds both, so the two never disagree.
//! * [`Stepper::player_dead`] says whether the player character is dead
//!   (`Query::CharacterStatus`); the death screen reads it.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;

use cotoroid_protocol::{
    CommandOutcome, CoreEvent, EntityId, ItemId, ItemPlace, Query, QueryResult, UnlockMethod,
};

use super::{Stepper, reject_name};

/// Combat lines kept for the HUD.
const MAX_LINES: usize = 12;
/// Lines kept for the message log.
const MAX_HISTORY: usize = 400;

/// The recent combat lines, the full message history and the creatures that
/// took part in a fight.
#[derive(Debug, Default)]
pub(super) struct CombatLog {
    lines: VecDeque<String>,
    history: VecDeque<String>,
    /// Counts lines ever added; the panel rebuilds when it changes.
    serial: u64,
    involved: BTreeSet<EntityId>,
}

impl CombatLog {
    /// A combat line: the HUD and the message log both get it.
    fn push(&mut self, line: String) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.clone());
        self.push_message(line);
    }

    /// A line for the message log only.
    fn push_message(&mut self, line: String) {
        if self.history.len() == MAX_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(line);
        self.serial += 1;
    }
}

impl Stepper {
    /// Name used in the log: the object's tag, else `player`, else `#index`.
    fn log_name(&self, id: EntityId) -> String {
        let Some(index) = self.index_of(id) else {
            return format!("{id:?}");
        };
        self.entity_descriptor(index)
            .and_then(|d| d.tag.clone())
            .map_or_else(
                || {
                    if self.player_index() == Some(index) {
                        "player".to_owned()
                    } else {
                        format!("#{index}")
                    }
                },
                |t| t.to_string(),
            )
    }

    /// `hit points / maximum` of a creature, the maximum derived.
    fn hp_pair(&self, id: EntityId) -> Option<(i32, i32)> {
        let current = self.world.sheet(id)?.hit_points;
        let (max, _) = self.world.max_vitality(id)?;
        Some((current, max))
    }

    /// The item's name as the core resolved it (in the pack of `owner` or
    /// worn by it), else its script tag, else `base N`, else `item`.
    fn log_item(&self, owner: EntityId, item: ItemId) -> String {
        let found = self
            .inventory(owner)
            .into_iter()
            .find(|v| v.item == item)
            .or_else(|| {
                self.equipment(owner)
                    .into_iter()
                    .map(|e| e.item)
                    .find(|v| v.item == item)
            });
        match found {
            Some(v) => match v.text.name.filter(|n| !n.is_empty()) {
                Some(name) => name,
                None if !v.tag.is_empty() => v.tag,
                None => format!("base {}", v.base_item),
            },
            None => "item".to_owned(),
        }
    }

    fn log_place(&self, place: &ItemPlace) -> String {
        match place {
            ItemPlace::Inventory(owner) => format!("pack of {}", self.log_name(*owner)),
            ItemPlace::Equipped { owner, slot } => {
                format!("slot {slot} of {}", self.log_name(*owner))
            }
        }
    }

    /// Adds the combat events of one tick to the log.
    pub(super) fn note_combat_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            let line = match event {
                CoreEvent::AttackResolved {
                    tick,
                    attacker,
                    target,
                    roll,
                    bonus,
                    defence,
                    hit,
                    critical,
                    damage,
                    ..
                } => {
                    self.combat.involved.insert(*attacker);
                    self.combat.involved.insert(*target);
                    let outcome = if !*hit {
                        "MISS".to_owned()
                    } else {
                        let total = damage.as_ref().map_or(0, |d| d.total);
                        let crit = if *critical { " CRIT" } else { "" };
                        format!("HIT{crit} for {total}")
                    };
                    format!(
                        "t{} {} attacks {}: d20 {roll}+{bonus} vs {defence} -> {outcome}",
                        tick.0,
                        self.log_name(*attacker),
                        self.log_name(*target),
                    )
                }
                CoreEvent::Damaged {
                    tick,
                    target,
                    applied,
                    hit_points,
                    ..
                } => {
                    let max = self.hp_pair(*target).map_or(0, |(_, m)| m);
                    format!(
                        "t{} {} takes {applied} damage ({hit_points}/{max})",
                        tick.0,
                        self.log_name(*target),
                    )
                }
                CoreEvent::Died { tick, entity, .. } => {
                    format!("t{} {} dies", tick.0, self.log_name(*entity))
                }
                _ => continue,
            };
            self.combat.push(line);
        }
    }

    /// Adds the non-combat events of one tick to the message log: refusals,
    /// experience, levels, items, trades, credits, the journal and locks.
    pub(super) fn note_message_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            let line = match event {
                CoreEvent::CommandResult {
                    tick,
                    outcome: CommandOutcome::Rejected(reason),
                    ..
                } => format!("t{} refused: {}", tick.0, reject_name(*reason)),
                CoreEvent::ExperienceChanged {
                    tick,
                    creature,
                    experience,
                    change,
                    level_pending,
                } => {
                    let pending = if *level_pending {
                        " (a level is available)"
                    } else {
                        ""
                    };
                    format!(
                        "t{} {} experience {change:+} (now {experience}){pending}",
                        tick.0,
                        self.log_name(*creature),
                    )
                }
                CoreEvent::LevelGained {
                    tick,
                    creature,
                    class,
                    level,
                    hit_points,
                    automatic,
                    ..
                } => format!(
                    "t{} {} reaches level {level} in class row {class}, +{hit_points} hit points{}",
                    tick.0,
                    self.log_name(*creature),
                    if *automatic { " (automatic)" } else { "" },
                ),
                CoreEvent::ItemMoved {
                    tick,
                    held_as,
                    from,
                    to,
                    units,
                    ..
                } => {
                    let holder = match to {
                        ItemPlace::Inventory(owner) | ItemPlace::Equipped { owner, .. } => *owner,
                    };
                    format!(
                        "t{} {} x{units}: {} -> {}",
                        tick.0,
                        self.log_item(holder, *held_as),
                        self.log_place(from),
                        self.log_place(to),
                    )
                }
                CoreEvent::ItemEquipped {
                    tick,
                    owner,
                    item,
                    slot,
                    ..
                } => format!(
                    "t{} {} equips {} in slot {slot}",
                    tick.0,
                    self.log_name(*owner),
                    self.log_item(*owner, *item),
                ),
                CoreEvent::ItemUnequipped {
                    tick,
                    owner,
                    held_as,
                    slot,
                    ..
                } => format!(
                    "t{} {} takes off {} (slot {slot})",
                    tick.0,
                    self.log_name(*owner),
                    self.log_item(*owner, *held_as),
                ),
                CoreEvent::ItemUsed {
                    tick,
                    actor,
                    base_item,
                    consumed,
                    ..
                } => format!(
                    "t{} {} uses base item {base_item}{}",
                    tick.0,
                    self.log_name(*actor),
                    if *consumed { " (used up)" } else { "" },
                ),
                CoreEvent::ItemBought {
                    tick,
                    base_item,
                    units,
                    price,
                    credits,
                    ..
                } => format!(
                    "t{} bought base item {base_item} x{units} for {price} (credits {credits})",
                    tick.0
                ),
                CoreEvent::ItemSold {
                    tick,
                    base_item,
                    units,
                    price,
                    credits,
                    ..
                } => format!(
                    "t{} sold base item {base_item} x{units} for {price} (credits {credits})",
                    tick.0
                ),
                CoreEvent::CreditsChanged {
                    tick,
                    credits,
                    delta,
                } => format!("t{} credits {delta:+} (now {credits})", tick.0),
                CoreEvent::JournalUpdated {
                    tick,
                    quest,
                    state,
                    previous,
                    ..
                } => {
                    let what = match (previous, state) {
                        (None, _) => "added",
                        (Some(_), 0) => "removed",
                        _ => "updated",
                    };
                    format!("t{} journal {quest} {what}: state {state}", tick.0)
                }
                CoreEvent::UnlockAttempted {
                    tick,
                    actor,
                    target,
                    method,
                    roll,
                    bonus,
                    dc,
                    success,
                } => {
                    let how = match (method, roll) {
                        (UnlockMethod::Security, Some(r)) => {
                            format!("security d20 {r}+{bonus} vs DC {dc}")
                        }
                        (UnlockMethod::Mine { strength }, Some(r)) => {
                            format!("blast {r}+{bonus}+{strength} vs DC {dc}")
                        }
                        _ => "a key".to_owned(),
                    };
                    format!(
                        "t{} {} tries {}: {how} -> {}",
                        tick.0,
                        self.log_name(*actor),
                        self.log_name(*target),
                        if *success { "opens" } else { "fails" },
                    )
                }
                _ => continue,
            };
            self.combat.push_message(line);
        }
    }

    /// Adds what scripts sent the player (`SendMessageToPC`) to the message log.
    pub(super) fn note_player_messages(&mut self) {
        for text in self.world.take_player_messages() {
            self.combat.push_message(text);
        }
    }

    /// The HUD text: the hit points of everyone who has fought, then the
    /// recent lines. Empty until the first attack.
    #[must_use]
    pub fn combat_text(&self) -> String {
        if self.combat.lines.is_empty() {
            return String::new();
        }
        let mut out = String::from("combat HP:");
        for id in &self.combat.involved {
            if let Some((hp, max)) = self.hp_pair(*id) {
                let _ = write!(out, "  {} {hp}/{max}", self.log_name(*id));
            }
        }
        for line in &self.combat.lines {
            out.push('\n');
            out.push_str(line);
        }
        out
    }

    /// The message log, oldest line first (at most [`MAX_HISTORY`]).
    #[must_use]
    pub fn message_log(&self) -> Vec<String> {
        self.combat.history.iter().cloned().collect()
    }

    /// Counts the lines ever added; a panel that sees it change rebuilds.
    #[must_use]
    pub fn message_log_serial(&self) -> u64 {
        self.combat.serial
    }

    /// Whether a script ended the game (`EndGame`, ADR-0041 amendment 1).
    #[must_use]
    pub fn game_ended(&self) -> bool {
        self.world.game_ended().is_some()
    }

    /// Whether the player character is dead, from the core's pure
    /// [`Query::CharacterStatus`]. False with no player.
    #[must_use]
    pub fn player_dead(&self) -> bool {
        let Some(actor) = self.world.player() else {
            return false;
        };
        self.world
            .query(&[Query::CharacterStatus { actor }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CharacterStatus(status) => status,
                _ => None,
            })
            .is_some_and(|s| !s.alive)
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{CommandId, DeathCause, RejectReason, Tick};

    use super::super::StepperConfig;
    use super::*;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn the_log_keeps_the_latest_lines() {
        let mut log = CombatLog::default();
        for i in 0..MAX_LINES + 5 {
            log.push(format!("line {i}"));
        }
        assert_eq!(log.lines.len(), MAX_LINES);
        assert_eq!(log.lines.front().unwrap(), "line 5");
        // The history keeps them all (it is longer than the HUD's window).
        assert_eq!(log.history.len(), MAX_LINES + 5);
    }

    #[test]
    fn the_history_is_bounded_and_counts_every_line() {
        let mut log = CombatLog::default();
        for i in 0..MAX_HISTORY + 7 {
            log.push_message(format!("m{i}"));
        }
        assert_eq!(log.history.len(), MAX_HISTORY);
        assert_eq!(log.history.front().unwrap(), "m7");
        assert_eq!(log.serial, (MAX_HISTORY + 7) as u64);
        // A message line is not a combat line: the HUD does not show it.
        assert!(log.lines.is_empty());
    }

    #[test]
    fn a_refusal_and_a_credit_change_reach_the_message_log_but_not_the_hud() {
        let mut s = module_stepper();
        let before = s.message_log_serial();
        s.note_message_events(&[
            CoreEvent::CommandResult {
                tick: Tick(3),
                id: CommandId(1),
                outcome: CommandOutcome::Rejected(RejectReason::Unreachable),
            },
            CoreEvent::CreditsChanged {
                tick: Tick(4),
                credits: 12,
                delta: -3,
            },
            // An event the log does not report leaves no line.
            CoreEvent::TargetReached {
                tick: Tick(5),
                entity: EntityId::new(0, 0),
            },
        ]);
        let log = s.message_log();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0], "t3 refused: unreachable");
        assert_eq!(log[1], "t4 credits -3 (now 12)");
        assert_eq!(s.message_log_serial(), before + 2);
        assert_eq!(s.combat_text(), "", "the HUD shows combat lines only");
    }

    #[test]
    fn a_combat_line_is_in_both_the_hud_and_the_message_log() {
        let mut s = module_stepper();
        s.note_combat_events(&[CoreEvent::Died {
            tick: Tick(9),
            entity: EntityId::new(0, 0),
            killer: None,
            cause: DeathCause::Damage,
        }]);
        assert!(s.combat_text().contains("dies"));
        assert!(s.message_log().last().unwrap().contains("dies"));
    }

    #[test]
    fn the_player_is_dead_when_the_core_says_it_is_not_alive() {
        let mut s = module_stepper();
        let player = s.world.player().expect("the synthetic module has a player");
        // The synthetic player has no hit-point data, so it is not dead.
        assert!(!s.player_dead());
        let (_, mut sheet) = s
            .world
            .creature_sheets()
            .into_iter()
            .find(|(id, _)| *id == player)
            .expect("the player has a sheet");
        sheet.max_hit_points = 10;
        sheet.hit_points = 4;
        assert_eq!(s.world.restore_sheets([(player, sheet)]), 0);
        assert!(!s.player_dead(), "4 of 10 hit points is alive");
        assert!(s.world.set_test_hit_points(player, 0));
        assert!(s.player_dead());
        // Back above zero (a revival) it is alive again.
        assert!(s.world.set_test_hit_points(player, 3));
        assert!(!s.player_dead());
    }
}
