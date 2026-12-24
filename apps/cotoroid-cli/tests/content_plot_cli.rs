// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `content plot` and `content check --all` with the plot-route graph: the
//! real binary on a synthetic install (invented routine declarations,
//! hand-assembled scripts) in a temp directory.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::erf::{Erf, ErfKind};
use cotoroid_formats::gff::{FileType, Gff, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_formats::resref::ResRef16;

const NSS: &str = "void AddJournalQuestEntry(string sTag, int nState, int bOverride = 0);\n";

fn run_in(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

/// `AddJournalQuestEntry("q1", entry)` with the optional argument omitted.
fn set_entry(entry: i32) -> Vec<u8> {
    Ncs::assemble(vec![
        (Opcode::ConstI, Operands::Int(entry)),
        (Opcode::ConstS, Operands::Str(b"q1".to_vec())),
        (
            Opcode::Action,
            Operands::Action {
                routine: 0,
                arg_count: 2,
            },
        ),
        (Opcode::Retn, Operands::None),
    ])
    .unwrap()
    .to_bytes()
    .unwrap()
}

fn ifo(script: &str) -> Vec<u8> {
    let mut g = Gff::new(FileType::from_tag("IFO ").unwrap());
    g.root = Struct::new(u32::MAX);
    g.root
        .push("Mod_Entry_Area", Value::ResRef(GffResRef::new("")));
    for l in [
        "Mod_Entry_X",
        "Mod_Entry_Y",
        "Mod_Entry_Z",
        "Mod_Entry_Dir_X",
        "Mod_Entry_Dir_Y",
    ] {
        g.root.push(l, Value::Float(0.0));
    }
    g.root.push("Mod_Area_list", Value::List(Vec::new()));
    g.root
        .push("Mod_OnModLoad", Value::ResRef(GffResRef::new(script)));
    g.to_bytes().unwrap()
}

fn module(script: &str, entry: i32) -> Vec<u8> {
    let mut m = Erf::new(ErfKind::Mod);
    m.push(ResRef16::new("module").unwrap(), 2014, ifo(script));
    m.push(ResRef16::new(script).unwrap(), 2010, set_entry(entry));
    m.to_bytes().unwrap()
}

fn install(root: &Path) {
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("modules")).unwrap();
    let journal = Jrl {
        categories: vec![JrlCategory {
            tag: Some("q1".into()),
            entries: vec![
                JrlEntry {
                    id: Some(1),
                    end: Some(0),
                    ..JrlEntry::default()
                },
                JrlEntry {
                    id: Some(2),
                    end: Some(1),
                    ..JrlEntry::default()
                },
            ],
            ..JrlCategory::default()
        }],
        ..Jrl::default()
    };
    let bif = Bif {
        resources: vec![
            BifResource {
                res_type: 2056,
                data: journal.to_bytes().unwrap(),
            },
            BifResource {
                res_type: 2009,
                data: NSS.as_bytes().to_vec(),
            },
        ],
    };
    let bytes = bif.to_bytes_as(0).unwrap();
    std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bytes.len()).unwrap(),
            name: r"data\a.bif".into(),
            drives: 1,
        }],
        resources: vec![
            KeyEntry {
                resref: ResRef16::new("global").unwrap(),
                res_type: 2056,
                resource_id: KeyEntry::make_id(0, 0),
            },
            KeyEntry {
                resref: ResRef16::new("nwscript").unwrap(),
                res_type: 2009,
                resource_id: KeyEntry::make_id(0, 1),
            },
        ],
        ..KeyFile::default()
    };
    std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
    // Two unlinked modules, each setting one entry.
    std::fs::write(root.join("modules/m01.mod"), module("s_one", 1)).unwrap();
    std::fs::write(root.join("modules/m02.mod"), module("s_two", 2)).unwrap();
}

#[test]
fn plot_summary_why_and_the_private_root_guard() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path().join("lab");
    let root = dir.path().join("install");
    std::fs::create_dir_all(lab.join("private/logs")).unwrap();
    install(&root);
    let base = [
        "--lab-root",
        lab.to_str().unwrap(),
        "--game-root",
        root.to_str().unwrap(),
        "--profile",
        "k1-patched",
        "content",
    ];
    let call = |extra: &[&str]| {
        let mut args: Vec<&str> = base.to_vec();
        args.extend_from_slice(extra);
        run_in(dir.path(), &args)
    };

    // No module leads anywhere, so there are no roots: the first module is
    // the start; only m01's script runs, so the end entry (2) is not reached.
    let out = call(&["plot"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("start: m01"), "{text}");
    assert!(text.contains("modules: 1 reachable of 2"), "{text}");
    assert!(
        text.contains("quest end states reachable: 0 of 1"),
        "{text}"
    );
    assert!(
        text.contains("q1 (end 2): setter in an unreachable module"),
        "{text}"
    );

    // Start at m02 and the end entry is reached, with the chain in ids.
    let text = stdout(&call(&["plot", "--from", "m02"]));
    assert!(
        text.contains("quest end states reachable: 1 of 1"),
        "{text}"
    );
    let out = call(&["plot", "--from", "m02", "why", "q1", "2"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("reachable in 2 steps"), "{text}");
    assert!(text.contains("module:m02"), "{text}");
    assert!(
        text.contains("--runs-script [Mod_OnModLoad]--> script:s_two@m02"),
        "{text}"
    );
    assert!(
        text.contains("--sets-journal [script]--> journal:q1#2"),
        "{text}"
    );

    // An unknown module or entry is an error.
    assert!(!call(&["plot", "--from", "nope"]).status.success());
    assert!(!call(&["plot", "why", "q1", "99"]).status.success());

    // The graph can be written under the private root, nowhere else.
    let inside = lab.join("private/logs/plot/plot.json"); // pointer-scan: allow
    let out = call(&["plot", "--json", inside.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&inside).unwrap()).unwrap();
    assert_eq!(v["profile"], "k1-patched");
    assert!(v["nodes"].as_array().unwrap().len() >= 5);
    let outside = dir.path().join("elsewhere/plot.json");
    let out = call(&["plot", "--json", outside.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(!outside.exists());
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(err.contains("write it under"), "{err}");
}

#[test]
fn check_all_includes_the_plot_invariants_unless_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path().join("lab");
    let root = dir.path().join("install");
    std::fs::create_dir_all(&lab).unwrap();
    install(&root);
    let call = |extra: &[&str]| {
        let mut args: Vec<&str> = vec![
            "--lab-root",
            lab.to_str().unwrap(),
            "--game-root",
            root.to_str().unwrap(),
            "--profile",
            "k1-patched",
            "content",
            "check",
        ];
        args.extend_from_slice(extra);
        run_in(dir.path(), &args)
    };
    let text = stdout(&call(&["--all"]));
    assert!(text.contains("== plot-route graph (start m01;"), "{text}");
    assert!(text.contains("plot.journal.end_reachable"), "{text}");
    assert!(text.contains("plot.modules.reachable"), "{text}");
    let text = stdout(&call(&["--all", "--no-plot"]));
    assert!(!text.contains("plot-route graph"), "{text}");
    let text = stdout(&call(&["--all", "--plot-from", "m02"]));
    assert!(text.contains("(start m02; requested)"), "{text}");
}
