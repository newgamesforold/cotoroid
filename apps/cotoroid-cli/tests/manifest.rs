// SPDX-License-Identifier: GPL-3.0-or-later

//! `manifest` against a fake lab, plus the end-to-end proof that a generated
//! manifest arms the leak check.

use crate::common;

use std::path::Path;
use std::process::Command;

use common::{build_lab, new_lab_dir, run_cli, stderr, stdout, write};
use sha2::{Digest, Sha256};

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn manifests_dir(lab: &Path) -> std::path::PathBuf {
    lab.join("private").join("manifests")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("read")
}

const SLUGS: [&str; 4] = [
    "kotor1-vanilla-source",
    "vanilla-reference",
    "k1cp-reference",
    "k1cp-1.10.0-release",
];

#[test]
fn dry_run_prints_counts_and_writes_nothing() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let out = run_cli(cwd.path(), lab.path(), &["manifest"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("dry run"), "{text}");
    for slug in SLUGS {
        assert!(text.contains(slug), "{slug} missing from:\n{text}");
    }
    assert!(text.contains("10 files"), "{text}");
    assert!(text.contains("would write"), "{text}");
    assert!(
        !manifests_dir(lab.path()).exists(),
        "dry run created the directory"
    );
}

#[test]
fn write_produces_sorted_sha256sum_files() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));

    for slug in SLUGS {
        let text = read(&manifests_dir(lab.path()).join(format!("{slug}.sha256")));
        assert!(text.ends_with('\n'));
        assert!(!text.contains('\r'));
        let mut paths = Vec::new();
        for line in text.lines() {
            let (hash, path) = line.split_once("  ").expect("two-space separator");
            assert_eq!(hash.len(), 64, "{line}");
            assert!(
                hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "{line}"
            );
            assert!(!path.contains('\\') && !path.starts_with('/'), "{line}");
            paths.push(path.to_owned());
        }
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted, "{slug} is not sorted");
    }

    let source = read(&manifests_dir(lab.path()).join("kotor1-vanilla-source.sha256"));
    assert_eq!(source.lines().count(), 10);
    // The hash is of the file content, and the path keeps its on-disk spelling.
    let expected = format!("{}  Modules/m1.bin", sha_hex(b"module-one"));
    assert!(source.lines().any(|l| l == expected), "{source}");
    let release = read(&manifests_dir(lab.path()).join("k1cp-1.10.0-release.sha256"));
    assert!(release.contains("  tslpatchdata/x.txt"));
}

#[test]
fn write_is_repeatable_and_leaves_no_temp_files() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    let first = read(&manifests_dir(lab.path()).join("install-record.toml"));
    let first_manifest = read(&manifests_dir(lab.path()).join("k1cp-reference.sha256"));
    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        read(&manifests_dir(lab.path()).join("install-record.toml")),
        first
    );
    assert_eq!(
        read(&manifests_dir(lab.path()).join("k1cp-reference.sha256")),
        first_manifest
    );
    let names: Vec<String> = std::fs::read_dir(manifests_dir(lab.path()))
        .expect("read_dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(!names.iter().any(|n| n.ends_with(".tmp")));
}

#[test]
fn install_record_has_counts_diffs_edition_and_installlog_hash() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let config = cwd.path().join("local.paths.toml");
    std::fs::write(&config, "k1cp_hotfix = \"1.10.1\"\nlanguage = \"en\"\n").expect("config");
    let out = run_cli(
        cwd.path(),
        lab.path(),
        &["--config", &config.to_string_lossy(), "manifest", "--write"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("vanilla-reference vs source: added 0 removed 0 changed 0"),
        "{text}"
    );
    assert!(text.contains("(identical)"), "{text}");

    let record: toml::Table = read(&manifests_dir(lab.path()).join("install-record.toml"))
        .parse()
        .expect("valid toml");
    assert_eq!(record["edition"].as_str(), Some("steam"));
    assert_eq!(
        record["edition_source"].as_str(),
        Some("inferred: 32370_install.vdf")
    );
    assert_eq!(record["language"].as_str(), Some("en"));
    assert_eq!(record["k1cp_version"].as_str(), Some("1.10.0"));
    assert_eq!(record["k1cp_hotfix"].as_str(), Some("1.10.1"));
    assert_eq!(
        record["holopatcher_installlog_sha256"].as_str(),
        Some(sha_hex(b"installer log").as_str())
    );

    let roots = record["roots"].as_table().expect("roots");
    assert_eq!(
        roots["kotor1-vanilla-source"]["files"].as_integer(),
        Some(10)
    );
    assert_eq!(
        roots["kotor1-vanilla-source"]["saves_files"].as_integer(),
        Some(1)
    );
    assert_eq!(roots["k1cp-reference"]["files"].as_integer(), Some(10));
    assert_eq!(roots["k1cp-1.10.0-release"]["files"].as_integer(), Some(2));
    assert!(roots["k1cp-1.10.0-release"].get("saves_files").is_none());
    assert_eq!(
        roots["k1cp-reference"]["path"].as_str(),
        Some("private/installs/k1cp-reference")
    );
    assert_eq!(
        roots["k1cp-reference"]["manifest"].as_str(),
        Some("k1cp-reference.sha256")
    );

    let diff = record["diff"].as_table().expect("diff");
    let same = &diff["vanilla_reference_vs_source"];
    assert_eq!(same["identical"].as_bool(), Some(true));
    assert_eq!(same["unchanged"].as_integer(), Some(10));
    let k1cp = &diff["k1cp_reference_vs_vanilla_reference"];
    assert_eq!(k1cp["added"].as_integer(), Some(1));
    assert_eq!(k1cp["removed"].as_integer(), Some(1));
    assert_eq!(k1cp["changed"].as_integer(), Some(1));
    assert_eq!(k1cp["unchanged"].as_integer(), Some(8));
    assert_eq!(k1cp["identical"].as_bool(), Some(false));
}

#[test]
fn configured_edition_beats_inference_and_unknown_is_the_fallback() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let config = cwd.path().join("local.paths.toml");
    std::fs::write(&config, "edition = \"gog\"\n").expect("config");
    let cfg = config.to_string_lossy().into_owned();
    let out = run_cli(
        cwd.path(),
        lab.path(),
        &["--config", &cfg, "manifest", "--write"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let record: toml::Table = read(&manifests_dir(lab.path()).join("install-record.toml"))
        .parse()
        .expect("toml");
    assert_eq!(record["edition"].as_str(), Some("gog"));
    assert_eq!(record["edition_source"].as_str(), Some("config"));

    for root in [
        "source/kotor1-vanilla",
        "installs/vanilla-reference",
        "installs/k1cp-reference",
    ] {
        std::fs::remove_file(lab.path().join(format!("private/{root}/32370_install.vdf")))
            .expect("rm marker");
    }
    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let record: toml::Table = read(&manifests_dir(lab.path()).join("install-record.toml"))
        .parse()
        .expect("toml");
    assert_eq!(record["edition"].as_str(), Some("unknown"));
}

#[test]
fn missing_roots_are_skipped_not_fatal() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    std::fs::remove_dir_all(lab.path().join("private/source/k1cp")).expect("rm");
    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(stdout(&out).contains("MISSING"));
    assert!(
        !manifests_dir(lab.path())
            .join("k1cp-1.10.0-release.sha256")
            .exists()
    );
    let record: toml::Table = read(&manifests_dir(lab.path()).join("install-record.toml"))
        .parse()
        .expect("toml");
    assert!(record.get("holopatcher_installlog_sha256").is_none());
    assert_eq!(record["roots"].as_table().map(toml::map::Map::len), Some(3));
}

#[test]
fn out_of_bounds_manifest_root_is_refused() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let elsewhere = cwd.path().join("elsewhere");
    for target in [
        "elsewhere-relative".to_owned(),
        "private/caches".to_owned(),
        "private".to_owned(),
        elsewhere.to_string_lossy().into_owned(),
        "private/manifests/../../escape".to_owned(),
    ] {
        let config = cwd.path().join("bad.toml");
        std::fs::write(&config, format!("manifest_root = {target:?}\n")).expect("config");
        let cfg = config.to_string_lossy().into_owned();
        for args in [vec!["manifest", "--write"], vec!["manifest"]] {
            let mut full = vec!["--config", cfg.as_str()];
            full.extend(args);
            let out = run_cli(cwd.path(), lab.path(), &full);
            assert!(!out.status.success(), "{target}: {}", stdout(&out));
            assert!(
                stderr(&out).contains("refusing to write"),
                "{target}: {}",
                stderr(&out)
            );
        }
    }
    assert!(!elsewhere.exists());
    assert!(!lab.path().join("elsewhere-relative").exists());
    assert!(!lab.path().join("private/caches").exists());
    assert!(!lab.path().join("escape").exists());
    assert!(!manifests_dir(lab.path()).exists());
}

#[test]
fn write_refuses_to_create_private_when_the_lab_is_wrong() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    // No roots exist and no <lab>/private either: nothing may be created.
    assert!(!out.status.success());
    assert!(!lab.path().join("private").exists());
}

// -- the manifest arms the leak check ---------------------------------------

fn git_repo_with(file: &str, content: &[u8]) -> tempfile::TempDir {
    let repo = new_lab_dir();
    let status = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["init", "--quiet"])
        .status()
        .expect("git init");
    assert!(status.success());
    write(repo.path(), file, content);
    let status = Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args(["add", "-A"])
        .status()
        .expect("git add");
    assert!(status.success());
    repo
}

#[test]
fn generated_manifest_makes_leak_check_fail_on_a_matching_repo_file() {
    let lab = build_lab();
    let cwd = new_lab_dir();
    let secret_bytes = b"synthetic stand-in for a game resource, unique to this test";
    write(
        lab.path(),
        "private/source/kotor1-vanilla/data/unique.bin",
        secret_bytes,
    );

    let leaking = git_repo_with("notes/innocent-name.txt", secret_bytes);
    let clean = git_repo_with("notes/other.txt", b"entirely different content");

    // Before any manifest exists the leak check cannot tell: it passes.
    for staged in [false, true] {
        let args: Vec<&str> = if staged {
            vec!["leak-check", "--staged"]
        } else {
            vec!["leak-check"]
        };
        let out = run_cli(leaking.path(), lab.path(), &args);
        assert!(out.status.success(), "unarmed: {}", stderr(&out));
    }

    let out = run_cli(cwd.path(), lab.path(), &["manifest", "--write"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));

    for staged in [false, true] {
        let args: Vec<&str> = if staged {
            vec!["leak-check", "--staged"]
        } else {
            vec!["leak-check"]
        };
        let out = run_cli(leaking.path(), lab.path(), &args);
        assert!(
            !out.status.success(),
            "armed leak check must fail (staged={staged})"
        );
        let err = stderr(&out);
        assert!(err.contains("innocent-name.txt"), "{err}");
        assert!(err.contains("kotor1-vanilla-source.sha256"), "{err}");

        let out = run_cli(clean.path(), lab.path(), &args);
        assert!(
            out.status.success(),
            "clean repo must pass: {}",
            stderr(&out)
        );
    }
}

// -- one run, one game -------------------------------------------------------

fn add_k2_roots(lab: &Path) {
    for (root, tag) in [
        ("source/kotor2-vanilla", "k2-source"),
        ("installs/k2-vanilla-reference", "k2-source"),
        ("installs/k2-patched-reference", "k2-patched"),
    ] {
        write(lab, &format!("private/{root}/chitin.key"), b"key");
        write(
            lab,
            &format!("private/{root}/override/o.txt"),
            tag.as_bytes(),
        );
    }
}

#[test]
fn a_run_hashes_and_records_only_its_own_game() {
    let lab = build_lab();
    add_k2_roots(lab.path());
    let cwd = new_lab_dir();
    let on = [("COTOROID_K2", "1")];
    let dir = manifests_dir(lab.path());
    let names = || -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(&dir)
            .expect("read_dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    };

    // A KotOR I run, KotOR II on and its folders present: K1's four roots only.
    let out = common::run_cli_env(cwd.path(), lab.path(), &["manifest", "--write"], &on);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(names().len(), 5, "{:?}", names());
    assert!(
        names()
            .iter()
            .all(|n| !n.starts_with("k2-") && !n.starts_with("kotor2-"))
    );
    assert!(!stdout(&out).contains("k2-"), "{}", stdout(&out));
    let k1_record = read(&dir.join("install-record.toml"));
    let k1_manifest = read(&dir.join("vanilla-reference.sha256"));

    // A KotOR II run: K2's three roots and its own record; K1's files untouched.
    let out = common::run_cli_env(
        cwd.path(),
        lab.path(),
        &["--game", "k2", "manifest", "--write"],
        &on,
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(!stdout(&out).contains("k1cp"), "{}", stdout(&out));
    assert_eq!(names().len(), 9, "{:?}", names());
    for slug in [
        "kotor2-vanilla-source",
        "k2-vanilla-reference",
        "k2-patched-reference",
    ] {
        assert!(dir.join(format!("{slug}.sha256")).is_file(), "{slug}");
    }
    assert_eq!(read(&dir.join("install-record.toml")), k1_record);
    assert_eq!(read(&dir.join("vanilla-reference.sha256")), k1_manifest);

    let record: toml::Table = read(&dir.join("install-record-k2.toml"))
        .parse()
        .expect("toml");
    assert!(
        record["content_profile"]
            .as_str()
            .is_some_and(|p| p.starts_with("k2-")),
        "{record:?}"
    );
    let roots = record["roots"].as_table().expect("roots");
    assert_eq!(roots.len(), 3, "{roots:?}");
    assert!(
        roots
            .keys()
            .all(|k| k.starts_with("k2-") || k.starts_with("kotor2-"))
    );
    let diff = record["diff"].as_table().expect("diff");
    assert_eq!(
        diff["k2_vanilla_reference_vs_source"]["identical"].as_bool(),
        Some(true)
    );
    assert_eq!(
        diff["k2_patched_reference_vs_vanilla_reference"]["changed"].as_integer(),
        Some(1)
    );
    assert!(!diff.contains_key("k1cp_reference_vs_vanilla_reference"));
}

#[test]
fn a_dry_run_names_the_games_own_record() {
    let lab = build_lab();
    add_k2_roots(lab.path());
    let cwd = new_lab_dir();
    let on = [("COTOROID_K2", "1")];
    let k1 = common::run_cli_env(cwd.path(), lab.path(), &["manifest"], &on);
    assert!(
        stdout(&k1).contains("install-record.toml"),
        "{}",
        stdout(&k1)
    );
    let k2 = common::run_cli_env(cwd.path(), lab.path(), &["--game", "k2", "manifest"], &on);
    assert!(
        stdout(&k2).contains("install-record-k2.toml"),
        "{}",
        stdout(&k2)
    );
    assert!(!manifests_dir(lab.path()).exists());
}
