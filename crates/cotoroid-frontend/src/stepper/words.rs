// SPDX-License-Identifier: GPL-3.0-or-later

//! Entity words of verification scripts that name an entity which does not
//! exist yet (protocol v19 check), and the automatic level-up
//! policy.
//!
//! `cotoroid-cli module run` names entities by `#N`. An entity of the loaded
//! module has a frontend index (the descriptor index, the `N` of the headless
//! words). One a script makes later (a party member that joins, a creature a
//! script creates) has none at load time, and the CLI keeps its word until the
//! command's tick (`module_deferred.rs`) or uses the raw handle (`--set-leader
//! 7950:#261`, `--interact 8050:#32@#261`). The headless Godot words say the
//! same with a `#`: `N` is a frontend index, `#N` is the entity handle with
//! generation 0. The core refuses a handle that names nothing at the tick
//! (`unknown_entity`), exactly as it refuses any command on a missing entity.
//!
//! Nothing here decides an outcome: the words only build the same commands the
//! CLI builds.

use cotoroid_core::LevelUpPolicy;
use cotoroid_protocol::{CommandId, CoreCommand, EntityId, QueueMode};

use super::{InteractError, LeaderError, Stepper};

/// An entity named by a verification word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityWord {
    /// `N`: a frontend entity index (the descriptor index of the loaded
    /// module, or the next index of an entity made at run time).
    Index(usize),
    /// `#N`: the entity handle with index `N` and generation 0, resolved by
    /// the core at the command's tick.
    Handle(u32),
}

impl EntityWord {
    /// Parses `N` or `#N`; `None` for anything else (empty, negative, text).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim();
        match t.strip_prefix('#') {
            Some(digits) => digits.parse::<u32>().ok().map(Self::Handle),
            None => t.parse::<usize>().ok().map(Self::Index),
        }
    }
}

impl Stepper {
    /// The entity a word names: a frontend index must exist now, a handle is
    /// taken as it is.
    fn resolve_word(&self, word: EntityWord) -> Option<EntityId> {
        match word {
            EntityWord::Index(i) => self.slots.get(i).copied(),
            EntityWord::Handle(h) => Some(EntityId::new(h, 0)),
        }
    }

    fn queue_of(append: bool) -> QueueMode {
        if append {
            QueueMode::Append
        } else {
            QueueMode::Replace
        }
    }

    /// Schedules an `Interact` with `target` at core tick `tick`, by `actor`
    /// (the leader when `None`): `cotoroid-cli module run --interact
    /// TICK:TARGET[:append][@ACTOR]`. Ids continue in call order.
    ///
    /// # Errors
    ///
    /// A frontend index that names no entity, or no leader to act.
    pub fn schedule_interact_word(
        &mut self,
        tick: u64,
        target: EntityWord,
        append: bool,
        actor: Option<EntityWord>,
    ) -> Result<CommandId, InteractError> {
        let target = self
            .resolve_word(target)
            .ok_or(InteractError::UnknownEntity)?;
        let actor = match actor {
            Some(a) => self.resolve_word(a).ok_or(InteractError::UnknownEntity)?,
            None => self.current.control.leader.ok_or(InteractError::NoLeader)?,
        };
        Ok(self.schedule_command(
            tick,
            CoreCommand::Interact {
                actor,
                target,
                queue: Self::queue_of(append),
            },
        ))
    }

    /// Schedules an `Attack` of the leader on `target` at core tick `tick`:
    /// `cotoroid-cli module run --attack TICK:#LEADER:TARGET[:append]`.
    ///
    /// # Errors
    ///
    /// A frontend index that names no entity, or no leader.
    pub fn schedule_attack_word(
        &mut self,
        tick: u64,
        target: EntityWord,
        append: bool,
    ) -> Result<CommandId, InteractError> {
        let target = self
            .resolve_word(target)
            .ok_or(InteractError::UnknownEntity)?;
        let actor = self.current.control.leader.ok_or(InteractError::NoLeader)?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::Attack {
                actor,
                target,
                queue: Self::queue_of(append),
            },
        ))
    }

    /// Schedules a `SetLeader` for `target` at core tick `tick`:
    /// `cotoroid-cli module run --set-leader TICK:TARGET`.
    ///
    /// # Errors
    ///
    /// A frontend index that names no entity.
    pub fn schedule_set_leader_word(
        &mut self,
        tick: u64,
        target: EntityWord,
    ) -> Result<CommandId, LeaderError> {
        let actor = self
            .resolve_word(target)
            .ok_or(LeaderError::UnknownEntity)?;
        Ok(self.schedule_command(tick, CoreCommand::SetLeader { actor }))
    }

    /// Turns the automatic level-up policy on or off (ADR-0026 amendment 1):
    /// on, every pending level of the player is taken at the end of its tick
    /// with the documented automatic picks, as `cotoroid-cli module run
    /// --level-up auto` does. A run setting of the world (it is not a
    /// command); set it before the first tick.
    pub fn set_level_up_automatic(&mut self, on: bool) {
        self.world.set_level_up_policy(if on {
            LevelUpPolicy::Automatic
        } else {
            LevelUpPolicy::Manual
        });
    }

    /// Whether the automatic level-up policy is on.
    #[must_use]
    pub fn level_up_automatic(&self) -> bool {
        self.world.level_up_policy() == LevelUpPolicy::Automatic
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{CommandOutcome, RejectReason};

    use super::super::StepperConfig;
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(
            loaded.world,
            StepperConfig {
                record: true,
                ..StepperConfig::new(0)
            },
        )
    }

    #[test]
    fn a_word_is_an_index_or_a_handle() {
        assert_eq!(EntityWord::parse("42"), Some(EntityWord::Index(42)));
        assert_eq!(EntityWord::parse(" #261 "), Some(EntityWord::Handle(261)));
        for bad in [
            "",
            "#",
            "x",
            "#x",
            "-1",
            "#-1",
            "4294967296x",
            "#4294967296",
        ] {
            assert_eq!(EntityWord::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_index_must_exist_a_handle_may_come_later() {
        let mut s = stepper();
        let beyond = s.entity_count();
        assert_eq!(
            s.schedule_attack_word(5, EntityWord::Index(beyond), false),
            Err(InteractError::UnknownEntity)
        );
        assert_eq!(
            s.schedule_set_leader_word(5, EntityWord::Index(beyond)),
            Err(LeaderError::UnknownEntity)
        );
        assert!(s.schedule.is_empty(), "a refused word schedules nothing");
        let a = s
            .schedule_attack_word(5, EntityWord::Handle(9_000), false)
            .unwrap();
        let b = s
            .schedule_interact_word(
                6,
                EntityWord::Index(1),
                true,
                Some(EntityWord::Handle(9_001)),
            )
            .unwrap();
        let c = s
            .schedule_set_leader_word(7, EntityWord::Handle(9_001))
            .unwrap();
        assert_eq!((a.0, b.0, c.0), (1, 2, 3));
        let target = s.slots[1];
        assert_eq!(
            s.schedule[0].command,
            CoreCommand::Attack {
                actor: s.leader().unwrap(),
                target: EntityId::new(9_000, 0),
                queue: QueueMode::Replace,
            }
        );
        assert_eq!(
            s.schedule[1].command,
            CoreCommand::Interact {
                actor: EntityId::new(9_001, 0),
                target,
                queue: QueueMode::Append,
            }
        );
    }

    #[test]
    fn the_core_refuses_a_handle_that_names_nothing() {
        let mut s = stepper();
        let id = s
            .schedule_attack_word(2, EntityWord::Handle(9_000), false)
            .unwrap();
        for _ in 0..4 {
            s.advance(DT);
        }
        let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
            panic!("{:?}", s.result(id))
        };
        // The synthetic world has no combat; any refusal shows the core decided.
        assert!(
            matches!(
                reason,
                RejectReason::UnsupportedCommand
                    | RejectReason::UnknownEntity
                    | RejectReason::UnknownTarget
            ),
            "{reason:?}"
        );
    }

    #[test]
    fn a_reply_by_the_leader_is_sent_as_the_leader_of_its_tick() {
        let mut s = stepper();
        let leader = s.leader().unwrap();
        let id = s.schedule_reply_by_leader(3, 7, 0);
        let other = s.schedule_reply_by_leader(5, 8, 1);
        assert_eq!((id.0, other.0), (1, 2));
        for _ in 0..6 {
            s.advance(DT);
        }
        // Sent in its tick, as the leader, in the order of the ids.
        let sent: Vec<(u64, CoreCommand)> = s
            .command_log()
            .iter()
            .flat_map(|(t, cs)| cs.iter().map(move |c| (t.0, c.body.clone())))
            .collect();
        assert_eq!(
            sent,
            vec![
                (
                    3,
                    CoreCommand::SelectReply {
                        actor: leader,
                        node: cotoroid_protocol::DialogueNodeId(7),
                        reply: 0
                    }
                ),
                (
                    5,
                    CoreCommand::SelectReply {
                        actor: leader,
                        node: cotoroid_protocol::DialogueNodeId(8),
                        reply: 1
                    }
                ),
            ]
        );
        // The core decided: there is no conversation.
        assert!(matches!(
            s.result(id).map(|r| r.1),
            Some(CommandOutcome::Rejected(_))
        ));
    }

    #[test]
    fn the_level_up_policy_is_a_run_setting() {
        let mut s = stepper();
        assert!(!s.level_up_automatic());
        s.set_level_up_automatic(true);
        assert!(s.level_up_automatic());
        s.set_level_up_automatic(false);
        assert!(!s.level_up_automatic());
    }
}
