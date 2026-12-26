// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0017 decision 6, the two cheap T5 checks that do not wait for Phase 6:
//!
//! 1. the same command log replays to the same hash whatever non-validated
//!    metadata (frontend, control scheme, binding profile) a recording
//!    carries;
//! 2. no controls or presentation setting type exists in the simulation
//!    crates: the type names of the frontend's input module
//!    (`crates/cotoroid-frontend/src/input.rs`, read at test time) and a fixed
//!    list of control-scheme words never appear as identifiers in their
//!    sources (ADR-0017 decision 2).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_core::{World, determinism_hash, synthetic_script};
use cotoroid_protocol::{Command, CommandId, CoreCommand, Facing, Gait, PROTOCOL_VERSION};
use serde_json::{Value, json};

/// A recorded run as a frontend writes it: a header (validated fields plus
/// free-form metadata) and the command log `(tick, commands)`.
fn recording(seed: u64, metadata: Value) -> Value {
    let mut log: Vec<(u64, Vec<Command>)> = Vec::new();
    for tick in 1..=600_u64 {
        let mut commands = synthetic_script(tick);
        if tick % 97 == 5 {
            commands.push(Command::new(
                CommandId(1_000_000 + tick),
                CoreCommand::Steer {
                    actor: cotoroid_core::SYNTHETIC_ENTITY,
                    heading: Facing(u16::try_from(tick * 211 % 65_536).expect("below 2^16")),
                    gait: if tick % 2 == 0 { Gait::Walk } else { Gait::Run },
                },
            ));
        }
        if !commands.is_empty() {
            log.push((tick, commands));
        }
    }
    json!({
        "header": {
            "seed": seed,
            "protocol_version": PROTOCOL_VERSION,
            "metadata": metadata,
        },
        "log": log,
    })
}

/// Replays a recording: reads only the validated header fields and the log.
fn replay(recording: &str, ticks: u64) -> String {
    let value: Value = serde_json::from_str(recording).expect("recording json");
    assert_eq!(
        value["header"]["protocol_version"].as_u64(),
        Some(u64::from(PROTOCOL_VERSION))
    );
    let seed = value["header"]["seed"].as_u64().expect("seed");
    let log: Vec<(u64, Vec<Command>)> =
        serde_json::from_value(value["log"].clone()).expect("command log");
    let mut world = World::synthetic(seed);
    let mut events = Vec::new();
    let mut snapshot = world.snapshot();
    for tick in 1..=ticks {
        let batch = log
            .iter()
            .find(|(t, _)| *t == tick)
            .map(|(_, c)| c.as_slice())
            .unwrap_or_default();
        let (e, s) = world.step(batch);
        events.extend(e);
        snapshot = s;
    }
    determinism_hash(&events, &snapshot).expect("hash")
}

#[test]
fn command_log_replays_to_the_same_hash_whatever_the_metadata() {
    let metadata = [
        json!(null),
        json!({ "frontend": "cotoroid-godot 0.1", "control_scheme": "classic", "bindings": "keymap" }),
        json!({ "frontend": "bot", "control_scheme": "modern-gamepad", "bindings": { "MoveForward": "LS-up" } }),
        json!({ "anything": [1, 2, 3], "nested": { "deep": true } }),
    ];
    let hashes: BTreeSet<String> = metadata
        .iter()
        .map(|m| replay(&recording(42, m.clone()).to_string(), 600))
        .collect();
    assert_eq!(hashes.len(), 1, "metadata changed the replay: {hashes:?}");
    // The check is not vacuous: the validated seed does change it.
    let other = replay(&recording(43, json!(null)).to_string(), 600);
    assert!(!hashes.contains(&other));
}

/// Words that name control schemes, bindings or presentation settings.
const CONTROL_WORDS: &[&str] = &[
    "ControlScheme",
    "ControlPreset",
    "KeyBinding",
    "KeyBindings",
    "InputBinding",
    "BindingProfile",
    "Keymap",
    "KeyMap",
    "InputMap",
    "GamepadLayout",
    "CameraMode",
    "CameraSettings",
    "UiPreset",
    "PresentationSettings",
    "ControlSettings",
];

/// Simulation crates (AGENTS.md rule 6) whose sources are scanned.
const SIMULATION_CRATES: &[&str] = &[
    "cotoroid-core",
    "cotoroid-ncs",
    "cotoroid-rules",
    "cotoroid-save",
    "cotoroid-formats",
    "cotoroid-resources",
    "cotoroid-protocol",
];

fn crates_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Type and constant names defined at the top level of a frontend source
/// file (`pub struct|enum|trait|type|const|static NAME`).
fn defined_names(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in src.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix("pub ") else {
            continue;
        };
        for kw in ["struct ", "enum ", "trait ", "type ", "const ", "static "] {
            if let Some(after) = rest.strip_prefix(kw) {
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                // Functions and constants named in snake or screaming case
                // are kept too; empty names (`const fn`) are skipped.
                if !name.is_empty() && name != "fn" {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// Whole-word occurrences of `word` in `text`.
fn contains_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let start = from + i;
        let end = start + word.len();
        let before = start == 0 || !is_ident(bytes[start - 1]);
        let after = end >= bytes.len() || !is_ident(bytes[end]);
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn simulation_crates_have_no_control_or_presentation_types() {
    let input = crates_dir().join("cotoroid-frontend/src/input.rs");
    let mut names: BTreeSet<String> = CONTROL_WORDS.iter().map(|s| (*s).to_owned()).collect();
    if let Ok(src) = fs::read_to_string(&input) {
        let frontend = defined_names(&src);
        // Guard against a vacuous pass: the frontend's input types are read.
        assert!(
            frontend.iter().any(|n| n == "CLASSIC_BINDINGS"),
            "{frontend:?}"
        );
        names.extend(frontend);
    }
    let mut files = Vec::new();
    for krate in SIMULATION_CRATES {
        rust_files(&crates_dir().join(krate).join("src"), &mut files);
    }
    assert!(files.len() > 50, "scanned only {} files", files.len());
    let mut findings = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("read source");
        for name in &names {
            if contains_word(&text, name) {
                findings.push(format!("{}: {name}", file.display()));
            }
        }
    }
    assert!(
        findings.is_empty(),
        "control or presentation names in simulation crates (ADR-0017 decision 2):\n{}",
        findings.join("\n")
    );
}

#[test]
fn the_name_scanner_finds_what_it_should() {
    assert!(contains_word("let x: ControlScheme = y;", "ControlScheme"));
    assert!(!contains_word("MyControlSchemeX", "ControlScheme"));
    assert!(contains_word("ControlScheme", "ControlScheme"));
    assert_eq!(
        defined_names("pub struct Foo {\npub enum Bar\npub const fn baz()\npub const QUX: u8 = 1;"),
        ["Foo", "Bar", "QUX"]
    );
}
