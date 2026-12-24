// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use cotoroid_core::World;
use cotoroid_protocol::{Command, CommandId, CoreEvent, PROTOCOL_VERSION, WorldSnapshot};

use crate::error::PlaytestError;
use crate::fingerprint::verify_content_fingerprints;
use crate::recording::{
    CheckpointRecord, CommandRecord, PlaytestReport, RECORDING_FORMAT_VERSION, RecordingHeader,
    TerminalOutcome,
};
use crate::runner::compute_checkpoint_digest;

/// Loads recorded commands from commands.jsonl.
///
/// # Errors
/// Returns [`PlaytestError`] on file read or parse error.
pub fn load_recorded_commands(
    commands_path: &Path,
) -> Result<BTreeMap<u64, Vec<Command>>, PlaytestError> {
    if !commands_path.exists() {
        return Ok(BTreeMap::new());
    }

    let file = File::open(commands_path).map_err(|e| PlaytestError::Io {
        path: commands_path.to_path_buf(),
        source: e,
    })?;
    let reader = BufReader::new(file);
    let mut map: BTreeMap<u64, Vec<Command>> = BTreeMap::new();

    for (line_idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| PlaytestError::Io {
            path: commands_path.to_path_buf(),
            source: e,
        })?;
        if line.trim().is_empty() {
            continue;
        }
        let rec: CommandRecord = serde_json::from_str(&line).map_err(|e| {
            PlaytestError::MalformedRecording(
                commands_path.to_path_buf(),
                format!("line {}: {e}", line_idx + 1),
            )
        })?;

        map.entry(rec.tick).or_default().push(Command {
            id: CommandId(rec.command_id),
            body: rec.command,
        });
    }

    Ok(map)
}

/// Loads recorded checkpoints from checks.jsonl.
///
/// # Errors
/// Returns [`PlaytestError`] on file read or parse error.
pub fn load_recorded_checkpoints(
    checks_path: &Path,
) -> Result<Vec<CheckpointRecord>, PlaytestError> {
    let file = File::open(checks_path).map_err(|e| PlaytestError::Io {
        path: checks_path.to_path_buf(),
        source: e,
    })?;
    let reader = BufReader::new(file);
    let mut checks = Vec::new();

    for (line_idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| PlaytestError::Io {
            path: checks_path.to_path_buf(),
            source: e,
        })?;
        if line.trim().is_empty() {
            continue;
        }
        let rec: CheckpointRecord = serde_json::from_str(&line).map_err(|e| {
            PlaytestError::MalformedRecording(
                checks_path.to_path_buf(),
                format!("line {}: {e}", line_idx + 1),
            )
        })?;
        checks.push(rec);
    }

    Ok(checks)
}

/// Loads and validates recording header.
///
/// # Errors
/// Returns [`PlaytestError`] if header is missing, malformed, or incompatible.
pub fn load_recording_header(run_dir: &Path) -> Result<RecordingHeader, PlaytestError> {
    let header_path = run_dir.join("header.json");
    let file = File::open(&header_path).map_err(|e| PlaytestError::Io {
        path: header_path.clone(),
        source: e,
    })?;
    let raw: serde_json::Value = serde_json::from_reader(file).map_err(|e| {
        PlaytestError::MalformedRecording(header_path.clone(), format!("cannot parse header: {e}"))
    })?;

    // The format version is read before the rest of the header so that a
    // recording of another format is refused as such, not as a parse error.
    let found = raw
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            PlaytestError::MalformedRecording(
                header_path.clone(),
                "header has no numeric format_version".to_owned(),
            )
        })?;
    if found != u64::from(RECORDING_FORMAT_VERSION) {
        return Err(PlaytestError::IncompatibleHeader(format!(
            "recording format version {found} is not supported (this build reads version {RECORDING_FORMAT_VERSION}); record the run again"
        )));
    }

    let header: RecordingHeader = serde_json::from_value(raw).map_err(|e| {
        PlaytestError::MalformedRecording(header_path, format!("cannot parse header: {e}"))
    })?;
    if header.protocol_version != PROTOCOL_VERSION {
        return Err(PlaytestError::IncompatibleHeader(format!(
            "protocol version {} != supported {}",
            header.protocol_version, PROTOCOL_VERSION
        )));
    }

    Ok(header)
}

/// Headless replayer that reproduces a recorded playtest run with policy disabled.
#[derive(Debug)]
pub struct PlaytestReplayer {
    pub world: World,
    pub run_dir: std::path::PathBuf,
    pub header: RecordingHeader,
    pub commands: BTreeMap<u64, Vec<Command>>,
    pub checkpoints: Vec<CheckpointRecord>,
}

impl PlaytestReplayer {
    /// Create a new playtest replayer from a recorded run directory.
    ///
    /// # Errors
    /// Returns [`PlaytestError`] on invalid run directory or incompatible recording.
    pub fn open(run_dir: &Path, world: World) -> Result<Self, PlaytestError> {
        let header = load_recording_header(run_dir)?;
        let commands = load_recorded_commands(&run_dir.join("commands.jsonl"))?;
        let checkpoints = load_recorded_checkpoints(&run_dir.join("checks.jsonl"))?;

        Ok(Self {
            world,
            run_dir: run_dir.to_path_buf(),
            header,
            commands,
            checkpoints,
        })
    }

    /// Refuses the replay when the recording's content fingerprints differ from
    /// `current` (see [`crate::fingerprint::content_fingerprints`]).
    ///
    /// # Errors
    /// [`PlaytestError::ContentMismatch`] naming the first differing key.
    pub fn check_content(&self, current: &BTreeMap<String, String>) -> Result<(), PlaytestError> {
        verify_content_fingerprints(&self.header.content_fingerprints, current)
    }

    /// Replay recorded commands and verify all sparse checkpoints match exactly.
    ///
    /// # Errors
    /// Returns [`PlaytestError`] on digest mismatch or runner error.
    pub fn replay(&mut self) -> Result<PlaytestReport, PlaytestError> {
        self.replay_observed(&mut |_, _| {})
    }

    /// Like [`Self::replay`], and calls `observer` with the tick and the core
    /// events of every step (the tick is the one the step finished, as in
    /// `checks.jsonl` and in the events' own `tick` fields). The observer only
    /// reads: the events it sees are the ones the digests cover, and nothing it
    /// does can change them.
    ///
    /// # Errors
    /// Returns [`PlaytestError`] on digest mismatch or runner error.
    pub fn replay_observed(
        &mut self,
        observer: &mut dyn FnMut(u64, &[CoreEvent]),
    ) -> Result<PlaytestReport, PlaytestError> {
        let mut last_digest = String::new();
        let mut accumulated_events = Vec::new();
        let mut prev_check_tick: u64 = 0;

        let checks_by_tick: BTreeMap<u64, &CheckpointRecord> =
            self.checkpoints.iter().map(|c| (c.tick, c)).collect();

        // 1. Verify tick 0 checkpoint
        let initial_snapshot = self.world.snapshot();
        let tick_0_digest = compute_checkpoint_digest(&last_digest, &[], &initial_snapshot)?;

        if let Some(expected_0) = checks_by_tick.get(&0)
            && tick_0_digest != expected_0.digest
        {
            return Err(PlaytestError::ReplayMismatch {
                interval_start: 0,
                interval_end: 0,
                expected: expected_0.digest.clone(),
                actual: tick_0_digest,
            });
        }
        last_digest = tick_0_digest;

        let final_tick = self.checkpoints.last().map_or(0, |c| c.tick);

        let mut current_tick: u64 = 0;
        while current_tick < final_tick {
            let empty_cmds = Vec::new();
            let cmds = self.commands.get(&current_tick).unwrap_or(&empty_cmds);

            let (step_events, step_snapshot) = self.world.step(cmds);
            current_tick += 1;
            observer(current_tick, &step_events);
            accumulated_events.extend(step_events);

            if let Some(expected_check) = checks_by_tick.get(&current_tick) {
                let digest =
                    compute_checkpoint_digest(&last_digest, &accumulated_events, &step_snapshot)?;

                if digest != expected_check.digest {
                    return Err(PlaytestError::ReplayMismatch {
                        interval_start: prev_check_tick,
                        interval_end: current_tick,
                        expected: expected_check.digest.clone(),
                        actual: digest,
                    });
                }

                last_digest = digest;
                accumulated_events.clear();
                prev_check_tick = current_tick;
            }
        }

        Ok(PlaytestReport {
            outcome: TerminalOutcome::Completed,
            completed: true,
            final_tick,
            commands_sent: self.commands.values().map(Vec::len).sum(),
            decisions_made: 0,
            checkpoints_recorded: self.checkpoints.len(),
            diagnostics: vec!["replay verified matching checkpoints".to_string()],
        })
    }
}

/// An inclusive range of ticks, for `playtest replay --events FROM..TO`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickRange {
    pub from: u64,
    pub to: u64,
}

impl TickRange {
    /// Parses `FROM..TO` (both ticks included) or a single tick.
    ///
    /// # Errors
    /// [`PlaytestError::InvalidTickRange`] on anything else or `TO < FROM`.
    pub fn parse(text: &str) -> Result<Self, PlaytestError> {
        crate::sweep::parse_inclusive_range(text)
            .map(|(from, to)| Self { from, to })
            .ok_or_else(|| PlaytestError::InvalidTickRange(text.to_string()))
    }

    /// Whether `tick` lies in the range.
    #[must_use]
    pub fn contains(&self, tick: u64) -> bool {
        (self.from..=self.to).contains(&tick)
    }
}

/// One line of event output: `t=<tick> <event as compact JSON>`.
#[must_use]
pub fn format_event_line(tick: u64, event: &CoreEvent) -> String {
    let json = serde_json::to_string(event).unwrap_or_else(|e| format!("\"unprintable: {e}\""));
    format!("t={tick} {json}")
}

/// The event lines of one replay step, in order, when `tick` is in `range`.
#[must_use]
pub fn event_lines(range: TickRange, tick: u64, events: &[CoreEvent]) -> Vec<String> {
    if !range.contains(tick) {
        return Vec::new();
    }
    events.iter().map(|e| format_event_line(tick, e)).collect()
}

/// Dense diagnosis finding the first tick of divergence between two simulation runners
/// within a mismatching interval.
pub fn dense_diagnose_divergence<F1, F2>(
    mut runner_baseline: F1,
    mut runner_candidate: F2,
    interval: (u64, u64),
) -> Option<u64>
where
    F1: FnMut(u64) -> (Vec<CoreEvent>, WorldSnapshot),
    F2: FnMut(u64) -> (Vec<CoreEvent>, WorldSnapshot),
{
    for tick in interval.0..=interval.1 {
        let (events_1, snap_1) = runner_baseline(tick);
        let (events_2, snap_2) = runner_candidate(tick);

        let h1 = compute_checkpoint_digest("", &events_1, &snap_1).ok()?;
        let h2 = compute_checkpoint_digest("", &events_2, &snap_2).ok()?;

        if h1 != h2 {
            return Some(tick);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::EntityId;

    #[test]
    fn tick_range_is_inclusive_and_takes_a_single_tick() {
        let r = TickRange::parse("41040..41340").unwrap();
        assert_eq!((r.from, r.to), (41_040, 41_340));
        assert!(r.contains(41_040) && r.contains(41_340));
        assert!(!r.contains(41_039) && !r.contains(41_341));
        let one = TickRange::parse("9").unwrap();
        assert!(one.contains(9) && !one.contains(10));
        for bad in ["", "..", "3..", "..3", "9..3", "x..y", "1..2..3"] {
            assert!(
                matches!(
                    TickRange::parse(bad),
                    Err(PlaytestError::InvalidTickRange(_))
                ),
                "`{bad}` should be refused"
            );
        }
    }

    #[test]
    fn event_lines_are_tick_labelled_json_in_range_only() {
        let ev = CoreEvent::TargetReached {
            tick: cotoroid_protocol::Tick(7),
            entity: EntityId::new(3, 0),
        };
        let range = TickRange::parse("5..7").unwrap();
        let lines = event_lines(range, 7, &[ev.clone(), ev.clone()]);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].starts_with("t=7 {\"TargetReached\""),
            "{}",
            lines[0]
        );
        assert!(event_lines(range, 8, std::slice::from_ref(&ev)).is_empty());
        assert!(event_lines(range, 4, std::slice::from_ref(&ev)).is_empty());
    }
}
