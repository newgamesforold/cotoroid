// SPDX-License-Identifier: GPL-3.0-or-later

//! **Tool-only.** Plays a recorded playtest run in the scene
//! (`smoke/run_replay.tscn`): the world gets the recorded commands at their
//! ticks and nothing else, so what the bot went through headlessly can be
//! seen. Nothing in the game calls this.

use std::collections::BTreeMap;

use cotoroid_core::minigame::MinigameStandIn;
use cotoroid_protocol::{Command, CommandId, CoreCommand, DialogueKind};

use super::Stepper;

/// One line of a recording's `commands.jsonl` (`cotoroid-playtest`).
#[derive(serde::Deserialize)]
struct RecordedCommand {
    tick: u64,
    command_id: u64,
    command: CoreCommand,
}

/// The commands of a recorded run by the tick the world has when it gets them.
pub(super) type RecordedRun = BTreeMap<u64, Vec<Command>>;

impl Stepper {
    /// Plays `commands` (the text of a `commands.jsonl`) from now on, under
    /// the host options of a bot run: the dice reseeded where the run did,
    /// minigames won by the stand-in, lines skipped only where the content
    /// lets them.
    ///
    /// # Errors
    /// A line that is not a recorded command.
    pub fn play_recorded_run(
        &mut self,
        commands: &str,
        reseed: Option<u64>,
    ) -> Result<usize, serde_json::Error> {
        // A recording counts the ticks from its start.
        let start = self.world.tick().0;
        let mut run = RecordedRun::new();
        let mut count = 0;
        for line in commands.lines().filter(|l| !l.trim().is_empty()) {
            let c: RecordedCommand = serde_json::from_str(line)?;
            run.entry(start.saturating_add(c.tick))
                .or_default()
                .push(Command::new(CommandId(c.command_id), c.command));
            count += 1;
        }
        if let Some(seed) = reseed {
            self.world.reseed_dice(seed);
        }
        self.set_minigame_stand_in(MinigameStandIn::Win);
        self.set_skip_policy(cotoroid_core::SkipPolicy::Content);
        self.recorded_run = Some(run);
        Ok(count)
    }

    /// Whether the last command is more than five seconds of play behind.
    #[must_use]
    pub fn recorded_run_over(&self) -> bool {
        self.recorded_run
            .as_ref()
            .and_then(|r| r.keys().next_back())
            .is_some_and(|last| self.tick().0 > last + 300)
    }

    /// How many of the commands the core has refused, of the results still kept.
    #[must_use]
    pub fn recorded_run_rejected(&self) -> usize {
        self.results
            .values()
            .filter(|(_, outcome)| {
                matches!(outcome, cotoroid_protocol::CommandOutcome::Rejected(_))
            })
            .count()
    }

    /// The conversation shot on screen in words: module, conversation, node
    /// and entry; empty without a conversation (a bark is none).
    #[must_use]
    pub fn conversation_shot_name(&self) -> String {
        let Some(d) = self.dialogue().filter(|d| d.kind != DialogueKind::Bark) else {
            return String::new();
        };
        let name = self
            .world
            .scripts()
            .and_then(|s| s.dialogue.active.as_ref())
            .map_or("", |c| c.dialogue.as_str());
        format!("{name} {} {}", d.node.0, d.entry)
    }
}
