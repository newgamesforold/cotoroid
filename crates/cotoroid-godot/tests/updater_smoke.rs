// SPDX-License-Identifier: GPL-3.0-or-later

//! Godot smoke test of the self-updater (ADR-0061 amendment 7): executes
//! `smoke/updater.tscn` headlessly. A stand-in replaces the network; this test
//! makes the signed files it serves (a package, `SHA256SUMS.txt` and its
//! signature under a throw-away key, and a tampered copy of the package) and
//! hands the key and the version to Godot as start-up arguments.

use crate::common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use cotoroid_setup::update::{Platform, SIG_NAME, SUMS_NAME, key_pair, sign};

/// Writes `<root>/good` and `<root>/tampered`; returns the public key (hex).
fn make_fixtures(root: &Path) -> String {
    let (secret, public) = key_pair([7u8; 32]);
    let platform = Platform::current().expect("a platform with packages");
    let name = platform.package_name("0.9.1");
    let package = b"synthetic package bytes".to_vec();
    let sums = format!(
        "{}  {name}\n",
        cotoroid_save::native::container::sha256_hex(&package)
    );
    let signature = sign(sums.as_bytes(), &secret).expect("sign the sums");
    for (dir, bytes) in [("good", package), ("tampered", b"other bytes".to_vec())] {
        let dir = root.join(dir);
        fs::create_dir_all(&dir).expect("fixture folder");
        fs::write(dir.join(&name), bytes).expect("package");
        if dir.ends_with("good") {
            fs::write(dir.join(SUMS_NAME), &sums).expect("sums");
            fs::write(dir.join(SIG_NAME), &signature).expect("signature");
        }
    }
    public
}

#[test]
fn godot_updater_smoke_passes() {
    if Platform::current().is_none() {
        eprintln!("SKIPPED: there are no packages for this platform");
        return;
    }
    let Some(godot) = common::find_godot() else {
        eprintln!("SKIPPED: Godot not found; set GODOT_BIN or put Godot on PATH");
        return;
    };
    common::setup(&godot).expect("build and register the extension");
    let root = tempfile::tempdir().expect("temp folder");
    let fixtures = root.path().join("fixtures");
    let work = root.path().join("work");
    let key = make_fixtures(&fixtures);
    let mut cmd = common::godot_command(godot);
    cmd.args(["--headless", "--fixed-fps", "60", "--path"])
        .arg(common::project_dir())
        .arg("res://smoke/updater.tscn")
        .arg("--")
        .arg(format!("--fixtures={}", fixtures.display()))
        .arg(format!("--work={}", work.display()))
        .arg("--update-version=0.9.0")
        .arg(format!("--update-key={key}"));
    let out = common::run(&mut cmd, Duration::from_secs(120));
    println!("{}", out.text);
    assert_eq!(out.status, Some(0), "updater smoke failed:\n{}", out.text);
    assert!(
        out.text.contains("UPDATER_OK"),
        "updater smoke did not print UPDATER_OK:\n{}",
        out.text
    );
}
