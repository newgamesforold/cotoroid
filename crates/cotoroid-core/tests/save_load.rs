// SPDX-License-Identifier: GPL-3.0-or-later

//! Worlds started from original saves (ADR-0021) on synthetic saves of the
//! synthetic module. No game content.

use crate::save_common;

use std::path::Path;

use cotoroid_core::saveload::{ModuleStateSource, OverlayStatus, RunStart};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_core::{
    LoadOptions, SaveLoadError, SaveLoaded, SheetOrigin, load_from_save, run_scheduled_keep,
};
use cotoroid_formats::gff::{FileType, Gff, Value};
use cotoroid_protocol::EntityKind;
use cotoroid_save::synthetic_state::{SyntheticModuleState, module_ifo};
use cotoroid_save::{OriginalSave, SaveImage};
use save_common::{
    SAVE_ONLY_TAG, SAVED_CLASS, SAVED_CREATURE_AT, SAVED_PLAYER_AT, TestModule, content,
    module_state, save, write,
};

fn options(mode: ScriptMode) -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode,
            ..ScriptConfig::default()
        },
    }
}

fn image(dir: &Path) -> SaveImage {
    SaveImage::read(&OriginalSave::open(dir).expect("opens")).expect("image")
}

fn start(m: &TestModule, dir: &Path) -> SaveLoaded {
    load_from_save(&m.manager(), &image(dir), 0, &options(ScriptMode::Fallback)).expect("starts")
}

fn mm(v: f32) -> i64 {
    i64::from(cotoroid_core::quantise_mm(v))
}

fn log_after(started: SaveLoaded, ticks: u64) -> (Vec<String>, String) {
    let (report, world) = run_scheduled_keep(started.loaded.world, &[], ticks).expect("runs");
    let log = world
        .scripts()
        .expect("scripts on")
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    (log, report.hash)
}

/// The original writes an area's lists in an order of its
/// own. A restored object carries its place in the area's own list, which the
/// encounters and the names of exits are read by; one the area does not place
/// has none.
#[test]
fn a_saved_object_carries_its_index_in_the_areas_own_list() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let waypoints = |w: &cotoroid_core::World| -> Vec<(String, Option<u32>)> {
        let mut v: Vec<_> = w
            .module_view()
            .expect("view")
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Waypoint)
            .map(|e| (e.tag.clone().unwrap_or_default(), e.git_index))
            .collect();
        v.sort();
        v
    };
    let fresh =
        cotoroid_core::load_module(&m.manager(), cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .expect("loads");
    let mut state = module_state(&m, true);
    for f in &mut state.git.root.fields {
        if f.label == "WaypointList"
            && let Value::List(items) = &mut f.value
        {
            assert!(items.len() >= 2);
            items.reverse();
        }
    }
    let path = state.write_save(&save(), dir.path()).expect("writes");
    let mut expected = waypoints(&fresh.world);
    expected.push((SAVE_ONLY_TAG.to_owned(), None));
    expected.sort();
    assert_eq!(waypoints(&start(&m, &path).loaded.world), expected);
}

#[test]
fn saved_globals_reach_get_global_number_and_get_global_boolean() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let started = start(&m, &write(dir.path(), &m, true));
    let g = &started.report.globals;
    assert_eq!(g.status, OverlayStatus::Applied);
    assert_eq!((g.booleans, g.numbers, g.strings), (1, 1, 1));
    assert_eq!(g.undeclared.get("boolean"), Some(&1));
    assert_eq!(
        started.report.not_applied.get("globals.locations"),
        Some(&1)
    );
    let state = started.loaded.world.scripts().expect("scripts");
    assert_eq!(state.globals.numbers.get("syn_num"), Some(&7));
    assert_eq!(state.globals.booleans.get("syn_flag"), Some(&true));
    assert_eq!(
        state
            .globals
            .strings
            .get("syn_text")
            .map(|v| v.as_bytes().to_vec()),
        Some(b"saved".to_vec())
    );
    let (log, _) = log_after(started, 2);
    assert!(log.iter().any(|l| l == "global number 7"), "{log:?}");
    assert!(log.iter().any(|l| l == "global boolean set"), "{log:?}");
}

#[test]
fn a_saved_journal_state_reaches_the_quest_routines() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let started = start(&m, &write(dir.path(), &m, true));
    assert_eq!(started.report.journal.status, OverlayStatus::Applied);
    assert_eq!(started.report.journal.applied, 1);
    assert_eq!(
        started
            .loaded
            .world
            .journal()
            .and_then(|j| j.get("syn_quest")),
        Some(&3)
    );
    let record = started.loaded.world.party_record().expect("party record");
    assert_eq!(record.gold, 250);
    assert_eq!(record.player_experience, Some(1234));
    let (log, _) = log_after(started, 2);
    assert!(log.iter().any(|l| l == "journal state 3"), "{log:?}");
}

#[test]
fn a_saved_door_state_and_creature_position_replace_the_content_ones() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let started = start(&m, &write(dir.path(), &m, true));
    let world = &started.loaded.world;
    let view = world.module_view().expect("module");
    let door = view
        .entities
        .iter()
        .find(|d| d.kind == EntityKind::Door)
        .expect("door");
    assert!(world.interactable(door.id).expect("door data").open);
    let creature = view
        .entities
        .iter()
        .find(|d| d.kind == EntityKind::Creature)
        .expect("creature");
    let (at, _) = world.placement(creature.id).expect("placed");
    assert_eq!(
        (at.x_mm, at.y_mm, at.z_mm),
        (
            mm(SAVED_CREATURE_AT[0]),
            mm(SAVED_CREATURE_AT[1]),
            mm(SAVED_CREATURE_AT[2])
        )
    );
    let sheet = world.sheet(creature.id).expect("sheet");
    assert_eq!((sheet.hit_points, sheet.max_hit_points), (3, 8));
    // The inline blueprint resolves the same model as the content template.
    assert!(creature.model.is_some());
    let r = &started.report.objects;
    assert_eq!(r.moved.get("creature"), Some(&1));
    assert_eq!(r.moved.values().sum::<usize>(), 1);
    assert_eq!(r.open_changed, 1);
    let (log, _) = log_after(started, 2);
    assert!(log.iter().any(|l| l == "door open"), "{log:?}");
}

#[test]
fn the_players_class_from_the_save_reaches_get_level_by_class() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let started = start(&m, &write(dir.path(), &m, true));
    let world = &started.loaded.world;
    let player = world.player().expect("player");
    let sheet = world.sheet(player).expect("player sheet");
    assert_eq!(sheet.origin, SheetOrigin::Save);
    assert_eq!(started.report.player.classes, vec![SAVED_CLASS]);
    assert_eq!(started.report.player.source, "module-ifo");
    assert!(started.report.player.position_from_save);
    let (at, _) = world.placement(player).expect("placed");
    assert_eq!(
        (at.x_mm, at.y_mm),
        (mm(SAVED_PLAYER_AT[0]), mm(SAVED_PLAYER_AT[1]))
    );
    assert!(started.report.locals.player && started.report.locals.module);
    assert!(started.report.locals.area);
    let state = world.scripts().expect("scripts");
    assert_eq!(state.module.locals.booleans, 1 << 3);
    assert_eq!(state.module.locals.numbers.get(&0), Some(&5));
    assert_eq!(state.area.locals.booleans, 1 << 4);
    let (log, _) = log_after(started, 2);
    assert!(log.iter().any(|l| l == "class level 2"), "{log:?}");
}

#[test]
fn an_object_only_in_the_content_is_not_spawned_and_one_only_in_the_save_is() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let started = start(&m, &write(dir.path(), &m, true));
    let r = &started.report.objects;
    assert_eq!(r.content_only.get("placeable"), Some(&1));
    assert_eq!(r.save_only.get("waypoint"), Some(&1));
    assert_eq!(r.matched.get("placeable"), Some(&1));
    assert_eq!(r.saved.get("placeable"), Some(&1));
    assert_eq!(r.content.get("placeable"), Some(&2));
    let view = started.loaded.world.module_view().expect("module");
    let placeables = view
        .entities
        .iter()
        .filter(|d| d.kind == EntityKind::Placeable)
        .count();
    assert_eq!(placeables, 1);
    assert!(
        view.entities
            .iter()
            .any(|d| d.tag.as_deref() == Some(SAVE_ONLY_TAG))
    );
    // Every saved object carries its blueprint inline.
    assert!(r.inline > 0);
    assert!(r.unreadable.is_empty());
    assert_eq!(started.loaded.report.templates_missing, 0);
}

#[test]
fn a_creature_that_ran_its_creation_script_does_not_spawn_again() {
    let mut m = content();
    m.script("syn_spawn", vec![save_common::print("spawned")]);
    m.hook("syn_c.utc", "ScriptSpawn", "syn_spawn");
    for (fired, expect_log) in [(true, false), (false, true)] {
        let dir = tempfile::tempdir().expect("tmp");
        let path = write(dir.path(), &m, fired);
        let started = start(&m, &path);
        assert_eq!(started.report.spawn_hooks_skipped, usize::from(fired));
        assert_eq!(started.report.spawn_hooks_kept, usize::from(!fired));
        let (log, _) = log_after(started, 2);
        assert_eq!(log.iter().any(|l| l == "spawned"), expect_log, "{log:?}");
    }
}

#[test]
fn the_same_save_gives_the_same_hash_and_a_renamed_copy_does_too() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let a = write(dir.path(), &m, true);
    let mut renamed = save();
    renamed.folder_name = "000077 - Game76".into();
    let b = module_state(&m, true)
        .write_save(&renamed, &dir.path().join("copy"))
        .expect("writes");
    let run = |p: &Path| {
        let started = start(&m, p);
        let header = started.start.header_line();
        let (_, hash) = log_after(started, 120);
        (header, hash)
    };
    let (ha, first) = run(&a);
    let (_, again) = run(&a);
    let (hb, copy) = run(&b);
    assert_eq!(first, again);
    assert_eq!(first, copy);
    assert_eq!(ha, hb);
    assert!(ha.starts_with("run header: start save sha256:"), "{ha}");
    assert_eq!(RunStart::Content.header_line(), "run header: start content");
    // A save start is not the content start.
    let content_world = m.load(ScriptMode::Fallback).world;
    let (content_run, _) = run_scheduled_keep(content_world, &[], 120).expect("runs");
    assert_ne!(content_run.hash, first);
}

#[test]
fn a_truncated_or_contradictory_save_is_an_error_or_a_counted_gap() {
    let m = content();
    // Truncated SAVEGAME.sav: no start, a typed reason.
    let dir = tempfile::tempdir().expect("tmp");
    let path = write(dir.path(), &m, true);
    let sav = path.join("SAVEGAME.sav");
    let bytes = std::fs::read(&sav).expect("read");
    std::fs::write(&sav, &bytes[..bytes.len() / 2]).expect("truncate");
    let err = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect_err("refused");
    assert!(
        err.code().starts_with("unreadable:savegame:"),
        "{}",
        err.code()
    );

    // Truncated GLOBALVARS.res: the start works, the globals are a gap.
    let dir = tempfile::tempdir().expect("tmp");
    let path = write(dir.path(), &m, true);
    let gv = path.join("GLOBALVARS.res");
    let bytes = std::fs::read(&gv).expect("read");
    std::fs::write(&gv, &bytes[..bytes.len() / 3]).expect("truncate");
    let started = start(&m, &path);
    assert!(
        matches!(started.report.globals.status, OverlayStatus::Failed(_)),
        "{:?}",
        started.report.globals.status
    );

    // The saved area is not an area of the module.
    let dir = tempfile::tempdir().expect("tmp");
    let mut state = module_state(&m, true);
    state.area = "syn_other".into();
    let path = state.write_save(&save(), dir.path()).expect("writes");
    let err = load_from_save(&m.manager(), &image(&path), 0, &LoadOptions::default())
        .expect_err("refused");
    assert!(matches!(err, SaveLoadError::AreaNotInModule { .. }));
    assert_eq!(err.code(), "area-not-in-module");

    // No player anywhere.
    let dir = tempfile::tempdir().expect("tmp");
    let mut state = module_state(&m, true);
    state.ifo = Some(module_ifo(SYNTHETIC_AREA, Vec::new()));
    let path = state.write_save(&save(), dir.path()).expect("writes");
    let err = load_from_save(&m.manager(), &image(&path), 0, &LoadOptions::default())
        .expect_err("refused");
    assert_eq!(err.code(), "no-player");

    // A saved object without a position is dropped and counted.
    let dir = tempfile::tempdir().expect("tmp");
    let mut state = module_state(&m, true);
    if let Some(Value::List(l)) = state
        .git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "WaypointList")
        .map(|f| &mut f.value)
    {
        l[0].fields.retain(|f| f.label != "XPosition");
    }
    let path = state.write_save(&save(), dir.path()).expect("writes");
    let started = start(&m, &path);
    assert_eq!(started.report.objects.unreadable.get("waypoint"), Some(&1));

    // The module of the save is not in the profile.
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = save();
    s.info.last_module = "syn_absent".into();
    s.modules[0].name = "syn_absent".into();
    let path = SyntheticModuleState {
        are: Gff::new(FileType(*b"ARE ")),
        ..module_state(&m, true)
    }
    .write_save(&s, dir.path())
    .expect("writes");
    let mut empty = TestModule::new();
    empty.remove("module.ifo");
    let err = load_from_save(&empty.manager(), &image(&path), 0, &LoadOptions::default())
        .expect_err("refused");
    assert_eq!(err.code(), "module-load:missing");
}

#[test]
fn without_a_saved_module_state_the_content_objects_and_entry_are_used() {
    let m = content();
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = save();
    s.modules[0].name = "syn_elsewhere".into();
    let path = s.write_to(dir.path()).expect("writes");
    // No pifo.ifo either: no player.
    let err = load_from_save(&m.manager(), &image(&path), 0, &LoadOptions::default())
        .expect_err("refused");
    assert_eq!(err.code(), "no-player");
    // With a pifo.ifo the player comes from it, at the content entry point.
    let pifo = module_ifo(
        SYNTHETIC_AREA,
        vec![cotoroid_save::synthetic_state::player_struct(
            &[SAVED_CLASS],
            [9.0, 9.0, 9.0],
            [1.0, 0.0],
        )],
    );
    std::fs::write(path.join("pifo.ifo"), pifo.to_bytes().expect("bytes")).expect("pifo");
    let started = start(&m, &path);
    assert_eq!(started.report.module_state, ModuleStateSource::Absent);
    assert_eq!(started.report.player.source, "pifo");
    assert!(!started.report.player.position_from_save);
    let content = m.load(ScriptMode::Fallback);
    assert_eq!(
        started.loaded.world.module_view().map(|v| v.entry),
        content.world.module_view().map(|v| v.entry)
    );
    assert_eq!(started.report.party.spawned, 1);
    assert_eq!(
        started.loaded.report.entities,
        content.report.entities + 1,
        "the content GIT is used, and the companion comes in with the hero"
    );
}

#[test]
fn with_scripts_off_the_script_overlays_are_counted_not_lost() {
    let m = content();
    let dir = tempfile::tempdir().expect("tmp");
    let path = write(dir.path(), &m, true);
    let started =
        load_from_save(&m.manager(), &image(&path), 0, &options(ScriptMode::Off)).expect("starts");
    assert_eq!(started.report.globals.status, OverlayStatus::ScriptsOff);
    assert_eq!(started.report.journal.status, OverlayStatus::ScriptsOff);
    assert!(
        started
            .report
            .not_applied
            .contains_key("globals.scripts_off")
    );
    assert!(
        started
            .report
            .not_applied
            .contains_key("journal.scripts_off")
    );
    // Positions and sheets do not need scripts.
    let player = started.loaded.world.player().expect("player");
    assert_eq!(
        started.loaded.world.sheet(player).map(|s| s.origin.clone()),
        Some(SheetOrigin::Save)
    );
}

/// The restrict mode of an original save is a field of the saved area
/// (`AreaProperties` of its GIT; ADR-0014 amendment 3).
#[test]
fn the_saved_areas_restrict_mode_is_read_adr14() {
    let m = TestModule::new();
    for on in [0_u8, 1] {
        let dir = tempfile::tempdir().expect("tmp");
        let mut state = module_state(&m, true);
        let mut area = cotoroid_formats::gff::Struct::new(100);
        area.push("RestrictMode", Value::Byte(on));
        state
            .git
            .root
            .fields
            .retain(|f| f.label != "AreaProperties");
        state
            .git
            .root
            .push("AreaProperties", Value::Struct(Box::new(area)));
        let path = state.write_save(&save(), dir.path()).expect("writes");
        let started = start(&m, &path);
        assert_eq!(
            started.loaded.world.control().restrict_mode(),
            i32::from(on)
        );
    }
}
