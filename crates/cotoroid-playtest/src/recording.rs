// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use cotoroid_core::PlayerSpec;
use cotoroid_protocol::CoreCommand;
use serde::{Deserialize, Serialize};

use crate::decision::{CandidateScore, ChosenAction, DecisionReason, GoalInfo};
use crate::error::PlaytestError;
use crate::scenario::ScenarioConfig;

/// Format version for recording schema.
///
/// - 1: first format. `content_fingerprints` was always empty and
///   a checkpoint was written on almost every tick. No longer read.
/// - 2: `content_fingerprints` holds the keys of [`crate::fingerprint`] and
///   checkpoints are written only at the interval, on module changes and on
///   ticks that send a state-changing command (see
///   [`crate::runner::checkpoint_due`]).
pub const RECORDING_FORMAT_VERSION: u32 = 2;
/// Default policy version.
pub const POLICY_VERSION: &str = "route-v193";

/// Reserved Windows device names forbidden as file/folder names.
const RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates that a run name is a portable, safe single directory component.
///
/// # Errors
/// Returns [`PlaytestError::InvalidRunName`] if the name does not comply.
pub fn validate_run_name(name: &str) -> Result<(), PlaytestError> {
    if name.is_empty() || name.len() > 64 {
        return Err(PlaytestError::InvalidRunName(name.to_string()));
    }

    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(PlaytestError::InvalidRunName(name.to_string()));
    }

    let upper = name.to_ascii_uppercase();
    // `sweeps` is the folder of the sweep summaries next to the recordings.
    if upper == "SWEEPS" || RESERVED_NAMES.contains(&upper.as_str()) {
        return Err(PlaytestError::InvalidRunName(name.to_string()));
    }

    Ok(())
}

/// Resolves and validates a playtest run directory.
///
/// # Errors
/// Returns [`PlaytestError`] if the name is invalid, unapproved, or already exists.
pub fn resolve_run_dir(
    playtest_logs: &Path,
    approved_logs_root: &Path,
    name: &str,
) -> Result<PathBuf, PlaytestError> {
    validate_run_name(name)?;

    if !playtest_logs.starts_with(approved_logs_root) {
        return Err(PlaytestError::UnapprovedLogDirectory(
            playtest_logs.to_path_buf(),
        ));
    }

    let run_dir = playtest_logs.join(name);
    if run_dir.exists() {
        return Err(PlaytestError::RunAlreadyExists(name.to_string()));
    }

    Ok(run_dir)
}

/// Final outcome of a playtest run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalOutcome {
    Completed,
    /// Legacy (an earlier policy): the player character died. Recordings and
    /// sweep summaries of older runs carry it; a run now ends with `PartyDown`.
    PlayerDied,
    /// Every member of the party is down (`CoreEvent::PartyDown`, 69a). A
    /// dead player with a living companion is not the end of a run.
    PartyDown,
    Stalled,
    LockedControlTimeout,
    /// The run kept changing between modules it had already entered, with no
    /// experience, journal or party change (see
    /// [`crate::ScenarioConfig::cycle_module_changes`]).
    Cycling,
    /// No experience, no journal change, no first-time module and no party
    /// change for [`crate::ScenarioConfig::no_progress_ticks`] ticks.
    NoProgress,
    TickLimit,
    EngineFailure,
    PolicyFailure,
    ReplayMismatch,
    IncompatibleRecording,
    Interrupted,
}

impl TerminalOutcome {
    /// Return standard process exit code:
    /// - 0: Completed successfully / matching replay
    /// - 1: Valid run ended unsuccessfully or replay diverged
    /// - 2: Configuration / engine / policy / runner error
    #[must_use]
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Completed => 0,
            Self::PlayerDied
            | Self::PartyDown
            | Self::Stalled
            | Self::LockedControlTimeout
            | Self::Cycling
            | Self::NoProgress
            | Self::TickLimit
            | Self::ReplayMismatch
            | Self::Interrupted => 1,
            Self::EngineFailure | Self::PolicyFailure | Self::IncompatibleRecording => 2,
        }
    }
}

/// Top-level metadata for a recorded playtest run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingHeader {
    pub format_version: u32,
    pub build_commit: String,
    pub dirty: bool,
    pub protocol_version: u32,
    pub policy_version: String,
    pub scenario: ScenarioConfig,
    pub player_spec: PlayerSpec,
    pub seed: u64,
    /// Fingerprints of the content the run started from, by key (see
    /// [`crate::fingerprint`]). A replay refuses a recording whose values
    /// differ from the current content.
    pub content_fingerprints: BTreeMap<String, String>,
}

/// One recorded command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRecord {
    pub tick: u64,
    pub command_id: u64,
    pub command: CoreCommand,
}

/// One recorded decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRecord {
    pub tick: u64,
    pub chosen_action: Option<ChosenAction>,
    pub goal: Option<GoalInfo>,
    pub reasons: Vec<DecisionReason>,
    pub candidates: Vec<CandidateScore>,
    /// How many consecutive ticks after the previous record repeated its goal
    /// and action without a new command (the runner writes a record only when
    /// something changes). Records of older recordings read as 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub repeats: u64,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// One recorded verification checkpoint digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub tick: u64,
    pub event_count: usize,
    pub digest: String,
}

/// Final summary report written to report.json.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaytestReport {
    pub outcome: TerminalOutcome,
    pub completed: bool,
    pub final_tick: u64,
    pub commands_sent: usize,
    pub decisions_made: usize,
    pub checkpoints_recorded: usize,
    pub diagnostics: Vec<String>,
}

/// Incremental recording file writer.
#[derive(Debug)]
pub struct RecordingWriter {
    run_dir: PathBuf,
    commands_file: BufWriter<File>,
    decisions_file: BufWriter<File>,
    checks_file: BufWriter<File>,
    milestones_file: BufWriter<File>,
    commands_count: usize,
    decisions_count: usize,
    checkpoints_count: usize,
}

impl RecordingWriter {
    /// Create run directory, write header.json and initial report.json.
    ///
    /// # Errors
    /// Returns [`PlaytestError`] on I/O or JSON failure.
    pub fn create(run_dir: &Path, header: &RecordingHeader) -> Result<Self, PlaytestError> {
        std::fs::create_dir_all(run_dir).map_err(|e| PlaytestError::Io {
            path: run_dir.to_path_buf(),
            source: e,
        })?;

        // Write header.json
        let header_path = run_dir.join("header.json");
        let header_bytes = serde_json::to_vec_pretty(header)?;
        std::fs::write(&header_path, header_bytes).map_err(|e| PlaytestError::Io {
            path: header_path,
            source: e,
        })?;

        // Initial report marked as Interrupted (replaced on normal finish)
        let initial_report = PlaytestReport {
            outcome: TerminalOutcome::Interrupted,
            completed: false,
            final_tick: 0,
            commands_sent: 0,
            decisions_made: 0,
            checkpoints_recorded: 0,
            diagnostics: vec!["recording initialized".to_string()],
        };
        let report_path = run_dir.join("report.json");
        let report_bytes = serde_json::to_vec_pretty(&initial_report)?;
        std::fs::write(&report_path, report_bytes).map_err(|e| PlaytestError::Io {
            path: report_path,
            source: e,
        })?;

        let open_jsonl = |name: &str| -> Result<BufWriter<File>, PlaytestError> {
            let path = run_dir.join(name);
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| PlaytestError::Io { path, source: e })?;
            Ok(BufWriter::new(file))
        };

        Ok(Self {
            run_dir: run_dir.to_path_buf(),
            commands_file: open_jsonl("commands.jsonl")?,
            decisions_file: open_jsonl("decisions.jsonl")?,
            checks_file: open_jsonl("checks.jsonl")?,
            milestones_file: open_jsonl("milestones.jsonl")?,
            commands_count: 0,
            decisions_count: 0,
            checkpoints_count: 0,
        })
    }

    /// Record a command.
    pub fn record_command(&mut self, record: &CommandRecord) -> Result<(), PlaytestError> {
        serde_json::to_writer(&mut self.commands_file, record)?;
        self.commands_file
            .write_all(b"\n")
            .map_err(|e| PlaytestError::Io {
                path: self.run_dir.join("commands.jsonl"),
                source: e,
            })?;
        self.commands_file.flush().map_err(|e| PlaytestError::Io {
            path: self.run_dir.join("commands.jsonl"),
            source: e,
        })?;
        self.commands_count += 1;
        Ok(())
    }

    /// Record a decision.
    pub fn record_decision(&mut self, record: &DecisionRecord) -> Result<(), PlaytestError> {
        serde_json::to_writer(&mut self.decisions_file, record)?;
        self.decisions_file
            .write_all(b"\n")
            .map_err(|e| PlaytestError::Io {
                path: self.run_dir.join("decisions.jsonl"),
                source: e,
            })?;
        self.decisions_file.flush().map_err(|e| PlaytestError::Io {
            path: self.run_dir.join("decisions.jsonl"),
            source: e,
        })?;
        self.decisions_count += 1;
        Ok(())
    }

    /// Record a verification checkpoint.
    pub fn record_checkpoint(&mut self, record: &CheckpointRecord) -> Result<(), PlaytestError> {
        serde_json::to_writer(&mut self.checks_file, record)?;
        self.checks_file
            .write_all(b"\n")
            .map_err(|e| PlaytestError::Io {
                path: self.run_dir.join("checks.jsonl"),
                source: e,
            })?;
        self.checks_file.flush().map_err(|e| PlaytestError::Io {
            path: self.run_dir.join("checks.jsonl"),
            source: e,
        })?;
        self.checkpoints_count += 1;
        Ok(())
    }

    /// Record a milestone line (`milestones.jsonl`): one JSON object per line.
    /// Observation only; replay never reads the file.
    pub fn record_milestone<T: Serialize>(&mut self, record: &T) -> Result<(), PlaytestError> {
        let path = self.run_dir.join("milestones.jsonl");
        serde_json::to_writer(&mut self.milestones_file, record)?;
        self.milestones_file
            .write_all(b"\n")
            .and_then(|()| self.milestones_file.flush())
            .map_err(|e| PlaytestError::Io { path, source: e })
    }

    /// Appends one reached goal milestone to `goals.jsonl` (policy route-v21).
    /// Goals are rare, so the file is opened for each line.
    pub fn record_goal<T: Serialize>(&mut self, record: &T) -> Result<(), PlaytestError> {
        let path = self.run_dir.join("goals.jsonl");
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(&line))
            .map_err(|e| PlaytestError::Io { path, source: e })
    }

    /// Writes `name` (a plain file name) into the run directory, replacing it.
    pub fn write_run_file(&self, name: &str, bytes: &[u8]) -> Result<(), PlaytestError> {
        let path = self.run_dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| PlaytestError::Io { path, source: e })
    }

    /// Finalize recording and write final report.json.
    pub fn finish(
        &mut self,
        outcome: TerminalOutcome,
        final_tick: u64,
        diagnostics: Vec<String>,
    ) -> Result<PlaytestReport, PlaytestError> {
        let report = PlaytestReport {
            outcome,
            completed: outcome == TerminalOutcome::Completed,
            final_tick,
            commands_sent: self.commands_count,
            decisions_made: self.decisions_count,
            checkpoints_recorded: self.checkpoints_count,
            diagnostics,
        };

        let report_path = self.run_dir.join("report.json");
        let report_bytes = serde_json::to_vec_pretty(&report)?;
        std::fs::write(&report_path, report_bytes).map_err(|e| PlaytestError::Io {
            path: report_path,
            source: e,
        })?;

        Ok(report)
    }
}

/// Helper to detect git commit and dirty status of repository.
#[must_use]
pub fn detect_build_info(repo_root: &Path) -> (String, bool) {
    let commit = git_head(repo_root).unwrap_or_else(|| "unknown".to_string());
    let dirty = git_dirty(repo_root).unwrap_or(false);
    (commit, dirty)
}

fn git_head(repo: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (sha.len() >= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

fn git_dirty(repo: &Path) -> Option<bool> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(!out.stdout.is_empty())
}
