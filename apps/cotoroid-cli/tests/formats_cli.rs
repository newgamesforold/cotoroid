// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: run the real `cotoroid-cli inspect` and `formats scan`
//! binary against synthetic files in a temp directory.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_formats::gff::{FileType, Gff, Value};
use cotoroid_formats::twoda::TwoDa;

fn run(args: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .args(args)
        .arg(path)
        .output()
        .expect("run cotoroid-cli")
}

fn run_with(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn sample_gff() -> Vec<u8> {
    let mut g = Gff::new(FileType::from_tag("UTC ").unwrap());
    g.root
        .push("Tag", Value::ExoString("super-secret-value".into()));
    g.root.push("Level", Value::Byte(7));
    g.to_bytes().unwrap()
}

fn sample_2da() -> Vec<u8> {
    let mut t = TwoDa::new(vec!["Label".into(), "Cost".into()]);
    t.push_row(vec![Some("secret-cell".into()), None]);
    t.to_binary().unwrap()
}

#[test]
fn inspect_gff_prints_shape_only() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.utc");
    std::fs::write(&file, sample_gff()).unwrap();
    let out = run(&["inspect", "gff"], &file);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("file_type: \"UTC \""), "{text}");
    assert!(text.contains("structs: 1"));
    assert!(text.contains("fields: 2"));
    assert!(!text.contains("super-secret-value"));
    assert!(!text.contains("Tag"));
}

#[test]
fn inspect_gff_json_is_canonical() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.utc");
    std::fs::write(&file, sample_gff()).unwrap();
    let out = run(&["inspect", "gff", "--json"], &file);
    assert!(out.status.success());
    assert_eq!(
        stdout(&out),
        concat!(
            r#"{"format":"gff","file_type":"UTC ","version":"V3.2","root":{"id":4294967295,"fields":["#,
            r#"{"label":"Tag","type":"cexostring","value":"super-secret-value"},"#,
            r#"{"label":"Level","type":"byte","value":7}]}}"#,
            "\n"
        )
    );
}

#[test]
fn inspect_2da_shape_and_json() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.2da");
    std::fs::write(&file, sample_2da()).unwrap();

    let out = run(&["inspect", "2da"], &file);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("columns: 2"));
    assert!(text.contains("rows: 1"));
    assert!(text.contains("empty_cells: 1"));
    assert!(!text.contains("secret-cell"));

    let out = run(&["inspect", "2da", "--json"], &file);
    assert_eq!(
        stdout(&out),
        "{\"format\":\"2da\",\"columns\":[\"Label\",\"Cost\"],\"rows\":[{\"label\":\"0\",\"cells\":[\"secret-cell\",null]}]}\n"
    );
}

#[test]
fn inspect_reports_parse_errors_with_a_failure_status() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.utc");
    std::fs::write(&file, b"definitely not a gff file").unwrap();
    let out = run(&["inspect", "gff"], &file);
    assert!(!out.status.success());
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("cannot parse"), "{err}");

    let out = run(&["inspect", "2da"], &dir.path().join("missing.2da"));
    assert!(!out.status.success());
}

#[test]
fn formats_scan_prints_counts_and_sets_the_exit_status() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.UTC"), sample_gff()).unwrap();
    std::fs::write(dir.path().join("b.2da"), sample_2da()).unwrap();
    std::fs::write(dir.path().join("note.txt"), b"ignored").unwrap();

    let out = run(&["formats", "scan"], dir.path());
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("utc"), "{text}");
    assert!(text.contains("2da"));
    assert!(text.contains("ignored (other extensions): 1"));

    std::fs::write(dir.path().join("broken.dlg"), b"nope").unwrap();
    let out = run(&["formats", "scan"], dir.path());
    assert!(!out.status.success());
    assert!(stdout(&out).contains("FAIL broken.dlg"));
}

#[test]
fn formats_scan_writes_hashes_and_dumps() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.utc"), sample_gff()).unwrap();
    let hashes = out_dir.path().join("h.tsv");
    let dumps = out_dir.path().join("dumps");
    let out = run_with(&[
        "formats",
        "scan",
        dir.path().to_str().unwrap(),
        "--hashes",
        hashes.to_str().unwrap(),
        "--dump-dir",
        dumps.to_str().unwrap(),
    ]);
    assert!(out.status.success());
    let tsv = std::fs::read_to_string(&hashes).unwrap();
    let fields: Vec<&str> = tsv.trim_end().split('\t').collect();
    assert_eq!(fields[..2], ["a.utc", "gff"]);
    assert_eq!(fields[2].len(), 64);
    assert!(dumps.join("a.utc.json").is_file());
}

#[test]
fn inspect_tlk_lyt_vis_and_walkmesh_print_counts_only() {
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    use cotoroid_formats::walkmesh::{Walkmesh, WalkmeshKind};

    let dir = tempfile::tempdir().unwrap();

    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text("super-secret-line").unwrap());
    let file = dir.path().join("dialog.tlk");
    std::fs::write(&file, tlk.to_bytes().unwrap()).unwrap();
    let text = stdout(&run(&["inspect", "tlk"], &file));
    assert!(
        text.contains("entries: 1\n") && text.contains("language: English\n"),
        "{text}"
    );
    assert!(!text.contains("super-secret-line"));
    let listing = stdout(&run(&["inspect", "tlk", "--listing"], &file));
    assert!(listing.starts_with("0\t0x1\t17\t"), "{listing}");
    assert!(!listing.contains("super-secret-line"));

    let file = dir.path().join("m.lyt");
    std::fs::write(
        &file,
        b"beginlayout\n roomcount 1\n  secretroom 0 0 0\n trackcount 0\n obstaclecount 0\n doorhookcount 0\ndonelayout\n",
    )
    .unwrap();
    let text = stdout(&run(&["inspect", "lyt"], &file));
    assert!(text.contains("rooms: 1\n"), "{text}");
    assert!(!text.contains("secretroom"));

    let file = dir.path().join("m.vis");
    std::fs::write(&file, b"secretroom 1\n  other\n").unwrap();
    let text = stdout(&run(&["inspect", "vis"], &file));
    assert!(
        text.contains("blocks: 1\n") && text.contains("children: 1\n"),
        "{text}"
    );
    assert!(!text.contains("secretroom"));

    let mut mesh = Walkmesh::new(WalkmeshKind::Area);
    mesh.vertices = vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    mesh.push_face([0, 1, 2], 1);
    let file = dir.path().join("r.wok");
    std::fs::write(&file, mesh.to_bytes().unwrap()).unwrap();
    for kind in ["wok", "pwk", "dwk"] {
        let text = stdout(&run(&["inspect", kind], &file));
        assert!(
            text.contains("faces: 1\n") && text.contains("canonical_layout: true\n"),
            "{text}"
        );
    }

    let mut table = TwoDa::new(vec!["Walk".into()]);
    table.push_row(vec![Some("0".into())]);
    table.push_row(vec![Some("1".into())]);
    let surface = dir.path().join("surfacemat.2da");
    std::fs::write(&surface, table.to_binary().unwrap()).unwrap();
    let out = run_with(&[
        "inspect",
        "wok",
        file.to_str().unwrap(),
        "--surfacemat",
        surface.to_str().unwrap(),
    ]);
    let text = stdout(&out);
    assert!(text.contains("walkable_aware_checks: true\n"), "{text}");
    // One walkable face and no adjacency row.
    assert!(
        text.contains("check.adjacency-rows-mismatch: 1\n"),
        "{text}"
    );

    let bad = dir.path().join("bad.wok");
    std::fs::write(&bad, b"nope").unwrap();
    assert!(!run(&["inspect", "wok"], &bad).status.success());
}
