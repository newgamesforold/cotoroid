// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: run the real `cotoroid-cli` binary on synthetic NCS
//! files and a synthetic install in a temp directory.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_formats::resref::ResRef16;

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

fn script(calls: &[(u16, u8)]) -> Vec<u8> {
    let mut ops = vec![(
        Opcode::ConstS,
        Operands::Str(b"super-secret-string".to_vec()),
    )];
    for &(routine, arg_count) in calls {
        ops.push((Opcode::Action, Operands::Action { routine, arg_count }));
    }
    ops.push((Opcode::Retn, Operands::None));
    Ncs::assemble(ops).unwrap().to_bytes().unwrap()
}

const NSS: &str = "int Alpha(int a);\nvoid Beta();\n";

/// An install with `nwscript.nss` and two scripts in one BIF.
fn install(root: &Path) {
    std::fs::create_dir_all(root.join("data")).unwrap();
    let bif = Bif {
        resources: vec![
            BifResource {
                res_type: 2009,
                data: NSS.as_bytes().to_vec(),
            },
            BifResource {
                res_type: 2010,
                data: script(&[(0, 1), (0, 1), (1, 0)]),
            },
            BifResource {
                res_type: 2010,
                data: script(&[(1, 0)]),
            },
        ],
    };
    let bytes = bif.to_bytes_as(0).unwrap();
    std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
    let entry = |name: &str, ty: u16, idx: u32| KeyEntry {
        resref: ResRef16::new(name).unwrap(),
        res_type: ty,
        resource_id: KeyEntry::make_id(0, idx),
    };
    let key = KeyFile {
        bifs: vec![KeyBifEntry {
            file_size: u32::try_from(bytes.len()).unwrap(),
            name: "data\\a.bif".into(),
            drives: 1,
        }],
        resources: vec![
            entry("nwscript", 2009, 0),
            entry("s1", 2010, 1),
            entry("s2", 2010, 2),
        ],
        ..KeyFile::default()
    };
    std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
}

#[test]
fn inspect_ncs_prints_counts_only_and_disasm_prints_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.ncs");
    std::fs::write(&file, script(&[(7, 2)])).unwrap();
    let f = file.to_str().unwrap();

    // Run in a directory with no config so the registry lookup cannot find a
    // real install.
    let out = run_in(dir.path(), &["inspect", "ncs", f]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("format: ncs"), "{text}");
    assert!(text.contains("instructions: 3"), "{text}");
    assert!(text.contains("action_call_sites: 1"));
    assert!(text.contains("bad_jumps: 0"));
    assert!(!text.contains("super-secret"));

    let out = run_in(dir.path(), &["inspect", "ncs", f, "--disasm"]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("super-secret-string"), "{text}");
    assert!(text.contains("ACTION 7"), "{text}");
}

#[test]
fn inspect_ncs_rejects_garbage() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.ncs");
    std::fs::write(&file, b"not a script at all").unwrap();
    let out = run_in(dir.path(), &["inspect", "ncs", file.to_str().unwrap()]);
    assert!(!out.status.success());
}

#[test]
fn formats_scan_counts_ncs_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.ncs"), script(&[(0, 1)])).unwrap();
    std::fs::write(dir.path().join("b.NCS"), script(&[])).unwrap();
    std::fs::write(dir.path().join("c.ncs"), b"NCS V1.0 junk").unwrap();
    let out = run_in(dir.path(), &["formats", "scan", "."]);
    // One file fails to parse, so the scan exits non-zero.
    assert!(!out.status.success());
    let text = stdout(&out);
    let ncs_line = text
        .lines()
        .find(|l| l.starts_with("ncs "))
        .unwrap_or_else(|| panic!("no ncs row in {text}"));
    let cols: Vec<&str> = ncs_line.split_whitespace().collect();
    assert_eq!(&cols[1..4], ["3", "2", "1"], "{ncs_line}");
    assert_eq!(cols[4], "2", "both good files are byte exact");
}

#[test]
fn ncs_commands_run_on_a_synthetic_install() {
    let dir = tempfile::tempdir().unwrap();
    let lab = dir.path().join("lab");
    let root = dir.path().join("install");
    std::fs::create_dir_all(&lab).unwrap();
    install(&root);
    let base = [
        "--lab-root",
        lab.to_str().unwrap(),
        "--game-root",
        root.to_str().unwrap(),
        "--profile",
        "k1-patched",
    ];
    let with = |extra: &[&str]| -> Vec<String> {
        base.iter()
            .chain(extra.iter())
            .map(|s| (*s).to_owned())
            .collect()
    };
    let call = |extra: &[&str]| {
        let args = with(extra);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        run_in(dir.path(), &refs)
    };

    let out = call(&["ncs", "actions", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("routines: 2"), "{text}");
    assert!(text.contains("fingerprint (sha256):"));
    let json = lab.join("private/caches/k1-patched/ncs/registry.json");
    assert!(json.is_file(), "registry.json at {}", json.display());
    let doc = std::fs::read_to_string(&json).unwrap();
    assert!(doc.contains("\"Alpha\"") && doc.contains("\"Beta\""));

    let out = call(&["ncs", "scan"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    assert!(
        text.contains("ncs scripts: 2   decoded: 2   failed: 0"),
        "{text}"
    );

    let logs = dir.path().join("logs");
    let out = call(&["ncs", "frequency", "--out-dir", logs.to_str().unwrap()]);
    // Alpha and Beta are called and have no handler: the report is written
    // and the command fails.
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("call sites: 4"), "{text}");
    assert!(text.contains("implemented routines: 0 (0.00% of call sites)"));
    assert!(
        text.contains("routines called without a handler: 2"),
        "{text}"
    );
    assert!(text.contains("  Alpha (0): 2 call site(s)"), "{text}");
    let csv = std::fs::read_to_string(logs.join("k1-patched_frequency.csv")).unwrap();
    assert!(csv.contains("\n0,Alpha,2,1,1,int,0\n"), "{csv}");
    assert!(csv.contains("\n1,Beta,2,2,0,void,0\n"), "{csv}");
    assert!(logs.join("k1-patched_frequency.json").is_file());
}
