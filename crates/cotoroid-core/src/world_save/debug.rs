// SPDX-License-Identifier: GPL-3.0-or-later

//! The debug section of a save (ADR-0059).
//!
//! The section maps entry names to `{ version, bytes }`, each entry its own
//! CSB. A reader skips what it does not know, so entries come and go
//! without a protocol bump. [`DIAGNOSTICS`] lists every diagnostic field of
//! a world: the Full capture writes each one (`world.<name>`, and
//! `kept.<module>.<name>` for each kept world), the restore reads them back,
//! and the protocol 40 to 41 step moves them out of old payloads.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_save::native::csb;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::debug::{DebugCapture, RunEvent};
use crate::world::World;

/// The version every entry of this build writes and reads.
pub const ENTRY_VERSION: u32 = 1;
/// How many script log lines the Standard capture keeps.
pub const LOG_TAIL: usize = 64;
/// The longest log line the Standard capture keeps, in bytes.
pub const LOG_LINE_MAX: usize = 256;
/// How many module entries the Standard capture keeps.
pub const TRANSIT_TAIL: usize = 16;
/// How many abort sites the Standard capture keeps.
pub const ABORT_SITES: usize = 20;
/// How many unimplemented routines the Standard capture keeps (most
/// called first).
pub const FALLBACK_ROUTINES: usize = 64;

/// Bytes, written as one CSB byte string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blob(pub Vec<u8>);

impl Serialize for Blob {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Blob;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Blob, E> {
                Ok(Blob(v.to_vec()))
            }
            fn visit_byte_buf<E: serde::de::Error>(self, v: Vec<u8>) -> Result<Blob, E> {
                Ok(Blob(v))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Blob, A::Error> {
                let mut out = Vec::new();
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(Blob(out))
            }
        }
        d.deserialize_bytes(V)
    }
}

/// One entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugEntry {
    /// The entry's version.
    pub version: u32,
    /// The entry, as its own CSB.
    pub bytes: Blob,
}

/// A save's debug section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugSection {
    /// The entries, by name.
    pub entries: BTreeMap<String, DebugEntry>,
}

impl DebugSection {
    /// The section's encoded size, in bytes.
    #[must_use]
    pub fn encoded_len(&self) -> usize {
        csb::to_vec(self).map_or(0, |b| b.len())
    }

    fn put<T: Serialize + ?Sized>(&mut self, name: &str, value: &T) {
        if let Ok(bytes) = csb::to_vec(value) {
            self.entries.insert(
                name.to_owned(),
                DebugEntry {
                    version: ENTRY_VERSION,
                    bytes: Blob(bytes),
                },
            );
        }
    }

    /// Decodes the entry `name`, if present at this build's version.
    #[must_use]
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let e = self.entries.get(name)?;
        (e.version == ENTRY_VERSION)
            .then(|| csb::from_slice(&e.bytes.0).ok())
            .flatten()
    }
}

/// What a restore read from a debug section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugReadReport {
    /// Entries read back into the world.
    pub restored: usize,
    /// Entries known to be views (not read back).
    pub views: usize,
    /// Entries skipped: unknown, another version, or not decoding.
    pub skipped: Vec<String>,
}

type Get = fn(&World) -> Option<Result<Vec<u8>, String>>;
type Put = fn(&mut World, &[u8]) -> Result<(), String>;

/// One diagnostic field of a world (ADR-0059 decision 1).
pub struct Diagnostic {
    /// Its entry name (after `world.` or `kept.<module>.`).
    pub name: &'static str,
    /// Its path in a saved world's tree, for the migration; `script` is an
    /// `Option` in the tree.
    pub path: &'static [&'static str],
    get: Get,
    put: Put,
}

fn enc<T: Serialize>(v: &T) -> Result<Vec<u8>, String> {
    csb::to_vec(v).map_err(|e| e.to_string())
}

fn dec<T: DeserializeOwned>(b: &[u8]) -> Result<T, String> {
    csb::from_slice(b).map_err(|e| e.to_string())
}

macro_rules! diag {
    ($name:literal, [$($p:literal),*], $($field:ident).+) => {
        Diagnostic {
            name: $name,
            path: &[$($p),*],
            get: |w| Some(enc(&w.$($field).+)),
            put: |w, b| {
                w.$($field).+ = dec(b)?;
                Ok(())
            },
        }
    };
    (script $name:literal, [$($p:literal),*], $field:ident) => {
        Diagnostic {
            name: $name,
            path: &[$($p),*],
            get: |w| w.script.as_deref().map(|s| enc(&s.$field)),
            put: |w, b| {
                if let Some(s) = w.script.as_deref_mut() {
                    s.$field = dec(b)?;
                }
                Ok(())
            },
        }
    };
}

impl std::fmt::Debug for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diagnostic")
            .field("name", &self.name)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Every diagnostic field a world holds (ADR-0059 decision 1).
pub static DIAGNOSTICS: &[Diagnostic] = &[
    diag!(
        "perception.stats",
        ["perception", "stats"],
        perception.stats
    ),
    diag!("combat.stats", ["combat", "stats"], combat.stats),
    diag!(script "script.stats", ["script", "stats"], stats),
    diag!(script "script.log", ["script", "log"], log),
    diag!(script "script.dialogue_stats", ["script", "dialogue_stats"], dialogue_stats),
    diag!("objects.stats", ["objects", "stats"], objects.stats),
    diag!(
        "objects.encounter_stats",
        ["objects", "encounter_stats"],
        objects.encounter_stats
    ),
    diag!("objects.corpses", ["objects", "corpses"], objects.corpses),
    diag!("items.stats", ["items", "stats"], items.stats),
    diag!("ai.stats", ["ai", "stats"], ai.stats),
    diag!("effects.stats", ["effects", "stats"], effects.stats),
    diag!("powers.stats", ["powers", "stats"], powers.stats),
    diag!("levelup.stats", ["levelup", "stats"], levelup.stats),
    diag!("traps.stats", ["traps", "stats"], traps.stats),
    diag!("commerce.stats", ["commerce", "stats"], commerce.stats),
    diag!("control_stats", ["control_stats"], control_stats),
    diag!("interact_stats", ["interact_stats"], interact_stats),
    diag!("use_stats", ["use_stats"], use_stats),
    diag!("transit.stats", ["transit", "stats"], transit.stats),
];

/// The Standard capture's summary of the script counters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptHealth {
    /// Script runs.
    pub runs: u64,
    /// Runs that completed.
    pub completed: u64,
    /// Aborted runs by kind.
    pub aborted: BTreeMap<String, u64>,
    /// The first abort sites: `(script, kind, offset)`.
    pub abort_sites: Vec<(String, String, Option<u32>)>,
    /// Runs that hit their budget.
    pub budget_exhausted: u64,
    /// Ticks whose budget ran out.
    pub tick_budget_hits: u64,
    /// Calls of unimplemented routines.
    pub fallback_calls: u64,
    /// The most called unimplemented routines.
    pub fallback_by_routine: Vec<(String, u64)>,
    /// Log lines dropped.
    pub log_dropped: u64,
}

fn script_health(s: &crate::script::ScriptState) -> ScriptHealth {
    let st = &s.stats;
    let mut fallback: Vec<(String, u64)> = st
        .fallback_by_routine
        .iter()
        .map(|(n, c)| (n.clone(), *c))
        .collect();
    fallback.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    fallback.truncate(FALLBACK_ROUTINES);
    ScriptHealth {
        runs: st.runs,
        completed: st.completed,
        aborted: st.aborted.clone(),
        abort_sites: st
            .abort_sites
            .iter()
            .take(ABORT_SITES)
            .map(|((script, kind), at)| (script.clone(), kind.clone(), *at))
            .collect(),
        budget_exhausted: st.budget_exhausted,
        tick_budget_hits: st.tick_budget_hits,
        fallback_calls: st.fallback_calls,
        fallback_by_routine: fallback,
        log_dropped: st.log_dropped,
    }
}

fn cut(text: &str) -> String {
    if text.len() <= LOG_LINE_MAX {
        return text.to_owned();
    }
    let mut end = LOG_LINE_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Writes the debug section of `world` as the host asked (ADR-0059
/// decision 3).
#[must_use]
pub fn capture(world: &World) -> DebugSection {
    let mut s = DebugSection::default();
    let d = &world.debug;
    if !d.run.is_empty() {
        s.put("run", &d.run);
    }
    if let Some(script) = world.script.as_deref() {
        s.put("script.health", &script_health(script));
        let tail: Vec<(u64, String)> = script
            .log
            .iter()
            .skip(script.log.len().saturating_sub(LOG_TAIL))
            .map(|(t, text)| (*t, cut(text)))
            .collect();
        if !tail.is_empty() {
            s.put("script.log.tail", &tail);
        }
    }
    let entered = &world.transit.stats.entered;
    if !entered.is_empty() {
        let recent: Vec<_> = entered
            .iter()
            .skip(entered.len().saturating_sub(TRANSIT_TAIL))
            .collect();
        s.put("transit.recent", &recent);
    }
    if !d.refusals.recent.is_empty() {
        s.put("commands.refused", &d.refusals);
    }
    if !d.dialogues.is_empty() {
        s.put("dialogue.recent", &d.dialogues);
    }
    if !d.actions.recent.is_empty() {
        s.put("actions.recent", &d.actions.recent);
    }
    if world.settings.debug.recent_commands && !d.commands.is_empty() {
        s.put("commands.recent", &d.commands);
    }
    for (name, bytes) in &d.records {
        s.entries.insert(
            format!("investigation.{name}"),
            DebugEntry {
                version: ENTRY_VERSION,
                bytes: Blob(bytes.clone()),
            },
        );
    }
    if world.settings.debug.capture == DebugCapture::Full {
        full(&mut s, world, "world");
        for (module, kept) in &world.transit.kept {
            full(&mut s, kept, &format!("kept.{module}"));
        }
    }
    s
}

fn full(s: &mut DebugSection, world: &World, prefix: &str) {
    for d in DIAGNOSTICS {
        if let Some(Ok(bytes)) = (d.get)(world) {
            s.entries.insert(
                format!("{prefix}.{}", d.name),
                DebugEntry {
                    version: ENTRY_VERSION,
                    bytes: Blob(bytes),
                },
            );
        }
    }
}

/// The entries that are views of a world's counters: known, never read
/// back.
const VIEWS: &[&str] = &["script.health", "script.log.tail", "transit.recent"];

/// Reads `section` back into `world` (ADR-0059 decision 2). Never fails: an
/// entry that cannot be read is skipped and named in the report.
pub fn restore(world: &mut World, section: &DebugSection) -> DebugReadReport {
    let mut report = DebugReadReport::default();
    for (name, entry) in &section.entries {
        let ok = if entry.version != ENTRY_VERSION {
            false
        } else if VIEWS.contains(&name.as_str()) {
            report.views += 1;
            continue;
        } else {
            read_one(world, name, &entry.bytes.0)
        };
        if ok {
            report.restored += 1;
        } else {
            report.skipped.push(name.clone());
        }
    }
    world.debug_actions_watch_queues();
    report
}

fn read_one(world: &mut World, name: &str, bytes: &[u8]) -> bool {
    let d = &mut world.debug;
    match name {
        "run" => dec(bytes).map(|v| d.run = v).is_ok(),
        "commands.refused" => dec(bytes).map(|v| d.refusals = v).is_ok(),
        "dialogue.recent" => dec(bytes).map(|v| d.dialogues = v).is_ok(),
        "actions.recent" => dec(bytes).map(|v| d.actions.recent = v).is_ok(),
        "commands.recent" => dec(bytes).map(|v| d.commands = v).is_ok(),
        _ => {
            if let Some(record) = name.strip_prefix("investigation.") {
                d.records.insert(record.to_owned(), bytes.to_vec());
                return true;
            }
            if let Some(field) = name.strip_prefix("world.") {
                return put_field(world, field, bytes);
            }
            if let Some(rest) = name.strip_prefix("kept.")
                && let Some((module, field)) = rest.split_once('.')
                && let Some(kept) = world.transit.kept.get_mut(module)
            {
                return put_field(Arc::make_mut(kept), field, bytes);
            }
            false
        }
    }
}

fn put_field(world: &mut World, field: &str, bytes: &[u8]) -> bool {
    DIAGNOSTICS
        .iter()
        .find(|d| d.name == field)
        .is_some_and(|d| (d.put)(world, bytes).is_ok())
}

impl World {
    /// Records a restore in the run's history (ADR-0059).
    pub(crate) fn debug_note_restore(
        &mut self,
        header: &cotoroid_save::native::NativeHeader,
        migrated_from: Option<u32>,
        changes: Vec<String>,
    ) {
        let tick = self.tick.0;
        self.debug_note_run(RunEvent::Restored {
            tick,
            name: None,
            protocol: header.protocol_version,
            writer: header.writer.clone(),
            snapshot: header.snapshot_hash.clone(),
            migrated_from,
            changes,
        });
    }
}
