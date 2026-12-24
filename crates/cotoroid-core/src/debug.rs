// SPDX-License-Identifier: GPL-3.0-or-later

//! Diagnostics a save carries in its debug section (ADR-0059).
//!
//! Nothing here changes an outcome: no rule reads it, and it is outside the
//! snapshot and every hash. [`DebugState`] holds what the debug section adds
//! to the counters the subsystems already keep: the run's history, the
//! refused commands, the recent conversations, the recent commands (when
//! the host asks for them) and an investigation's own entries. The host
//! chooses what a save carries ([`DebugOptions`]); `world_save::debug`
//! writes and reads the section.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cotoroid_protocol::{Command, CommandOutcome, CoreEvent};
use serde::{Deserialize, Serialize};

use crate::world::World;

/// How many run events are kept.
pub const RUN_CAPACITY: usize = 32;
/// How many refusals are kept with their ticks.
pub const REFUSALS_CAPACITY: usize = 16;
/// How many conversations are kept.
pub const DIALOGUES_CAPACITY: usize = 8;
/// How many commands the recent-commands option keeps.
pub const COMMANDS_CAPACITY: usize = 256;
/// The largest custom entry, encoded.
pub const RECORD_MAX_BYTES: usize = 256 * 1024;
/// The largest total of custom entries, encoded.
pub const RECORDS_MAX_BYTES: usize = 1024 * 1024;

/// What a save's debug section carries (ADR-0059 decision 3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DebugCapture {
    /// The small set every save carries.
    #[default]
    Standard,
    /// Every diagnostic, of the current world and every kept one.
    Full,
}

/// The host's debug choices (ADR-0059 decision 5): never saved or restored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugOptions {
    /// What a save carries.
    pub capture: DebugCapture,
    /// Keep the last [`COMMANDS_CAPACITY`] commands, and save them.
    pub recent_commands: bool,
    /// The investigation entries switched on, by name.
    pub records: BTreeSet<String>,
}

/// One event of the run's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunEvent {
    /// The run was restored from a save.
    Restored {
        /// The tick restored.
        tick: u64,
        /// The save's protocol.
        protocol: u32,
        /// The build that wrote the save.
        writer: String,
        /// The save's bare name (never a path; ADR-0059 decision 4), when
        /// the host gave it ([`World::debug_name_restore`]).
        name: Option<String>,
        /// The save's snapshot hash.
        snapshot: String,
        /// Migrated from this protocol, if it was.
        migrated_from: Option<u32>,
        /// Brought forward: each content change, as `kind:name`.
        changes: Vec<String>,
    },
}

/// One refused command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The tick.
    pub tick: u64,
    /// The command's kind.
    pub command: String,
    /// Why it was refused.
    pub reason: String,
}

/// The refused commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusals {
    /// Counts by `(command kind, reason)`.
    pub counts: BTreeMap<(String, String), u64>,
    /// The last [`REFUSALS_CAPACITY`], oldest first.
    pub recent: VecDeque<Refusal>,
}

/// One conversation, as far as it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationRecord {
    /// The conversation's resref.
    pub dialogue: String,
    /// The tag of its owner (empty for a non-entity owner).
    pub owner: String,
    /// Its kind.
    pub kind: String,
    /// The tick it started, or was refused.
    pub started: u64,
    /// The tick it ended.
    pub ended: Option<u64>,
    /// How it ended (or why it was refused).
    pub outcome: Option<String>,
    /// The last entry shown.
    pub last_entry: Option<u32>,
    /// The last reply chosen.
    pub last_reply: Option<u32>,
    /// The id of the conversation (not saved across a restore's identity).
    #[serde(skip)]
    id: Option<cotoroid_protocol::ConversationId>,
}

/// What the debug section adds to the subsystems' counters. Not saved with
/// the world: `world_save::debug` writes it in the debug section.
#[derive(Debug, Clone, Default)]
pub(crate) struct DebugState {
    pub(crate) run: VecDeque<RunEvent>,
    pub(crate) refusals: Refusals,
    pub(crate) dialogues: VecDeque<ConversationRecord>,
    pub(crate) commands: VecDeque<(u64, Command)>,
    pub(crate) records: BTreeMap<String, Vec<u8>>,
    pub(crate) actions: crate::debug_actions::ActionWatch,
}

fn push_capped<T>(list: &mut VecDeque<T>, item: T, capacity: usize) {
    list.push_back(item);
    while list.len() > capacity {
        list.pop_front();
    }
}

/// The variant name of a `Debug` form: `Steer { .. }` is `Steer`.
fn variant_name(debug: &str) -> String {
    debug
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default()
        .to_owned()
}

impl World {
    /// The host's debug choices.
    #[must_use]
    pub fn debug_options(&self) -> &DebugOptions {
        &self.settings.debug
    }

    /// Sets the host's debug choices (ADR-0059 decision 5). Turning recent
    /// commands off forgets the ones kept.
    pub fn set_debug_options(&mut self, options: DebugOptions) {
        if !options.recent_commands {
            self.debug.commands.clear();
        }
        self.settings.debug = options;
    }

    /// Records `value` as the investigation entry `name` (ADR-0059 decision
    /// 3), replacing an earlier one, when the host has switched `name` on.
    /// Returns whether it was recorded: a value over [`RECORD_MAX_BYTES`],
    /// or one that would take the entries over [`RECORDS_MAX_BYTES`], is
    /// not.
    pub fn debug_record<T: Serialize>(&mut self, name: &str, value: &T) -> bool {
        if !self.settings.debug.records.contains(name) {
            return false;
        }
        let Ok(bytes) = cotoroid_save::native::csb::to_vec(value) else {
            return false;
        };
        let others: usize = self
            .debug
            .records
            .iter()
            .filter(|(n, _)| n.as_str() != name)
            .map(|(_, b)| b.len())
            .sum();
        if bytes.len() > RECORD_MAX_BYTES || others + bytes.len() > RECORDS_MAX_BYTES {
            return false;
        }
        self.debug.records.insert(name.to_owned(), bytes);
        true
    }

    /// The investigation entries recorded, by name (encoded).
    #[must_use]
    pub fn debug_records(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.debug.records
    }

    /// The run's history.
    #[must_use]
    pub fn debug_run(&self) -> &VecDeque<RunEvent> {
        &self.debug.run
    }

    /// The refused commands.
    #[must_use]
    pub fn debug_refusals(&self) -> &Refusals {
        &self.debug.refusals
    }

    /// The recent conversations.
    #[must_use]
    pub fn debug_conversations(&self) -> &VecDeque<ConversationRecord> {
        &self.debug.dialogues
    }

    /// The recent commands, with the tick each came in.
    #[must_use]
    pub fn debug_commands(&self) -> &VecDeque<(u64, Command)> {
        &self.debug.commands
    }

    /// Names the save the run was last restored from in its history: the
    /// bare name (a path is cut to its file stem, ADR-0059 decision 4).
    pub fn debug_name_restore(&mut self, save: &str) {
        let stem = std::path::Path::new(save)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        if let Some(RunEvent::Restored { name, .. }) = self.debug.run.back_mut() {
            *name = Some(stem);
        }
    }

    pub(crate) fn debug_note_run(&mut self, event: RunEvent) {
        push_capped(&mut self.debug.run, event, RUN_CAPACITY);
    }

    /// Records what a step's commands and events say (end of a step).
    pub(crate) fn debug_observe(&mut self, commands: &[Command]) {
        let tick = self.tick.0;
        self.debug_actions_sweep();
        if self.settings.debug.recent_commands {
            for c in commands {
                push_capped(
                    &mut self.debug.commands,
                    (tick, c.clone()),
                    COMMANDS_CAPACITY,
                );
            }
        }
        let mut seen = Vec::new();
        for e in &self.out {
            match e {
                CoreEvent::CommandResult {
                    id,
                    outcome: CommandOutcome::Rejected(reason),
                    ..
                } => {
                    let command = commands
                        .iter()
                        .find(|c| c.id == *id)
                        .map(|c| variant_name(&format!("{:?}", c.body)))
                        .unwrap_or_default();
                    seen.push(Refusal {
                        tick,
                        command,
                        reason: variant_name(&format!("{reason:?}")),
                    });
                }
                CoreEvent::DialogueStarted {
                    conversation,
                    dialogue,
                    owner,
                    kind,
                    ..
                } => {
                    let owner = self
                        .script
                        .as_deref()
                        .and_then(|s| s.obj(*owner))
                        .map(|o| o.tag.clone())
                        .unwrap_or_default();
                    push_capped(
                        &mut self.debug.dialogues,
                        ConversationRecord {
                            dialogue: dialogue.clone(),
                            owner,
                            kind: variant_name(&format!("{kind:?}")),
                            started: tick,
                            ended: None,
                            outcome: None,
                            last_entry: None,
                            last_reply: None,
                            id: Some(*conversation),
                        },
                        DIALOGUES_CAPACITY,
                    );
                }
                CoreEvent::DialogueStartRefused {
                    dialogue, reason, ..
                } => push_capped(
                    &mut self.debug.dialogues,
                    ConversationRecord {
                        dialogue: dialogue.clone(),
                        owner: String::new(),
                        kind: String::new(),
                        started: tick,
                        ended: Some(tick),
                        outcome: Some(format!("refused:{}", variant_name(&format!("{reason:?}")))),
                        last_entry: None,
                        last_reply: None,
                        id: None,
                    },
                    DIALOGUES_CAPACITY,
                ),
                CoreEvent::DialogueNodeEntered {
                    conversation,
                    entry,
                    ..
                } => {
                    if let Some(r) = self
                        .debug
                        .dialogues
                        .iter_mut()
                        .rev()
                        .find(|r| r.id == Some(*conversation))
                    {
                        r.last_entry = Some(*entry);
                    }
                }
                CoreEvent::DialogueReplyChosen {
                    conversation,
                    reply,
                    ..
                } => {
                    if let Some(r) = self
                        .debug
                        .dialogues
                        .iter_mut()
                        .rev()
                        .find(|r| r.id == Some(*conversation))
                    {
                        r.last_reply = Some(*reply);
                    }
                }
                CoreEvent::DialogueEnded {
                    conversation,
                    reason,
                    ..
                } => {
                    if let Some(r) = self
                        .debug
                        .dialogues
                        .iter_mut()
                        .rev()
                        .find(|r| r.id == Some(*conversation))
                    {
                        r.ended = Some(tick);
                        r.outcome = Some(variant_name(&format!("{reason:?}")));
                    }
                }
                _ => {}
            }
        }
        for r in seen {
            *self
                .debug
                .refusals
                .counts
                .entry((r.command.clone(), r.reason.clone()))
                .or_default() += 1;
            push_capped(&mut self.debug.refusals.recent, r, REFUSALS_CAPACITY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_names_drop_the_fields() {
        assert_eq!(variant_name("Steer { x: 1 }"), "Steer");
        assert_eq!(variant_name("NotWhilePaused"), "NotWhilePaused");
        assert_eq!(variant_name("Invalid(\"x\")"), "Invalid");
    }

    #[test]
    fn lists_keep_their_newest_items() {
        let mut l = VecDeque::new();
        for i in 0..10 {
            push_capped(&mut l, i, 3);
        }
        assert_eq!(l, VecDeque::from(vec![7, 8, 9]));
    }
}
