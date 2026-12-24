// SPDX-License-Identifier: GPL-3.0-or-later

//! The patch log of one namespace (or one loose mod): notes, warnings and
//! errors per operation, plus counts. It plays the part of PyKotor's
//! `PatchLogger`; the format is Cotoroid's own.

use serde::Serialize;

/// How serious a log entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    /// Information.
    Note,
    /// Something the owner should know; does not stop an apply.
    Warning,
    /// Something went wrong; a strict apply refuses.
    Error,
}

/// Which part of a mod an entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListKind {
    /// Reading the ini, `[Settings]`, required files.
    Config,
    /// `[InstallList]`.
    Install,
    /// `[TLKList]`.
    Tlk,
    /// `[2DAList]`.
    TwoDa,
    /// `[GFFList]`.
    Gff,
    /// `[CompileList]`.
    Compile,
    /// `[HACKList]`.
    Hack,
    /// `[SSFList]`.
    Ssf,
    /// Loose files.
    Loose,
}

/// One log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    /// Severity.
    pub level: LogLevel,
    /// The list it came from.
    pub list: ListKind,
    /// The file (or section) concerned, when there is one.
    pub file: Option<String>,
    /// What happened.
    pub message: String,
}

/// A patch log with counts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct PatchLog {
    /// Entries in order.
    pub entries: Vec<LogEntry>,
    /// Operations that wrote something.
    pub applied: usize,
    /// Operations skipped on purpose (`File#` over an existing file).
    pub skipped: usize,
}

impl PatchLog {
    fn push(&mut self, level: LogLevel, list: ListKind, file: Option<&str>, message: String) {
        self.entries.push(LogEntry {
            level,
            list,
            file: file.map(str::to_owned),
            message,
        });
    }

    /// Adds a note.
    pub fn note(&mut self, list: ListKind, file: Option<&str>, message: impl Into<String>) {
        self.push(LogLevel::Note, list, file, message.into());
    }

    /// Adds a warning.
    pub fn warning(&mut self, list: ListKind, file: Option<&str>, message: impl Into<String>) {
        self.push(LogLevel::Warning, list, file, message.into());
    }

    /// Adds an error.
    pub fn error(&mut self, list: ListKind, file: Option<&str>, message: impl Into<String>) {
        self.push(LogLevel::Error, list, file, message.into());
    }

    /// Number of entries at `level`.
    #[must_use]
    pub fn count(&self, level: LogLevel) -> usize {
        self.entries.iter().filter(|e| e.level == level).count()
    }

    /// Number of warnings.
    #[must_use]
    pub fn warnings(&self) -> usize {
        self.count(LogLevel::Warning)
    }

    /// Number of errors.
    #[must_use]
    pub fn errors(&self) -> usize {
        self.count(LogLevel::Error)
    }

    /// Appends another log.
    pub fn extend(&mut self, other: Self) {
        self.entries.extend(other.entries);
        self.applied += other.applied;
        self.skipped += other.skipped;
    }
}
