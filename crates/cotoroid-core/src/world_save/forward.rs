// SPDX-License-Identifier: GPL-3.0-or-later

//! Bringing a save forward onto other content (ADR-0031 amendment 26).
//!
//! An exact restore (decision 3) refuses a save whose content manifest does
//! not read the same from the profile. A restore in
//! [`RestoreMode::BringForward`] takes the profile's version of what
//! differs instead, and refuses only where saved state points into content
//! that changed:
//!
//! * a suspended script continuation (`DelayCommand`, `AssignCommand`,
//!   `ActionDoCommand`) whose program changed or went: it holds an
//!   instruction offset and a stack image of the saved program
//!   ([`suspended_programs`]);
//! * a conversation in progress whose conversation changed: it holds a node
//!   and entry index into the saved DLG;
//! * another engine-action table (`nwscript.nss`): every saved action id
//!   and engine value would mean something else;
//! * a spawn kit the current content cannot build: a party member is built
//!   from it.
//!
//! Everything else the manifest pins is static data and is taken from the
//! profile. The differences are reported as [`ContentChange`]s; a refusal
//! lists every [`UnsafeItem`] found.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::content::{ContentManifest, NamedDigest, WorldContent, short};
use crate::script::{Action, Job};
use crate::world::World;

/// How a restore treats content that differs from the save's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RestoreMode {
    /// Every digest the save pins must read the same (ADR-0031 decision 3).
    /// The default, and always tried first.
    #[default]
    Exact,
    /// Content that differs is taken from the profile, unless saved state
    /// points into it (amendment 26). A save whose content matches restores
    /// exactly as [`RestoreMode::Exact`] does.
    BringForward,
}

/// How a pinned item differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Change {
    /// The profile has another version.
    Changed,
    /// The profile has it and the save did not (a script or conversation a
    /// changed one now names).
    Added,
    /// The profile no longer has it.
    Removed,
}

impl Change {
    /// `changed`, `added` or `removed`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Added => "added",
            Self::Removed => "removed",
        }
    }
}

/// One item of content that differs from the save's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContentChange {
    /// What kind of resource (`program`, `dialogue`, `talk table`, ...: the
    /// `what` of [`super::RestoreError::Content`]).
    pub kind: String,
    /// Its name.
    pub name: String,
    /// How it differs.
    pub change: Change,
}

/// Why a save cannot be brought forward: saved state points into content
/// that changed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct UnsafeItem {
    /// What kind of resource.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// What saved state points into it.
    pub why: String,
}

impl std::fmt::Display for UnsafeItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} `{}`: {}", self.kind, self.name, self.why)
    }
}

/// What a restore brought forward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroughtForward {
    /// Every item that differs, by kind and name (the worlds of the save
    /// merged).
    pub changed: Vec<ContentChange>,
    /// The save's content fingerprint.
    pub from_fingerprint: String,
    /// The fingerprint of the content the world now holds (the next save's).
    pub to_fingerprint: String,
    /// The run's origin, marked as gone on once more: the restored world is a
    /// new run, not the saved one's continuation (ADR-0031 amendment 48).
    pub origin: cotoroid_save::native::RunOrigin,
    /// (Amendment 45) The templates of items the party carries that were not
    /// found: those items have no name or description.
    #[serde(default)]
    pub nameless: Vec<String>,
}

/// Most names [`BroughtForward::summary`] gives of the items without text.
const NAMELESS_SHOWN: usize = 3;

impl BroughtForward {
    /// A short count of the changes: `talk table, 12 conversations, 3
    /// scripts`, and the carried items left without text, if any.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut out = summarize(&self.changed);
        let n = self.nameless.len();
        if n > 0 {
            let shown = self.nameless.iter().take(NAMELESS_SHOWN);
            out.push_str("; no name or description found for ");
            out.push_str(&if n == 1 {
                "1 kind".to_owned()
            } else {
                format!("{n} kinds")
            });
            out.push_str(" of item you carry: ");
            out.push_str(&shown.cloned().collect::<Vec<_>>().join(", "));
            if n > NAMELESS_SHOWN {
                out.push_str(&format!(" and {} more", n - NAMELESS_SHOWN));
            }
        }
        out
    }
}

/// A plain-words label of a kind, singular and plural.
fn label(kind: &str) -> (&str, &str) {
    match kind {
        "program" => ("script", "scripts"),
        "dialogue" => ("conversation", "conversations"),
        "item template" => ("item template", "item templates"),
        "spawn template" => (
            "creature or placeable template",
            "creature or placeable templates",
        ),
        "spawn kit" => ("party member template", "party member templates"),
        "rules" => ("rules tables", "rules tables"),
        "talk table" => ("talk table", "talk table"),
        "plot table" => ("plot table", "plot table"),
        "combat animations" => ("animation tables", "animation tables"),
        "encounter data" => ("encounter data", "encounter data"),
        "nwscript" => ("engine-action table", "engine-action table"),
        "audio" => ("area audio", "area audio"),
        "module" => ("module", "modules"),
        other => (other, other),
    }
}

/// The order kinds are named in a summary: whole tables first.
const ORDER: [&str; 13] = [
    "talk table",
    "rules",
    "plot table",
    "combat animations",
    "nwscript",
    "dialogue",
    "program",
    "item template",
    "spawn template",
    "spawn kit",
    "encounter data",
    "audio",
    "module",
];

/// A short count of `changes` by kind (see [`BroughtForward::summary`]).
#[must_use]
pub fn summarize(changes: &[ContentChange]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for c in changes {
        *counts.entry(c.kind.as_str()).or_default() += 1;
    }
    let mut kinds: Vec<&str> = counts.keys().copied().collect();
    kinds.sort_by_key(|k| ORDER.iter().position(|o| o == k).unwrap_or(ORDER.len()));
    kinds
        .iter()
        .map(|k| {
            let n = counts[k];
            let (one, many) = label(k);
            if one == many {
                one.to_owned()
            } else if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn push(out: &mut BTreeSet<ContentChange>, kind: &str, name: &str, change: Change) {
    out.insert(ContentChange {
        kind: kind.to_owned(),
        name: name.to_owned(),
        change,
    });
}

fn named(
    out: &mut BTreeSet<ContentChange>,
    kind: &str,
    saved: &[NamedDigest],
    now: &[NamedDigest],
) {
    let now_by: BTreeMap<&str, &str> = now
        .iter()
        .map(|n| (n.name.as_str(), n.digest.as_str()))
        .collect();
    let saved_by: BTreeMap<&str, &str> = saved
        .iter()
        .map(|n| (n.name.as_str(), n.digest.as_str()))
        .collect();
    for (name, digest) in &saved_by {
        match now_by.get(name) {
            Some(d) if d == digest => {}
            Some(_) => push(out, kind, name, Change::Changed),
            None => push(out, kind, name, Change::Removed),
        }
    }
    for name in now_by.keys() {
        if !saved_by.contains_key(name) {
            push(out, kind, name, Change::Added);
        }
    }
}

fn single(
    out: &mut BTreeSet<ContentChange>,
    kind: &str,
    name: &str,
    saved: Option<&str>,
    now: Option<&str>,
) {
    match (saved, now) {
        (a, b) if a == b => {}
        (Some(_), Some(_)) => push(out, kind, name, Change::Changed),
        (Some(_), None) => push(out, kind, name, Change::Removed),
        (None, Some(_)) => push(out, kind, name, Change::Added),
        (None, None) => {}
    }
}

fn world_changes(out: &mut BTreeSet<ContentChange>, saved: &WorldContent, now: &WorldContent) {
    let before = out.len();
    if saved.module != now.module {
        push(
            out,
            "module",
            saved.module.as_deref().unwrap_or("-"),
            Change::Changed,
        );
    }
    single(
        out,
        "audio",
        "area",
        saved.audio.as_deref(),
        now.audio.as_deref(),
    );
    match (&saved.scripts, &now.scripts) {
        (Some(s), Some(n)) => {
            if s.registry != n.registry {
                push(out, "nwscript", "nwscript", Change::Changed);
            }
            named(out, "program", &s.programs, &n.programs);
            let nd: BTreeMap<&str, _> = n.dialogues.iter().map(|d| (d.name.as_str(), d)).collect();
            let sd: BTreeMap<&str, _> = s.dialogues.iter().map(|d| (d.name.as_str(), d)).collect();
            for (name, d) in &sd {
                match nd.get(name) {
                    Some(now) if now == d => {}
                    Some(_) => push(out, "dialogue", name, Change::Changed),
                    None => push(out, "dialogue", name, Change::Removed),
                }
            }
            for name in nd.keys() {
                if !sd.contains_key(name) {
                    push(out, "dialogue", name, Change::Added);
                }
            }
        }
        (None, None) => {}
        _ => push(out, "nwscript", "scripts", Change::Changed),
    }
    single(
        out,
        "talk table",
        "dialog.tlk",
        saved.talk.as_deref(),
        now.talk.as_deref(),
    );
    single(
        out,
        "rules",
        "tables",
        saved.rules.as_deref(),
        now.rules.as_deref(),
    );
    single(
        out,
        "combat animations",
        "catalog",
        Some(saved.combat_animations.as_str()),
        Some(now.combat_animations.as_str()),
    );
    named(
        out,
        "item template",
        &saved.item_templates,
        &now.item_templates,
    );
    named(
        out,
        "spawn template",
        &saved.spawn_templates,
        &now.spawn_templates,
    );
    single(
        out,
        "encounter data",
        "encounters",
        saved.encounters.as_deref(),
        now.encounters.as_deref(),
    );
    single(
        out,
        "plot table",
        "plot",
        saved.plot.as_deref(),
        now.plot.as_deref(),
    );
    named(out, "spawn kit", &saved.kits, &now.kits);
    // Anything the comparisons above do not name (the camera list is world
    // data and cannot differ) still counts, never silently.
    if out.len() == before && saved != now {
        push(out, "content", "other", Change::Changed);
    }
}

/// Every item that differs between the saved manifest and the one the
/// restored world now gives, by kind and name (the worlds merged).
#[must_use]
pub fn changes(saved: &ContentManifest, now: &ContentManifest) -> Vec<ContentChange> {
    let mut out = BTreeSet::new();
    let now_by: BTreeMap<&[String], &WorldContent> =
        now.worlds.iter().map(|w| (w.path.as_slice(), w)).collect();
    for w in &saved.worlds {
        match now_by.get(w.path.as_slice()) {
            Some(n) => world_changes(&mut out, w, n),
            None => push(&mut out, "module", &w.path.join("/"), Change::Removed),
        }
    }
    out.into_iter().collect()
}

/// Where a world holds suspended script code: every `(program, digest)` a
/// saved continuation resumes inside, with the number of continuations.
///
/// These are the only places saved state holds an instruction offset and a
/// stack image (`cotoroid_ncs::vm::Continuation`): the scheduler's
/// `Job::Continuation` (`DelayCommand`, `AssignCommand`), and the
/// `Action::DoCommand` entries (`ActionDoCommand`) of the action queues of
/// the module, the area and every object, and of the player's combat
/// orders (ADR-0047). A script run in progress (`ScriptState::frames`)
/// never outlives a tick and is not saved.
#[must_use]
pub fn suspended_programs(world: &World) -> BTreeMap<(String, String), usize> {
    let mut out: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut add = |c: &cotoroid_ncs::vm::Continuation| {
        *out.entry((c.script.name.clone(), short(&c.script.digest.to_hex())))
            .or_default() += 1;
    };
    if let Some(state) = world.script.as_deref() {
        for job in state.queue.values() {
            if let Job::Continuation { continuation, .. } = job {
                add(continuation);
            }
        }
        for obj in std::iter::once(&state.module)
            .chain(std::iter::once(&state.area))
            .chain(state.objects.values())
        {
            for queued in &obj.actions {
                if let Action::DoCommand(c) = &queued.action {
                    add(c);
                }
            }
        }
    }
    for queue in world.combat.orders.values() {
        for queued in queue {
            if let Action::DoCommand(c) = &queued.action {
                add(c);
            }
        }
    }
    out
}

fn world_at<'w>(root: &'w World, path: &[String]) -> Option<&'w World> {
    let mut w = root;
    for key in path {
        w = w.transit.kept.get(key)?.as_ref();
    }
    Some(w)
}

/// The saved state that points into content that changed: suspended
/// continuations in a program whose saved version the world no longer
/// runs, a conversation in progress whose conversation changed, and
/// another engine-action table. `root` is the restored world, with the
/// profile's content attached.
#[must_use]
pub fn unsafe_state(
    root: &World,
    saved: &ContentManifest,
    changed: &[ContentChange],
) -> Vec<UnsafeItem> {
    let mut out: BTreeSet<UnsafeItem> = BTreeSet::new();
    if changed.iter().any(|c| c.kind == "nwscript") {
        out.insert(UnsafeItem {
            kind: "nwscript".into(),
            name: "nwscript".into(),
            why: "the engine-action table differs, so every saved action and engine value would mean something else".into(),
        });
    }
    let changed_dialogues: BTreeSet<&str> = changed
        .iter()
        .filter(|c| c.kind == "dialogue")
        .map(|c| c.name.as_str())
        .collect();
    let mut stale: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &saved.worlds {
        let Some(world) = world_at(root, &entry.path) else {
            continue;
        };
        let Some(state) = world.script.as_deref() else {
            continue;
        };
        // A continuation resumes only in the very program it was captured
        // from (`run_continuation` drops it otherwise). One the save could
        // resume, and the world now cannot, would be lost.
        let resumable: BTreeSet<(&str, &str)> = entry
            .scripts
            .iter()
            .flat_map(|s| s.programs.iter())
            .map(|p| (p.name.as_str(), p.digest.as_str()))
            .collect();
        for ((name, digest), n) in suspended_programs(world) {
            if !resumable.contains(&(name.as_str(), digest.as_str())) {
                continue;
            }
            // The same bytes under another name resume there (amendment 38):
            // a wrapped script's original, served under its alias.
            let resumes = state
                .engine
                .programs()
                .values()
                .any(|p| short(&p.script().digest.to_hex()) == digest);
            if !resumes {
                *stale.entry(name).or_default() += n;
            }
        }
        if let Some(active) = &state.dialogue.active
            && changed_dialogues.contains(active.dialogue.as_str())
        {
            out.insert(UnsafeItem {
                kind: "dialogue".into(),
                name: active.dialogue.clone(),
                why:
                    "the save was made during this conversation, which the current content changes"
                        .into(),
            });
        }
    }
    for (name, n) in stale {
        out.insert(UnsafeItem {
            kind: "program".into(),
            name,
            why: format!(
                "{n} suspended script continuation{} (DelayCommand, AssignCommand or ActionDoCommand) would resume inside the saved version, which the current content changes",
                if n == 1 { "" } else { "s" }
            ),
        });
    }
    out.into_iter().collect()
}

/// The words of a refusal: every unsafe item, `; `-separated.
#[must_use]
pub fn unsafe_text(items: &[UnsafeItem]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: &str, name: &str) -> ContentChange {
        ContentChange {
            kind: kind.into(),
            name: name.into(),
            change: Change::Changed,
        }
    }

    #[test]
    fn the_summary_counts_by_kind_whole_tables_first() {
        let changes = vec![
            change("program", "a"),
            change("program", "b"),
            change("program", "c"),
            change("dialogue", "x"),
            change("talk table", "dialog.tlk"),
            change("item template", "i"),
        ];
        assert_eq!(
            summarize(&changes),
            "talk table, 1 conversation, 3 scripts, 1 item template"
        );
        assert_eq!(summarize(&[]), "");
    }

    #[test]
    fn the_summary_names_the_carried_items_left_without_text() {
        let mut report = BroughtForward {
            changed: vec![change("talk table", "dialog.tlk")],
            from_fingerprint: String::new(),
            to_fingerprint: String::new(),
            origin: cotoroid_save::native::RunOrigin::tool("test"),
            nameless: Vec::new(),
        };
        assert_eq!(report.summary(), "talk table");
        report.nameless = vec!["syn_a".into()];
        assert_eq!(
            report.summary(),
            "talk table; no name or description found for 1 kind of item you carry: syn_a"
        );
        report.nameless = ["syn_a", "syn_b", "syn_c", "syn_d", "syn_e"]
            .map(String::from)
            .to_vec();
        assert!(
            report
                .summary()
                .ends_with("5 kinds of item you carry: syn_a, syn_b, syn_c and 2 more")
        );
    }
}
