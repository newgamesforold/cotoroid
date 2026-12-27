// SPDX-License-Identifier: GPL-3.0-or-later

//! Every integration test of this crate, one module per file, in one test binary:
//! one link instead of one per file (each link pulls in the whole crate graph).
//! A new test file is added here as `pub mod <file>;`. Shared helpers are declared
//! once below and reached from a test module as `use crate::<helper>;`.

mod combat_common;
mod control_common;
mod dialogue_common;
mod interact_common;
mod items_common;
mod k2_common;
mod party_common;
mod perception_common;
mod save_common;
mod save_mutate_common;
mod scripts_common;
mod transition_common;
mod upgrades_common;
mod use_common;

pub mod actions_recent;
pub mod ai;
pub mod audit_routines;
pub mod blocking;
pub mod blocking_props;
pub mod body_appearance;
pub mod catalog_restore;
pub mod combat;
pub mod combat_access;
pub mod combat_effectiveness;
pub mod combat_orders;
pub mod combat_preview;
pub mod combat_props;
pub mod combat_rounds;
pub mod commands_results;
pub mod companion_engagement;
pub mod control_locks;
pub mod conversation_party;
pub mod conversation_queues;
pub mod corpse_fade;
pub mod corpse_fade_party;
pub mod cotoroid_saves;
pub mod creation_fill;
pub mod creature_sheet;
pub mod danger_window;
pub mod deflection;
pub mod dialogue;
pub mod dialogue_cameras;
pub mod dialogue_facing;
pub mod dialogue_fade;
pub mod dialogue_hiding;
pub mod dialogue_params;
pub mod dialogue_props;
pub mod dialogue_reply_record;
pub mod dialogue_skip_policy;
pub mod dialogue_staging;
pub mod dice_streams;
pub mod difficulty;
pub mod door_cutting;
pub mod door_unlock_chain;
pub mod effects;
pub mod effects_beam_kept;
pub mod effects_defence;
pub mod effects_icons;
pub mod effects_poses;
pub mod effects_props;
pub mod effects_saves;
pub mod effects_saves_damage;
pub mod effects_shield_look;
pub mod effects_speed;
pub mod effects_states;
pub mod effects_transitions;
pub mod effects_visual_kept;
pub mod encounters;
pub mod equip_queue;
pub mod execute_script;
pub mod experience;
pub mod explored_ground;
pub mod factions;
pub mod floor_items;
pub mod gait_speeds;
pub mod galaxy_map;
pub mod galaxy_save;
pub mod game_end;
pub mod grenades;
pub mod heartbeat_period;
pub mod helpless_attack_figures;
pub mod hostile_renotice;
pub mod interaction;
pub mod interaction_props;
pub mod item_commands;
pub mod item_commands_props;
pub mod item_properties;
pub mod item_talents;
pub mod item_text;
pub mod item_transition;
pub mod item_use_preview;
pub mod items;
pub mod items_changed;
pub mod items_props;
pub mod k2_ai_routines;
pub mod k2_alignment_story;
pub mod k2_balance;
pub mod k2_batch_routines;
pub mod k2_blast;
pub mod k2_craft;
pub mod k2_forms;
pub mod k2_influence;
pub mod k2_influence_notice;
pub mod k2_last_weapon;
pub mod k2_level_global;
pub mod k2_locks;
pub mod k2_party_base;
pub mod k2_plain_routines;
pub mod k2_puppets;
pub mod k2_saves;
pub mod k2_screen_routines;
pub mod k2_shapes;
pub mod k2_swoop;
pub mod k2_upgrades;
pub mod k2_world_routines;
pub mod kill_experience;
pub mod levelup;
pub mod levelup_build;
pub mod levelup_feat_order;
pub mod levelup_force_floor;
pub mod levelup_props;
pub mod levelup_vitality;
pub mod loose_ends;
pub mod mechanics_66b;
pub mod mechanics_67a;
pub mod mechanics_68a;
pub mod mechanics_69c;
pub mod mechanics_69c_perception;
pub mod minigame;
pub mod minigame_pin;
pub mod minigame_play;
pub mod module_entry_area;
pub mod module_heads;
pub mod module_odd_git;
pub mod module_synthetic;
pub mod objects_beams;
pub mod objects_create;
pub mod objects_destroy_fade;
pub mod objects_item_filters;
pub mod objects_moves;
pub mod objects_props;
pub mod objects_random_walk;
pub mod objects_shapes;
pub mod open_loops;
pub mod original_import;
pub mod pack_order;
pub mod party;
pub mod party_bench;
pub mod party_carry_ai;
pub mod party_engagement;
pub mod party_follow_speed;
pub mod party_levels;
pub mod party_made_by_script;
pub mod party_pack;
pub mod party_props;
pub mod party_save;
pub mod party_screen;
pub mod party_screen_props;
pub mod party_side;
pub mod party_switch_across;
pub mod party_switch_aside;
pub mod party_tactics;
pub mod party_tactics_friendly_fire;
pub mod party_tactics_movement;
pub mod party_tactics_powers;
pub mod party_tactics_stances;
pub mod party_tactics_triage;
pub mod path_follow;
pub mod pazaak;
pub mod perception;
pub mod perception_props;
pub mod placed_tags;
pub mod player_screens;
pub mod playtest_queries;
pub mod powers;
pub mod powers_armour;
pub mod powers_saber_throw;
pub mod presentation;
pub mod presentation_props;
pub mod prestige;
pub mod push_flight;
pub mod ranged_sight;
pub mod rapid_transit;
pub mod rapid_transit_admission;
pub mod recovery;
pub mod returned_bolt;
pub mod rise;
pub mod room_animations;
pub mod save_debug;
pub mod save_load;
pub mod save_load_props;
pub mod save_party_entry;
pub mod save_restore_malformed;
pub mod save_schema;
pub mod saved_items;
pub mod saved_queues;
pub mod scheduler_entering;
pub mod script_animation_committed;
pub mod script_constants;
pub mod scripts_props;
pub mod scripts_world;
pub mod scripts_worldfree;
pub mod shared_vertex;
pub mod skills;
pub mod spawn_placement;
pub mod stealth;
pub mod stealth_transition;
pub mod steering;
pub mod stores;
pub mod survival;
pub mod transitions;
pub mod transitions_props;
pub mod traps;
pub mod tutorial_windows;
pub mod upgrade_bench_party;
pub mod upgrade_transition;
pub mod upgrades;
pub mod use_actions;
pub mod use_actions_props;
pub mod walking_past;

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
