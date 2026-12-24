// SPDX-License-Identifier: GPL-3.0-or-later

//! `saves load` and `module run --from-save` (ADR-0021) on synthetic saves of
//! the synthetic module. No game content.

use crate::save_common;

use cotoroid_cli::saves_index::{build_entry, make_index, write_index};
use cotoroid_cli::saves_load::{
    CorpusCounts, render_corpus, render_report, render_summary, resolve_save_at, start_for_run,
    try_start,
};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, PlayerSpec, load_from_save, run_scheduled};
use cotoroid_save::classify::ProfileVerdict;
use cotoroid_save::digest::digest_folder;
use cotoroid_save::{Classification, OriginalSave, SaveClass, SaveImage};
use save_common::{content, write};

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    }
}

#[test]
fn the_load_report_prints_counts_codes_and_the_start_header() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let path = write(dir.path(), &m, true);
    let image = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect("image");
    let started = load_from_save(&m.manager(), &image, 0, &options()).expect("starts");
    let text = render_report(&started);
    let header = format!(
        "run header: start save sha256:{} module syn_mod",
        image.content_hash
    );
    assert!(text.starts_with(&header), "{text}");
    for line in [
        "objects content-only (not spawned): placeable=1",
        "objects save-only (spawned): waypoint=1",
        "globals: applied, booleans 1, numbers 1, strings 1, undeclared boolean=1",
        "journal: applied, applied 1",
        "locals: module yes, area yes, player yes",
        "spawn hooks: skipped",
        "  globals.locations: 1",
    ] {
        assert!(text.contains(line), "missing `{line}` in\n{text}");
    }
    // No saved text reaches the report: the saved string global's value
    // and the journal's plot id are not printed.
    assert!(
        !text.contains("saved\n") && !text.contains("SYN_Quest"),
        "{text}"
    );
    let summary = render_summary(&started);
    assert!(summary.starts_with(&header), "{summary}");
    assert!(
        summary.contains("objects saved player module-ifo"),
        "{summary}"
    );
    // The started world runs like any other.
    assert!(
        !run_scheduled(started.loaded.world, &[], 5)
            .expect("runs")
            .hash
            .is_empty()
    );
}

#[test]
fn a_save_is_found_by_folder_by_index_id_or_by_hash_prefix() {
    let lab = tempfile::tempdir().expect("tmp");
    let m = content();
    let path = write(&lab.path().join("saves"), &m, true);
    let save = OriginalSave::open(&path).expect("opens");
    let digest = digest_folder(&save).expect("digest");
    let class = Classification {
        class: SaveClass::Unclassified,
        inferred: true,
        invalid_reason: None,
        vanilla: ProfileVerdict::default(),
        k1cp: ProfileVerdict::default(),
    };
    let entry = build_entry(lab.path(), &save, Some(&digest), &class);
    let index_path = lab.path().join("index").join("saves.json");
    write_index(&index_path, &make_index(vec![entry.clone()])).expect("index");

    let by_dir =
        resolve_save_at(path.to_str().expect("utf-8"), lab.path(), &index_path).expect("folder");
    assert_eq!(by_dir, path);
    let by_id = resolve_save_at(&entry.id, lab.path(), &index_path).expect("id");
    assert_eq!(
        OriginalSave::open(&by_id).expect("opens").folder_name,
        save.folder_name
    );
    let prefix = &digest.content_hash[..10];
    assert!(resolve_save_at(prefix, lab.path(), &index_path).is_ok());
    let wrong = resolve_save_at("deadbeefdeadbeef", lab.path(), &index_path).unwrap_err();
    assert!(wrong.to_string().contains("no save"), "{wrong}");
    let short = resolve_save_at("abc", lab.path(), &index_path).unwrap_err();
    assert!(short.to_string().contains("not a save folder"), "{short}");
}

#[test]
fn from_save_refuses_player_flags_before_anything_else() {
    let spec = PlayerSpec::from_args(&["soldier"], None, None, None).expect("spec");
    let err = start_for_run(
        &cotoroid_cli::context::ConfigArgs::default(),
        "anything",
        &spec,
        0,
        &options(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("--pc-*"), "{err}");
}

#[test]
fn a_folder_that_is_not_a_save_is_refused_with_a_code() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut manager = content().manager();
    let missing = try_start(
        &mut manager,
        &dir.path().join("absent"),
        0,
        &LoadOptions::default(),
    )
    .expect_err("refused");
    assert!(missing.code.starts_with("open:"), "{}", missing.code);
    let empty =
        try_start(&mut manager, dir.path(), 0, &LoadOptions::default()).expect_err("refused");
    assert_eq!(empty.code, "missing:savenfo");
}

#[test]
fn the_corpus_counts_name_every_refusal_reason() {
    let mut c = CorpusCounts {
        total: 3,
        started: 1,
        with_saved_state: 1,
        ..CorpusCounts::default()
    };
    c.refused.insert("missing:savegame".into(), 2);
    c.not_applied.insert("git.effect_list".into(), 4);
    let text = render_corpus(&c);
    assert!(text.contains("3 in the index, 1 started"), "{text}");
    assert!(text.contains("refused: missing:savegame: 2"), "{text}");
    assert!(text.contains("  git.effect_list: 4"), "{text}");
}
