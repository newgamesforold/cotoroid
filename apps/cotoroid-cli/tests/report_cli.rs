// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `cotoroid-cli report open` against synthetic report zips and a temporary lab. The save is
//! built in code; nothing of a game is involved.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output};

use cotoroid_resources::GameId;
use cotoroid_save::native::{NativeHeader, NativeSave, RunOrigin};

const ID: &str = "2026-12-17_142233";

fn cli(lab: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(lab)
        .env_remove("KOTOR_LAB_ROOT")
        .env_remove("KOTOR_GAME_ROOT")
        .env_remove("KOTOR_K1CP_ROOT")
        .env_remove("COTOROID_K2")
        .arg("--lab-root")
        .arg(lab)
        .arg("report")
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn err(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

fn save_bytes(game: GameId) -> Vec<u8> {
    let header = NativeHeader {
        format_version: 0,
        payload_encoding: String::new(),
        payload_compression: String::new(),
        schema_version: 1,
        protocol_version: 1,
        writer: "test".into(),
        game,
        profile: "synthetic".into(),
        content_fingerprint: "0".repeat(64),
        module: "end_m01aa".into(),
        area: "end_m01aa".into(),
        tick: 42,
        origin: RunOrigin::tool("test"),
        kept_modules: Vec::new(),
        snapshot_hash: "0".repeat(64),
        payload_bytes: 0,
        payload_sha256: String::new(),
        mod_set: None,
        character: None,
        parent: None,
        saved_at: None,
        play_seconds: None,
        thumbnail: None,
    };
    NativeSave::new(header, vec![0, 1, 2, 3])
        .to_bytes()
        .unwrap()
}

fn report_txt() -> String {
    format!(
        "It hung.\n\nReport: {ID}\nBuild: 0.9.0\nGame: k1\nModule: end_m01aa\nTick: 42\n\n--- Log, last lines ---\nSECRETLOG line\n"
    )
}

fn zip_of(dir: &Path, entries: &[(&str, &[u8])]) -> std::path::PathBuf {
    let path = dir.join(format!("cotoroid-report-{ID}.zip"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        z.start_file(*name, o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    path
}

fn lab() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn details_are_printed_and_the_save_is_installed_under_the_default_name() {
    let lab = lab();
    let txt = report_txt();
    let save = save_bytes(GameId::K1);
    let zip = zip_of(
        lab.path(),
        &[
            ("report.txt", txt.as_bytes()),
            (&format!("{ID}.cotsav"), &save),
        ],
    );
    let o = cli(lab.path(), &["open", zip.to_str().unwrap()]);
    let text = out(&o);
    assert!(o.status.success(), "{text}{}", err(&o));
    assert!(text.contains(&format!("Report: {ID}")));
    assert!(text.contains("Build: 0.9.0"));
    assert!(!text.contains("SECRETLOG"), "the log is not printed");
    let installed = lab
        .path()
        .join("private/saves/cotoroid/k1")
        .join(format!("report-{ID}.cotsav"));
    assert_eq!(std::fs::read(&installed).unwrap(), save);
    assert!(text.contains("module end_m01aa"), "inspect output: {text}");
    assert!(text.contains(&format!("--from-cotoroid-save report-{ID} --ticks 42")));
}

#[test]
fn to_names_the_save_and_an_existing_name_is_refused() {
    let lab = lab();
    let txt = report_txt();
    let save = save_bytes(GameId::K1);
    let zip = zip_of(
        lab.path(),
        &[
            ("report.txt", txt.as_bytes()),
            (&format!("{ID}.cotsav"), &save),
        ],
    );
    let z = zip.to_str().unwrap();
    let o = cli(lab.path(), &["open", z, "--to", "mine"]);
    assert!(o.status.success(), "{}", err(&o));
    let path = lab.path().join("private/saves/cotoroid/k1/mine.cotsav");
    assert!(path.is_file());
    std::fs::write(&path, b"keep me").unwrap();
    let o = cli(lab.path(), &["open", z, "--to", "mine"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("already exists"), "{}", err(&o));
    assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
    let o = cli(lab.path(), &["open", z, "--to", "../x"]);
    assert!(!o.status.success());
}

#[test]
fn a_zip_with_a_path_entry_or_a_stranger_is_refused() {
    let lab = lab();
    let txt = report_txt();
    for bad in ["../x.cotsav", "sub/x.cotsav", "x.exe", "..\\x.cotsav"] {
        let zip = zip_of(lab.path(), &[("report.txt", txt.as_bytes()), (bad, b"x")]);
        let o = cli(lab.path(), &["open", zip.to_str().unwrap()]);
        assert!(!o.status.success(), "{bad} was accepted");
        assert!(err(&o).contains("refused"), "{bad}: {}", err(&o));
    }
    assert!(!lab.path().join("private/saves").exists());
}

#[test]
fn a_zip_without_a_save_just_prints_the_details() {
    let lab = lab();
    let txt = report_txt();
    let zip = zip_of(lab.path(), &[("report.txt", txt.as_bytes())]);
    let o = cli(lab.path(), &["open", zip.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(text.contains(&format!("Report: {ID}")));
    assert!(text.contains("no save"));
    assert!(!lab.path().join("private/saves").exists());
}

#[test]
fn something_that_is_not_a_zip_is_refused_without_a_panic() {
    let lab = lab();
    let path = lab.path().join("junk.zip");
    std::fs::write(&path, b"not a zip at all").unwrap();
    let o = cli(lab.path(), &["open", path.to_str().unwrap()]);
    assert!(!o.status.success());
    assert!(!err(&o).contains("panicked"), "{}", err(&o));
}
