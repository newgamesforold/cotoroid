// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use cotoroid_content::plot::PlotGraph;
use cotoroid_core::World;
use cotoroid_protocol::{
    AreaAudioView, Command, CommandId, CoreCommand, CoreEvent, EntityId, Facing, ModuleView,
    Position, QueryResult, ScriptOutcome, WalkmeshView, WorldSnapshot,
};
use sha2::{Digest, Sha256};

use crate::binding::EntityBinder;
use crate::decision::{ChosenAction, Decision, GoalInfo};
use crate::error::PlaytestError;
use crate::evidence::{
    CycleVerdict, CycleWatch, EventRing, ProgressWatch, milestone, read_final, read_party,
};
use crate::goals::{GoalProgress, GoalReached};
use crate::ledger::Ledger;
use crate::observation::{Observation, holds_party};
use crate::policy::Policy;
use crate::recording::{
    CheckpointRecord, CommandRecord, DecisionRecord, PlaytestReport, RecordingWriter,
    TerminalOutcome,
};
use crate::scenario::ScenarioConfig;
use crate::why::RunDigest;

/// Computes the chained digest for a sparse checkpoint.
///
/// # Errors
/// Returns [`PlaytestError`] if JSON encoding fails.
pub fn compute_checkpoint_digest(
    prev_digest: &str,
    events: &[CoreEvent],
    snapshot: &WorldSnapshot,
) -> Result<String, PlaytestError> {
    let encoded = serde_json::to_vec(&(events, snapshot))?;
    let mut hasher = Sha256::new();
    hasher.update(b"cotoroid-playtest-checkpoint-v1\n");
    hasher.update(prev_digest.as_bytes());
    hasher.update(b"\n");
    hasher.update(&encoded);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

/// Whether a command changes state, and so forces a checkpoint on its tick.
///
/// `Wait` is planned as nothing by the core, so a run that idles submits one
/// every tick; a checkpoint there would add nothing the interval does not.
#[must_use]
pub fn is_state_changing(command: &CoreCommand) -> bool {
    !matches!(command, CoreCommand::Wait)
}

/// Whether the tick that just finished (`tick`, counted after the step) needs a
/// checkpoint (recording format v2).
///
/// A checkpoint is due on every `interval` tick, on a tick that sent a
/// state-changing command ([`is_state_changing`]), and on a tick that changed
/// the active module. A change of the policy's goal or action alone no longer
/// forces one.
///
/// What replay needs: checkpoints exist so that a mismatch is localised to the
/// interval between two of them, and `dense_diagnose_divergence` then re-steps
/// that interval tick by tick. The recorded commands already carry every input
/// the policy made, and a goal change is not an input, so a checkpoint on one
/// bounds nothing. A state-changing command and a module change are where
/// outside state enters the simulation, so a divergence is pinned to the
/// command (or load) that caused it rather than to a stretch of waiting.
#[must_use]
pub fn checkpoint_due(
    tick: u64,
    interval: u64,
    state_changing_command: bool,
    module_changed: bool,
) -> bool {
    tick.is_multiple_of(interval) || state_changing_command || module_changed
}

/// The report line for the modules a run entered, `module entries: m@tick ...`,
/// or `None` when it never left its first module.
#[must_use]
pub fn module_entries_line(entries: &[(u64, String)]) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let list: Vec<String> = entries.iter().map(|(t, m)| format!("{m}@{t}")).collect();
    Some(format!("module entries: {}", list.join(" ")))
}

/// Whether two goals are the same for the decisions log: kind and summary.
fn same_goal(a: &Option<GoalInfo>, b: &Option<GoalInfo>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.kind == b.kind && a.summary == b.summary,
        _ => false,
    }
}

/// Whether two actions are the same for the decisions log: name, node and
/// entity (the command is compared on its own, and a `Wait` never counts).
fn same_action(a: &Option<ChosenAction>, b: &Option<ChosenAction>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.name == b.name && a.target_node == b.target_node && a.entity_id == b.entity_id
        }
        _ => false,
    }
}

/// Fallback synthetic module view when running worlds without placed geometry.
#[must_use]
pub fn synthetic_module_view(module_name: &str) -> ModuleView {
    ModuleView {
        module: module_name.to_string(),
        area: "synthetic".to_string(),
        rooms: Vec::new(),
        player: EntityId::new(0, 0),
        entry: Position::new(0, 0, 0),
        entry_facing: Facing(0),
        entities: Vec::new(),
        walkmesh: WalkmeshView {
            vertices: Vec::new(),
            faces: Vec::new(),
        },
        polygons: Vec::new(),
        cameras: Vec::new(),
        audio: AreaAudioView::default(),
        lighting: cotoroid_protocol::AreaLightingView::default(),
    }
}

/// Whether the party is down: the core sent `PartyDown` with the last step, or
/// no member of the party is alive in the snapshot (the party list is read
/// first; a world that lists none is judged by its player). A dead player with
/// a living companion is not the end.
#[must_use]
pub fn party_is_down(
    snapshot: &WorldSnapshot,
    module: &ModuleView,
    last_events: &[CoreEvent],
) -> bool {
    if last_events
        .iter()
        .any(|e| matches!(e, CoreEvent::PartyDown { .. }))
    {
        return true;
    }
    let alive = |id: EntityId| {
        snapshot
            .entities
            .iter()
            .find(|e| e.id == id)
            .is_some_and(|e| !e.dead)
    };
    if snapshot.control.party.is_empty() {
        return !alive(module.player);
    }
    !snapshot.control.party.iter().any(|&m| alive(m))
}

/// (route-v101) Adds the creation of every object scripts made in this module
/// before the run or the visit began, as a frontend that loads a save draws
/// them: a run from a save knew no name for the creatures of its module that
/// a script had made, and a plan that named one had no effect.
pub fn tell_of_created(
    events: &mut Vec<CoreEvent>,
    made: &[cotoroid_protocol::EntityDescriptor],
    tick: cotoroid_protocol::Tick,
) {
    let heard: BTreeSet<EntityId> = events
        .iter()
        .filter_map(|ev| match ev {
            CoreEvent::ObjectCreated { descriptor, .. } => Some(descriptor.id),
            _ => None,
        })
        .collect();
    let earlier: Vec<CoreEvent> = made
        .iter()
        .filter(|d| !heard.contains(&d.id))
        .map(|d| CoreEvent::ObjectCreated {
            tick,
            descriptor: d.clone(),
            creator: None,
        })
        .collect();
    events.splice(0..0, earlier);
}

/// Tracks meaningful game progress for ordinary and locked inactivity timers.
#[derive(Debug, Default)]
struct ProgressTracker {
    unlocked_ticks_since_progress: u64,
    locked_ticks_since_progress: u64,
    visited_cells: BTreeSet<(i64, i64)>, // (x_cell, y_cell) in 2m increments
    prev_dialogue_entry: Option<(u64, u32)>,
    prev_party: Vec<EntityId>,
    prev_live_entities: BTreeSet<EntityId>,
    /// The fewest hit points seen on each creature outside the party, by
    /// module: a long fight that wears a foe down is going somewhere.
    lowest_hit_points: BTreeMap<(String, EntityId), i32>,
    /// Ticks since a party member last rolled an attack; none before the first.
    since_party_attack: Option<u64>,
    /// (route-v156) The steps of the goal plan the policy has turned to.
    steps_begun: BTreeSet<String>,
}

/// A party that rolled an attack this many ticks ago or less still fights
/// (a round is 180 ticks).
const FIGHTING_TICKS: u64 = 600;

impl ProgressTracker {
    /// (route-v156) The policy turned to a step of the plan. The first time
    /// counts as progress: the idle time of the step given up before it left
    /// too little for the walk to the next one.
    fn note_step(&mut self, step: &str) -> bool {
        let first = self.steps_begun.insert(step.to_string());
        if first {
            self.unlocked_ticks_since_progress = 0;
        }
        first
    }

    /// Whether a party member rolled an attack lately. Against a foe only a
    /// natural 20 hits, a minute can pass without a hit while the fight is
    /// still open, so it has the longer budget, as a rest has.
    fn note_fight(&mut self, events: &[CoreEvent], party: &[EntityId]) -> bool {
        let rolled = events.iter().any(|ev| {
            matches!(ev, CoreEvent::AttackResolved { attacker, target, .. }
                if party.contains(attacker) && !party.contains(target))
        });
        self.since_party_attack = if rolled {
            Some(0)
        } else {
            self.since_party_attack.map(|t| t.saturating_add(1))
        };
        self.since_party_attack.is_some_and(|t| t <= FIGHTING_TICKS)
    }

    fn update(
        &mut self,
        snapshot: &WorldSnapshot,
        events: &[CoreEvent],
        module: &ModuleView,
        is_locked: bool,
    ) -> bool {
        let mut made_progress = false;

        // 1. Visited regions: 2-metre XY grid cell
        if let Some(player_ent) = snapshot.entities.iter().find(|e| e.id == module.player) {
            let cell_x = player_ent.position.x_mm / 2000;
            let cell_y = player_ent.position.y_mm / 2000;
            if self.visited_cells.insert((cell_x, cell_y)) {
                made_progress = true;
            }
        }

        // 2. Dialogue progression
        if let Some(dlg) = &snapshot.dialogue {
            let current = (dlg.conversation.0, dlg.entry);
            if self.prev_dialogue_entry != Some(current) {
                self.prev_dialogue_entry = Some(current);
                made_progress = true;
            }
        } else if self.prev_dialogue_entry.is_some() {
            self.prev_dialogue_entry = None;
            made_progress = true;
        }

        // 3. Party composition
        if snapshot.control.party != self.prev_party {
            self.prev_party = snapshot.control.party.clone();
            made_progress = true;
        }

        // 4. Object lifecycle changes (deaths, spawns)
        let current_live: BTreeSet<EntityId> = snapshot.entities.iter().map(|e| e.id).collect();
        if current_live != self.prev_live_entities {
            self.prev_live_entities = current_live;
            made_progress = true;
        }

        // 5. Action completion or events
        for ev in events {
            match ev {
                CoreEvent::InteractionCompleted { .. }
                | CoreEvent::DialogueStarted { .. }
                | CoreEvent::DialogueNodeEntered { .. }
                | CoreEvent::DialogueReplyChosen { .. }
                | CoreEvent::DialogueEnded { .. }
                | CoreEvent::JournalUpdated { .. }
                | CoreEvent::TriggerEntered { .. }
                | CoreEvent::Died { .. }
                | CoreEvent::EntityDestroyed { .. } => {
                    made_progress = true;
                }
                CoreEvent::Damaged {
                    target, hit_points, ..
                } if !snapshot.control.party.contains(target) => {
                    let lowest = self
                        .lowest_hit_points
                        .entry((module.module.clone(), *target))
                        .or_insert(i32::MAX);
                    if hit_points < lowest {
                        *lowest = *hit_points;
                        made_progress = true;
                    }
                }
                _ => {}
            }
        }

        if made_progress {
            self.unlocked_ticks_since_progress = 0;
            self.locked_ticks_since_progress = 0;
        } else if is_locked {
            self.locked_ticks_since_progress += 1;
        } else {
            self.unlocked_ticks_since_progress += 1;
        }

        made_progress
    }
}

/// How long a party may rest before the run counts as stuck, in percent of
/// the locked budget (72,000 ticks for a run from a save). The policy gives a
/// rest up itself once hit points stop rising. (route-v149: 250 before; KotOR
/// II's remote, a level 1 droid of 150 hit points, takes about 53,000 ticks
/// from the 1 it gets up with.)
const REST_BUDGET_PERCENT: u64 = 400;

/// Headless playtest runner owning the simulation world.
#[derive(Debug)]
pub struct PlaytestRunner<'a> {
    pub world: World,
    pub scenario: ScenarioConfig,
    pub graph: &'a PlotGraph,
    pub binder: EntityBinder,
    pub next_command_id: u64,
    current_module_name: String,
    last_checkpoint_digest: String,
    last_checkpoint_tick: u64,
    accumulated_events: Vec<CoreEvent>,
    progress: ProgressTracker,
    last_goal: Option<GoalInfo>,
    /// The last tick's goal was a rest.
    was_resting: bool,
    last_action: Option<ChosenAction>,
    /// Every module the run entered after the first: tick and resref. The
    /// report ends with them, so a run that stops says how far it got.
    module_entries: Vec<(u64, String)>,
    /// The last real (non-`Wait`) command submitted.
    last_command: Option<CoreCommand>,
    /// Ticks since the last decision record that repeated it.
    pending_repeats: u64,
    /// `JournalUpdated` events seen.
    journal_updates: u64,
    /// The last events, for `tail.txt`.
    ring: EventRing,
    /// The tally behind `why.txt`.
    why: RunDigest,
    /// Every distinct thing the run did ([`crate::ledger`]).
    ledger: Ledger,
    /// Module entries without progress; set when a run starts.
    cycle: Option<CycleWatch>,
    /// Ticks without any progress; set when a run starts.
    no_progress: Option<ProgressWatch>,
    /// (policy route-v21) The milestones of the scenario's goal plan the run
    /// has reached, read from the world by the harness, not by the policy.
    goal_progress: Option<GoalProgress>,
    /// The tick of the next periodic read of the goal facts.
    goal_poll_tick: u64,
    /// A goal-plan milestone whose reaching ends the run (`--save-at-goal`):
    /// the caller then saves the world, for a harness that starts there.
    pub stop_at_goal: Option<String>,
    /// Whether `stop_at_goal` was reached (the run ends once the party is
    /// out of any conversation and scripted lock).
    stopped_at_goal: bool,
}

/// Ticks between periodic reads of the goal facts (items, party, level):
/// a module entry or a journal change reads them at once.
const GOAL_POLL_TICKS: u64 = 300;

impl<'a> PlaytestRunner<'a> {
    /// Create a new playtest runner.
    #[must_use]
    pub fn new(world: World, scenario: ScenarioConfig, graph: &'a PlotGraph) -> Self {
        let initial_module = world
            .module_view()
            .map_or_else(|| scenario.start_module.clone(), |v| v.module.clone());
        Self {
            world,
            scenario,
            graph,
            binder: EntityBinder::new(),
            next_command_id: 1,
            current_module_name: initial_module,
            last_checkpoint_digest: String::new(),
            last_checkpoint_tick: 0,
            accumulated_events: Vec::new(),
            progress: ProgressTracker::default(),
            last_goal: None,
            was_resting: false,
            last_action: None,
            module_entries: Vec::new(),
            last_command: None,
            pending_repeats: 0,
            journal_updates: 0,
            ring: EventRing::new(),
            why: RunDigest::default(),
            ledger: Ledger::default(),
            cycle: None,
            no_progress: None,
            goal_progress: None,
            goal_poll_tick: 0,
            stop_at_goal: None,
            stopped_at_goal: false,
        }
    }

    /// Reads what the step showed of the goal plan's facts and records the
    /// milestones newly reached. Returns whether every main milestone is now
    /// reached. Queries only; nothing in the world changes.
    fn track_goals(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        force_read: bool,
        snapshot: &WorldSnapshot,
        writer: Option<&mut RecordingWriter>,
    ) -> Result<bool, PlaytestError> {
        let (Some(plan), Some(progress)) = (&self.scenario.goals, &mut self.goal_progress) else {
            return Ok(false);
        };
        let mut changed = progress.facts.note_events(events);
        changed |= progress.facts.note_lines(events, plan);
        if let Some(view) = self.world.module_view() {
            changed |= progress.facts.note_deaths(events, view);
            changed |= progress.facts.note_stores(events, &view.module);
        }
        if force_read || changed || tick >= self.goal_poll_tick {
            self.goal_poll_tick = tick + GOAL_POLL_TICKS;
            progress.facts.note_module(&self.current_module_name);
            if let Some(view) = self.world.module_view() {
                let player = view.player;
                let leader = snapshot.control.leader.unwrap_or(player);
                let answers = self
                    .world
                    .query(&crate::goals::GoalFacts::queries(player, leader));
                progress.facts.note_answers(&answers, player);
            }
            changed = true;
        }
        if !changed {
            return Ok(progress.complete(plan));
        }
        let reached: Vec<GoalReached> = progress.update(plan, tick, &self.current_module_name);
        if let Some(w) = writer {
            for r in &reached {
                w.record_goal(r)?;
            }
        }
        if let Some(stop) = &self.stop_at_goal
            && reached.iter().any(|r| &r.id == stop)
        {
            self.stopped_at_goal = true;
        }
        if !reached.is_empty()
            && let Some(watch) = &mut self.no_progress
        {
            watch.note_progress(tick);
        }
        Ok(progress.complete(plan))
    }
    /// Run the scenario to completion, recording the decisions that change
    /// something, every command and sparse checkpoints, plus the milestones,
    /// the event tail and the final party (see [`crate::evidence`]).
    ///
    /// A `Wait` from the policy is neither submitted nor recorded: the core
    /// accepts it and does nothing else (`wait_is_accepted_and_changes_nothing`
    /// in `cotoroid-core`), so it only adds a result event and a line.
    ///
    /// # Errors
    /// Returns [`PlaytestError`] on runner, recording, or policy error.
    #[allow(clippy::too_many_lines)]
    pub fn run(
        &mut self,
        policy: &mut dyn Policy,
        mut writer: Option<&mut RecordingWriter>,
    ) -> Result<PlaytestReport, PlaytestError> {
        // The view of a world with no placed geometry. The module view itself
        // is borrowed from the world on every tick, never cloned.
        let synthetic = synthetic_module_view(&self.scenario.start_module);
        // The snapshot a step returns is the one the next tick starts from.
        let mut snapshot = self.world.snapshot();

        // Sparse checkpoint at tick 0
        let tick_0_digest =
            compute_checkpoint_digest(&self.last_checkpoint_digest, &[], &snapshot)?;
        self.last_checkpoint_digest = tick_0_digest.clone();
        self.last_checkpoint_tick = 0;
        if let Some(w) = writer.as_deref_mut() {
            w.record_checkpoint(&CheckpointRecord {
                tick: 0,
                event_count: 0,
                digest: tick_0_digest,
            })?;
        }

        self.binder
            .refresh(self.world.module_view().unwrap_or(&synthetic));

        let view = self.world.module_view().unwrap_or(&synthetic);
        self.why.enter(&view.module, &view.entities);
        self.ledger.enter(0, &view.module, &view.entities);
        for e in self.world.created_descriptors() {
            self.why.name(e);
            self.ledger.name(e);
        }

        // The start of the run, for the milestones and the cycle watch.
        let start_read = read_party(&self.world, &snapshot);
        self.cycle = Some(CycleWatch::new(
            self.scenario.cycle_module_changes,
            self.scenario.cycle_window_ticks,
            &self.current_module_name,
            start_read.total_xp(),
            start_read.ids(),
            0,
        ));
        self.no_progress = Some(ProgressWatch::new(
            self.scenario.no_progress_ticks,
            &self.current_module_name,
            snapshot.control.party.len(),
        ));
        if let Some(w) = writer.as_deref_mut() {
            w.record_milestone(&milestone(
                "start",
                0,
                &self.current_module_name,
                &start_read,
            ))?;
        }

        if self.scenario.goals.is_some() {
            self.goal_progress = Some(GoalProgress::new());
            let done = self.track_goals(0, &[], true, &snapshot, writer.as_deref_mut())?;
            if done && !self.stopped_at_goal {
                return self.finish_run(
                    TerminalOutcome::Completed,
                    0,
                    vec![
                        "every main milestone of the goal plan is reached at the start".to_string(),
                    ],
                    writer.as_deref_mut(),
                );
            }
        }

        let mut current_tick: u64 = 0;
        let mut prev_events: Vec<CoreEvent> = Vec::new();
        let mut told_of: Option<String> = None;

        loop {
            // Check overall hard tick limit
            if current_tick >= self.scenario.max_ticks {
                let mut diag = vec![format!("reached max ticks {}", self.scenario.max_ticks)];
                if let Some(view) = self.world.module_view() {
                    diag.extend(self.stall_state(&snapshot, view));
                }
                let report = self.finish_run(
                    TerminalOutcome::TickLimit,
                    current_tick,
                    diag,
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            let module_view: &ModuleView = self.world.module_view().unwrap_or(&synthetic);

            // Check destination module reach (a run with a goal plan ends when
            // the plan is done instead)
            if self.scenario.goals.is_none()
                && module_view
                    .module
                    .eq_ignore_ascii_case(&self.scenario.destination_module)
            {
                // The one clone of a view: the world is stepped below, and the
                // run ends here.
                let module_view = module_view.clone();
                // Step 1 ordinary tick there without commands
                let (dest_events, dest_snap) = self.world.step(&[]);
                current_tick += 1;
                self.ring.push_all(current_tick, &dest_events);
                self.accumulated_events.extend(dest_events.iter().cloned());

                if party_is_down(&dest_snap, &module_view, &dest_events) {
                    let report = self.finish_run(
                        TerminalOutcome::PartyDown,
                        current_tick,
                        vec!["the party went down on entering the destination module".to_string()],
                        writer.as_deref_mut(),
                    )?;
                    return Ok(report);
                }

                // Verify no engine failure / aborted script events
                let mut abort_err = None;
                for ev in &dest_events {
                    if let CoreEvent::ScriptRan {
                        outcome: ScriptOutcome::Aborted { kind, offset },
                        script,
                        ..
                    } = ev
                    {
                        abort_err = Some(format!(
                            "script {script} aborted at offset {offset:?}: {kind}"
                        ));
                        break;
                    }
                }
                if let Some(err) = abort_err {
                    let report = self.finish_run(
                        TerminalOutcome::EngineFailure,
                        current_tick,
                        vec![err],
                        writer.as_deref_mut(),
                    )?;
                    return Ok(report);
                }

                let report = self.finish_run(
                    TerminalOutcome::Completed,
                    current_tick,
                    vec![format!(
                        "reached destination module `{}` successfully",
                        self.scenario.destination_module
                    )],
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            // The run ends when the whole party is down. A dead player with a
            // living companion plays on: the core hands the lead over.
            if party_is_down(&snapshot, module_view, &prev_events) {
                let report = self.finish_run(
                    TerminalOutcome::PartyDown,
                    current_tick,
                    vec![format!("the party is down at tick {current_tick}")],
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            self.binder.refresh(module_view);

            let is_locked = self
                .world
                .control()
                .locks()
                .values()
                .any(|l| !l.scope.is_empty())
                || self.world.control().context() != cotoroid_protocol::PlayContext::World
                || snapshot.dialogue.as_ref().is_some_and(holds_party);
            // A party that rests (its goal, until it has healed) waits for
            // something, as under a lock: the longer budget counts.
            let resting = self.last_goal.as_ref().is_some_and(|g| g.kind == "rest");
            if std::mem::replace(&mut self.was_resting, resting) && !resting {
                // A rest that ended is over: its ticks are not held against
                // what comes next.
                self.progress.locked_ticks_since_progress = 0;
            }
            let fighting = self
                .progress
                .note_fight(&prev_events, &snapshot.control.party);
            self.progress.update(
                &snapshot,
                &prev_events,
                module_view,
                is_locked || resting || fighting,
            );

            // Check inactivity budgets
            if self.progress.unlocked_ticks_since_progress
                >= self.scenario.ordinary_inactivity_ticks
            {
                let mut diag = vec![format!(
                    "ordinary inactivity budget exhausted ({} ticks)",
                    self.progress.unlocked_ticks_since_progress
                )];
                diag.extend(self.stall_state(&snapshot, module_view));
                let report = self.finish_run(
                    TerminalOutcome::Stalled,
                    current_tick,
                    diag,
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }
            // Hit points come back slowly (KotOR II: a near-dead character
            // takes about 30,000 ticks), so a rest that goes on is no stall.
            let budget = if resting && !is_locked {
                self.scenario.locked_inactivity_ticks * REST_BUDGET_PERCENT / 100
            } else {
                self.scenario.locked_inactivity_ticks
            };
            if self.progress.locked_ticks_since_progress >= budget {
                let mut diag = vec![format!(
                    "locked control inactivity budget exhausted ({} ticks)",
                    self.progress.locked_ticks_since_progress
                )];
                diag.extend(self.stall_state(&snapshot, module_view));
                let report = self.finish_run(
                    TerminalOutcome::LockedControlTimeout,
                    current_tick,
                    diag,
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            if told_of.as_ref() != Some(&module_view.module) {
                told_of = Some(module_view.module.clone());
                tell_of_created(
                    &mut prev_events,
                    self.world.created_descriptors(),
                    snapshot.tick,
                );
            }

            // Policy decision loop (up to 2 query rounds)
            let mut query_results: Vec<QueryResult> = Vec::new();
            let mut decision = Decision::default();
            for round in 0..=2 {
                let obs = Observation {
                    snapshot: &snapshot,
                    events: &prev_events,
                    module: module_view,
                    query_results: &query_results,
                    graph: self.graph,
                };

                let d = policy.decide(&obs);
                if d.queries.is_empty() {
                    decision = d;
                    break;
                }

                if round == 2 {
                    let report = self.finish_run(
                        TerminalOutcome::PolicyFailure,
                        current_tick,
                        vec![format!(
                            "policy exceeded 2 query rounds in tick {current_tick}"
                        )],
                        writer.as_deref_mut(),
                    )?;
                    return Ok(report);
                }

                query_results = self.world.query(&d.queries);
            }

            // Enforce at most 1 command per tick
            if decision.commands.len() > 1 {
                let report = self.finish_run(
                    TerminalOutcome::PolicyFailure,
                    current_tick,
                    vec![format!(
                        "policy emitted {} commands at tick {current_tick} (max 1)",
                        decision.commands.len()
                    )],
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            let mut command_to_step: Vec<Command> = Vec::new();
            let mut state_changing_command = false;
            let mut command_record: Option<CommandRecord> = None;
            let mut new_real_command = false;

            // A `Wait` is nothing to the core: not submitted, not recorded.
            if let Some(cmd_body) = decision
                .commands
                .into_iter()
                .next()
                .filter(|c| !matches!(c, CoreCommand::Wait))
            {
                let cmd_id = CommandId(self.next_command_id);
                self.next_command_id += 1;
                command_to_step.push(Command {
                    id: cmd_id,
                    body: cmd_body.clone(),
                });
                state_changing_command = is_state_changing(&cmd_body);
                new_real_command = self.last_command.as_ref() != Some(&cmd_body);
                self.last_command = Some(cmd_body.clone());
                command_record = Some(CommandRecord {
                    tick: current_tick,
                    command_id: cmd_id.0,
                    command: cmd_body,
                });
            }

            for r in &decision.reasons {
                // (route-v157) The long budget too: several side steps in a row
                // that came to nothing used it up before the main step's turn.
                if r.code == "goal_changed"
                    && self.progress.note_step(&r.explanation)
                    && let Some(watch) = &mut self.no_progress
                {
                    watch.note_progress(current_tick);
                }
            }

            // A decision is written when its goal (kind and summary), its
            // action or the real command changes, or when it notes a change of
            // the goal plan's milestone; a repeat is only counted.
            let decision_changed = new_real_command
                || decision.reasons.iter().any(|r| r.code == "goal_changed")
                || !same_goal(&self.last_goal, &decision.goal)
                || !same_action(&self.last_action, &decision.chosen_action);

            if decision_changed {
                if let (Some(watch), Some(goal)) = (&mut self.no_progress, &decision.goal) {
                    watch.note_goal(format!("{}: {}", goal.kind, goal.summary));
                }
                if let Some(goal) = &decision.goal {
                    self.why
                        .note_goal(current_tick, &format!("{}: {}", goal.kind, goal.summary));
                }
                self.last_goal.clone_from(&decision.goal);
                self.last_action.clone_from(&decision.chosen_action);
                if let Some(w) = writer.as_deref_mut() {
                    w.record_decision(&DecisionRecord {
                        tick: current_tick,
                        chosen_action: decision.chosen_action,
                        goal: decision.goal,
                        reasons: decision.reasons,
                        candidates: decision.candidates,
                        repeats: std::mem::take(&mut self.pending_repeats),
                    })?;
                } else {
                    self.pending_repeats = 0;
                }
            } else {
                // The newest entity and detail stay available to a stall report.
                self.last_goal = decision.goal;
                self.last_action = decision.chosen_action;
                self.pending_repeats += 1;
            }

            if let Some(rec) = command_record
                && let Some(w) = writer.as_deref_mut()
            {
                w.record_command(&rec)?;
            }

            // Step the simulation
            let (step_events, step_snapshot) = self.world.step(&command_to_step);
            current_tick += 1;
            self.ring.push_all(current_tick, &step_events);
            self.journal_updates += step_events
                .iter()
                .filter(|e| matches!(e, CoreEvent::JournalUpdated { .. }))
                .count() as u64;
            self.accumulated_events.extend(step_events.iter().cloned());
            prev_events = step_events;

            let active: &String = self
                .world
                .module_view()
                .map_or(&self.scenario.start_module, |v| &v.module);
            let module_changed = *active != self.current_module_name;
            if module_changed && let Some(view) = self.world.module_view() {
                self.why.enter(&view.module, &view.entities);
                self.ledger
                    .enter(current_tick, &view.module, &view.entities);
                for e in self.world.created_descriptors() {
                    self.why.name(e);
                    self.ledger.name(e);
                }
            }
            self.why.note_step(
                current_tick,
                &prev_events,
                &step_snapshot.control.party,
                self.world.player(),
            );
            self.ledger.note_step(
                current_tick,
                &prev_events,
                &step_snapshot.control.party,
                self.world.player(),
            );
            if let Some(watch) = &mut self.no_progress {
                watch.note_step(
                    current_tick,
                    &prev_events,
                    step_snapshot.control.party.len(),
                );
                if module_changed {
                    watch.note_module(current_tick, active);
                }
            }
            let mut cycle_verdict = None;
            if module_changed {
                let active_module = active.clone();
                cycle_verdict = self.enter_module(
                    current_tick,
                    active_module,
                    &step_snapshot,
                    writer.as_deref_mut(),
                )?;
            }
            let goals_done = self.track_goals(
                current_tick,
                &prev_events,
                module_changed,
                &step_snapshot,
                writer.as_deref_mut(),
            )?;

            // Check if sparse checkpoint is due this tick
            let needs_checkpoint = checkpoint_due(
                current_tick,
                self.scenario.checkpoint_interval,
                state_changing_command,
                module_changed,
            );

            if needs_checkpoint && current_tick > self.last_checkpoint_tick {
                let digest = compute_checkpoint_digest(
                    &self.last_checkpoint_digest,
                    &self.accumulated_events,
                    &step_snapshot,
                )?;
                if let Some(w) = writer.as_deref_mut() {
                    w.record_checkpoint(&CheckpointRecord {
                        tick: current_tick,
                        event_count: self.accumulated_events.len(),
                        digest: digest.clone(),
                    })?;
                }
                self.last_checkpoint_digest = digest;
                self.accumulated_events.clear();
                self.last_checkpoint_tick = current_tick;
            }

            snapshot = step_snapshot;

            // A plan that ends at the milestone to save at ends by the save below.
            if goals_done && !self.stopped_at_goal {
                let report = self.finish_run(
                    TerminalOutcome::Completed,
                    current_tick,
                    vec!["every main milestone of the goal plan is reached".to_string()],
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }
            // A milestone met in a conversation (a journal entry on a line)
            // waits for the conversation and any scripted lock to end, so the
            // save starts with the party free.
            if self.stopped_at_goal
                && snapshot.dialogue.is_none()
                && self
                    .world
                    .control()
                    .locks()
                    .values()
                    .all(|l| l.scope.is_empty())
                && self.world.control().context() == cotoroid_protocol::PlayContext::World
            {
                let stop = self.stop_at_goal.clone().unwrap_or_default();
                let report = self.finish_run(
                    TerminalOutcome::Completed,
                    current_tick,
                    vec![format!("stopped at milestone `{stop}` (--save-at-goal)")],
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            if let Some(verdict) = cycle_verdict {
                let report = self.finish_run(
                    TerminalOutcome::Cycling,
                    current_tick,
                    verdict.lines(),
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }

            if let Some(lines) = self
                .no_progress
                .as_ref()
                .filter(|w| w.expired(current_tick))
                .map(|w| w.lines(current_tick))
            {
                let mut lines = lines;
                if let Some(view) = self.world.module_view() {
                    lines.extend(self.stall_state(&snapshot, view));
                }
                let report = self.finish_run(
                    TerminalOutcome::NoProgress,
                    current_tick,
                    lines,
                    writer.as_deref_mut(),
                )?;
                return Ok(report);
            }
        }
    }

    /// A module entry: the entry list, the milestone line and the cycle watch.
    /// Queries only; nothing in the world changes.
    fn enter_module(
        &mut self,
        tick: u64,
        module: String,
        snapshot: &WorldSnapshot,
        writer: Option<&mut RecordingWriter>,
    ) -> Result<Option<CycleVerdict>, PlaytestError> {
        self.module_entries.push((tick, module.clone()));
        self.current_module_name = module;
        let read = read_party(&self.world, snapshot);
        if let Some(w) = writer {
            w.record_milestone(&milestone("module", tick, &self.current_module_name, &read))?;
        }
        Ok(self.cycle.as_mut().and_then(|watch| {
            watch.entered(
                tick,
                &self.current_module_name,
                read.total_xp(),
                read.ids(),
                self.journal_updates,
            )
        }))
    }

    /// Where the run stands when it stalls: module, leader position, the last
    /// goal and action the policy recorded, and the closed doors with their
    /// content tags. Numbers, tags and resrefs only.
    fn stall_state(&self, snapshot: &WorldSnapshot, module: &ModuleView) -> Vec<String> {
        let mut out = vec![format!(
            "stall module={} tick={}",
            module.module, snapshot.tick.0
        )];
        let leader = snapshot.control.leader.unwrap_or(module.player);
        if let Some(e) = snapshot.entities.iter().find(|e| e.id == leader) {
            out.push(format!(
                "stall leader=#{} at ({}, {}, {})mm",
                leader.index, e.position.x_mm, e.position.y_mm, e.position.z_mm
            ));
        }
        if let Some(g) = &self.last_goal {
            out.push(format!(
                "stall last_goal={} entity={} summary={}",
                g.kind,
                g.entity_id
                    .map_or_else(|| "-".to_string(), |e| format!("#{}", e.index)),
                g.summary
            ));
        }
        if let Some(a) = &self.last_action {
            out.push(format!(
                "stall last_action={} node={}",
                a.name,
                a.target_node.as_deref().unwrap_or("-")
            ));
        }
        for e in snapshot
            .entities
            .iter()
            .filter(|e| e.kind == cotoroid_protocol::EntityKind::Door && e.open != Some(true))
        {
            let desc = module.entities.iter().find(|d| d.id == e.id);
            out.push(format!(
                "stall closed_door=#{} tag={} template={}",
                e.id.index,
                desc.and_then(|d| d.tag.as_deref()).unwrap_or("-"),
                desc.and_then(|d| d.template.as_deref()).unwrap_or("-")
            ));
        }
        out
    }

    fn finish_run(
        &mut self,
        outcome: TerminalOutcome,
        final_tick: u64,
        mut diagnostics: Vec<String>,
        mut writer: Option<&mut RecordingWriter>,
    ) -> Result<PlaytestReport, PlaytestError> {
        if let Some(line) = module_entries_line(&self.module_entries) {
            diagnostics.push(line);
        }
        let final_snapshot = self.world.snapshot();
        if final_tick > self.last_checkpoint_tick {
            let final_digest = compute_checkpoint_digest(
                &self.last_checkpoint_digest,
                &self.accumulated_events,
                &final_snapshot,
            )?;
            if let Some(w) = writer.as_deref_mut() {
                w.record_checkpoint(&CheckpointRecord {
                    tick: final_tick,
                    event_count: self.accumulated_events.len(),
                    digest: final_digest.clone(),
                })?;
            }
            self.last_checkpoint_digest = final_digest;
            self.accumulated_events.clear();
            self.last_checkpoint_tick = final_tick;
        }

        // The decisions that repeated since the last record, and the evidence
        // of where the run ended.
        if let Some(w) = writer.as_deref_mut() {
            if self.pending_repeats > 0 {
                w.record_decision(&DecisionRecord {
                    tick: final_tick,
                    chosen_action: self.last_action.clone(),
                    goal: self.last_goal.clone(),
                    reasons: Vec::new(),
                    candidates: Vec::new(),
                    repeats: std::mem::take(&mut self.pending_repeats),
                })?;
            }
            let furthest = self
                .cycle
                .as_ref()
                .map_or(self.scenario.start_module.as_str(), CycleWatch::furthest);
            let evidence = read_final(
                &self.world,
                &final_snapshot,
                &format!("{outcome:?}"),
                final_tick,
                &self.current_module_name,
                furthest,
                &self.module_entries,
                self.journal_updates,
            );
            let mut evidence = evidence;
            if let (Some(plan), Some(progress)) = (&self.scenario.goals, &self.goal_progress) {
                evidence.goals = Some(progress.summary(plan));
            }
            let mut json = serde_json::to_vec_pretty(&evidence)?;
            json.push(b'\n');
            w.write_run_file("final.json", &json)?;
            w.write_run_file("tail.txt", self.ring.render().as_bytes())?;
            let why = self.why.render(&evidence, &diagnostics);
            w.write_run_file("why.txt", why.as_bytes())?;
            let mut ledger = serde_json::to_vec(self.ledger.facts())?;
            ledger.push(b'\n');
            w.write_run_file("ledger.json", &ledger)?;
        }

        if let Some(w) = writer {
            let report = w.finish(outcome, final_tick, diagnostics)?;
            Ok(report)
        } else {
            Ok(PlaytestReport {
                outcome,
                completed: outcome == TerminalOutcome::Completed,
                final_tick,
                commands_sent: 0,
                decisions_made: 0,
                checkpoints_recorded: 0,
                diagnostics,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_content::plot::PlotGraph;

    #[test]
    fn the_report_lists_the_modules_entered_with_their_ticks() {
        assert_eq!(module_entries_line(&[]), None);
        let entries = vec![
            (120, "tar_m02aa".to_string()),
            (900, "tar_m02ab".to_string()),
        ];
        assert_eq!(
            module_entries_line(&entries).as_deref(),
            Some("module entries: tar_m02aa@120 tar_m02ab@900")
        );
    }

    #[test]
    fn wait_is_the_only_command_that_does_not_change_state() {
        assert!(!is_state_changing(&CoreCommand::Wait));
        assert!(is_state_changing(&CoreCommand::CancelPartySelection));
    }

    #[test]
    fn checkpoint_is_due_on_the_interval_a_command_or_a_module_change_only() {
        // Nothing special: only the interval.
        assert!(!checkpoint_due(7, 10, false, false));
        assert!(checkpoint_due(10, 10, false, false));
        assert!(checkpoint_due(20, 10, false, false));
        // A state-changing command or a module change forces one.
        assert!(checkpoint_due(7, 10, true, false));
        assert!(checkpoint_due(7, 10, false, true));
    }

    #[test]
    fn objects_made_before_the_run_are_told_once_and_before_the_news() {
        let made = |i: u32| cotoroid_protocol::EntityDescriptor {
            id: EntityId::new(i, 0),
            kind: cotoroid_protocol::EntityKind::Creature,
            tag: Some(format!("syn_{i}")),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        };
        let tick = cotoroid_protocol::Tick(5);
        let gone = CoreEvent::EntityDestroyed {
            tick,
            entity: EntityId::new(1, 0),
        };
        let news = CoreEvent::ObjectCreated {
            tick,
            descriptor: made(2),
            creator: None,
        };
        let mut events = vec![news.clone(), gone.clone()];
        tell_of_created(&mut events, &[made(1), made(2)], tick);
        let first = CoreEvent::ObjectCreated {
            tick,
            descriptor: made(1),
            creator: None,
        };
        assert_eq!(events, vec![first, news, gone]);
    }

    #[test]
    fn a_death_counts_as_progress_for_the_inactivity_timer() {
        use cotoroid_protocol::{DeathCause, Tick};
        let snapshot = World::synthetic(0).snapshot();
        let module = synthetic_module_view("syn_m01");
        let mut tracker = ProgressTracker::default();
        // The first look sees new ground; the second sees nothing new.
        tracker.update(&snapshot, &[], &module, false);
        assert!(!tracker.update(&snapshot, &[], &module, false));
        assert_eq!(tracker.unlocked_ticks_since_progress, 1);
        // A death leaves the entity in the snapshot (flagged dead), so only the
        // event shows a long fight is going somewhere.
        let died = CoreEvent::Died {
            tick: Tick(2),
            entity: EntityId::new(9, 0),
            killer: None,
            cause: DeathCause::Damage,
        };
        assert!(tracker.update(&snapshot, &[died], &module, false));
        assert_eq!(tracker.unlocked_ticks_since_progress, 0);
    }

    #[test]
    fn the_first_turn_to_a_step_of_the_plan_counts_as_progress() {
        let mut tracker = ProgressTracker {
            unlocked_ticks_since_progress: 3_000,
            ..ProgressTracker::default()
        };
        assert!(tracker.note_step("now working on a (side), heading for syn_m01"));
        assert_eq!(tracker.unlocked_ticks_since_progress, 0);
        // Going back and forth between two steps is none.
        tracker.unlocked_ticks_since_progress = 3_000;
        assert!(!tracker.note_step("now working on a (side), heading for syn_m01"));
        assert_eq!(tracker.unlocked_ticks_since_progress, 3_000);
    }

    #[test]
    fn a_party_that_still_swings_is_in_a_fight_for_a_while() {
        use cotoroid_protocol::{ActionId, Tick, WeaponSource};
        let hero = EntityId::new(0, 0);
        let foe = EntityId::new(9, 0);
        let miss = |attacker: EntityId, target: EntityId| CoreEvent::AttackResolved {
            tick: Tick(1),
            action: ActionId(1),
            attacker,
            target,
            round: 1,
            roll: 2,
            bonus: 0,
            bonus_modifiers: Vec::new(),
            defence: 34,
            defence_modifiers: Vec::new(),
            hit: false,
            threat: false,
            confirm_roll: None,
            critical: false,
            damage: None,
            weapon: WeaponSource::Unarmed,
            hit_tick: Tick(1),
            round_end: Tick(1),
            shots: Vec::new(),
            roll_shot: None,
            shot_hands: Vec::new(),
            attack: 1,
            off_hand: false,
            mode: None,
            bolt_returns: false,
        };
        let mut tracker = ProgressTracker::default();
        assert!(!tracker.note_fight(&[], &[hero]));
        // A foe's attack on the party is not the party's fight.
        assert!(!tracker.note_fight(&[miss(foe, hero)], &[hero]));
        // The party's own miss is, and for some rounds after it.
        assert!(tracker.note_fight(&[miss(hero, foe)], &[hero]));
        for _ in 0..FIGHTING_TICKS {
            assert!(tracker.note_fight(&[], &[hero]));
        }
        assert!(!tracker.note_fight(&[], &[hero]));
    }

    #[test]
    fn wearing_a_foe_down_counts_as_progress_but_a_foe_that_heals_does_not() {
        use cotoroid_protocol::{DamageCause, Tick};
        let snapshot = World::synthetic(0).snapshot();
        let module = synthetic_module_view("syn_m01");
        let mut tracker = ProgressTracker::default();
        tracker.update(&snapshot, &[], &module, false);
        let hit = |target: EntityId, hit_points: i32| CoreEvent::Damaged {
            tick: Tick(2),
            target,
            source: None,
            cause: DamageCause::Effect,
            amount: 2,
            damage_type: 0,
            applied: 2,
            prevented: None,
            hit_points,
        };
        let foe = EntityId::new(9, 0);
        assert!(tracker.update(&snapshot, &[hit(foe, 20)], &module, false));
        assert!(tracker.update(&snapshot, &[hit(foe, 18)], &module, false));
        // It healed in between: no new low.
        assert!(!tracker.update(&snapshot, &[hit(foe, 19)], &module, false));
        assert!(!tracker.update(&snapshot, &[hit(foe, 18)], &module, false));
        // What the party suffers is no progress.
        let mut with_party = snapshot;
        with_party.control.party = vec![module.player];
        tracker.update(&with_party, &[], &module, false);
        assert!(!tracker.update(&with_party, &[hit(module.player, 1)], &module, false));
    }

    #[test]
    fn a_dead_player_with_a_living_companion_is_not_the_end() {
        let mut snapshot = World::synthetic(0).snapshot();
        let module = synthetic_module_view("syn_m01");
        let player = module.player;
        let mut companion = snapshot
            .entities
            .iter()
            .find(|e| e.id == player)
            .expect("the synthetic world has its player")
            .clone();
        let other = EntityId::new(77, 0);
        companion.id = other;
        snapshot.entities.push(companion);
        snapshot.control.party = vec![player, other];
        for e in &mut snapshot.entities {
            e.dead = e.id == player;
        }
        assert!(!party_is_down(&snapshot, &module, &[]));
        // Every member down: the end, whether the snapshot or the event says so.
        for e in &mut snapshot.entities {
            e.dead = true;
        }
        assert!(party_is_down(&snapshot, &module, &[]));
    }

    #[test]
    fn the_party_down_event_ends_the_run() {
        use cotoroid_protocol::Tick;
        let snapshot = World::synthetic(0).snapshot();
        let module = synthetic_module_view("syn_m01");
        assert!(!party_is_down(&snapshot, &module, &[]));
        assert!(party_is_down(
            &snapshot,
            &module,
            &[CoreEvent::PartyDown { tick: Tick(3) }]
        ));
    }

    #[test]
    fn a_party_down_outcome_is_an_unsuccessful_run_not_an_error() {
        assert_eq!(TerminalOutcome::PartyDown.exit_code(), 1);
    }

    /// Does nothing, tick after tick.
    struct Idle;
    impl Policy for Idle {
        fn name(&self) -> &'static str {
            "idle"
        }
        fn decide(&mut self, _obs: &Observation<'_>) -> Decision {
            Decision::default()
        }
    }

    /// Waits for the party to heal, tick after tick.
    struct Resting;
    impl Policy for Resting {
        fn name(&self) -> &'static str {
            "resting"
        }
        fn decide(&mut self, _obs: &Observation<'_>) -> Decision {
            Decision {
                goal: Some(GoalInfo {
                    kind: "rest".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: "waiting".to_string(),
                }),
                ..Decision::default()
            }
        }
    }

    #[test]
    fn a_resting_party_has_the_longer_inactivity_budget() {
        let graph = PlotGraph::new("test");
        let run = |policy: &mut dyn Policy| {
            let mut scenario = ScenarioConfig::synthetic(500);
            scenario.ordinary_inactivity_ticks = 50;
            scenario.locked_inactivity_ticks = 60;
            scenario.no_progress_ticks = 0;
            PlaytestRunner::new(World::synthetic(1), scenario, &graph)
                .run(policy, None)
                .expect("run")
        };
        let idle = run(&mut Idle);
        assert_eq!(idle.outcome, TerminalOutcome::Stalled);
        let resting = run(&mut Resting);
        assert_eq!(resting.outcome, TerminalOutcome::LockedControlTimeout);
        assert!(resting.final_tick >= 240, "{}", resting.final_tick);
    }

    #[test]
    fn a_run_with_no_progress_ends_at_the_budget_and_a_budget_of_zero_runs_on() {
        let graph = PlotGraph::new("test");
        let run = |budget: u64| {
            let mut scenario = ScenarioConfig::synthetic(500);
            scenario.ordinary_inactivity_ticks = 10_000;
            scenario.locked_inactivity_ticks = 10_000;
            scenario.no_progress_ticks = budget;
            PlaytestRunner::new(World::synthetic(1), scenario, &graph)
                .run(&mut Idle, None)
                .expect("run")
        };
        let ended = run(50);
        assert_eq!(ended.outcome, TerminalOutcome::NoProgress);
        assert_eq!(ended.final_tick, 50);
        assert!(
            ended
                .diagnostics
                .iter()
                .any(|d| d.starts_with("last goals:")),
            "{:?}",
            ended.diagnostics
        );
        assert_eq!(run(0).outcome, TerminalOutcome::TickLimit);
    }

    fn quiet_runner(graph: &PlotGraph) -> PlaytestRunner<'_> {
        let runner = PlaytestRunner::new(World::synthetic(1), ScenarioConfig::synthetic(10), graph);
        let snap = runner.world.snapshot();
        let read = read_party(&runner.world, &snap);
        PlaytestRunner {
            cycle: Some(CycleWatch::new(12, 0, "syn_m01", 0, read.ids(), 0)),
            ..runner
        }
    }

    #[test]
    fn twelve_quiet_changes_between_known_modules_stop_the_run_as_cycling() {
        let graph = PlotGraph::new("synthetic");
        let mut runner = quiet_runner(&graph);
        let snap = runner.world.snapshot();
        let mut verdict = None;
        // The first entry into `syn_b` is new; the twelve after it are not.
        runner
            .enter_module(1, "syn_b".to_string(), &snap, None)
            .unwrap();
        for i in 0..12u64 {
            let m = if i.is_multiple_of(2) {
                "syn_m01"
            } else {
                "syn_b"
            };
            verdict = runner
                .enter_module(10 + i, m.to_string(), &snap, None)
                .unwrap();
            assert_eq!(verdict.is_some(), i == 11, "change {i}");
        }
        let verdict = verdict.expect("the twelfth quiet change");
        let report = runner
            .finish_run(TerminalOutcome::Cycling, 22, verdict.lines(), None)
            .unwrap();
        assert_eq!(report.outcome, TerminalOutcome::Cycling);
        assert_eq!(report.outcome.exit_code(), 1);
        assert!(report.diagnostics[0].starts_with("cycling: 12 module changes"));
        assert_eq!(report.diagnostics[1], "cycle modules: syn_b x6, syn_m01 x6");
    }

    #[test]
    fn a_new_module_or_a_journal_update_in_the_window_never_triggers_it() {
        let graph = PlotGraph::new("synthetic");
        let mut runner = quiet_runner(&graph);
        let snap = runner.world.snapshot();
        for i in 0..60u64 {
            let m = format!("syn_new_{i}");
            assert!(runner.enter_module(i, m, &snap, None).unwrap().is_none());
        }
        let mut runner = quiet_runner(&graph);
        runner
            .enter_module(1, "syn_b".to_string(), &snap, None)
            .unwrap();
        for i in 0..60u64 {
            runner.journal_updates += 1;
            let m = if i.is_multiple_of(2) {
                "syn_m01"
            } else {
                "syn_b"
            };
            assert!(
                runner
                    .enter_module(10 + i, m.to_string(), &snap, None)
                    .unwrap()
                    .is_none()
            );
        }
    }
}
