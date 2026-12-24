// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests: run the real `cotoroid-cli leak-check` binary against
//! throwaway Git repositories. `KOTOR_LAB_ROOT` always points at a temp dir so
//! the real lab root is never touched.

use std::path::Path;
use std::process::{Command, Output};

use cotoroid_cli::leak_check;
use tempfile::TempDir;

fn git(repo: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

fn new_repo() -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    git(dir.path(), &["init", "--quiet"]);
    dir
}

fn write(repo: &Path, rel: &str, content: &[u8]) {
    let path = repo.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, content).expect("write");
}

fn run_cli(repo: &Path, lab_root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(repo)
        .env("KOTOR_LAB_ROOT", lab_root)
        .arg("leak-check")
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn clean_repo_passes_in_both_modes() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "src/lib.rs", b"// ok\n");
    write(repo.path(), ".gitignore", b"private/\n");

    let out = run_cli(repo.path(), lab.path(), &[]);
    assert!(out.status.success(), "{}", stderr(&out));

    git(repo.path(), &["add", "-A"]);
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn untracked_protected_file_fails_working_tree_mode() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "assets/chunk.bif", b"BIFFV1  ");

    let out = run_cli(repo.path(), lab.path(), &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("assets/chunk.bif"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn staged_mode_sees_only_staged_files() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "ok.rs", b"// ok\n");
    write(repo.path(), "leak.tlk", b"x");
    git(repo.path(), &["add", "ok.rs"]);

    // leak.tlk is untracked and unstaged: staged mode passes.
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(out.status.success(), "{}", stderr(&out));

    git(repo.path(), &["add", "leak.tlk"]);
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("leak.tlk"));
}

#[test]
fn allowlist_with_reason_permits_fixture_and_without_reason_fails() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "tests/synthetic/tiny.2da", b"2DA V2.0\n");
    write(
        repo.path(),
        leak_check::ALLOWLIST_PATH,
        b"tests/synthetic/tiny.2da  # hand-built fixture\n",
    );
    git(repo.path(), &["add", "-A"]);
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(out.status.success(), "{}", stderr(&out));

    write(
        repo.path(),
        leak_check::ALLOWLIST_PATH,
        b"tests/synthetic/tiny.2da\n",
    );
    git(repo.path(), &["add", "-A"]);
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("no `# reason` comment"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn staged_check_reads_index_content_not_working_tree() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "data.txt", b"small");
    git(repo.path(), &["add", "data.txt"]);
    // Grow the working-tree copy past the limit without staging it.
    write(
        repo.path(),
        "data.txt",
        &vec![0_u8; usize::try_from(leak_check::MAX_FILE_BYTES).expect("fits") + 10],
    );
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let out = run_cli(repo.path(), lab.path(), &[]);
    assert!(!out.status.success());
}

#[test]
fn manifest_hash_match_fails_via_lab_root() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    // sha256("abc")
    let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    write(
        lab.path(),
        "private/manifests/vanilla.sha256",
        format!("{hash}  chitin/file.bin\n").as_bytes(),
    );
    write(repo.path(), "notes.txt", b"abc");
    git(repo.path(), &["add", "-A"]);

    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("vanilla.sha256"), "{}", stderr(&out));

    // Without the manifest the same repo passes.
    let empty_lab = tempfile::tempdir().expect("empty lab");
    let out = run_cli(repo.path(), empty_lab.path(), &["--staged"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn private_path_fails_when_forced_into_the_index() {
    let repo = new_repo();
    let lab = tempfile::tempdir().expect("lab");
    write(repo.path(), "private/secret.txt", b"x");
    git(repo.path(), &["add", "-f", "private/secret.txt"]);
    let out = run_cli(repo.path(), lab.path(), &["--staged"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("private/"), "{}", stderr(&out));
}

#[test]
fn library_run_matches_binary_behaviour() {
    let repo = new_repo();
    write(repo.path(), "x.sav", b"x");
    let report = leak_check::run(repo.path(), false, None).expect("run");
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.files_checked, 1);
}

#[test]
fn outside_a_git_repository_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let lab = tempfile::tempdir().expect("lab");
    // GIT_CEILING_DIRECTORIES stops git from discovering a parent repository.
    let out = Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(dir.path())
        .env("KOTOR_LAB_ROOT", lab.path())
        .env(
            "GIT_CEILING_DIRECTORIES",
            dir.path().parent().expect("parent"),
        )
        .arg("leak-check")
        .output()
        .expect("run");
    assert!(!out.status.success());
}

/// `leak-check` as in a fresh clone: no lab, no config file, no per-user setup.
fn run_without_a_lab(repo: &Path) -> Output {
    let home = tempfile::tempdir().expect("home");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"));
    cmd.current_dir(repo).arg("leak-check");
    for name in ["KOTOR_LAB_ROOT", "KOTOR_GAME_ROOT", "KOTOR_K1CP_ROOT"] {
        cmd.env_remove(name);
    }
    for name in ["LOCALAPPDATA", "USERPROFILE", "HOME", "XDG_CONFIG_HOME"] {
        cmd.env(name, home.path());
    }
    cmd.output().expect("run cotoroid-cli")
}

#[test]
fn without_a_lab_the_check_still_runs_and_still_finds_leaks() {
    let repo = new_repo();
    write(repo.path(), "src/main.rs", b"fn main() {}\n");
    let out = run_without_a_lab(repo.path());
    assert!(out.status.success(), "{}", stderr(&out));

    write(repo.path(), "data/area.rim", b"not a real archive");
    let out = run_without_a_lab(repo.path());
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("area.rim"), "{}", stderr(&out));
}

#[test]
fn a_broken_config_file_is_an_error_not_a_missing_lab() {
    let repo = new_repo();
    write(repo.path(), "config/local.paths.toml", b"lab_root = [\n");
    let out = run_without_a_lab(repo.path());
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("local.paths.toml"),
        "{}",
        stderr(&out)
    );
}
