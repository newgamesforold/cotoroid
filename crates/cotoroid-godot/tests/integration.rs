// SPDX-License-Identifier: GPL-3.0-or-later

//! Every integration test of this crate, one module per file, in one test binary:
//! one link instead of one per file (each link pulls in the whole crate graph).
//! A new test file is added here as `pub mod <file>;`. Shared helpers are declared
//! once below and reached from a test module as `use crate::<helper>;`.

mod common;
#[path = "../../cotoroid-core/tests/dialogue_common/mod.rs"]
mod dialogue_common;
mod galaxy_fixture;
#[path = "../../cotoroid-core/tests/party_common/mod.rs"]
mod party_common;
mod pazaak_fixture;
mod screens_fixture;
#[path = "../../cotoroid-core/tests/scripts_common/mod.rs"]
mod scripts_common;

pub mod action_adapters;
pub mod actions_menu_smoke;
pub mod actions_toast_smoke;
pub mod area_lighting_smoke;
pub mod armour_bodies_smoke;
pub mod attack_adapters;
pub mod audio_smoke;
pub mod autosave_race_smoke;
pub mod beam_fx_smoke;
pub mod character_creation_smoke;
pub mod combat_access_real;
pub mod combat_fx_smoke;
pub mod combat_hud_smoke;
pub mod combat_ui_adapters;
pub mod created_objects;
pub mod creation_adapters;
pub mod creation_real;
pub mod effect_rehearsal_smoke;
pub mod effects_board_casts_real;
pub mod effects_gallery;
pub mod effects_gaps_c_smoke;
pub mod emitter_module_real;
pub mod emitter_sprites_smoke;
pub mod first_run_smoke;
pub mod footsteps_smoke;
pub mod force_wheel_smoke;
pub mod fx_affliction_smoke;
pub mod fx_atmosphere_smoke;
pub mod fx_barrier_smoke;
pub mod fx_body_aura_smoke;
pub mod fx_burst_smoke;
pub mod fx_combat_smoke;
pub mod fx_dark_smoke;
pub mod fx_field_ripple_smoke;
pub mod fx_ground_area_smoke;
pub mod fx_hex_shield_smoke;
pub mod fx_light_smoke;
pub mod fx_lightning_family_smoke;
pub mod fx_particles_chunks_smoke;
pub mod fx_particles_lightning_smoke;
pub mod fx_particles_smoke;
pub mod fx_redesign_smoke;
pub mod fx_rows_smoke;
pub mod fx_small_retunes_smoke;
pub mod fx_surface_smoke;
pub mod galaxy_map_adapters;
pub mod game_switch_smoke;
pub mod gamepad_smoke;
pub mod godot_smoke;
pub mod gpu_preset_smoke;
pub mod grass_smoke;
pub mod hover_name_smoke;
pub mod input_adapters;
pub mod interact_adapters;
pub mod inv_model_head_smoke;
pub mod item_adapters;
pub mod item_icons_real;
pub mod item_notices_smoke;
pub mod item_text_adapters;
pub mod mesh_fx_smoke;
pub mod minigame_view_smoke;
pub mod model_prefetch_smoke;
pub mod mouth_smoke;
pub mod movie_player_smoke;
pub mod movie_screen_smoke;
pub mod pad_input_smoke;
pub mod pad_keyboard_smoke;
pub mod pad_menus_smoke;
pub mod party_tactics_adapters;
pub mod pass_fade_smoke;
pub mod patch_page_smoke;
pub mod pazaak_adapters;
pub mod pick_halo_smoke;
pub mod player_screen_adapters;
pub mod power_rehearsal_smoke;
pub mod prefetch_compile_smoke;
pub mod presentation_adapters;
pub mod room_culling_smoke;
pub mod room_loops_smoke;
pub mod saber_override_smoke;
pub mod scripted_entities;
pub mod shader_clock;
pub mod shader_warmup_smoke;
pub mod shaders_compile_smoke;
pub mod smoke_sixway_smoke;
pub mod start_crash;
pub mod start_veil_smoke;
pub mod store_adapters;
pub mod stunt_reach_real;
pub mod subtitle_carry;
pub mod surface_materials_smoke;
pub mod ui_conformance;
pub mod ui_scaling;
pub mod updater_smoke;
pub mod user_folder_smoke;
pub mod visual_fx_kept_smoke;
pub mod visual_fx_phases_smoke;

/// With `autotests = false` a test file left out of the list above is never built, so
/// its tests would vanish without a word: every `tests/*.rs` must be a module here.
#[test]
fn every_test_file_is_a_module_of_this_binary() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let listed = include_str!("integration.rs");
    let mut missing: Vec<String> = std::fs::read_dir(&dir)
        .expect("read tests/")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .filter(|stem| stem != "integration" && !listed.contains(&format!("pub mod {stem};")))
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "add to tests/integration.rs: {missing:?}"
    );
}
