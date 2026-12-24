// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the integration tests: a synthetic "lab" in a temp dir.
//! Everything here is hand-made; no game content is involved.

#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Marker string written into synthetic files; must never appear in output.
pub(crate) const SECRET: &str = "SYNTHETIC-FILE-CONTENT-MARKER";

pub(crate) fn write(root: &Path, rel: &str, content: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, content).expect("write");
}

/// A lab root whose name has spaces and non-ASCII characters.
pub(crate) fn new_lab_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("Lab Ünï ")
        .tempdir()
        .expect("lab tempdir")
}

fn write_game_root(lab: &Path, rel_root: &str) {
    let root = format!("private/{rel_root}");
    let w = |rel: &str, content: &str| write(lab, &format!("{root}/{rel}"), content.as_bytes());
    w("chitin.key", &format!("{SECRET} key"));
    w("dialog.tlk", &format!("{SECRET} tlk"));
    w("32370_install.vdf", "marker");
    w("data/a.bin", "data-a");
    w("Modules/m1.bin", "module-one");
    w("Modules/m2.bin", "module-two");
    w("texturepacks/t.bin", "tex");
    w("StreamWaves/w.bin", "wave");
    w("Override/o.txt", "override-original");
    w("saves/s1.txt", "save-one");
}

/// Builds a complete fake lab:
///
/// * `kotor1-vanilla` source and `vanilla-reference` identical;
/// * `k1cp-reference` = vanilla + one added file, one changed file, one removed;
/// * a K1CP release dir with an `installlog.txt`;
/// * `tools/` with one real git repo and one plain directory;
/// * `private/saves/inbox`.
pub(crate) fn build_lab() -> TempDir {
    let lab = new_lab_dir();
    let p = lab.path();
    write_game_root(p, "source/kotor1-vanilla");
    write_game_root(p, "installs/vanilla-reference");
    write_game_root(p, "installs/k1cp-reference");
    // K1CP changes relative to vanilla.
    write(
        p,
        "private/installs/k1cp-reference/Override/added.txt",
        b"added",
    );
    write(
        p,
        "private/installs/k1cp-reference/Modules/m1.bin",
        b"module-one-patched",
    );
    std::fs::remove_file(p.join("private/installs/k1cp-reference/Modules/m2.bin")).expect("rm");

    write(
        p,
        "private/source/k1cp/1.10.0/installlog.txt",
        b"installer log",
    );
    write(
        p,
        "private/source/k1cp/1.10.0/tslpatchdata/x.txt",
        b"patch data",
    );
    write(p, "private/saves/inbox/x.sav", b"synthetic save");
    std::fs::create_dir_all(p.join("tools/plain-dir")).expect("mkdir");
    make_git_repo(&p.join("tools/fake-repo"));
    lab
}

pub(crate) fn make_git_repo(dir: &Path) {
    std::fs::create_dir_all(dir).expect("mkdir");
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            // A commit may start maintenance that goes on in the background and writes
            // to the repository while a test looks at it.
            .args(["-c", "maintenance.auto=false"])
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "--quiet"]);
    write(dir, "f.txt", b"x");
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "init"]);
}

/// Runs `cotoroid-cli <args>` hermetically: the lab root comes only from
/// `KOTOR_LAB_ROOT`, `cwd` is `cwd` (which must not contain a config file).
pub(crate) fn run_cli(cwd: &Path, lab: &Path, args: &[&str]) -> Output {
    run_cli_env(cwd, lab, args, &[])
}

/// [`run_cli`] with extra environment variables (`COTOROID_K2` is removed
/// unless given, so the KotOR II feature flag is off by default).
pub(crate) fn run_cli_env(cwd: &Path, lab: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .current_dir(cwd)
        .env("KOTOR_LAB_ROOT", lab)
        .env_remove("KOTOR_GAME_ROOT")
        .env_remove("KOTOR_K1CP_ROOT")
        .env_remove("COTOROID_K2")
        .envs(envs.iter().copied())
        .args(args)
        .output()
        .expect("run cotoroid-cli")
}

pub(crate) fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub(crate) fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}
