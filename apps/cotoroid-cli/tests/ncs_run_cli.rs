// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests for `ncs run`: the real binary on a synthetic install
//! (invented routine names, hand-assembled scripts) in a temp directory.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_formats::resref::ResRef16;

const NSS: &str =
    "int Alpha(int a);\nvoid Later(float f, action a);\nfloat IntToFloat(int nInteger);\n";
const SECRET: &[u8] = b"super-secret-string";

fn run_in(cwd: &Path, args: &[String]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn bytes(ops: Vec<(Opcode, Operands)>) -> Vec<u8> {
    Ncs::assemble(ops).unwrap().to_bytes().unwrap()
}

/// `ok`: a string constant (never printed), then Alpha(2): completes with an
/// int on top. `bad`: Alpha on a string: type mismatch. `delay`:
/// Later(1.0, <block calling Alpha(5)>).
fn scripts() -> Vec<(&'static str, Vec<u8>)> {
    let ok = bytes(vec![
        (Opcode::ConstS, Operands::Str(SECRET.to_vec())),
        (Opcode::MovSp, Operands::Offset(-4)),
        (Opcode::ConstI, Operands::Int(2)),
        (
            Opcode::Action,
            Operands::Action {
                routine: 0,
                arg_count: 1,
            },
        ),
        (Opcode::Retn, Operands::None),
    ]);
    let bad = bytes(vec![
        (Opcode::ConstS, Operands::Str(SECRET.to_vec())),
        (
            Opcode::Action,
            Operands::Action {
                routine: 0,
                arg_count: 1,
            },
        ),
        (Opcode::Retn, Operands::None),
    ]);
    // 13 STORE_STATE (resume 29) ; 23 JMP -> 48 ; 29 CONSTI 5 ; 35 ACTION
    // Alpha ; 40 MOVSP -4 ; 46 RETN ; 48 CONSTF 1.0 ; 54 ACTION Later ; RETN
    let delay = bytes(vec![
        (Opcode::StoreState, Operands::StoreState { bp: 0, sp: 0 }),
        (Opcode::Jmp, Operands::Jump(48 - 23)),
        (Opcode::ConstI, Operands::Int(5)),
        (
            Opcode::Action,
            Operands::Action {
                routine: 0,
                arg_count: 1,
            },
        ),
        (Opcode::MovSp, Operands::Offset(-4)),
        (Opcode::Retn, Operands::None),
        (Opcode::ConstF, Operands::Float(1.0f32.to_bits())),
        (
            Opcode::Action,
            Operands::Action {
                routine: 1,
                arg_count: 2,
            },
        ),
        (Opcode::Retn, Operands::None),
    ]);
    // `conv`: IntToFloat(7), which has a world-free handler.
    let conv = bytes(vec![
        (Opcode::ConstI, Operands::Int(7)),
        (
            Opcode::Action,
            Operands::Action {
                routine: 2,
                arg_count: 1,
            },
        ),
        (Opcode::MovSp, Operands::Offset(-4)),
        (Opcode::Retn, Operands::None),
    ]);
    vec![("ok", ok), ("bad", bad), ("delay", delay), ("conv", conv)]
}

fn install(root: &Path) {
    std::fs::create_dir_all(root.join("data")).unwrap();
    let mut resources = vec![BifResource {
        res_type: 2009,
        data: NSS.as_bytes().to_vec(),
    }];
    let mut entries = vec![("nwscript", 2009u16)];
    for (name, data) in scripts() {
        resources.push(BifResource {
            res_type: 2010,
            data,
        });
        entries.push((name, 2010));
    }
    let bif = Bif { resources };
    let bif_bytes = bif.to_bytes_as(0).unwrap();
    std::fs::write(root.join("data/a.bif"), &bif_bytes).unwrap();
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bif_bytes.len()).unwrap(),
            name: "data\\a.bif".into(),
            drives: 1,
        }],
        resources: entries
            .iter()
            .enumerate()
            .map(|(i, (name, ty))| KeyEntry {
                resref: ResRef16::new(name).unwrap(),
                res_type: *ty,
                resource_id: KeyEntry::make_id(0, u32::try_from(i).unwrap()),
            })
            .collect(),
        ..KeyFile::default()
    };
    std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
}

#[test]
fn ncs_run_single_all_and_trace() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path().join("lab");
    let root = dir.path().join("install");
    std::fs::create_dir_all(&lab).unwrap();
    install(&root);
    let call = |extra: &[&str]| {
        let mut args: Vec<String> = [
            "--lab-root",
            lab.to_str().unwrap(),
            "--game-root",
            root.to_str().unwrap(),
            "--profile",
            "k1-patched",
            "ncs",
            "run",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        run_in(dir.path(), &args)
    };
    let secret = String::from_utf8(SECRET.to_vec()).unwrap();

    // One script by resref.
    let out = call(&["ok"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(
        text.contains("outcome: completed (top of stack: int 0)"),
        "{text}"
    );
    assert!(text.contains("instructions executed: 5"), "{text}");
    assert!(text.contains("Alpha"), "{text}");
    assert!(!text.contains(&secret), "content text leaked: {text}");

    // A type mismatch is reported with its kind.
    let text = stdout(&call(&["bad"]));
    assert!(text.contains("aborted: type_mismatch"), "{text}");
    assert!(!text.contains(&secret));

    // A continuation is captured; following it runs the block.
    let text = stdout(&call(&["delay", "--follow", "1"]));
    assert!(text.contains("continuations captured: 1"), "{text}");
    assert!(text.contains("via Later"), "{text}");
    assert!(text.contains("completed"), "{text}");

    // A file path works too; --trace prints offsets and mnemonics only.
    let file = dir.path().join("ok.ncs");
    std::fs::write(&file, &scripts()[0].1).unwrap();
    let text = stdout(&call(&[file.to_str().unwrap(), "--trace"]));
    assert!(text.contains("trace:"), "{text}");
    assert!(text.contains("00000013  CONSTS"), "{text}");
    assert!(!text.contains(&secret), "{text}");

    // The budget is honoured.
    let text = stdout(&call(&["ok", "--budget", "2"]));
    assert!(text.contains("outcome: budget exhausted"), "{text}");

    // --all: counts and logs.
    let logs = dir.path().join("logs");
    let out = call(&["--all", "--out-dir", logs.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(
        text.contains("scripts: 4  ran: 4  did not decode: 0"),
        "{text}"
    );
    assert!(text.contains("type_mismatch"), "{text}");
    assert!(text.contains("continuations: 1 from 1 scripts"), "{text}");
    assert!(!text.contains(&secret));
    let tsv = std::fs::read_to_string(logs.join("k1-patched_run_all.tsv")).unwrap();
    assert_eq!(tsv.lines().count(), 5, "{tsv}");
    assert!(tsv.contains("\tbad\ttype_mismatch\t"), "{tsv}");
    assert!(logs.join("k1-patched_run_all.txt").is_file());
}

/// Routines with a world-free handler run it; `--stub-only` answers them with
/// the typed default as before.
#[test]
fn ncs_run_uses_the_world_free_handlers_unless_told_not_to() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path().join("lab");
    let root = dir.path().join("install");
    std::fs::create_dir_all(&lab).unwrap();
    install(&root);
    let call = |extra: &[&str]| {
        let mut args: Vec<String> = [
            "--lab-root",
            lab.to_str().unwrap(),
            "--game-root",
            root.to_str().unwrap(),
            "--profile",
            "k1-patched",
            "ncs",
            "run",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        run_in(dir.path(), &args)
    };

    let out = call(&["conv"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("IntToFloat"), "{text}");
    assert!(text.contains("1 answered by world-free handlers"), "{text}");

    let text = stdout(&call(&["conv", "--stub-only"]));
    assert!(text.contains("0 answered by world-free handlers"), "{text}");

    let logs = dir.path().join("logs");
    let text = stdout(&call(&["--all", "--out-dir", logs.to_str().unwrap()]));
    assert!(text.contains("handlers: world-free"), "{text}");
    assert!(
        text.contains("action calls answered by world-free handlers: 1 of"),
        "{text}"
    );
    let text = stdout(&call(&[
        "--all",
        "--stub-only",
        "--out-dir",
        logs.to_str().unwrap(),
    ]));
    assert!(text.contains("handlers: stub only"), "{text}");
    assert!(
        text.contains("action calls answered by world-free handlers: 0 of"),
        "{text}"
    );
}
