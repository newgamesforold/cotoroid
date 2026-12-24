// SPDX-License-Identifier: GPL-3.0-or-later

//! Library half of `cotoroid-cli`, split out so the commands are testable.

pub mod asset_scan;
// The camera models of a module's conversations.
pub mod assets_cameras;
pub mod assets_cmd;
pub mod canonical_json;
pub mod content_cmd;
pub mod content_encounters;
pub mod content_grenades;
pub mod content_holders;
pub mod content_itemprops;
pub mod content_pazaak;
pub mod content_stores;
pub mod content_upgrades;
pub mod content_vitality;
pub mod context;
pub mod divergence;
pub mod doctor;
pub mod events_out;
pub mod formats_audio;
pub mod formats_dlg;
pub mod formats_extra;
pub mod formats_scan;
pub mod inspect;
pub mod inspect_archives;
pub mod inspect_assets;
pub mod install_files;
pub mod leak_check;
pub mod live_names;
pub mod live_outfit;
pub mod live_words;
pub mod manifest;
// Bink movies: `movies list` and `movies check`.
pub mod mods_cmd;
pub mod movies_cmd;
pub mod release_cmd;
pub mod report_cmd;
pub mod setup_cmd;
// Module loading into the core.
pub mod module_cmd;
// Script reports of `module run` and `module scripts`.
pub mod args_file;
pub mod chain_cmd;
pub mod module_scripts;
pub mod module_state;
pub mod module_stores;
// Command, lock and steering reports of `module run`.
pub mod module_control;
// Entity words resolved at the tick they fire.
pub mod module_deferred;
// Dialogue reports of `module run` and `content dialogue`.
pub mod module_dialogue;
// Interaction reports of `module run` and `content interact`.
pub mod module_interact;
// Combat (`--attack`, `--combat-trace`).
pub mod module_actions;
pub mod module_ai;
pub mod module_combat;
pub mod module_powers;
// Faction and perception reports.
pub mod module_perception;
// Presentation state (ADR-0029).
pub mod module_presentation;
// `module run --anim-trace`.
pub mod module_anim;
// The player character flags and the sheet reports.
pub mod module_sheet;
// Item reports of `module load` and `module run`.
pub mod module_inventory;
pub mod module_items;
// Effects, saving throws and experience (ADR-0026).
pub mod module_effects;
// Module transitions (ADR-0023).
pub mod module_transition;
// Door, placeable and creature blocking (ADR-0015 amendment 4).
pub mod module_blocking;
// Level-up (ADR-0026 amendment 1).
pub mod module_levelup;
// The party (ADR-0027).
pub mod module_entities;
pub mod module_galaxy;
pub mod module_minigame;
pub mod module_objects;
pub mod module_party;
pub mod module_pazaak;
pub mod ncs_args;
pub mod ncs_cmd;
pub mod ncs_compile_check;
pub mod ncs_run;
pub mod probes;
pub mod profile_scan;
pub mod provenance;
pub mod resources_cmd;
pub mod resources_diff;
pub mod rules_cmd;
pub mod save_diff;
pub mod save_size;
pub mod saves_cli;
pub mod saves_index;
pub mod saves_intake;
// Worlds started from original saves (ADR-0021).
pub mod saves_load;
// Cotoroid saves (ADR-0031).
pub mod cotoroid_saves;
pub mod save_bench;
// Deterministic playtest bot.
pub mod playtest_cmd;
pub mod playtest_round;
pub mod playtest_start;
pub mod saves_scan;
pub mod simulate;
pub mod walk;
// Stride measurement of creature locomotion clips (review E4).
pub mod stride_cmd;
pub mod stride_measure;
