// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic regression tests for animated conversation actor staging and
//! active camera restoration (ADR-0033). Hand-built fixtures only.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::world_save::{
    DriverState, RestoreContext, RestoreError, SaveInfo, restore_world, save_world,
};
use cotoroid_formats::dlg::{DlgAnim, DlgStunt};
use cotoroid_formats::gff::ResRef;
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{CoreEvent, DialogueEndReason, EntityId};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;
use dialogue_common::*;
use scripts_common::h;

const PROFILE: &str = "synthetic";

fn info() -> SaveInfo {
    SaveInfo {
        profile: PROFILE.into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn save_bytes(world: &World, info: &SaveInfo) -> Vec<u8> {
    save_world(world, info)
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restore_bytes(
    bytes: &[u8],
    manager: &mut ResourceManager,
) -> Result<(World, Option<DriverState>), RestoreError> {
    let save = NativeSave::parse(bytes).expect("parses");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    )?;
    Ok((restored.world, restored.driver))
}

fn synthetic_model_with_anims(name: &str, anims: &[(&str, f32)]) -> Vec<u8> {
    let mut model = SyntheticModel::new(name);
    for &(anim_name, length) in anims {
        model.animations.push(SynAnimation {
            name: anim_name.to_string(),
            length,
            transition: 0.0,
            root: name.to_string(),
            events: Vec::new(),
            nodes: vec![(name.to_string(), None, Vec::new())],
        });
    }
    model.build().0
}

/// A stunt model whose clips key their `cutscenedummy` at an area place
/// (`true`) or leave it at the model origin (`false`), as K1CP's Leviathan and
/// Unknown World stunt models do (ADR-0033 amendment 2).
fn synthetic_stunt_in_area(name: &str, anims: &[(&str, f32, bool)]) -> Vec<u8> {
    use cotoroid_formats::mdl::CONTROLLER_POSITION;
    use cotoroid_formats::mdl::synthetic::SynController;
    let mut model = SyntheticModel::new(name);
    for &(anim_name, length, keyed) in anims {
        let dummy = if keyed {
            vec![SynController {
                type_id: CONTROLLER_POSITION,
                column_count: 3,
                times: vec![0.0, length],
                values: vec![276.3, 54.8, 9.0, 276.3, 54.8, 9.0],
            }]
        } else {
            Vec::new()
        };
        model.animations.push(SynAnimation {
            name: anim_name.to_string(),
            length,
            transition: 0.0,
            root: name.to_string(),
            events: Vec::new(),
            nodes: vec![
                (name.to_string(), None, Vec::new()),
                ("cutscenedummy".to_string(), Some(0), dummy),
            ],
        });
    }
    model.build().0
}

#[test]
fn existing_dispatch_owner_player_tag_and_unresolved() {
    let mut syn_model = SyntheticModel::new("syn_mc");
    syn_model.animations.push(SynAnimation {
        name: "bow".to_string(),
        length: 2.0,
        transition: 0.0,
        root: "syn_mc".to_string(),
        events: Vec::new(),
        nodes: vec![("syn_mc".to_string(), None, Vec::new())],
    });

    let mut entry_node = entry(embedded("Staged dialog"), vec![]);
    entry_node.anims = vec![
        DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(1200), // cut001w
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            animation: Some(1201), // cut002w
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 2,
            participant: Some("UNRESOLVED_NPC".into()),
            animation: Some(1202),
            extra: Default::default(),
        },
    ];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![
        DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_own")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_pc")),
            extra: Default::default(),
        },
    ];

    let mut m = module_with(&dlg);
    m.file("syn_mc.mdl", syn_model.build().0);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 3.0)]),
    );
    m.file(
        "stunt_pc.mdl",
        synthetic_model_with_anims("stunt_pc", &[("cut002w", 4.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    let (events, snap) = run(&mut world, 3);

    let diag = &world.scripts().unwrap().dialogue_stats;
    assert_eq!(
        diag.participants_unresolved, 1,
        "UNRESOLVED_NPC must be counted as unresolved"
    );

    let dlg_view = snap.dialogue.as_ref().expect("dialogue active");
    let staging = dlg_view.staging.as_ref().expect("staging active");
    assert_eq!(staging.actors.len(), 2, "both owner and player bound");

    let own_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .expect("owner staged");
    assert_eq!(own_staged.stunt_model.as_str(), "stunt_own");
    assert_eq!(own_staged.clip.as_deref(), Some("cut001w"));
    assert_eq!(own_staged.duration_ticks, 180); // 3.0s * 60Hz

    let pc_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == player())
        .expect("player staged");
    assert_eq!(pc_staged.stunt_model.as_str(), "stunt_pc");
    assert_eq!(pc_staged.clip.as_deref(), Some("cut002w"));
    assert_eq!(pc_staged.duration_ticks, 240); // 4.0s * 60Hz

    // AnimationStarted is still dispatched through existing event stream
    let anim_events: Vec<(&str, EntityId)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity, animation, ..
            } => Some((animation.as_str(), *entity)),
            _ => None,
        })
        .collect();
    assert!(anim_events.contains(&("cut001w", creature())));
    assert!(anim_events.contains(&("cut002w", player())));
}

#[test]
fn stunt_source_selection_missing_source_and_missing_clip_fallback() {
    let mut entry_node = entry(embedded("Staged dialog"), vec![]);
    entry_node.anims = vec![
        DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(1200), // cut001w, exists in stunt_own
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            animation: Some(1201), // cut002w, missing in stunt_pc
            extra: Default::default(),
        },
    ];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![
        DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_own")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 1,
            participant: Some("owner".into()), // duplicate binding!
            stunt_model: Some(ResRef::new("stunt_dup")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 2,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_pc")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 3,
            participant: Some("SYN_CREATURE".into()),
            stunt_model: Some(ResRef::new("nonexistent_stunt")), // missing stunt source!
            extra: Default::default(),
        },
    ];

    let mut m = module_with(&dlg);
    m.file(
        "syn_mc.mdl",
        synthetic_model_with_anims("syn_mc", &[("cut002w", 1.0)]),
    );
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 2.5)]),
    );
    m.file(
        "stunt_dup.mdl",
        synthetic_model_with_anims("stunt_dup", &[("cut001w", 1.0)]),
    );
    // stunt_pc has NO clip cut002w!
    m.file(
        "stunt_pc.mdl",
        synthetic_model_with_anims("stunt_pc", &[("other_clip", 1.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    let (_, snap) = run(&mut world, 3);

    let diag = &world.scripts().unwrap().dialogue_stats;
    assert_eq!(
        diag.stunt_duplicate_bindings, 1,
        "duplicate binding on owner must be counted"
    );
    assert_eq!(
        diag.stunt_sources_missing, 1,
        "nonexistent_stunt must be counted"
    );
    assert_eq!(
        diag.stunt_clips_missing, 1,
        "clip cut002w missing in stunt_pc must be counted"
    );

    let dlg_view = snap.dialogue.as_ref().expect("dialogue active");
    let staging = dlg_view.staging.as_ref().expect("staging active");

    // Owner used the first binding (stunt_own)
    let own_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .expect("owner staged");
    assert_eq!(own_staged.stunt_model.as_str(), "stunt_own");
    assert_eq!(own_staged.clip.as_deref(), Some("cut001w"));

    // Player had missing clip in stunt source: MUST NOT fall back to ordinary creature clip cut002w!
    let pc_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == player())
        .expect("player staged");
    assert_eq!(
        pc_staged.clip, None,
        "missing stunt clip does not substitute ordinary model clip"
    );
}

#[test]
fn a_scripted_pause_leaves_the_actors_and_the_camera_playing() {
    let mut entry_node = entry(embedded("Line 0"), vec![link(0)]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200), // cut001w
        extra: Default::default(),
    }];

    let mut dlg = conversation(
        vec![entry_node],
        vec![reply(embedded("Reply 0"), vec![])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 5.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;

    // Step 5 ticks
    run(&mut world, 5);

    let snap_before = world.snapshot();
    let dlg_before = snap_before.dialogue.as_ref().unwrap();
    let actor_before = &dlg_before.staging.as_ref().unwrap().actors[0];
    let cam_before = dlg_before.active_camera.as_ref().unwrap();
    let actor_ticks_before = actor_before.elapsed_playback_ticks;
    let cam_ticks_before = cam_before.elapsed_playback_ticks;

    // Pause conversation
    world.pause_conversation(true);

    // Step 5 more ticks while paused
    run(&mut world, 5);

    let snap_paused = world.snapshot();
    let dlg_paused = snap_paused.dialogue.as_ref().unwrap();
    let actor_paused = &dlg_paused.staging.as_ref().unwrap().actors[0];
    let cam_paused = dlg_paused.active_camera.as_ref().unwrap();

    assert!(actor_paused.paused);
    assert!(cam_paused.paused);
    assert_eq!(actor_paused.elapsed_playback_ticks, actor_ticks_before + 5);
    assert_eq!(cam_paused.elapsed_playback_ticks, cam_ticks_before + 5);

    // Unpause conversation
    world.pause_conversation(false);

    // Step 5 ticks after unpause
    run(&mut world, 5);

    let snap_resumed = world.snapshot();
    let dlg_resumed = snap_resumed.dialogue.as_ref().unwrap();
    let actor_resumed = &dlg_resumed.staging.as_ref().unwrap().actors[0];
    let cam_resumed = dlg_resumed.active_camera.as_ref().unwrap();

    assert!(!actor_resumed.paused);
    assert!(!cam_resumed.paused);
    assert_eq!(
        actor_resumed.elapsed_playback_ticks,
        actor_ticks_before + 10
    );
    assert_eq!(cam_resumed.elapsed_playback_ticks, cam_ticks_before + 10);
}

#[test]
fn dialogue_lifecycle_cleans_up_staging_and_active_camera() {
    let mut entry_node = entry(embedded("Ending line"), vec![link(0)]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(
        vec![entry_node],
        vec![reply(embedded("Bye"), vec![])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 1.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 3);

    assert!(
        world
            .snapshot()
            .dialogue
            .as_ref()
            .unwrap()
            .staging
            .is_some()
    );
    assert!(
        world
            .snapshot()
            .dialogue
            .as_ref()
            .unwrap()
            .active_camera
            .is_some()
    );

    // End the conversation
    world.end_conversation(DialogueEndReason::Finished);
    let (_, snap) = run(&mut world, 1);

    assert!(
        snap.dialogue.is_none(),
        "dialogue view must be cleared after conversation ends"
    );
}

#[test]
fn save_and_restore_preserves_dialogue_staging_and_active_camera() {
    let mut entry_node = entry(embedded("Save mid-conversation"), vec![]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 4.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 10);

    let snap_before = world.snapshot();
    let dlg_before = snap_before.dialogue.as_ref().unwrap();
    let staging_before = dlg_before.staging.as_ref().unwrap();
    let camera_before = dlg_before.active_camera.as_ref().unwrap();

    let bytes = save_bytes(&world, &info());

    // Restore from bytes
    let (restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restore save");
    let snap_after = restored.snapshot();
    let dlg_after = snap_after.dialogue.as_ref().expect("dialogue active");
    let staging_after = dlg_after.staging.as_ref().expect("staging active");
    let camera_after = dlg_after.active_camera.as_ref().expect("camera active");

    assert_eq!(
        staging_after.actors.len(),
        staging_before.actors.len(),
        "staged actor count matches"
    );
    assert_eq!(
        staging_after.actors[0].stunt_model,
        staging_before.actors[0].stunt_model
    );
    assert_eq!(staging_after.actors[0].clip, staging_before.actors[0].clip);
    assert_eq!(
        staging_after.actors[0].elapsed_playback_ticks,
        staging_before.actors[0].elapsed_playback_ticks
    );

    assert_eq!(camera_after.shot, camera_before.shot);
    assert_eq!(
        camera_after.elapsed_playback_ticks,
        camera_before.elapsed_playback_ticks
    );
    assert_eq!(camera_after.paused, camera_before.paused);
}

#[test]
fn modified_stunt_content_refuses_restore_with_content_dialogue() {
    let mut entry_node = entry(embedded("Save mid-conversation"), vec![]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 2.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 5);

    let bytes = save_bytes(&world, &info());

    // Modified stunt model: different animation length changes the digest
    let mut modified = module_with(&dlg);
    modified.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 5.0)]),
    );

    let err = restore_bytes(&bytes, &mut modified.manager())
        .expect_err("modified stunt content must refuse");
    assert_eq!(err.code(), "content:dialogue");
    assert!(err.to_string().contains("stunt_own"));
}

/// Save schema 1 is the migration floor (ADR-0068): a save of an older schema is refused.
#[test]
fn a_save_below_the_migration_floor_is_refused() {
    let dlg = conversation(vec![entry(embedded("Hi"), vec![])], vec![], vec![link(0)]);
    let m = module_with(&dlg);
    let loaded = load(&m);
    let bytes = save_bytes(&loaded.world, &info());
    let mut save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parse container");
    save.header.schema_version = cotoroid_core::world_save::MIGRATION_FLOOR - 1;
    let rewritten = save.to_bytes().expect("serialize rewritten");
    let err = restore_bytes(&rewritten, &mut m.manager()).expect_err("refused");
    assert_eq!(err.code(), "schema:0");
}

#[test]
fn destroyed_actor_is_removed_from_staging() {
    let mut entry_node = entry(embedded("Dialog"), vec![]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![
        DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_own")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_pc")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 2,
            participant: Some("SYN_PLC".into()),
            stunt_model: Some(ResRef::new("stunt_plc")),
            extra: Default::default(),
        },
    ];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 2.0)]),
    );
    m.file(
        "stunt_pc.mdl",
        synthetic_model_with_anims("stunt_pc", &[("cut001w", 2.0)]),
    );
    m.file(
        "stunt_plc.mdl",
        synthetic_model_with_anims("stunt_plc", &[("cut001w", 2.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 3);

    let plc = EntityId::new(h::PLC, 0);

    let snap_before = world.snapshot();
    let staging_before = snap_before
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap();
    assert_eq!(staging_before.actors.len(), 3);
    assert!(staging_before.actors.iter().any(|a| a.entity == plc));

    // Destroy the non-owner placeable actor
    world.destroy_entity(plc);
    let (_, snap_after) = run(&mut world, 1);

    let staging_after = snap_after
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap();
    assert_eq!(
        staging_after.actors.len(),
        2,
        "destroyed entity removed from staging"
    );
    assert!(!staging_after.actors.iter().any(|a| a.entity == plc));

    // Destroy the conversation owner: conversation ends and staging is cleared
    world.destroy_entity(creature());
    let (_, snap_owner_gone) = run(&mut world, 1);
    assert!(
        snap_owner_gone.dialogue.is_none(),
        "owner destruction ends dialogue and clears staging"
    );
}

#[test]
fn kept_module_departure_clears_staging_and_active_camera() {
    let mut entry_node = entry(embedded("Dialog"), vec![]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 2.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 3);

    assert!(
        world
            .snapshot()
            .dialogue
            .as_ref()
            .unwrap()
            .staging
            .is_some()
    );
    assert!(
        world
            .snapshot()
            .dialogue
            .as_ref()
            .unwrap()
            .active_camera
            .is_some()
    );

    // Module departure cleanup (called on departing world before storing in kept map)
    world.cleanup_dialogue_staging();

    let snap = world.snapshot();
    let dlg = snap.dialogue.as_ref().unwrap();
    assert!(
        dlg.staging.is_none(),
        "staging must be None after module departure cleanup"
    );
    assert!(
        dlg.active_camera.is_none(),
        "active camera must be None after module departure cleanup"
    );
}

#[test]
fn staged_actors_do_not_alter_authoritative_gameplay_transform() {
    let mut entry_node = entry(embedded("Dialog"), vec![]);
    entry_node.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200),
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 2.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;

    let initial_placement = world.placement(creature());

    run(&mut world, 3);

    let snap = world.snapshot();
    let staging = snap.dialogue.as_ref().unwrap().staging.as_ref().unwrap();
    assert!(staging.actors.iter().any(|a| a.entity == creature()));

    // Authoritative gameplay transform is preserved and not zeroed
    let cur_placement = world.placement(creature());
    assert_eq!(
        cur_placement, initial_placement,
        "gameplay placement unaffected by staging"
    );
}

#[test]
fn cutscene_spotcheck_endar_bridge_stunt_00() {
    let mut entry0 = entry(embedded("Bridge scene entry 0"), vec![link(0)]);
    entry0.anims = vec![
        DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(1200), // cut001w
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            animation: Some(1201), // cut002w
            extra: Default::default(),
        },
    ];

    let mut entry1 = entry(embedded("Bridge scene entry 1"), vec![]);
    // Missing clip cut099w on owner; player has no anim in this entry
    entry1.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1299), // cut099w (missing in stunt_00)
        extra: Default::default(),
    }];

    let mut dlg = conversation(
        vec![entry0, entry1],
        vec![reply(embedded("Next"), vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![
        DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_00")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_00")),
            extra: Default::default(),
        },
    ];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_00.mdl",
        synthetic_model_with_anims("stunt_00", &[("cut001w", 4.0), ("cut002w", 4.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;
    let initial_owner_placement = world.placement(creature());
    let initial_player_placement = world.placement(player());

    // Step 5 ticks into Entry 0
    run(&mut world, 5);

    let snap = world.snapshot();
    let dlg_view = snap.dialogue.as_ref().expect("dialogue active");
    let staging = dlg_view.staging.as_ref().expect("staging active");
    assert_eq!(
        staging.actors.len(),
        2,
        "both owner and player bound to stunt_00"
    );

    let own_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(own_staged.stunt_model.as_str(), "stunt_00");
    assert_eq!(own_staged.clip.as_deref(), Some("cut001w"));

    let pc_staged = staging
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    assert_eq!(pc_staged.stunt_model.as_str(), "stunt_00");
    assert_eq!(pc_staged.clip.as_deref(), Some("cut002w"));

    // Verify area-space rest pose/tracks apply without altering authoritative gameplay positions
    assert_eq!(world.placement(creature()), initial_owner_placement);
    assert_eq!(world.placement(player()), initial_player_placement);

    // Active camera is present and synchronized
    assert!(dlg_view.active_camera.is_some());

    // Advance to Entry 1 via reply 0
    let (_, snap_wait) = until_awaiting(&mut world, 400);
    let node = snap_wait.dialogue.as_ref().unwrap().node;
    world.step(&[cmd(1, select(node, 0))]);

    run(&mut world, 5);

    let snap_e1 = world.snapshot();
    let diag = &world.scripts().unwrap().dialogue_stats;
    assert_eq!(
        diag.stunt_clips_missing, 1,
        "missing cut099w must increment stunt_clips_missing"
    );

    let staging_e1 = snap_e1.dialogue.as_ref().unwrap().staging.as_ref().unwrap();
    let own_e1 = staging_e1
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    // Missing clip retains previous staged clip cut001w without ordinary fallback
    assert_eq!(own_e1.clip.as_deref(), Some("cut001w"));

    let pc_e1 = staging_e1
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    // No anim in entry retains preceding clip cut002w
    assert_eq!(pc_e1.clip.as_deref(), Some("cut002w"));

    // Mid-cutscene save and restore
    let info = info();
    let bytes = save_bytes(&world, &info);
    let (restored_world, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores world");

    let snap_restored = restored_world.snapshot();
    let staging_restored = snap_restored
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap();
    let cam_restored = snap_restored
        .dialogue
        .as_ref()
        .unwrap()
        .active_camera
        .as_ref()
        .unwrap();

    let cam_e1 = snap_e1
        .dialogue
        .as_ref()
        .unwrap()
        .active_camera
        .as_ref()
        .unwrap();
    assert_eq!(cam_restored.shot, cam_e1.shot);
    assert_eq!(
        cam_restored.elapsed_playback_ticks,
        cam_e1.elapsed_playback_ticks
    );

    let own_restored = staging_restored
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(own_restored.clip, own_e1.clip);
    assert_eq!(
        own_restored.elapsed_playback_ticks,
        own_e1.elapsed_playback_ticks
    );

    let pc_restored = staging_restored
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    assert_eq!(pc_restored.clip, pc_e1.clip);
    assert_eq!(
        pc_restored.elapsed_playback_ticks,
        pc_e1.elapsed_playback_ticks
    );
}

#[test]
fn cutscene_spotcheck_taris_swoop_platform_stunt_03a() {
    let mut entry0 = entry(embedded("Swoop platform scene"), vec![link(0)]);
    entry0.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200), // cut001w, duration 1.0s = 60 ticks
        extra: Default::default(),
    }];

    let mut dlg = conversation(
        vec![entry0],
        vec![reply(embedded("Reply"), vec![])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_03a")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_03a.mdl",
        synthetic_model_with_anims("stunt_03a", &[("cut001w", 1.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;

    // Run 80 ticks: clip duration is 60 ticks, so it finishes and clamps to final pose
    run(&mut world, 80);

    let snap = world.snapshot();
    let staging = snap.dialogue.as_ref().unwrap().staging.as_ref().unwrap();
    let own = staging
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(
        own.elapsed_playback_ticks, 60,
        "one-shot clip clamps to duration"
    );

    // Pause dialogue mid-cutscene
    world.pause_conversation(true);
    run(&mut world, 5);

    let snap_paused = world.snapshot();
    let own_paused = snap_paused
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap()
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(
        own_paused.elapsed_playback_ticks, 60,
        "clamped pose holds while paused"
    );
    assert!(own_paused.paused);

    // Save while paused and clamped, then restore
    let info = info();
    let bytes = save_bytes(&world, &info);
    let (mut restored_world, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores world");

    let snap_restored = restored_world.snapshot();
    let own_restored = snap_restored
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap()
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(own_restored.elapsed_playback_ticks, 60);
    assert!(own_restored.paused);

    // Unpause on restored world and complete conversation
    restored_world.pause_conversation(false);
    let (_, snap_wait) = until_awaiting(&mut restored_world, 400);
    let node = snap_wait.dialogue.as_ref().unwrap().node;
    restored_world.step(&[cmd(1, select(node, 0))]);

    run(&mut restored_world, 5);
    let snap_end = restored_world.snapshot();
    assert!(snap_end.dialogue.is_none(), "dialogue finished");
}

#[test]
fn cutscene_spotcheck_leviathan_bridge_stunt_06() {
    let mut entry0 = entry(embedded("Leviathan confrontation 0"), vec![link(0)]);
    entry0.anims = vec![
        DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(1200), // cut001w
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            animation: Some(1201), // cut002w
            extra: Default::default(),
        },
    ];

    let mut entry1 = entry(embedded("Leviathan confrontation 1"), vec![]);
    // Entry 1 updates player animation to cut003w, owner has no animation
    entry1.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("PLAYER".into()),
        animation: Some(1202), // cut003w
        extra: Default::default(),
    }];

    let mut dlg = conversation(
        vec![entry0, entry1],
        vec![reply(embedded("Continue"), vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![
        DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_06")),
            extra: Default::default(),
        },
        DlgStunt {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_06")),
            extra: Default::default(),
        },
    ];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_06.mdl",
        synthetic_model_with_anims(
            "stunt_06",
            &[("cut001w", 5.0), ("cut002w", 5.0), ("cut003w", 5.0)],
        ),
    );

    let loaded = load(&m);
    let mut world = loaded.world;

    run(&mut world, 10);

    let snap0 = world.snapshot();
    let staging0 = snap0.dialogue.as_ref().unwrap().staging.as_ref().unwrap();
    assert_eq!(staging0.actors.len(), 2);
    let pc0 = staging0
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    assert_eq!(pc0.clip.as_deref(), Some("cut002w"));
    assert!(pc0.elapsed_playback_ticks > 0);

    // Advance to Entry 1
    let (_, snap_wait) = until_awaiting(&mut world, 400);
    let node = snap_wait.dialogue.as_ref().unwrap().node;
    world.step(&[cmd(1, select(node, 0))]);

    run(&mut world, 5);

    let snap1 = world.snapshot();
    let staging1 = snap1.dialogue.as_ref().unwrap().staging.as_ref().unwrap();
    let pc1 = staging1
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    assert_eq!(
        pc1.clip.as_deref(),
        Some("cut003w"),
        "player updated to entry 1 animation"
    );

    let own1 = staging1
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(
        own1.clip.as_deref(),
        Some("cut001w"),
        "owner retained preceding animation"
    );
    assert!(
        own1.elapsed_playback_ticks > pc1.elapsed_playback_ticks,
        "owner continued preceding playback while player restarted"
    );

    // Mid-cutscene save and restore
    let info = info();
    let bytes = save_bytes(&world, &info);
    let (restored_world, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores world");

    let snap_restored = restored_world.snapshot();
    let staging_restored = snap_restored
        .dialogue
        .as_ref()
        .unwrap()
        .staging
        .as_ref()
        .unwrap();
    assert_eq!(staging_restored.actors.len(), 2);

    let pc_restored = staging_restored
        .actors
        .iter()
        .find(|a| a.entity == player())
        .unwrap();
    assert_eq!(pc_restored.clip, pc1.clip);
    assert_eq!(
        pc_restored.elapsed_playback_ticks,
        pc1.elapsed_playback_ticks
    );

    let own_restored = staging_restored
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .unwrap();
    assert_eq!(own_restored.clip, own1.clip);
    assert_eq!(
        own_restored.elapsed_playback_ticks,
        own1.elapsed_playback_ticks
    );
}

#[test]
fn playback_preserves_ticks_at_dialogue_transition() {
    let mut entry0 = entry(embedded("Line 0"), vec![link(0)]);
    entry0.delay = Some(3); // 180 ticks at 60 Hz
    entry0.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200), // cut001w
        extra: Default::default(),
    }];

    // Entry 1 has no animation for owner, continuing owner's clip
    let mut entry1 = entry(embedded("Line 1"), vec![]);
    entry1.delay = Some(3);

    // Reply 0 has empty text so it auto-advances
    let reply0 = reply(None, vec![link(1)]);

    let mut dlg = conversation(vec![entry0, entry1], vec![reply0], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut m = module_with(&dlg);
    m.file(
        "stunt_own.mdl",
        synthetic_model_with_anims("stunt_own", &[("cut001w", 10.0)]),
    );

    let loaded = load(&m);
    let mut world = loaded.world;

    // Step until entry 0 starts speaking (node ID 1)
    let mut entry0_started = false;
    for _ in 0..10 {
        world.step(&[]);
        if let Some(snap_dlg) = world.snapshot().dialogue
            && snap_dlg.node == cotoroid_protocol::DialogueNodeId(1)
        {
            entry0_started = true;
            break;
        }
    }
    assert!(entry0_started, "entry 0 should start");

    // Entry 0 has delay=3s (180 ticks). Step exactly 180 ticks.
    for _ in 0..180 {
        world.step(&[]);
    }

    let snap = world.snapshot();
    let snap_dlg = snap.dialogue.as_ref().expect("dialogue active");
    assert_eq!(
        snap_dlg.node,
        cotoroid_protocol::DialogueNodeId(2),
        "should have transitioned to entry 1"
    );

    let staging = snap_dlg.staging.as_ref().expect("staging active");
    let own = staging
        .actors
        .iter()
        .find(|a| a.entity == creature())
        .expect("owner staged");

    assert_eq!(
        own.elapsed_playback_ticks, 180,
        "continuing actor clip must have elapsed exactly 180 ticks without drift at transition"
    );
}

/// (ADR-0033 amendment 6) A line that names the clip its actor is playing goes
/// on with it; once a clip that plays once is over, the line begins it again.
#[test]
fn a_line_that_repeats_an_actors_running_clip_goes_on_with_it() {
    let second_line = |length: f32| {
        let mut entries = vec![
            entry(embedded("Line 0"), vec![link(0)]),
            entry(embedded("Line 1"), vec![]),
        ];
        for e in &mut entries {
            e.delay = Some(3); // 180 ticks at 60 Hz
            e.anims = vec![DlgAnim {
                struct_id: 0,
                participant: Some("owner".into()),
                animation: Some(1200), // cut001w
                extra: Default::default(),
            }];
        }
        let mut dlg = conversation(entries, vec![reply(None, vec![link(1)])], vec![link(0)]);
        dlg.header.animated_cut = Some(1);
        dlg.stunts = vec![DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model: Some(ResRef::new("stunt_own")),
            extra: Default::default(),
        }];
        let mut m = module_with(&dlg);
        m.file(
            "stunt_own.mdl",
            synthetic_model_with_anims("stunt_own", &[("cut001w", length)]),
        );
        let mut world = load(&m).world;
        for _ in 0..200 {
            let (_, snap) = world.step(&[]);
            if let Some(d) = snap.dialogue.as_ref()
                && d.node == cotoroid_protocol::DialogueNodeId(2)
            {
                let own = &d.staging.as_ref().expect("staged").actors[0];
                return (own.generation, own.elapsed_playback_ticks);
            }
        }
        panic!("no second line");
    };
    let (generation, elapsed) = second_line(10.0);
    assert_eq!(generation, 1);
    assert!((179..=181).contains(&elapsed), "{elapsed}");
    let (generation, elapsed) = second_line(1.0);
    assert_eq!(generation, 2);
    assert!(elapsed <= 1, "{elapsed}");
}

#[test]
fn save_validation_detects_changed_stunt_supermodel_even_with_identical_clip_timing() {
    let mut entry0 = entry(embedded("Hi"), vec![]);
    entry0.anims = vec![DlgAnim {
        struct_id: 0,
        participant: Some("owner".into()),
        animation: Some(1200), // cut001w
        extra: Default::default(),
    }];

    let mut dlg = conversation(vec![entry0], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("owner".into()),
        stunt_model: Some(ResRef::new("stunt_own")),
        extra: Default::default(),
    }];

    let mut stunt_a = SyntheticModel::new("stunt_own");
    stunt_a.supermodel = Some("s_super_a".into());
    let (stunt_a_bytes, _) = stunt_a.build();

    let mut stunt_b = SyntheticModel::new("stunt_own");
    stunt_b.supermodel = Some("s_super_b".into());
    let (stunt_b_bytes, _) = stunt_b.build();

    let super_a_bytes = synthetic_model_with_anims("s_super_a", &[("cut001w", 2.0)]);
    let super_b_bytes = synthetic_model_with_anims("s_super_b", &[("cut001w", 2.0)]);

    let mut m = module_with(&dlg);
    m.file("stunt_own.mdl", stunt_a_bytes);
    m.file("s_super_a.mdl", super_a_bytes);

    let loaded = load(&m);
    let mut world = loaded.world;
    run(&mut world, 5);

    let bytes = save_bytes(&world, &info());

    // Modified stunt: replaces supermodel s_super_a with s_super_b while preserving clip length and timing.
    // Under ADR-0033, stunt source validation covers the resolved supermodel chain and must refuse restore.
    let mut modified = module_with(&dlg);
    modified.file("stunt_own.mdl", stunt_b_bytes);
    modified.file("s_super_b.mdl", super_b_bytes);

    let err = restore_bytes(&bytes, &mut modified.manager())
        .expect_err("modified stunt supermodel chain must refuse restore");
    assert_eq!(err.code(), "content:dialogue");
    assert!(err.to_string().contains("stunt_own"));
}

/// ADR-0033 amendment 1: a conversation that is not marked an animated
/// cutscene but names a camera model stages its `StuntList` participants
/// (its camera and stunt clips share the area's frame); one with neither
/// leaves them in ordinary presentation.
#[test]
fn a_camera_model_stages_stunt_actors_without_an_animated_cut() {
    let build = |animated_cut: Option<u8>, camera: Option<&str>| {
        let mut entry_node = entry(embedded("Staged dialog"), vec![]);
        entry_node.anims = vec![DlgAnim {
            struct_id: 0,
            participant: Some("PLAYER".into()),
            animation: Some(1201), // cut002w
            extra: Default::default(),
        }];
        let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
        dlg.header.animated_cut = animated_cut;
        dlg.header.camera_model = camera.map(ResRef::new);
        dlg.stunts = vec![DlgStunt {
            struct_id: 0,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_pc")),
            extra: Default::default(),
        }];
        let mut m = module_with(&dlg);
        m.file(
            "stunt_pc.mdl",
            synthetic_model_with_anims("stunt_pc", &[("cut002w", 4.0)]),
        );
        let loaded = load(&m);
        let mut world = loaded.world;
        let (events, snap) = run(&mut world, 3);
        let staged = snap
            .dialogue
            .as_ref()
            .expect("dialogue active")
            .staging
            .as_ref()
            .map(|s| {
                s.actors
                    .iter()
                    .map(|a| (a.entity, a.clip.clone()))
                    .collect::<Vec<_>>()
            });
        // The stunt clip is timed from the stunt model (4 s), not unavailable.
        let stunt_clip_started = events.iter().any(|e| {
            matches!(e, CoreEvent::AnimationStarted { entity, animation, ticks, .. }
                if *entity == player() && animation == "cut002w" && *ticks == Some(240))
        });
        (staged, stunt_clip_started)
    };

    for (cut, camera) in [(Some(0), Some("syn_cam")), (None, Some("syn_cam"))] {
        let (staged, started) = build(cut, camera);
        assert_eq!(
            staged,
            Some(vec![(player(), Some("cut002w".to_owned()))]),
            "AnimatedCut {cut:?} with a camera model stages the player"
        );
        assert!(started, "the stunt clip plays on the staged player");
    }
    for (cut, camera) in [(Some(0), None), (None, None), (Some(0), Some(""))] {
        let (staged, started) = build(cut, camera);
        assert_eq!(
            staged, None,
            "AnimatedCut {cut:?}, camera {camera:?}: no staging"
        );
        assert!(!started, "the stunt model does not time an unstaged clip");
    }
    // An animated cutscene without a camera model is staged, as before.
    let (staged, started) = build(Some(1), None);
    assert_eq!(staged, Some(vec![(player(), Some("cut002w".to_owned()))]));
    assert!(started);
}

/// ADR-0033 amendment 2: a conversation with neither
/// `AnimatedCut` nor a camera model stages its `StuntList` participants when
/// every clip of each stunt model keys its `cutscenedummy` in area space
/// (K1CP's on-screen death of Saul Karath). The staged participant plays the
/// stunt clip; an ordinary clip the line names for it is not dispatched, so a
/// short line no longer hands the body a clip that ends (and stands it up)
/// while the conversation is paused. A stunt model with a clip at the model
/// origin leaves the conversation unstaged, as before.
#[test]
fn an_area_space_stunt_model_stages_a_conversation_with_neither_flag() {
    let build = |clips: &[(&str, f32, bool)], anim: u16| {
        let mut entry_node = entry(embedded("Last words"), vec![]);
        entry_node.anims = vec![DlgAnim {
            struct_id: 0,
            participant: Some("PLAYER".into()),
            animation: Some(anim),
            extra: Default::default(),
        }];
        let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
        dlg.header.animated_cut = Some(0);
        dlg.stunts = vec![DlgStunt {
            struct_id: 0,
            participant: Some("PLAYER".into()),
            stunt_model: Some(ResRef::new("stunt_death")),
            extra: Default::default(),
        }];
        let mut m = module_with(&dlg);
        m.file(
            "stunt_death.mdl",
            synthetic_stunt_in_area("stunt_death", clips),
        );
        let loaded = load(&m);
        let mut world = loaded.world;
        let (events, snap) = run(&mut world, 3);
        let staged = snap
            .dialogue
            .as_ref()
            .expect("dialogue active")
            .staging
            .as_ref()
            .map(|s| {
                s.actors
                    .iter()
                    .map(|a| (a.entity, a.clip.clone()))
                    .collect::<Vec<_>>()
            });
        let started: Vec<(String, Option<u64>)> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    entity,
                    animation,
                    ticks,
                    ..
                } if *entity == player() => Some((animation.clone(), *ticks)),
                _ => None,
            })
            .collect();
        (staged, started)
    };

    // The death clip (1200 = cut001w) keys its dummy in area space: staged,
    // and timed from the stunt model (12.5 s).
    let (staged, started) = build(&[("cut001w", 12.5, true)], 1200);
    assert_eq!(staged, Some(vec![(player(), Some("cut001w".to_owned()))]));
    assert_eq!(started, vec![("cut001w".to_owned(), Some(750))]);

    // An ordinary looping clip the line names (10139, prone) is not one of
    // the stunt model's own: the body stays staged without a stunt clip and
    // plays it on its own model, as in an unstaged conversation (Saul
    // stood up between his prone lines when it was dropped).
    let (staged, own) = build(&[("cut001w", 12.5, true)], 10139);
    assert_eq!(staged, Some(vec![(player(), None)]));

    // One clip at the model origin (the Unknown World stunt model's shape)
    // leaves the conversation unstaged; the ordinary clip is dispatched.
    let (staged, started) = build(&[("cut001w", 1.5, false), ("cut002w", 3.1, true)], 10139);
    assert_eq!(staged, None);
    assert_eq!(started.len(), 1, "the ordinary clip plays: {started:?}");
    assert_eq!(own, started, "the staged body plays the same ordinary clip");
}

/// ADR-0033 amendment 3: a `StuntList` entry that names no stunt model
/// (`m12aa_c06`'s hologram of the admiral, who has only his own model) stages
/// the participant with its own model and own clips. Left unstaged, the
/// model's area-space clips played as ordinary ones and carried the body far
/// from the shot.
#[test]
fn a_stunt_entry_without_a_model_stages_the_participants_own_model() {
    let build = |stunt_model: Option<ResRef>| {
        let mut own = SyntheticModel::new("syn_mc");
        own.animations.push(SynAnimation {
            name: "cut001w".to_string(),
            length: 3.0,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
        let mut entry_node = entry(embedded("Hologram"), vec![]);
        entry_node.anims = vec![DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(1200), // cut001w
            extra: Default::default(),
        }];
        let mut dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
        dlg.header.animated_cut = Some(1);
        dlg.stunts = vec![DlgStunt {
            struct_id: 0,
            participant: Some("owner".into()),
            stunt_model,
            extra: Default::default(),
        }];
        let mut m = module_with(&dlg);
        m.file("syn_mc.mdl", own.build().0);
        let loaded = load(&m);
        let mut world = loaded.world;
        let (_events, snap) = run(&mut world, 3);
        let staging = snap
            .dialogue
            .as_ref()
            .expect("dialogue active")
            .staging
            .clone();
        let missing = world
            .scripts()
            .unwrap()
            .dialogue_stats
            .stunt_sources_missing;
        (staging, missing)
    };

    for named in [None, Some(ResRef::new(""))] {
        let (staging, missing) = build(named);
        let actors = staging.expect("an animated cutscene stages").actors;
        assert_eq!(actors.len(), 1, "the owner is staged");
        assert_eq!(actors[0].entity, creature());
        assert_eq!(actors[0].stunt_model.as_str(), "syn_mc");
        assert_eq!(actors[0].clip.as_deref(), Some("cut001w"));
        assert_eq!(actors[0].duration_ticks, 180, "timed from its own clip");
        assert_eq!(missing, 0);
    }
}

/// The conversation's shot cycle is saved with it. A save
/// made after a cut restores the cycle, and the restored world cuts
/// the next shot as the original does.
#[test]
fn a_saved_conversation_keeps_its_shot_cycle() {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(0);
    dlg.entries[1].camera_angle = Some(0);
    dlg.replies[0].camera_angle = Some(0);
    let m = module_with(&dlg);
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 600);
    let node = snap.dialogue.as_ref().expect("awaiting").node;
    let bytes = save_bytes(&world, &info());
    let (mut restored, _) = restore_bytes(&bytes, &mut m.manager()).expect("restores");
    let cycle = |w: &World| {
        w.dialogue()
            .and_then(|d| d.active.as_ref())
            .map(|c| c.shot_cycle)
    };
    assert!(cycle(&world).flatten().is_some(), "a cut seeds the cycle");
    assert_eq!(cycle(&restored), cycle(&world));
    let step = |w: &mut World| {
        let (mut events, _) = w.step(&[cmd(1, select(node, 0))]);
        events.extend(run(w, 5).0);
        events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::DialogueCamera { shot, .. } => Some(shot.cycled_angle),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let a = step(&mut world);
    let b = step(&mut restored);
    assert_eq!(a, b);
    assert_eq!(a.len(), 1, "entry 1's cut");
    assert!(a[0].is_some());
}

/// A staged actor the scene laid down (`prone`, an ordinary clip on
/// its own model) goes on to its stunt clip directly. The rise rules
/// (`crate::rise` of the core) never put a get-up before the scene's own
/// clip (Saul Karath's death clip after his `prone` lines).
#[test]
fn a_staged_actor_lying_goes_to_its_stunt_clip_without_a_rise() {
    use cotoroid_formats::mdl::getup::GETUP_BACK_CLIP;
    let anim = |a: u16| {
        vec![DlgAnim {
            struct_id: 0,
            participant: Some("PLAYER".into()),
            animation: Some(a),
            extra: Default::default(),
        }]
    };
    let mut first = entry(embedded("Lying"), vec![link(0)]);
    first.anims = anim(10139); // prone
    let mut last = entry(embedded("Death"), vec![]);
    last.anims = anim(1200); // cut001w
    let mut dlg = conversation(
        vec![first, last],
        vec![reply(None, vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(0);
    dlg.stunts = vec![DlgStunt {
        struct_id: 0,
        participant: Some("PLAYER".into()),
        stunt_model: Some(ResRef::new("stunt_death")),
        extra: Default::default(),
    }];
    let mut m = module_with(&dlg);
    m.file(
        "stunt_death.mdl",
        synthetic_stunt_in_area("stunt_death", &[("cut001w", 2.0, true)]),
    );
    let mut world = load(&m).world;
    assert!(world.test_set_model_clips(player(), &["prone", "getfromgnd", "pause1"]));
    let (events, _) = run(&mut world, 900);
    let clips: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity, animation, ..
            } if *entity == player() => Some(animation.clone()),
            _ => None,
        })
        .collect();
    let prone = clips.iter().position(|c| c == "prone");
    let death = clips.iter().position(|c| c == "cut001w");
    assert!(
        prone.is_some() && death.is_some() && prone < death,
        "{clips:?}"
    );
    assert!(!clips.iter().any(|c| c == GETUP_BACK_CLIP), "{clips:?}");
}
