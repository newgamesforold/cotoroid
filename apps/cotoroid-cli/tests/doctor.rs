// SPDX-License-Identifier: GPL-3.0-or-later

//! `doctor` against a fake lab built in a temp dir.

use crate::common;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use common::{SECRET, build_lab, new_lab_dir, run_cli, stderr, stdout};
use cotoroid_cli::doctor::{self, DoctorInputs, DoctorReport, Status, Toolchain};
use cotoroid_resources::{CliOverrides, resolve};

fn fixed_toolchain() -> Toolchain {
    Toolchain {
        rustc: Some("rustc test".into()),
        cargo: Some("cargo test".into()),
        uv: Some("uv test".into()),
        cargo_deny: None,
        cargo_nextest: Some("nextest test".into()),
        cargo_fuzz: None,
        tar: Some("bsdtar test".into()),
    }
}

fn report_for(lab: &std::path::Path, env_extra: &[(&str, &str)]) -> DoctorReport {
    let mut env: BTreeMap<String, String> = env_extra
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    env.insert("KOTOR_LAB_ROOT".into(), lab.to_string_lossy().into_owned());
    let file = cotoroid_resources::LocalPaths::parse("k1cp_hotfix = \"1.10.1\"\n").expect("parse");
    let config = resolve(Some(&file), &env, None, &CliOverrides::default()).expect("resolve");
    doctor::run(&DoctorInputs {
        config: &config,
        config_file: None,
        env: &env,
        home: None,
        toolchain: fixed_toolchain(),
        now: SystemTime::UNIX_EPOCH + Duration::from_secs(4_000_000_000),
    })
}

fn check<'a>(report: &'a DoctorReport, name: &str) -> &'a doctor::Check {
    report
        .checks
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no check {name}"))
}

#[test]
fn healthy_fake_lab_reports_counts_layout_and_edition() {
    let lab = build_lab();
    let report = report_for(lab.path(), &[]);

    assert_eq!(report.game_roots.len(), 3);
    for root in &report.game_roots {
        assert!(root.exists && root.layout_ok, "{root:?}");
        assert!(root.error.is_none(), "{root:?}");
        assert_eq!(root.inferred_edition.as_deref(), Some("steam"));
        assert_eq!(root.saves_files, Some(1));
        assert_eq!(root.dir_file_counts["data"], Some(1));
        assert_eq!(root.dir_file_counts["streamwaves"], Some(1));
        assert_eq!(root.dir_file_counts["lips"], None);
    }
    let source = &report.game_roots[0];
    assert_eq!(source.dir_file_counts["modules"], Some(2));
    assert_eq!(source.dir_file_counts["override"], Some(1));
    assert_eq!(source.total_files, 10);

    let k1cp = &report.game_roots[2];
    assert_eq!(k1cp.dir_file_counts["modules"], Some(1));
    assert_eq!(k1cp.dir_file_counts["override"], Some(2));

    assert!(report.k1cp.present);
    assert!(report.k1cp.installlog_present);
    assert_eq!(report.k1cp.files, Some(2));
    assert_eq!(report.k1cp.hotfix.as_deref(), Some("1.10.1"));
    assert_eq!(report.k1cp.version.as_deref(), Some("1.10.0"));

    let repo = report
        .tools
        .iter()
        .find(|t| t.name == "fake-repo")
        .expect("fake-repo");
    assert!(repo.present);
    assert_eq!(repo.head.as_deref().map(str::len), Some(40));
    let plain = report
        .tools
        .iter()
        .find(|t| t.name == "plain-dir")
        .expect("plain-dir");
    assert!(plain.present && plain.head.is_none());
    let xoreos = report
        .tools
        .iter()
        .find(|t| t.name == "xoreos")
        .expect("xoreos");
    assert!(!xoreos.present);

    let saves = report.saves.as_ref().expect("saves root");
    assert_eq!(saves.len(), 1);
    assert_eq!((saves[0].name.as_str(), saves[0].files), ("inbox", 1));

    assert!(!report.manifests.present);
    assert_eq!(check(&report, "manifests").status, Status::Warn);
    assert_eq!(check(&report, "tools").status, Status::Warn);
    assert_eq!(check(&report, "k1cp_hotfix").status, Status::Ok);
    assert_eq!(check(&report, "uv").status, Status::Ok);
    assert_eq!(check(&report, "cargo-deny").status, Status::Warn);
    assert!(!report.has_failures(), "{:?}", report.checks);
    assert!(report.has_warnings());
}

#[test]
fn manifests_are_counted_with_age() {
    let lab = build_lab();
    common::write(lab.path(), "private/manifests/a.sha256", b"x");
    common::write(lab.path(), "private/manifests/install-record.toml", b"x");
    let report = report_for(lab.path(), &[]);
    assert!(report.manifests.present);
    assert_eq!(report.manifests.sha256_count, 1);
    assert_eq!(report.manifests.files.len(), 2);
    assert!(report.manifests.files.iter().all(|f| f.age_secs.is_some()));
    assert_eq!(check(&report, "manifests").status, Status::Ok);
}

#[test]
fn broken_layout_and_missing_roots_fail() {
    let lab = build_lab();
    std::fs::remove_file(
        lab.path()
            .join("private/installs/k1cp-reference/chitin.key"),
    )
    .expect("rm");
    std::fs::remove_dir_all(lab.path().join("private/installs/vanilla-reference")).expect("rm");
    std::fs::remove_dir_all(lab.path().join("private/source/k1cp")).expect("rm");
    let report = report_for(lab.path(), &[]);

    assert!(report.has_failures());
    let k1cp_ref = check(&report, "game_root:k1cp_reference");
    assert_eq!(k1cp_ref.status, Status::Fail);
    assert!(
        k1cp_ref.detail.contains("chitin.key"),
        "{}",
        k1cp_ref.detail
    );
    assert_eq!(
        check(&report, "game_root:vanilla_reference").status,
        Status::Fail
    );
    assert_eq!(
        check(&report, "game_root:vanilla_source").status,
        Status::Ok
    );
    assert_eq!(check(&report, "k1cp_release").status, Status::Fail);
}

#[test]
fn onedrive_redirection_is_warned_about() {
    let lab = build_lab();
    let onedrive = lab
        .path()
        .parent()
        .expect("parent")
        .to_string_lossy()
        .into_owned();
    let report = report_for(lab.path(), &[("OneDrive", &onedrive)]);
    assert!(report.onedrive.lab_root_inside);
    assert_eq!(check(&report, "onedrive").status, Status::Warn);

    let report = report_for(lab.path(), &[("OneDrive", "Z:\\Elsewhere\\OneDrive")]);
    assert!(!report.onedrive.lab_root_inside);
    assert_eq!(check(&report, "onedrive").status, Status::Ok);
}

#[test]
fn renderings_are_complete_and_never_contain_file_contents() {
    let lab = build_lab();
    let report = report_for(lab.path(), &[]);
    let text = doctor::render_text(&report);
    assert!(text.contains("== Game roots =="));
    assert!(text.contains("layout OK"));
    assert!(text.contains("edition hint: steam"));
    assert!(!text.contains(SECRET));

    let json = doctor::render_json(&report).expect("json");
    assert!(!json.contains(SECRET));
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    assert_eq!(value["game_roots"].as_array().map(Vec::len), Some(3));
    assert_eq!(value["config"]["content_profile"], "k1-patched");
    assert_eq!(value["k1cp"]["hotfix"], "1.10.1");
}

#[test]
fn missing_lab_gives_failures_not_a_crash() {
    let lab = new_lab_dir();
    let report = report_for(&lab.path().join("does-not-exist"), &[]);
    assert!(report.has_failures());
    assert!(report.game_roots.iter().all(|r| !r.exists && !r.layout_ok));
    assert!(report.saves.is_none());
}

#[test]
fn binary_exit_codes_json_and_strict() {
    let lab = build_lab();
    let cwd = new_lab_dir();

    let out = run_cli(cwd.path(), lab.path(), &["doctor", "--json", "--strict"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let value: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("json");
    assert_eq!(value["game_roots"][2]["layout_ok"], true);
    assert!(!stdout(&out).contains(SECRET));

    // Break a root: plain doctor still exits 0, --strict does not.
    std::fs::remove_dir_all(lab.path().join("private/installs/k1cp-reference")).expect("rm");
    let out = run_cli(cwd.path(), lab.path(), &["doctor"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("FAIL"));
    let out = run_cli(cwd.path(), lab.path(), &["doctor", "--strict"]);
    assert!(!out.status.success());
}

#[test]
fn doctor_is_read_only() {
    fn snapshot(root: &std::path::Path) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read_dir") {
                let entry = entry.expect("entry");
                let meta = entry.metadata().expect("meta");
                let rel = entry
                    .path()
                    .strip_prefix(root)
                    .expect("prefix")
                    .to_string_lossy()
                    .into_owned();
                if meta.is_dir() {
                    stack.push(entry.path());
                }
                out.push((rel, meta.len()));
            }
        }
        out.sort();
        out
    }
    let lab = build_lab();
    let cwd = new_lab_dir();
    let before = snapshot(lab.path());
    let out = run_cli(cwd.path(), lab.path(), &["doctor", "--strict"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(snapshot(lab.path()), before);
}

#[test]
fn no_k2_paths_means_no_k2_section_and_no_failure() {
    let lab = build_lab();
    let report = report_for(lab.path(), &[]);
    assert!(report.k2_roots.is_empty());
    assert!(
        report.checks.iter().all(|c| !c.name.contains("k2")),
        "{:?}",
        report.checks
    );
    assert!(!doctor::render_text(&report).contains("KotOR II"));
    assert!(
        !doctor::render_json(&report)
            .expect("json")
            .contains("k2_roots")
    );
}

#[test]
fn a_k2_reference_is_checked_for_its_own_layout_and_exe() {
    let lab = build_lab();
    let root = lab.path().join("private/installs/k2-vanilla-reference");
    for d in ["data", "modules", "texturepacks", "streamvoice"] {
        std::fs::create_dir_all(root.join(d)).expect("mkdir");
    }
    std::fs::write(root.join("chitin.key"), b"x").expect("write");
    std::fs::write(root.join("dialog.tlk"), b"x").expect("write");
    // Off by default: nothing of KotOR II is inspected, even with its folders there.
    assert!(report_for(lab.path(), &[]).k2_roots.is_empty());
    let on = [("COTOROID_K2", "1")];
    let report = report_for(lab.path(), &on);
    assert_eq!(report.k2_roots.len(), 3);
    assert_eq!(report.k2_roots[2].key, "k2.patched_reference");
    let reference = &report.k2_roots[1];
    assert!(reference.layout_ok, "{reference:?}");
    assert_eq!(reference.exe_present, Some(false));
    // The absent pristine copy and the missing exe warn; neither fails.
    assert_eq!(
        check(&report, "game_root:k2.vanilla_source").status,
        Status::Warn
    );
    assert_eq!(
        check(&report, "game_root:k2.vanilla_reference").status,
        Status::Warn
    );
    std::fs::write(root.join("swkotor2.exe"), b"x").expect("write");
    let report = report_for(lab.path(), &on);
    assert_eq!(
        check(&report, "game_root:k2.vanilla_reference").status,
        Status::Ok
    );
    assert!(doctor::render_text(&report).contains("KotOR II"));
}

#[test]
fn the_k2_edition_hint_comes_from_the_install_identity_not_the_k1_vdf() {
    use cotoroid_resources::{GameId, list_dir};
    use cotoroid_setup::identify::IdentityManifest;
    use sha2::{Digest, Sha256};

    let lab = new_lab_dir();
    let root = lab.path().join("k2");
    common::write(&root, "chitin.key", b"k2 key");
    common::write(&root, "steam_api.dll", b"steam api");
    common::write(&root, "swkotor2.exe", b"exe");
    let hex = |b: &[u8]| -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    };
    let manifest = IdentityManifest::parse(&format!(
        "[[edition]]\ngame = \"k2\"\nname = \"steam\"\n\
         [[edition.files]]\npath = \"chitin.key\"\nsha256 = \"{}\"\n\
         [[edition.files]]\npath = \"steam_api.dll\"\nsha256 = \"{}\"\n",
        hex(b"k2 key"),
        hex(b"steam api"),
    ))
    .expect("manifest");
    let listing = list_dir(&root).expect("list");
    // No `32370_install.vdf` here: the old marker finds nothing.
    assert_eq!(
        doctor::edition_hint(GameId::K1, &root, &listing, None),
        None
    );
    assert_eq!(
        doctor::edition_hint(GameId::K2, &root, &listing, Some(&manifest)).as_deref(),
        Some("steam")
    );
    // KotOR I's entries are not KotOR II's, and a changed file no longer matches.
    assert_eq!(
        doctor::edition_hint(GameId::K1, &root, &listing, Some(&manifest)),
        None
    );
    common::write(&root, "steam_api.dll", b"other");
    assert_eq!(
        doctor::edition_hint(GameId::K2, &root, &listing, Some(&manifest)),
        None
    );
}

#[test]
fn the_manifests_check_counts_only_the_active_games_manifests() {
    let lab = build_lab();
    common::write(
        lab.path(),
        "private/manifests/k2-vanilla-reference.sha256",
        b"x",
    );
    // KotOR I has none of its own: the KotOR II manifest does not vouch for it.
    assert_eq!(
        check(&report_for(lab.path(), &[]), "manifests").status,
        Status::Warn
    );
    common::write(
        lab.path(),
        "private/manifests/vanilla-reference.sha256",
        b"x",
    );
    assert_eq!(
        check(&report_for(lab.path(), &[]), "manifests").status,
        Status::Ok
    );
}
