// SPDX-License-Identifier: GPL-3.0-or-later

//! The `GlxyMap` of an original save's `PARTYTABLE.res` (ADR-0040, ADR-0031
//! amendment 12) on synthetic saves of the synthetic module: the available
//! mask is kept raw, the selected row and the point count are read, the bits
//! no planet row owns are reported, and a save without a map leaves the
//! default state. No game content.

use crate::save_common;

use cotoroid_core::saveload::OverlayStatus;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, load_from_save};
use cotoroid_save::OriginalSave;
use cotoroid_save::SaveImage;
use cotoroid_save::party::GalaxyMap;

fn options() -> LoadOptions {
    LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    }
}

fn start_with(map: Option<GalaxyMap>) -> (cotoroid_core::SaveLoaded, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tmp");
    let m = save_common::content();
    let mut save = save_common::save();
    save.party.galaxy_map = map;
    let path = save_common::module_state(&m, false)
        .write_save(&save, dir.path())
        .expect("writes the save");
    let image = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect("image");
    let started = load_from_save(&m.manager(), &image, 0, &options()).expect("starts");
    (started, dir)
}

#[test]
fn a_synthetic_original_glxy_map_sets_the_available_planets_and_the_selected_one() {
    // Rows 3 and 5 and the unowned bits 17 and 20, with 16 points; row 5 is
    // the selected one.
    let mask = (1 << 3) | (1 << 5) | (1 << 17) | (1 << 20);
    let (started, _dir) = start_with(Some(GalaxyMap {
        points: 16,
        planet_mask: mask,
        selected: 5,
    }));
    let g = started.loaded.world.galaxy();
    assert_eq!(g.available_mask(), mask, "the raw mask is kept");
    assert_eq!(
        g.selectable_mask(),
        0,
        "the original does not save selectability"
    );
    assert_eq!(g.selected(), 5);
    assert_eq!(g.points(), 16);
    assert!(g.screen().is_none());
    let party = &started.report.party;
    assert_eq!(party.status, OverlayStatus::Applied);
    assert_eq!(party.galaxy_points, Some(16));
    assert_eq!(party.galaxy_available, 4);
    assert_eq!(party.galaxy_selected, Some(5));
    // What no row owns is reported, not dropped.
    assert_eq!(
        started
            .report
            .not_applied
            .get("party.galaxy_mask_unowned_bits"),
        Some(&2)
    );
    assert_eq!(started.report.not_applied.get("party.galaxy_map"), None);
}

#[test]
fn a_save_without_a_glxy_map_leaves_the_default_state() {
    let (started, _dir) = start_with(None);
    let g = started.loaded.world.galaxy();
    assert!(g.is_default());
    assert_eq!(g.selected(), -1);
    assert_eq!(started.report.party.galaxy_points, None);
}

#[test]
fn a_world_started_from_an_original_map_keeps_its_state_through_a_tick() {
    // The saved mask reaches GetPlanetAvailable through a script run after
    // the start.
    let (started, _dir) = start_with(Some(GalaxyMap {
        points: 16,
        planet_mask: 0b1010,
        selected: 3,
    }));
    let mut w = started.loaded.world;
    // No planet table in the synthetic content: the bound is the mask width.
    assert!(w.planet_table().is_none());
    w.step(&[]);
    assert_eq!(w.galaxy().selected(), 3);
    assert_eq!(w.galaxy().available_mask(), 0b1010);
}
