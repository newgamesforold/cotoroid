// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlaytestError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "invalid run name `{0}`: must be 1-64 ASCII alphanumeric, '_' or '-' characters, and not a reserved device name"
    )]
    InvalidRunName(String),
    #[error(
        "invalid seed range `{0}`: use A..B (both included, at most 10000 seeds) or a single seed"
    )]
    InvalidSeedRange(String),
    #[error("invalid tick range `{0}`: use FROM..TO (both included) or a single tick")]
    InvalidTickRange(String),
    #[error("run `{0}` already exists; refusing to overwrite")]
    RunAlreadyExists(String),
    #[error("log directory `{0}` is outside approved private logs")]
    UnapprovedLogDirectory(PathBuf),
    #[error("recording header is incompatible: {0}")]
    IncompatibleHeader(String),
    #[error(
        "recording is incompatible with the current content: fingerprint `{key}` differs (recorded {recorded}, current {current}); re-record the run against this content"
    )]
    ContentMismatch {
        key: String,
        recorded: String,
        current: String,
    },
    #[error("malformed recording file `{0}`: {1}")]
    MalformedRecording(PathBuf, String),
    #[error("exceeded maximum of 2 query rounds in tick {tick}")]
    ExceededQueryRounds { tick: u64 },
    #[error("policy emitted multiple commands in tick {tick}")]
    ExcessiveCommands { tick: u64 },
    #[error("policy error: {0}")]
    Policy(String),
    #[error("engine failure: {0}")]
    Engine(String),
    #[error(
        "replay diverged at interval {interval_start}..={interval_end}: expected {expected}, got {actual}"
    )]
    ReplayMismatch {
        interval_start: u64,
        interval_end: u64,
        expected: String,
        actual: String,
    },
}
