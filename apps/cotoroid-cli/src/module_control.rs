// SPDX-License-Identifier: GPL-3.0-or-later

//! Command, lock and steering reports of `module run` (ADR-0013 to
//! ADR-0015, `specs/scheduler.md` sections 4, 7 and 7a, `specs/movement.md`).
//!
//! Output is counts and snake-case reason names; no text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::angle::facing_from_direction;
use cotoroid_core::script::ScriptStats;
use cotoroid_core::{
    AnsweredPrompt, Command, DialoguePlan, RunReport, ScheduledCommand, World, number_commands,
};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait, PlayContext,
    Position, WorldSnapshot,
};

/// Parses a gait word: `stop`, `walk` or `run`.
///
/// # Errors
///
/// Any other text.
pub fn parse_gait(text: &str) -> anyhow::Result<Gait> {
    match text.trim().to_ascii_lowercase().as_str() {
        "stop" => Ok(Gait::Stop),
        "walk" => Ok(Gait::Walk),
        "run" => Ok(Gait::Run),
        other => bail!("`{other}` is not a gait (stop, walk or run)"),
    }
}

/// Parses a `TICK:FACING:GAIT` steer for `actor`. `FACING` is the heading in
/// facing units (`0..=65535`, 1/65536 turn, counter-clockwise from +Y; 0 is
/// +Y, 16384 is -X). The command id is a placeholder until
/// `cotoroid_core::number_commands` numbers the script.
///
/// # Errors
///
/// Malformed text, a facing outside `0..=65535`, an unknown gait.
pub fn parse_steer(text: &str, actor: EntityId) -> anyhow::Result<ScheduledCommand> {
    let mut parts = text.split(':');
    let (Some(tick), Some(facing), Some(gait), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("expected TICK:FACING:GAIT, got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let facing: u16 = facing
        .trim()
        .parse()
        .with_context(|| format!("`{facing}` is not a facing in 0..=65535 (1/65536 turn)"))?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Steer {
            actor,
            heading: Facing(facing),
            gait: parse_gait(gait)?,
        },
    })
}

fn pairs(map: &BTreeMap<String, u64>) -> String {
    if map.is_empty() {
        return "none".into();
    }
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Counts of the command and steering events in a run.
#[derive(Debug, Default, PartialEq, Eq)]
struct EventCounts {
    results: u64,
    accepted: u64,
    superseded: u64,
    rejected: u64,
    steer_stopped: u64,
}

fn count_events(events: &[CoreEvent]) -> EventCounts {
    let mut c = EventCounts::default();
    for e in events {
        match e {
            CoreEvent::CommandResult { outcome, .. } => {
                c.results += 1;
                match outcome {
                    CommandOutcome::Accepted { .. } => c.accepted += 1,
                    CommandOutcome::Superseded => c.superseded += 1,
                    CommandOutcome::Rejected(_) => c.rejected += 1,
                    _ => {}
                }
            }
            CoreEvent::SteerStopped { .. } => c.steer_stopped += 1,
            _ => {}
        }
    }
    c
}

/// The command, lock, steering and move lines of a `module run`.
#[must_use]
pub fn render_control_run(world: &World, report: &RunReport) -> String {
    let stats = world.control_stats();
    let ev = count_events(&report.events);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "command results: {} (accepted {}, superseded {}, rejected {}); by outcome and reason: {}",
        ev.results,
        ev.accepted,
        ev.superseded,
        ev.rejected,
        pairs(&stats.results)
    );
    let counted: u64 = stats.results.values().sum();
    if counted != ev.results {
        let _ = writeln!(
            out,
            "WARNING: {} CommandResult events but {} counted results",
            ev.results, counted
        );
    }
    let _ = writeln!(
        out,
        "locks: taken {}; extended {}; unchanged {}; released {}",
        pairs(&stats.locks_taken),
        pairs(&stats.locks_extended),
        pairs(&stats.locks_unchanged),
        pairs(&stats.locks_released)
    );
    let _ = writeln!(
        out,
        "steer: stopped {} ({} SteerStopped events); slides {}, second blocks {}, off-mesh ticks {}",
        pairs(&stats.steer_stops),
        ev.steer_stopped,
        stats.steer_slides,
        stats.steer_second_blocks,
        stats.steer_off_mesh_ticks
    );
    match world.script_stats() {
        Some(s) => out.push_str(&render_move_counters(s)),
        None => out.push_str(
            "moves: scripts off (no move counters)
",
        ),
    }
    out
}

/// The move counters of the script statistics (`MoveTo` outcomes and the
/// actions a steer cancelled).
#[must_use]
pub fn render_move_counters(s: &ScriptStats) -> String {
    format!(
        "moves: arrived {}, interrupted {}, ended out of range {}; actions cancelled by steer {}\n",
        s.moves_arrived,
        s.moves_interrupted,
        s.moves_ended_out_of_range,
        s.actions_cancelled_by_steer
    )
}

/// How close (ground distance, mm) the follower must come to a path corner
/// before it heads for the next one: two run steps.
pub const FOLLOW_REACH_MM: i64 = 150;

/// Parses a `TICK:X,Y[,Z]` follow target (millimetres).
///
/// # Errors
///
/// Malformed text.
pub fn parse_follow(text: &str, default_z: i64) -> anyhow::Result<(u64, Position)> {
    let (tick, point) = text
        .split_once(':')
        .with_context(|| format!("expected TICK:X,Y[,Z], got `{text}`"))?;
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    Ok((tick, crate::module_cmd::parse_point(point, default_z)?))
}

/// The bot's steering as a player holding a direction key would do it: from
/// tick `start` it heads for the next corner of the path the core plans from
/// the player's position to `goal`, and it sends a `Steer` only when the
/// heading (quantised to 1/1024 turn) or the gait changes, like the
/// frontend's filter. Every fourth leg walks; a `Stop` follows the last
/// corner. It sends nothing while a lock blocks movement or a conversation
/// holds control (a frontend is stricter than the core there, ADR-0014
/// decision 1), and sends the held intent again once the actor is no longer
/// steering (a lock, a conversation or a script ended the steer).
///
/// It reads the world and the snapshot of the previous tick only, so it can
/// run beside the world it steers ([`follow_with_steers`] runs it on a
/// private copy; the combined driver of `module run` runs it live).
#[derive(Debug, Clone)]
pub struct Follower {
    player: EntityId,
    start: u64,
    goal: Position,
    corners: Option<Vec<Position>>,
    next: usize,
    last: Option<(u16, Gait)>,
    done: bool,
}

impl Follower {
    /// A follower of `player` toward `goal` from tick `start`.
    #[must_use]
    pub fn new(player: EntityId, (start, goal): (u64, Position)) -> Self {
        Self {
            player,
            start,
            goal,
            corners: None,
            next: 0,
            last: None,
            done: false,
        }
    }

    /// The `Steer` to send in `tick`, if any: `world` is the world before
    /// the tick's step, `snap` the snapshot after the previous tick.
    ///
    /// # Errors
    ///
    /// The player is gone, the world has no walkmesh, or there is no path.
    pub fn steer(
        &mut self,
        tick: u64,
        world: &World,
        snap: &WorldSnapshot,
    ) -> anyhow::Result<Option<CoreCommand>> {
        if tick < self.start || self.done {
            return Ok(None);
        }
        let player = self.player;
        let (here, _) = world.placement(player).context("the player is gone")?;
        if self.corners.is_none() {
            let path = world
                .plan_path(here, self.goal)
                .context("the world has no walkmesh")?
                .map_err(|e| anyhow::anyhow!("no path to the follow target: {e:?}"))?;
            let mesh = world.walkmesh().context("the world has no walkmesh")?;
            self.corners = Some(waypoints(mesh, here, &path.corners));
        }
        let list = self.corners.as_deref().unwrap_or_default();
        let near = |c: &Position| {
            let (dx, dy) = (c.x_mm - here.x_mm, c.y_mm - here.y_mm);
            dx * dx + dy * dy <= FOLLOW_REACH_MM * FOLLOW_REACH_MM
        };
        // A reached waypoint is left behind only when the step toward the
        // one after it is not blocked from here (or the waypoint is
        // exactly here): a corner a few millimetres away along a wall
        // would otherwise give a heading straight into that wall.
        let free_toward = |a: &Position| {
            let Some(mesh) = world.walkmesh() else {
                return true;
            };
            let Some(h) = facing_from_direction(a.x_mm - here.x_mm, a.y_mm - here.y_mm) else {
                return true;
            };
            let (dx, dy) =
                cotoroid_core::locomotion::heading_step(h, cotoroid_core::PLAYER_SPEED_MM_PER_TICK);
            let p = |v: i64| i32::try_from(v).unwrap_or(0);
            mesh.resolve_step([p(here.x_mm), p(here.y_mm), p(here.z_mm)], dx, dy)
                .is_some_and(|r| {
                    let (mx, my) = (
                        i64::from(r.end[0]) - here.x_mm,
                        i64::from(r.end[1]) - here.y_mm,
                    );
                    4 * (mx * mx + my * my)
                        >= cotoroid_core::PLAYER_SPEED_MM_PER_TICK
                            * cotoroid_core::PLAYER_SPEED_MM_PER_TICK
                })
        };
        while self.next < list.len() && near(&list[self.next]) {
            let exact = list[self.next].x_mm == here.x_mm && list[self.next].y_mm == here.y_mm;
            if exact || list.get(self.next + 1).is_none_or(&free_toward) {
                self.next += 1;
            } else {
                break;
            }
        }
        let wanted = match list.get(self.next) {
            None => {
                self.done = true;
                Some((Facing(0), Gait::Stop))
            }
            Some(c) => facing_from_direction(c.x_mm - here.x_mm, c.y_mm - here.y_mm).map(|h| {
                let gait = if self.next % 4 == 3 {
                    Gait::Walk
                } else {
                    Gait::Run
                };
                (h, gait)
            }),
        };
        // Like the frontend: nothing is sent while a lock blocks movement or
        // a conversation holds control, and the held intent is sent again
        // once the actor is not steering.
        let locked = snap.control.locks.iter().any(|l| {
            l.blocks
                .contains(&cotoroid_protocol::CommandClass::Movement)
        }) || matches!(snap.control.context, PlayContext::Conversation { .. });
        let steering = snap
            .entities
            .iter()
            .any(|e| e.id == player && e.gait.is_some() && e.target.is_none());
        if locked || (!steering && self.last.is_some_and(|l| l.1 != Gait::Stop)) {
            self.last = None;
        }
        let Some((heading, gait)) = wanted.filter(|_| !locked) else {
            return Ok(None);
        };
        let key = (heading.0 >> 6, gait);
        if self.last == Some(key) {
            return Ok(None);
        }
        self.last = Some(key);
        Ok(Some(CoreCommand::Steer {
            actor: player,
            heading,
            gait,
        }))
    }
}

/// Drives `player` with `Steer` commands along the path the core plans, at
/// `start`, from the player's position to `goal`: the [`Follower`]'s
/// commands, chosen from a private run of `world` with `script` (so they are
/// a pure function of the world and the script) and returned as scheduled
/// commands for the real run; their ids are placeholders until
/// `number_commands`. Replies to conversations are not part of that private
/// run; a run that answers conversations uses the live driver instead
/// (`module run --steer-follow` with `--dialogue-choose`).
///
/// # Errors
///
/// No player, or no path from the player's position at `start` to `goal`.
pub fn follow_with_steers(
    world: &World,
    script: &[ScheduledCommand],
    follow: (u64, Position),
    ticks: u64,
) -> anyhow::Result<Vec<ScheduledCommand>> {
    let player = world.player().context("the world has no player")?;
    let mut w = world.clone();
    let mut follower = Follower::new(player, follow);
    let mut out: Vec<ScheduledCommand> = Vec::new();
    let mut snap = w.snapshot();
    for tick in 1..=ticks {
        let mut batch: Vec<Command> = script
            .iter()
            .filter(|c| c.tick == tick)
            .map(ScheduledCommand::envelope)
            .collect();
        if let Some(command) = follower.steer(tick, &w, &snap)? {
            let command = ScheduledCommand {
                tick,
                id: CommandId(0),
                command,
            };
            batch.push(command.envelope());
            out.push(command);
        }
        snap = w.step(&batch).1;
    }
    Ok(out)
}

/// What [`run_follow_with_dialogue`] produced.
#[derive(Debug)]
pub struct FollowDialogueRun {
    /// The run, as the explicit command list (the words printed from it)
    /// replays it.
    pub report: RunReport,
    /// The world after the last tick.
    pub world: World,
    /// The followed steers, numbered in the script they are part of.
    pub steers: Vec<ScheduledCommand>,
    /// The replies sent, numbered after the script and the steers.
    pub replies: Vec<ScheduledCommand>,
    /// The prompts answered.
    pub prompts: Vec<AnsweredPrompt>,
}

/// A run that follows a path with steers (the [`Follower`]) and answers
/// every reply prompt of its conversations (`plan`), the two schedules
/// merged in tick order (ADR-0012 amendment 4).
///
/// The steering decisions depend on what the conversations do to the player,
/// so they are made live, beside the dialogue driver, from the snapshot of
/// the previous tick (a private first run, with provisional ids). The
/// generated steers are then numbered into `script` after its moves and
/// steers and before its interactions, the replies after everything, and
/// the whole list is run again as a plain command script: that second run
/// is the result, so printing its words (`--steer`, `--reply`) and running
/// them gives the same hash. The two runs must end in the same snapshot
/// (command ids reach events only); a mismatch is an error.
///
/// `script` is numbered from 1 by the caller's `number_commands` order
/// (moves, steers, interactions; no steers followed yet).
///
/// # Errors
///
/// No player or path for the follower, a hashing error, or the two runs
/// disagreeing.
pub fn run_follow_with_dialogue(
    world: World,
    script: &[ScheduledCommand],
    follow: (u64, Position),
    ticks: u64,
    plan: &DialoguePlan,
) -> anyhow::Result<FollowDialogueRun> {
    let player = world.player().context("the world has no player")?;
    let mut follower = Follower::new(player, follow);
    let mut failure: Option<anyhow::Error> = None;
    let first = cotoroid_core::run_with_dialogue_driven(
        world.clone(),
        script,
        ticks,
        plan,
        u64::try_from(script.len())
            .unwrap_or(u64::MAX)
            .saturating_add(1),
        &mut |tick, w, snap| match follower.steer(tick, w, snap) {
            Ok(command) => command.into_iter().collect(),
            Err(e) => {
                failure.get_or_insert(e);
                Vec::new()
            }
        },
    )
    .context("the live run failed")?;
    if let Some(e) = failure {
        return Err(e);
    }
    // The explicit script: steers before the first interaction.
    let at = script
        .iter()
        .position(|c| matches!(c.command, CoreCommand::Interact { .. }))
        .unwrap_or(script.len());
    let mut numbered: Vec<ScheduledCommand> = script[..at].to_vec();
    numbered.extend(first.driven.iter().cloned());
    numbered.extend(script[at..].iter().cloned());
    number_commands(&mut numbered, 1);
    let steers: Vec<ScheduledCommand> = numbered[at..at + first.driven.len()].to_vec();
    let mut replies = first.replies.clone();
    let mut next = u64::try_from(numbered.len())
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    for r in &mut replies {
        r.id = CommandId(next);
        next = next.saturating_add(1);
    }
    let mut all = numbered.clone();
    all.extend(replies.iter().cloned());
    let (report, world) =
        cotoroid_core::run_scheduled_keep(world, &all, ticks).context("the explicit run failed")?;
    if report.snapshot != first.report.snapshot {
        bail!(
            "the explicit replay of the followed steers and replies ended in another state than the live run (live hash {}, replay hash {})",
            first.report.hash,
            report.hash
        );
    }
    Ok(FollowDialogueRun {
        report,
        world,
        steers,
        replies,
        prompts: first.prompts,
    })
}

/// The follower's waypoints: the path corners, each but the last followed by
/// a point [`FOLLOW_REACH_MM`] past it along the incoming direction when
/// that point is walkable. Funnel corners lie on wall vertices, so heading
/// for the next corner from just short of one would push into the wall.
fn waypoints(
    mesh: &cotoroid_core::AreaWalkmesh,
    start: Position,
    corners: &[[i32; 3]],
) -> Vec<Position> {
    let mut out = Vec::new();
    let mut prev = start;
    for (i, c) in corners.iter().enumerate() {
        let c = Position::new(c[0].into(), c[1].into(), c[2].into());
        out.push(c);
        let (dx, dy) = (c.x_mm - prev.x_mm, c.y_mm - prev.y_mm);
        let len = i64::try_from(
            (i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)).isqrt(),
        )
        .unwrap_or(0);
        if i + 1 < corners.len() && len > 0 {
            let past = Position::new(
                c.x_mm + dx * FOLLOW_REACH_MM / len,
                c.y_mm + dy * FOLLOW_REACH_MM / len,
                c.z_mm,
            );
            let p = |v: i64| i32::try_from(v).unwrap_or(0);
            if mesh
                .locate_walkable([p(past.x_mm), p(past.y_mm), p(past.z_mm)])
                .is_some()
            {
                out.push(past);
            }
        }
        prev = c;
    }
    out
}

/// `TICK:FACING:GAIT` words of steer commands (for re-running a follower's
/// script with `--steer`, or in a frontend smoke test).
#[must_use]
pub fn steer_words(script: &[ScheduledCommand]) -> String {
    script
        .iter()
        .filter_map(|c| match c.command {
            CoreCommand::Steer { heading, gait, .. } => Some(format!(
                "{}:{}:{}",
                c.tick,
                heading.0,
                match gait {
                    Gait::Stop => "stop",
                    Gait::Walk => "walk",
                    Gait::Run => "run",
                }
            )),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How many of the player's moves in `events` end off the walkable mesh
/// (`None` without a walkmesh), and how many moves there were. After a module
/// change only the moves in the module `world` is in count (the mesh is its).
#[must_use]
pub fn player_moves_off_mesh(world: &World, events: &[CoreEvent]) -> Option<(u64, u64)> {
    let mesh = world.walkmesh()?;
    let player = world.player()?;
    let mut moves = 0;
    let mut off = 0;
    let from = events
        .iter()
        .rposition(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        .unwrap_or(0);
    for e in &events[from..] {
        if let CoreEvent::EntityMoved { entity, to, .. } = e
            && *entity == player
        {
            moves += 1;
            let c = |v: i64| i32::try_from(v).unwrap_or(i32::MAX);
            if mesh
                .locate_walkable([c(to.x_mm), c(to.y_mm), c(to.z_mm)])
                .is_none()
            {
                off += 1;
            }
        }
    }
    Some((moves, off))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
    use cotoroid_core::{load_module, number_commands, run_scheduled_keep};

    #[test]
    fn steer_follow_reaches_the_goal_on_the_mesh_and_replays() {
        let m = synthetic::manager().expect("synthetic stack");
        let world = load_module(&m, SYNTHETIC_MODULE, 0).expect("loads").world;
        let player = world.player().expect("player");
        // Round the wall to the far side of room 0 (`cotoroid_core::synthetic`).
        let goal = Position::new(5_000, 1_500, 0);
        let steers = follow_with_steers(&world, &[], (1, goal), 400).expect("path");
        assert!(steers.len() >= 2, "{}", steer_words(&steers));
        assert!(matches!(
            steers.last().map(|s| &s.command),
            Some(CoreCommand::Steer {
                gait: Gait::Stop,
                ..
            })
        ));
        let mut script = steers.clone();
        number_commands(&mut script, 1);
        let (report, end) = run_scheduled_keep(world.clone(), &script, 400).expect("run");
        let (p, _) = end.placement(player).expect("player");
        let (dx, dy) = (p.x_mm - goal.x_mm, p.y_mm - goal.y_mm);
        assert!(
            dx * dx + dy * dy <= FOLLOW_REACH_MM * FOLLOW_REACH_MM,
            "{p:?}"
        );
        let (moves, off) = player_moves_off_mesh(&end, &report.events).expect("walkmesh");
        assert!(moves > 50);
        assert_eq!(off, 0);
        // The printed words give the same run.
        let mut again: Vec<ScheduledCommand> = steer_words(&steers)
            .split(' ')
            .map(|w| parse_steer(w, player).expect("word"))
            .collect();
        number_commands(&mut again, 1);
        let (report2, _) = run_scheduled_keep(world, &again, 400).expect("run");
        assert_eq!(report.hash, report2.hash);
        assert_eq!(
            parse_follow("7:1,2", 9).expect("follow"),
            (7, Position::new(1, 2, 9))
        );
        assert!(parse_follow("7", 0).is_err());
    }

    #[test]
    fn steer_parses() {
        let actor = EntityId::new(0, 0);
        let s = parse_steer("5:16384:walk", actor).unwrap();
        assert_eq!(s.tick, 5);
        assert_eq!(
            s.command,
            CoreCommand::Steer {
                actor,
                heading: Facing(16_384),
                gait: Gait::Walk
            }
        );
        let s = parse_steer(" 9 : 0 : STOP ", actor).unwrap();
        assert!(matches!(
            s.command,
            CoreCommand::Steer {
                gait: Gait::Stop,
                ..
            }
        ));
        assert!(parse_steer("5:65535:run", actor).is_ok());
        for bad in [
            "",
            "5",
            "5:0",
            "5:0:run:1",
            "x:0:run",
            "5:65536:run",
            "5:-1:run",
            "5:1.5:run",
            "5:0:sprint",
        ] {
            assert!(parse_steer(bad, actor).is_err(), "`{bad}` should fail");
        }
    }

    fn run_steer_script(texts: &[&str], ticks: u64) -> (World, RunReport) {
        let manager = synthetic::manager().unwrap();
        let loaded = load_module(&manager, SYNTHETIC_MODULE, 0).unwrap();
        let player = loaded.world.player().unwrap();
        let mut script: Vec<ScheduledCommand> = texts
            .iter()
            .map(|t| parse_steer(t, player).unwrap())
            .collect();
        number_commands(&mut script, 1);
        let (report, world) = run_scheduled_keep(loaded.world, &script, ticks).unwrap();
        (world, report)
    }

    #[test]
    fn ids_follow_list_order() {
        let actor = EntityId::new(0, 0);
        let mut script = vec![
            parse_steer("3:0:run", actor).unwrap(),
            parse_steer("1:0:walk", actor).unwrap(),
        ];
        number_commands(&mut script, 1);
        assert_eq!(script[0].id, CommandId(1));
        assert_eq!(script[1].id, CommandId(2));
    }

    #[test]
    fn report_counts_results_stops_and_moves() {
        // Two steers in one batch (the first is superseded), a later steer
        // and a stop.
        let (world, report) =
            run_steer_script(&["2:0:run", "5:16384:walk", "5:32768:run", "9:0:stop"], 12);
        let text = render_control_run(&world, &report);
        assert!(
            text.contains("command results: 4 (accepted 3, superseded 1, rejected 0)"),
            "{text}"
        );
        assert!(text.contains("accepted=3"), "{text}");
        assert!(text.contains("superseded=1"), "{text}");
        assert!(
            text.contains("locks: taken none; extended none; unchanged none; released none"),
            "{text}"
        );
        assert!(
            text.contains("steer: stopped none (0 SteerStopped events)"),
            "{text}"
        );
        assert!(!text.contains("WARNING"), "{text}");
        assert!(text.contains("moves: "), "{text}");
    }

    #[test]
    fn a_move_intent_ends_a_steer_and_is_reported() {
        let manager = synthetic::manager().unwrap();
        let loaded = load_module(&manager, SYNTHETIC_MODULE, 0).unwrap();
        let player = loaded.world.player().unwrap();
        let mut script = vec![
            parse_steer("1:0:run", player).unwrap(),
            crate::module_cmd::parse_move("4:3000,500", player, 0).unwrap(),
        ];
        number_commands(&mut script, 1);
        let (report, world) = run_scheduled_keep(loaded.world, &script, 6).unwrap();
        let text = render_control_run(&world, &report);
        assert!(
            text.contains("steer: stopped move_intent=1 (1 SteerStopped events)"),
            "{text}"
        );
        assert!(!text.contains("WARNING"), "{text}");
    }

    #[test]
    fn move_counters_line() {
        let s = ScriptStats {
            moves_arrived: 3,
            moves_interrupted: 2,
            moves_ended_out_of_range: 1,
            actions_cancelled_by_steer: 4,
            ..ScriptStats::default()
        };
        assert_eq!(
            render_move_counters(&s),
            "moves: arrived 3, interrupted 2, ended out of range 1; actions cancelled by steer 4
"
        );
    }

    #[test]
    fn rejected_steers_are_counted_by_reason() {
        let manager = synthetic::manager().unwrap();
        let loaded = load_module(&manager, SYNTHETIC_MODULE, 0).unwrap();
        let mut script = vec![parse_steer("1:0:run", EntityId::new(9_999, 0)).unwrap()];
        number_commands(&mut script, 1);
        let (report, world) = run_scheduled_keep(loaded.world, &script, 3).unwrap();
        let text = render_control_run(&world, &report);
        assert!(text.contains("rejected 1"), "{text}");
        assert!(text.contains("rejected:unknown_entity=1"), "{text}");
    }
}
