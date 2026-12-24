// SPDX-License-Identifier: GPL-3.0-or-later

//! Replay helpers: a deterministic synthetic command script, a run harness and
//! the determinism hash used by tests and the CLI.
//!
//! # Hash scheme
//!
//! `determinism_hash` is SHA-256 over the ASCII prefix
//! `cotoroid-determinism-v1\n` followed by the `serde_json` encoding of the
//! two-element array `[events, snapshot]`. The snapshot's `party_intents` (ADR-0056
//! decision 13, presentation only) are left out. `serde_json` over `Vec`, structs and
//! enums is deterministic (field order is declaration order; there are no maps
//! in the protocol types). The result is lowercase hex.

use std::fmt::Write as _;

use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, ConversationId, CoreCommand, CoreEvent, DialogueNodeId,
    DialoguePhase, DialogueView, EntityId, Facing, Gait, Position, WorldSnapshot,
};
use sha2::{Digest, Sha256};

use crate::CoreError;
use crate::world::{MAX_ABS_COORD_MM, SYNTHETIC_ENTITY, World};

const HASH_DOMAIN: &[u8] = b"cotoroid-determinism-v1\n";

/// Hashes an event stream plus a snapshot. See the module docs for the scheme.
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if JSON encoding fails (not expected for
/// protocol types).
pub fn determinism_hash(
    events: &[CoreEvent],
    snapshot: &WorldSnapshot,
) -> Result<String, CoreError> {
    // (ADR-0056 decision 13) The companions' intents are presentation, read
    // from their queues: never part of the hash.
    let encoded = if snapshot.party_intents.is_empty() {
        serde_json::to_vec(&(events, snapshot))?
    } else {
        let mut plain = snapshot.clone();
        plain.party_intents.clear();
        serde_json::to_vec(&(events, &plain))?
    };
    let mut hasher = Sha256::new();
    hasher.update(HASH_DOMAIN);
    hasher.update(&encoded);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// The determinism hash with `protocol_version` set to 0 (ADR-0049 decision 13):
/// the same scheme as [`determinism_hash`] over the same events and snapshot,
/// so it stays equal across a protocol bump that changes nothing else. It is a
/// comparison aid, not a second contract; the ordinary hash is what runs print.
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if JSON encoding fails (not expected for
/// protocol types).
pub fn version_neutral_hash(
    events: &[CoreEvent],
    snapshot: &WorldSnapshot,
) -> Result<String, CoreError> {
    let mut neutral = snapshot.clone();
    neutral.protocol_version = 0;
    determinism_hash(events, &neutral)
}

/// The id [`synthetic_script`] gives the command at `index` of the batch of
/// `tick`: `tick * 16 + index` (a batch has at most 16 commands), so ids
/// increase through a run.
#[must_use]
pub fn synthetic_command_id(tick: u64, index: usize) -> CommandId {
    CommandId(
        tick.saturating_mul(16)
            .saturating_add(u64::try_from(index).unwrap_or(15)),
    )
}

/// A pure function of the tick number (no RNG, no state): the command script
/// used by the synthetic scenario. Mixes valid moves, steers, waits and
/// invalid commands so rejection, supersession and steer-stop paths are
/// exercised during replays. Ids come from [`synthetic_command_id`].
#[must_use]
pub fn synthetic_script(tick: u64) -> Vec<Command> {
    let mut commands = Vec::new();
    if tick.is_multiple_of(3) {
        commands.push(CoreCommand::Wait);
    }
    if tick.is_multiple_of(211) {
        // Deterministic pseudo-position derived arithmetically from the tick.
        let t = i64::try_from(tick % 100_000).unwrap_or(0);
        let x = (t * 7_919) % 20_000 - 10_000;
        let y = (t * 104_729) % 20_000 - 10_000;
        commands.push(CoreCommand::MoveIntent {
            entity: SYNTHETIC_ENTITY,
            target: Position::new(x, y, 0),
        });
    }
    if tick.is_multiple_of(397) {
        commands.push(CoreCommand::MoveIntent {
            entity: EntityId::new(42, 0),
            target: Position::new(0, 0, 0),
        });
    }
    if tick.is_multiple_of(599) {
        commands.push(CoreCommand::MoveIntent {
            entity: SYNTHETIC_ENTITY,
            target: Position::new(MAX_ABS_COORD_MM + 1, 0, 0),
        });
    }
    if tick % 307 == 100 {
        // A steer whose heading comes from the tick, superseded by a second
        // one in the same batch; a later `MoveIntent` (every 211 ticks) or
        // the stop below ends it.
        let heading = Facing(u16::try_from((tick * 2_654) % 65_536).unwrap_or(0));
        let steer = |heading: Facing, gait: Gait| CoreCommand::Steer {
            actor: SYNTHETIC_ENTITY,
            heading,
            gait,
        };
        commands.push(steer(heading, Gait::Walk));
        commands.push(steer(Facing(heading.0.wrapping_add(9_000)), Gait::Run));
    }
    if tick % 307 == 160 {
        commands.push(CoreCommand::Steer {
            actor: SYNTHETIC_ENTITY,
            heading: Facing(0),
            gait: Gait::Stop,
        });
    }
    if tick.is_multiple_of(503) {
        commands.push(CoreCommand::Steer {
            actor: EntityId::new(42, 0),
            heading: Facing(0),
            gait: Gait::Run,
        });
    }
    commands
        .into_iter()
        .enumerate()
        .map(|(i, body)| Command::new(synthetic_command_id(tick, i), body))
        .collect()
}

/// Everything produced by running a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// Every event, in order, across the whole run.
    pub events: Vec<CoreEvent>,
    /// Snapshot after the final tick.
    pub snapshot: WorldSnapshot,
    /// Determinism hash of `events` + `snapshot`.
    pub hash: String,
}

/// Runs `World::synthetic(seed)` for `ticks` ticks using [`synthetic_script`].
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_synthetic(seed: u64, ticks: u64) -> Result<RunReport, CoreError> {
    let mut world = World::synthetic(seed);
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=ticks {
        let (step_events, step_snapshot) = world.step(&synthetic_script(tick));
        events.extend(step_events);
        snapshot = step_snapshot;
    }
    let hash = determinism_hash(&events, &snapshot)?;
    Ok(RunReport {
        events,
        snapshot,
        hash,
    })
}

/// A command to hand to the core at a given tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledCommand {
    /// The tick whose `step` receives the command (1 is the first step).
    pub tick: u64,
    /// The command's id (ADR-0013 decision 1).
    pub id: CommandId,
    /// The command.
    pub command: CoreCommand,
}

impl ScheduledCommand {
    /// The command envelope.
    #[must_use]
    pub fn envelope(&self) -> Command {
        Command::new(self.id, self.command.clone())
    }
}

/// Gives scheduled commands ids in list order, starting at `first`: the
/// deterministic numbering tools use for a command script.
pub fn number_commands(script: &mut [ScheduledCommand], first: u64) {
    for (i, c) in script.iter_mut().enumerate() {
        c.id = CommandId(first.saturating_add(u64::try_from(i).unwrap_or(u64::MAX)));
    }
}

/// Runs `world` for `ticks` ticks, handing each step the scheduled commands
/// of its tick in list order, and hashes every event plus the final
/// snapshot. This is the pure-Rust reference a frontend run is compared with.
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_scheduled(
    world: World,
    script: &[ScheduledCommand],
    ticks: u64,
) -> Result<RunReport, CoreError> {
    run_scheduled_keep(world, script, ticks).map(|(report, _)| report)
}

/// [`run_scheduled`], also returning the world after the last tick (for
/// tools that read its counters, such as the script statistics).
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_scheduled_keep(
    mut world: World,
    script: &[ScheduledCommand],
    ticks: u64,
) -> Result<(RunReport, World), CoreError> {
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=ticks {
        let commands: Vec<Command> = script
            .iter()
            .filter(|c| c.tick == tick)
            .map(ScheduledCommand::envelope)
            .collect();
        let (step_events, step_snapshot) = world.step(&commands);
        events.extend(step_events);
        snapshot = step_snapshot;
    }
    let hash = determinism_hash(&events, &snapshot)?;
    Ok((
        RunReport {
            events,
            snapshot,
            hash,
        },
        world,
    ))
}

/// How [`run_with_dialogue`] answers conversations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialoguePlan {
    /// The reply index (0 is the first offered reply) for each reply prompt
    /// in order: prompt `k` takes `choices[k]` when it is below the number
    /// of offered replies, else the first reply. Prompts beyond the list
    /// take the first reply.
    pub choices: Vec<u32>,
}

/// The nodes the driver answered in the conversation that is open now. A node
/// id is only unique within one conversation, so an answered node of an
/// earlier conversation (or of an earlier run of the same one) must not hide
/// the same id in a later one: the record is dropped when the conversation
/// ends or another one is in the snapshot.
#[derive(Debug, Default, Clone)]
pub(crate) struct AnsweredHere {
    conversation: Option<ConversationId>,
    nodes: Vec<DialogueNodeId>,
}

impl AnsweredHere {
    /// Forgets the record unless `dialogue` is the conversation it is for.
    pub(crate) fn sync(&mut self, dialogue: Option<&DialogueView>) {
        if self.conversation != dialogue.map(|d| d.conversation) {
            self.conversation = None;
            self.nodes.clear();
        }
    }

    /// Whether `node` was answered in the open conversation.
    pub(crate) fn has(&self, node: DialogueNodeId) -> bool {
        self.nodes.contains(&node)
    }

    /// Records an answered node of `conversation`.
    pub(crate) fn push(&mut self, conversation: ConversationId, node: DialogueNodeId) {
        if self.conversation != Some(conversation) {
            self.conversation = Some(conversation);
            self.nodes.clear();
        }
        self.nodes.push(node);
    }
}

/// One reply prompt the driver answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnsweredPrompt {
    /// The node answered.
    pub node: DialogueNodeId,
    /// Replies offered.
    pub offered: usize,
    /// The index chosen.
    pub chosen: u32,
    /// The tick of the `SelectReply`.
    pub tick: u64,
}

/// [`run_scheduled_keep`] that also answers every reply prompt: when the
/// snapshot after tick `t` awaits a reply to a node, the leader's
/// `SelectReply` for that node is handed to tick `t + 1`, after that
/// tick's scripted commands, with the next id from `first_id` on. A
/// refused reply is sent again in the next tick. The generated commands are
/// returned, so a frontend can replay the same script (`--reply` words).
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_with_dialogue(
    world: World,
    script: &[ScheduledCommand],
    ticks: u64,
    plan: &DialoguePlan,
    first_id: u64,
) -> Result<(RunReport, World, Vec<ScheduledCommand>, Vec<AnsweredPrompt>), CoreError> {
    let run = run_with_dialogue_driven(world, script, ticks, plan, first_id, &mut |_, _, _| {
        Vec::new()
    })?;
    Ok((run.report, run.world, run.replies, run.prompts))
}

/// A frontend-side driver of [`run_with_dialogue_driven`]: called once per
/// tick, before the step, with the tick, the world and the snapshot after
/// the previous tick (the snapshot a frontend would have). It returns the
/// commands a player would send now (a held steering key, say).
pub type Driver<'a> = dyn FnMut(u64, &World, &WorldSnapshot) -> Vec<CoreCommand> + 'a;

/// What [`run_with_dialogue_driven`] produced.
#[derive(Debug)]
pub struct DrivenRun {
    /// Events, final snapshot and hash.
    pub report: RunReport,
    /// The world after the last tick.
    pub world: World,
    /// The `SelectReply` commands that answered prompts, with the ids they
    /// were sent with.
    pub replies: Vec<ScheduledCommand>,
    /// The commands the driver produced, with the ids they were sent with.
    pub driven: Vec<ScheduledCommand>,
    /// The prompts answered.
    pub prompts: Vec<AnsweredPrompt>,
}

/// [`run_with_dialogue`] with a driver (ADR-0012 amendment 4: steering
/// combined with dialogue replies). Within a tick the commands reach the
/// core in this order: the script's commands up to its first `Interact`,
/// the driver's, the script's `Interact`s, then the reply. The driver's and
/// the reply's commands take ids from `first_id` on, in the order sent, so
/// the schedules merge in tick order; the caller can renumber them and run
/// the lists as a plain script to get the same run again.
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_with_dialogue_driven(
    world: World,
    script: &[ScheduledCommand],
    ticks: u64,
    plan: &DialoguePlan,
    first_id: u64,
    driver: &mut Driver<'_>,
) -> Result<DrivenRun, CoreError> {
    run_with_dialogue_forced(world, script, ticks, plan, first_id, driver, &[])
}

/// [`run_with_dialogue_driven`] that also forces transitions
/// ([`crate::transition::ForcedTransition`]): each is requested just before its
/// tick's step.
///
/// # Errors
///
/// Returns [`CoreError::Serialize`] if hashing fails.
pub fn run_with_dialogue_forced(
    mut world: World,
    script: &[ScheduledCommand],
    ticks: u64,
    plan: &DialoguePlan,
    first_id: u64,
    driver: &mut Driver<'_>,
    forced: &[crate::transition::ForcedTransition],
) -> Result<DrivenRun, CoreError> {
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    let mut generated: Vec<ScheduledCommand> = Vec::new();
    let mut driven: Vec<ScheduledCommand> = Vec::new();
    let mut prompts: Vec<AnsweredPrompt> = Vec::new();
    let mut next_id = first_id;
    // The reply sent in the previous tick, waiting for its result.
    let mut in_flight: Option<(CommandId, AnsweredPrompt)> = None;
    let mut in_flight_conversation: Option<ConversationId> = None;
    let mut answered_here = AnsweredHere::default();
    for tick in 1..=ticks {
        for f in forced.iter().filter(|f| f.tick == tick) {
            world.force_transition(&f.module, &f.waypoint);
        }
        let scripted: Vec<&ScheduledCommand> = script.iter().filter(|c| c.tick == tick).collect();
        let split = scripted
            .iter()
            .position(|c| matches!(c.command, CoreCommand::Interact { .. }))
            .unwrap_or(scripted.len());
        let mut commands: Vec<Command> = Vec::new();
        commands.extend(scripted[..split].iter().map(|c| c.envelope()));
        for body in driver(tick, &world, &snapshot) {
            let id = CommandId(next_id);
            next_id = next_id.saturating_add(1);
            driven.push(ScheduledCommand {
                tick,
                id,
                command: body.clone(),
            });
            commands.push(Command::new(id, body));
        }
        commands.extend(scripted[split..].iter().map(|c| c.envelope()));
        answered_here.sync(snapshot.dialogue.as_ref());
        let awaiting = snapshot
            .dialogue
            .as_ref()
            .filter(|d| d.phase == DialoguePhase::AwaitingReply && !answered_here.has(d.node));
        if let (Some(d), Some(actor), None) = (awaiting, snapshot.control.leader, &in_flight) {
            in_flight_conversation = Some(d.conversation);
            let k = prompts.len();
            let offered = d.replies.len();
            let wanted = plan.choices.get(k).copied().unwrap_or(0);
            let chosen = if (wanted as usize) < offered {
                wanted
            } else {
                0
            };
            let id = CommandId(next_id);
            next_id = next_id.saturating_add(1);
            let body = CoreCommand::SelectReply {
                actor,
                node: d.node,
                reply: chosen,
            };
            generated.push(ScheduledCommand {
                tick,
                id,
                command: body.clone(),
            });
            commands.push(Command::new(id, body));
            in_flight = Some((
                id,
                AnsweredPrompt {
                    node: d.node,
                    offered,
                    chosen,
                    tick,
                },
            ));
        }
        let (step_events, step_snapshot) = world.step(&commands);
        if let Some((id, prompt)) = in_flight.take() {
            let accepted = step_events.iter().any(|e| {
                matches!(e, CoreEvent::CommandResult { id: i, outcome: CommandOutcome::Accepted { .. }, .. } if *i == id)
            });
            if accepted {
                if let Some(c) = in_flight_conversation {
                    answered_here.push(c, prompt.node);
                }
                prompts.push(prompt);
            }
        }
        events.extend(step_events);
        snapshot = step_snapshot;
    }
    let hash = determinism_hash(&events, &snapshot)?;
    Ok(DrivenRun {
        report: RunReport {
            events,
            snapshot,
            hash,
        },
        world,
        replies: generated,
        driven,
        prompts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_64_lowercase_hex_chars() {
        let report = run_synthetic(1, 10).unwrap();
        assert_eq!(report.hash.len(), 64);
        assert!(
            report
                .hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    #[test]
    fn neutral_hash_ignores_only_the_version() {
        let report = run_synthetic(5, 200).unwrap();
        let neutral = version_neutral_hash(&report.events, &report.snapshot).unwrap();
        assert_ne!(neutral, report.hash, "the ordinary hash covers the version");
        let mut other = report.snapshot.clone();
        other.protocol_version = report.snapshot.protocol_version + 1;
        assert_ne!(
            determinism_hash(&report.events, &other).unwrap(),
            report.hash
        );
        assert_eq!(
            version_neutral_hash(&report.events, &other).unwrap(),
            neutral,
            "only the version differs"
        );
        // Any other change still moves it.
        let mut moved = report.snapshot.clone();
        moved.tick = cotoroid_protocol::Tick(moved.tick.0 + 1);
        assert_ne!(
            version_neutral_hash(&report.events, &moved).unwrap(),
            neutral
        );
        assert_ne!(
            version_neutral_hash(&[], &report.snapshot).unwrap(),
            neutral
        );
    }

    #[test]
    fn run_is_repeatable() {
        assert_eq!(
            run_synthetic(5, 200).unwrap(),
            run_synthetic(5, 200).unwrap()
        );
    }

    #[test]
    fn script_is_a_pure_function_of_tick() {
        for tick in 0..1_000 {
            assert_eq!(synthetic_script(tick), synthetic_script(tick));
        }
    }

    #[test]
    fn zero_ticks_yields_initial_snapshot() {
        let report = run_synthetic(3, 0).unwrap();
        assert!(report.events.is_empty());
        assert_eq!(report.snapshot, World::synthetic(3).snapshot());
    }

    fn view(conversation: u64, node: u64) -> DialogueView {
        DialogueView {
            conversation: ConversationId(conversation),
            kind: cotoroid_protocol::DialogueKind::Computer,
            owner: cotoroid_protocol::ScriptObject::Area,
            speaker: None,
            listener: None,
            node: DialogueNodeId(node),
            entry: 0,
            text: cotoroid_protocol::DialogueText::default(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            replies: Vec::new(),
            phase: DialoguePhase::AwaitingReply,
            paused: false,
            skippable: false,
            staging: None,
            active_camera: None,
            hides_held_items: false,
            hides_head_gear: false,
        }
    }

    #[test]
    fn an_answered_node_stays_answered_while_its_conversation_is_open() {
        let mut here = AnsweredHere::default();
        let v = view(1, 6);
        here.sync(Some(&v));
        assert!(!here.has(DialogueNodeId(6)));
        here.push(ConversationId(1), DialogueNodeId(6));
        here.sync(Some(&v));
        assert!(here.has(DialogueNodeId(6)));
        assert!(!here.has(DialogueNodeId(7)));
    }

    #[test]
    fn the_same_node_id_is_open_again_in_a_later_conversation() {
        // A module change restarts the node counter: the conversation that
        // follows a finished one meets the same node ids again.
        let mut here = AnsweredHere::default();
        here.push(ConversationId(1), DialogueNodeId(6));
        // The conversation ends: the snapshot has none.
        here.sync(None);
        assert!(!here.has(DialogueNodeId(6)));
        // Another conversation that numbers its nodes from the same start.
        here.sync(Some(&view(1, 6)));
        assert!(!here.has(DialogueNodeId(6)));
    }

    #[test]
    fn another_conversation_in_the_snapshot_drops_the_record() {
        let mut here = AnsweredHere::default();
        here.push(ConversationId(1), DialogueNodeId(6));
        here.sync(Some(&view(2, 6)));
        assert!(!here.has(DialogueNodeId(6)));
    }
}
