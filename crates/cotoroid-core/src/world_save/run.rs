// SPDX-License-Identifier: GPL-3.0-or-later

//! A headless run that can stop and resume (ADR-0031 decision 6): the
//! command script and the reply plan of [`crate::run_with_dialogue_forced`]
//! from any tick, with the reply driver's state ([`DriverState`]) kept in
//! the save, an observer after every tick (where a tool saves), and the
//! per-tick snapshot hashes the invariant compares.
//!
//! From a world at tick 0 the run is the same as
//! [`crate::run_with_dialogue_forced`] without a frontend driver (with a
//! plan) or [`crate::transition::run_scheduled_forced`] (without one):
//! commands reach the core in the same order with the same ids
//! (`resumable_run_from_zero_equals_the_existing_runners`).

use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, DialogueNodeId, DialoguePhase,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::replay::{AnsweredPrompt, DialoguePlan, RunReport, ScheduledCommand, determinism_hash};
use crate::transition::ForcedTransition;
use crate::world::World;

/// One reply prompt a driver answered (a serde copy of
/// [`AnsweredPrompt`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptRecord {
    /// The node answered.
    pub node: DialogueNodeId,
    /// Replies offered.
    pub offered: usize,
    /// The index chosen.
    pub chosen: u32,
    /// The tick of the `SelectReply`.
    pub tick: u64,
}

impl From<&AnsweredPrompt> for PromptRecord {
    fn from(p: &AnsweredPrompt) -> Self {
        Self {
            node: p.node,
            offered: p.offered,
            chosen: p.chosen,
            tick: p.tick,
        }
    }
}

impl From<&PromptRecord> for AnsweredPrompt {
    fn from(p: &PromptRecord) -> Self {
        Self {
            node: p.node,
            offered: p.offered,
            chosen: p.chosen,
            tick: p.tick,
        }
    }
}

/// The state of a headless reply driver between two ticks: the next
/// command id it hands out and the prompts it answered (a node answered
/// once is not answered again). Saved with the world so a resumed run sends
/// the same replies with the same ids.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverState {
    /// The id the next generated command takes.
    pub next_id: u64,
    /// The prompts answered, in order.
    pub prompts: Vec<PromptRecord>,
    /// The ticks and ids of the scripted commands still to be sent when the
    /// save was made, in script order (see [`continue_script_ids`]). Empty
    /// in a save that has none, and then not encoded at all, so a save made
    /// before this field existed decodes and re-encodes to the same bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub script: Vec<ScriptMark>,
}

/// A scripted command the run had still to send when a save was made: its
/// tick and the id the uninterrupted run sends it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptMark {
    /// The tick the command is scheduled at.
    pub tick: u64,
    /// The command id.
    pub id: u64,
}

/// Whether a resumed run's scripted commands took the ids of the save's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptIds {
    /// Every future command takes the id the uninterrupted run gave it.
    Followed,
    /// The future commands are not those the save's run had (`given` of
    /// them against `saved` marks, or other ticks); they keep the ids they
    /// came with, and the run's hash is then not the save's resume check.
    Differs {
        /// The marks the save holds.
        saved: usize,
        /// The future commands given.
        given: usize,
    },
}

impl DriverState {
    /// A driver whose first generated command takes `first_id`.
    #[must_use]
    pub fn starting_at(first_id: u64) -> Self {
        Self {
            next_id: first_id,
            prompts: Vec::new(),
            script: Vec::new(),
        }
    }

    /// This driver with the marks of the commands of `script` scheduled
    /// after tick `after`, which is what a save made after that tick keeps
    /// so that a resumed run can send them with the same ids.
    #[must_use]
    pub fn with_future_script(mut self, script: &[ScheduledCommand], after: u64) -> Self {
        self.script = script
            .iter()
            .filter(|c| c.tick > after)
            .map(|c| ScriptMark {
                tick: c.tick,
                id: c.id.0,
            })
            .collect();
        self
    }
}

/// The scripted commands of a run resumed from a save made after tick
/// `after`, with the ids the uninterrupted run gave them.
///
/// A command script is numbered by position in the whole script, so a run
/// resumed with only the words after the save (the ones before it are
/// dropped) would number them from the start and send other ids than the
/// uninterrupted run. The ids reach the `CommandResult` events and so the
/// determinism hash, accepted commands as well as rejected ones. The save
/// holds the ticks and ids of the commands still to come; when the future
/// commands given have the same ticks in the same order they take those ids.
/// Otherwise the script is returned unchanged with [`ScriptIds::Differs`].
/// Commands at or before `after` are never sent and stay as they are.
#[must_use]
pub fn continue_script_ids(
    script: &[ScheduledCommand],
    after: u64,
    marks: &[ScriptMark],
) -> (Vec<ScheduledCommand>, ScriptIds) {
    let future = script.iter().filter(|c| c.tick > after);
    let given = future.clone().count();
    let same = given == marks.len() && future.zip(marks).all(|(c, m)| c.tick == m.tick);
    if !same {
        return (
            script.to_vec(),
            ScriptIds::Differs {
                saved: marks.len(),
                given,
            },
        );
    }
    let mut next = marks.iter();
    let out = script
        .iter()
        .map(|c| {
            let mut c = c.clone();
            if c.tick > after
                && let Some(m) = next.next()
            {
                c.id = CommandId(m.id);
            }
            c
        })
        .collect();
    (out, ScriptIds::Followed)
}

/// What a resumable run does.
#[derive(Debug, Clone, Copy)]
pub struct RunPlan<'a> {
    /// The scheduled commands (those at ticks the run does not step are
    /// never sent).
    pub script: &'a [ScheduledCommand],
    /// The last tick to step.
    pub end_tick: u64,
    /// How reply prompts are answered; `None`: never.
    pub plan: Option<&'a DialoguePlan>,
    /// Transitions forced before their tick's step.
    pub forced: &'a [ForcedTransition],
    /// Hash the snapshot after every tick ([`RunOutcome::tick_hashes`]).
    pub tick_hashes: bool,
}

/// What a resumable run produced.
#[derive(Debug)]
pub struct RunOutcome {
    /// Every event of the ticks stepped, the final snapshot and their hash.
    pub report: RunReport,
    /// The world after the last tick.
    pub world: World,
    /// The driver after the last tick.
    pub driver: DriverState,
    /// The `SelectReply` commands sent, with their ids.
    pub replies: Vec<ScheduledCommand>,
    /// The commands the frontend driver produced (a party selection, say),
    /// with the ids they were sent with.
    pub driven: Vec<ScheduledCommand>,
    /// Per tick stepped: the tick, the number of events so far, and (with
    /// [`RunPlan::tick_hashes`]) the snapshot's determinism hash.
    pub ticks: Vec<TickMark>,
}

/// One tick of a resumable run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickMark {
    /// The tick.
    pub tick: u64,
    /// Events of the run up to and including this tick.
    pub events: usize,
    /// The snapshot's determinism hash (empty unless asked for).
    pub snapshot_hash: String,
}

impl RunOutcome {
    /// The hash of the events after tick `after` and the final snapshot:
    /// what a run resumed from a save made at `after` reports as its hash.
    ///
    /// # Errors
    ///
    /// When hashing fails (not expected).
    pub fn tail_hash(&self, after: u64) -> Result<String, crate::CoreError> {
        let from = self
            .ticks
            .iter()
            .rev()
            .find(|m| m.tick <= after)
            .map_or(0, |m| m.events);
        let events = self.report.events.get(from..).unwrap_or(&[]);
        determinism_hash(events, &self.report.snapshot)
    }

    /// The chain of the per-tick snapshot hashes of the ticks after
    /// `after`: SHA-256 over the hashes in tick order, one per line. Equal
    /// chains mean equal snapshots at every one of those ticks.
    #[must_use]
    pub fn snapshot_chain(&self, after: u64) -> String {
        let mut h = Sha256::new();
        for m in self.ticks.iter().filter(|m| m.tick > after) {
            h.update(m.snapshot_hash.as_bytes());
            h.update(b"\n");
        }
        h.finalize()
            .iter()
            .fold(String::with_capacity(64), |mut s, b| {
                use std::fmt::Write as _;
                let _ = write!(s, "{b:02x}");
                s
            })
    }
}

/// Steps `world` from its tick to `run.end_tick` (see the module docs).
/// `observe` runs after every tick with the tick, the world and the driver
/// (a tool saves there).
///
/// # Errors
///
/// [`crate::CoreError`] when hashing fails, or what `observe` returns.
pub fn run_resumable<E: From<crate::CoreError>>(
    world: World,
    run: RunPlan<'_>,
    driver: DriverState,
    observe: &mut dyn FnMut(u64, &World, &DriverState) -> Result<(), E>,
) -> Result<RunOutcome, E> {
    run_resumable_driven(world, run, driver, &mut |_, _, _| Vec::new(), observe)
}

/// [`run_resumable`] with a frontend driver, as in
/// [`crate::run_with_dialogue_forced`]: each tick, before the step, the
/// driver sees the tick, the world and the previous snapshot and returns the
/// commands a player would send (the automatic party selection of
/// `--party-select auto`). Within a tick the commands reach the core in this
/// order: the script's up to its first `Interact`, the driver's, the script's
/// `Interact`s, then the reply. The driver's and the reply's commands take
/// ids from [`DriverState::next_id`] on, in the order sent, so the next id is
/// saved with the driver state. The driver must be a function of the tick,
/// the world and the snapshot only: nothing of it is saved.
///
/// # Errors
///
/// As [`run_resumable`].
pub fn run_resumable_driven<E: From<crate::CoreError>>(
    world: World,
    run: RunPlan<'_>,
    driver: DriverState,
    frontend: &mut crate::replay::Driver<'_>,
    observe: &mut dyn FnMut(u64, &World, &DriverState) -> Result<(), E>,
) -> Result<RunOutcome, E> {
    run_resumable_watched(world, run, driver, frontend, &mut |_, _| {}, observe)
}

/// [`run_resumable_driven`] with a watcher: after every step `watch` sees the
/// tick and the events that step produced (a host tool that reacts to events,
/// such as the CLI's event-relative words, keeps what it needs and answers in
/// `frontend` at the next tick). The watcher cannot change the run.
///
/// # Errors
///
/// As [`run_resumable`].
pub fn run_resumable_watched<E: From<crate::CoreError>>(
    world: World,
    run: RunPlan<'_>,
    driver: DriverState,
    frontend: &mut crate::replay::Driver<'_>,
    watch: &mut dyn FnMut(u64, &[CoreEvent]),
    observe: &mut dyn FnMut(u64, &World, &DriverState) -> Result<(), E>,
) -> Result<RunOutcome, E> {
    run_resumable_until(world, run, driver, frontend, watch, observe, &mut |_| false)
}

/// [`run_resumable_watched`] that a host tool can end early: after each step and its `observe`,
/// `stop` is asked with the tick, and `true` ends the run there, as if the plan's end tick had
/// been that one. Asking changes nothing in the world.
///
/// # Errors
///
/// As [`run_resumable`].
pub fn run_resumable_until<E: From<crate::CoreError>>(
    mut world: World,
    run: RunPlan<'_>,
    mut driver: DriverState,
    frontend: &mut crate::replay::Driver<'_>,
    watch: &mut dyn FnMut(u64, &[CoreEvent]),
    observe: &mut dyn FnMut(u64, &World, &DriverState) -> Result<(), E>,
    stop: &mut dyn FnMut(u64) -> bool,
) -> Result<RunOutcome, E> {
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    let mut replies: Vec<ScheduledCommand> = Vec::new();
    let mut driven: Vec<ScheduledCommand> = Vec::new();
    let mut ticks = Vec::new();
    let mut answered_here = crate::replay::AnsweredHere::default();
    let mut in_flight_conversation: Option<cotoroid_protocol::ConversationId> = None;
    let start = world.tick().0;
    for tick in start.saturating_add(1)..=run.end_tick {
        for f in run.forced.iter().filter(|f| f.tick == tick) {
            world.force_transition(&f.module, &f.waypoint);
        }
        let scripted: Vec<&ScheduledCommand> =
            run.script.iter().filter(|c| c.tick == tick).collect();
        let split = scripted
            .iter()
            .position(|c| matches!(c.command, CoreCommand::Interact { .. }))
            .unwrap_or(scripted.len());
        let mut commands: Vec<Command> = Vec::new();
        commands.extend(scripted[..split].iter().map(|c| c.envelope()));
        for body in frontend(tick, &world, &snapshot) {
            let id = CommandId(driver.next_id);
            driver.next_id = driver.next_id.saturating_add(1);
            driven.push(ScheduledCommand {
                tick,
                id,
                command: body.clone(),
            });
            commands.push(Command::new(id, body));
        }
        commands.extend(scripted[split..].iter().map(|c| c.envelope()));
        let mut in_flight: Option<(CommandId, PromptRecord)> = None;
        if let Some(plan) = run.plan {
            answered_here.sync(snapshot.dialogue.as_ref());
            let awaiting = snapshot
                .dialogue
                .as_ref()
                .filter(|d| d.phase == DialoguePhase::AwaitingReply && !answered_here.has(d.node));
            if let (Some(d), Some(actor)) = (awaiting, snapshot.control.leader) {
                in_flight_conversation = Some(d.conversation);
                let k = driver.prompts.len();
                let offered = d.replies.len();
                let wanted = plan.choices.get(k).copied().unwrap_or(0);
                let chosen = if (wanted as usize) < offered {
                    wanted
                } else {
                    0
                };
                let id = CommandId(driver.next_id);
                driver.next_id = driver.next_id.saturating_add(1);
                let body = CoreCommand::SelectReply {
                    actor,
                    node: d.node,
                    reply: chosen,
                };
                replies.push(ScheduledCommand {
                    tick,
                    id,
                    command: body.clone(),
                });
                commands.push(Command::new(id, body));
                in_flight = Some((
                    id,
                    PromptRecord {
                        node: d.node,
                        offered,
                        chosen,
                        tick,
                    },
                ));
            }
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
                driver.prompts.push(prompt);
            }
        }
        watch(tick, &step_events);
        events.extend(step_events);
        snapshot = step_snapshot;
        let snapshot_hash = if run.tick_hashes {
            determinism_hash(&[], &snapshot)?
        } else {
            String::new()
        };
        ticks.push(TickMark {
            tick,
            events: events.len(),
            snapshot_hash,
        });
        observe(tick, &world, &driver)?;
        if stop(tick) {
            break;
        }
    }
    let hash = determinism_hash(&events, &snapshot)?;
    Ok(RunOutcome {
        report: RunReport {
            events,
            snapshot,
            hash,
        },
        world,
        driver,
        replies,
        driven,
        ticks,
    })
}
