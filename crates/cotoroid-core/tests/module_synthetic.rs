// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The synthetic module (`cotoroid_core::synthetic`) loaded through a resource
//! manager: counts, entity order, facings, walkmesh queries, movement and
//! determinism. No game content.

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{
    LoadedModule, PathError, PointClass, ScheduledCommand, World, load_module, run_scheduled,
};
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, EntityKind, FaceClass,
    Facing, ModuleView, Position, RejectReason, WorldSnapshot,
};

fn load(seed: u64) -> LoadedModule {
    let manager = synthetic::manager().unwrap();
    load_module(&manager, SYNTHETIC_MODULE, seed).unwrap()
}

fn view(world: &World) -> &ModuleView {
    world.module_view().unwrap()
}

#[test]
fn report_counts_match_the_hand_built_module() {
    let LoadedModule { report, .. } = load(1);
    assert_eq!(report.area, "syn_area");
    assert_eq!(report.areas_in_module, 1);
    assert_eq!(report.rooms, 4);
    assert_eq!(report.rooms_placeholder, 1);
    assert_eq!(report.rooms_without_walkmesh, 0);
    assert_eq!(
        report.git_counts,
        vec![
            ("creature", 1),
            ("door", 1),
            ("placeable", 2),
            ("waypoint", 1),
            ("trigger", 1),
            ("sound", 1),
            ("encounter", 1),
            ("store", 1),
            ("camera", 1),
        ]
    );
    assert_eq!(report.entities, 11);
    assert_eq!(report.with_model, 3);
    assert_eq!(
        report.unresolved_model,
        vec![("creature", 0), ("door", 0), ("placeable", 1)]
    );
    // The player and the seven model-less kinds (two of them by count 1 each).
    assert_eq!(report.no_model_by_kind, 1 + 6);
    assert_eq!(report.templates_missing, 1, "the sound template is absent");
    assert_eq!(report.templates_unreadable, 0);
    // The trigger's zero direction vector is not counted.
    assert_eq!(report.facing_defaulted, 0);

    let w = &report.walkmesh;
    assert_eq!(w.rooms, 3);
    assert_eq!(w.faces, 48 + 1 + 32 + 16);
    assert_eq!(w.degenerate, 1);
    assert_eq!(w.non_walkable, 6);
    assert_eq!(w.walkable, 48 + 32 + 16 - 6);
    assert_eq!(w.edges_snapped, 4, "room 2 joins room 1 by snapping");
    assert_eq!(w.transition_edges, 16);
    assert_eq!(w.transition_edges_unmatched, 0);
    assert_eq!(w.non_manifold_edges, 0);
    assert_eq!(report.entry, Position::new(500, 500, 0));
    assert!(report.entry_face.is_some());
    // The creature, stored 1.25 m above the ramp, is stood on it.
    assert_eq!(report.creatures_grounded, 1);
    assert_eq!(report.creatures_grounded_max_mm, 1_250);
    // Every read is traced to the synthetic provider.
    assert!(report.reads.iter().any(|r| r.key == "module.ifo"));
    let missing: Vec<_> = report
        .reads
        .iter()
        .filter(|r| r.provider.is_none())
        .map(|r| r.key.as_str())
        .collect();
    // The class and portrait tables are read for the player (ADR-0019,
    // amendment 1) and the synthetic content has neither; nor the base-item
    // table for the items (ADR-0025), the faction and range tables (ADR-0024)
    // or the closed walkmesh of the door and the walkmesh of the placeable
    // (ADR-0015 amendment 4); the template of the sound is missing; the synthetic content has no nwscript.nss, so scripts are off
    // (ADR-0012), the two audio track maps used by area defaults, and the
    // combat animation tables (ADR-0036).
    assert_eq!(
        missing,
        [
            "ambientmusic.2da",
            "ambientsound.2da",
            "classes.2da",
            "baseitems.2da",
            "portraits.2da",
            "repute.2da",
            "ranges.2da",
            "animations.2da",
            "combatanimations.2da",
            "syn_s.uts",
            "syn_md0.dwk",
            "syn_mp.pwk",
            "nwscript.nss"
        ]
    );
    assert!(report.sheets.class_table_unavailable);
    assert_eq!(report.sheets.sheets, 1, "the one creature");
    assert_eq!(report.sheets.without_template, 0);
    assert!(!report.scripts.enabled);
    assert!(report.scripts.disabled_reason.is_some());
    assert!(
        report
            .reads
            .iter()
            .filter(|r| r.provider.is_some())
            .all(|r| r.provider.as_deref() == Some("synthetic") && r.layer == Some(1))
    );
}

#[test]
fn entities_are_in_fixed_kind_order_with_resolved_models_and_facings() {
    let LoadedModule { world, .. } = load(1);
    let v = view(&world);
    let kinds: Vec<EntityKind> = v.entities.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            EntityKind::Player,
            EntityKind::Creature,
            EntityKind::Door,
            EntityKind::Placeable,
            EntityKind::Placeable,
            EntityKind::Waypoint,
            EntityKind::Trigger,
            EntityKind::Sound,
            EntityKind::Encounter,
            EntityKind::Store,
            EntityKind::Camera,
        ]
    );
    for (i, e) in v.entities.iter().enumerate() {
        assert_eq!(e.id, EntityId::new(u32::try_from(i).unwrap(), 0));
    }
    assert_eq!(v.player, EntityId::new(0, 0));
    let models: Vec<Option<&str>> = v.entities.iter().map(|e| e.model.as_deref()).collect();
    assert_eq!(
        models,
        [
            None,
            Some("syn_mc"),
            Some("syn_md"),
            Some("syn_mp"),
            None,
            None,
            None,
            None,
            None,
            None,
            None
        ]
    );
    // The GIT tag wins over the template's.
    assert_eq!(v.entities[2].tag.as_deref(), Some("SYN_DOOR"));
    assert_eq!(v.entities[1].tag.as_deref(), Some("SYN_CREATURE"));
    assert_eq!(v.entities[4].git_index, Some(1));
    assert_eq!(v.entities[4].template.as_deref(), Some("syn_p2"));

    let snap = world.snapshot();
    let facing = |i: usize| snap.entities[i].facing;
    assert_eq!(facing(0), Facing(0), "entry direction +Y");
    assert_eq!(facing(1), Facing(49_152), "creature looking along +X");
    assert_eq!(facing(2), Facing(16_384), "door bearing pi/2");
    assert_eq!(facing(4), Facing(32_768), "placeable bearing pi");
    assert_eq!(facing(5), Facing(0), "waypoint looking along +Y");
    assert_eq!(snap.entities[2].position, Position::new(6_000, 2_000, 0));
    // The GIT stores the creature 1.25 m up; it stands on the ramp.
    assert_eq!(snap.entities[1].position, Position::new(8_500, 2_500, 625));
    assert_eq!(v.rooms.len(), 4);
    assert_eq!(v.rooms[1].model, "syn_r1");
    assert_eq!(v.rooms[1].position, Position::new(4_000, 2_000, 0));

    // Trigger and encounter geometry is relative to the object (ADR-0053
    // amendment 2).
    let trigger = &v.polygons[0];
    assert_eq!(trigger.entity, EntityId::new(6, 0));
    assert_eq!(trigger.points[0], Position::new(4_500, 1_000, 0));
    assert_eq!(trigger.points[2], Position::new(5_500, 2_000, 0));
    let encounter = &v.polygons[1];
    assert_eq!(encounter.points[0], Position::new(8_500, 500, 0));
}

#[test]
fn walkmesh_queries_on_the_synthetic_area() {
    let LoadedModule { world, .. } = load(1);
    let mesh = world.walkmesh().unwrap();
    // The ramp: z = (x - 6 m) / 4.
    let f = mesh.locate_walkable([8_000, 2_000, 0]).unwrap();
    assert_eq!(mesh.height(f, 8_000, 2_000), Some(500));
    // A point exactly on the cross-room edge x = 6 m belongs to room 0's face
    // (lowest index) and has the shared height 0.
    let on_edge = mesh.locate_walkable([6_000, 2_500, 0]).unwrap();
    assert_eq!(mesh.view().faces[on_edge as usize].room, 0);
    assert_eq!(mesh.height(on_edge, 6_000, 2_500), Some(0));
    assert!(mesh.faces_containing(6_000, 2_500).len() >= 2);
    assert_eq!(
        mesh.classify_point([3_500, 500, 0]),
        PointClass::NonWalkable
    );
    assert_eq!(mesh.classify_point([-1_000, 0, 0]), PointClass::Outside);
    let view = mesh.view();
    assert_eq!(
        view.faces
            .iter()
            .filter(|f| f.class == FaceClass::Degenerate)
            .count(),
        1
    );
    // Room 2 is reached through the snapped border.
    let path = mesh.find_path([500, 500, 0], [11_500, 3_500, 0]).unwrap();
    assert_eq!(path.corners.last(), Some(&[11_500, 3_500, 1_000]));
    assert_eq!(
        mesh.find_path([500, 500, 0], [3_500, 500, 0]),
        Err(PathError::GoalOffMesh)
    );
}

fn player_moves(target: Position) -> Vec<ScheduledCommand> {
    vec![ScheduledCommand {
        tick: 1,
        id: CommandId(1),
        command: CoreCommand::MoveIntent {
            entity: EntityId::new(0, 0),
            target,
        },
    }]
}

#[test]
fn player_walks_round_the_wall_to_the_target_with_snapped_height() {
    let LoadedModule { world, .. } = load(7);
    let target = Position::new(11_500, 3_500, 0);
    let report = run_scheduled(world, &player_moves(target), 600).unwrap();
    let planned = report
        .events
        .iter()
        .find_map(|e| match e {
            CoreEvent::PathPlanned { corners, .. } => Some(corners.clone()),
            _ => None,
        })
        .unwrap();
    assert!(planned.len() >= 2, "the wall forces a corner: {planned:?}");
    assert_eq!(planned.last(), Some(&Position::new(11_500, 3_500, 1_000)));
    assert!(
        report
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::TargetReached { .. }))
    );
    let player = &report.snapshot.entities[0];
    assert_eq!(player.position, Position::new(11_500, 3_500, 1_000));
    assert_eq!(player.target, None);
    // On the ramp the height follows the walkmesh.
    for e in &report.events {
        if let CoreEvent::EntityMoved { to, .. } = e
            && (6_000..=10_000).contains(&to.x_mm)
        {
            let expected = (to.x_mm - 6_000) / 4;
            assert!(
                (to.z_mm - expected).abs() <= 1,
                "height {} at x {}",
                to.z_mm,
                to.x_mm
            );
        }
        if let CoreEvent::EntityMoved { from, to, .. } = e {
            let (dx, dy) = (to.x_mm - from.x_mm, to.y_mm - from.y_mm);
            assert!(dx * dx + dy * dy <= 75 * 75, "step too long");
        }
    }
}

#[test]
fn invalid_moves_are_rejected_with_typed_reasons() {
    let LoadedModule { mut world, .. } = load(1);
    let before = world.snapshot();
    let mv = |index: u32, x: i64, y: i64| CoreCommand::MoveIntent {
        entity: EntityId::new(index, 0),
        target: Position::new(x, y, 0),
    };
    let commands = [
        mv(0, 3_500, 500),   // inside the wall
        mv(0, -5_000, 0),    // off every face
        mv(2, 1_000, 1_000), // a door
        mv(99, 1_000, 1_000),
    ];
    let commands: Vec<Command> = commands
        .into_iter()
        .zip(1..)
        .map(|(body, id)| Command::new(CommandId(id), body))
        .collect();
    let (events, snap) = world.step(&commands);
    let reasons: Vec<RejectReason> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(reason),
                ..
            } => Some(*reason),
            _ => None,
        })
        .collect();
    assert_eq!(
        reasons,
        [
            RejectReason::TargetOffMesh,
            RejectReason::TargetOffMesh,
            // The door is not in the party (ADR-0014 decision 3, step 2).
            RejectReason::NotInParty,
            RejectReason::UnknownEntity,
        ]
    );
    assert_eq!(snap.entities, before.entities);
}

#[test]
fn runs_are_deterministic_across_loads() {
    let target = Position::new(9_000, 3_800, 0);
    let a = run_scheduled(load(3).world, &player_moves(target), 400).unwrap();
    let b = run_scheduled(load(3).world, &player_moves(target), 400).unwrap();
    assert_eq!(a.hash, b.hash);
    assert_eq!(a.events, b.events);
    // The same path is planned by a fresh load and by a cloned world.
    let world = load(3).world;
    let path_a = world.plan_path(Position::new(500, 500, 0), target);
    let path_b = world.clone().plan_path(Position::new(500, 500, 0), target);
    assert_eq!(path_a, path_b);
}

#[test]
fn protocol_json_round_trip_of_module_data() {
    let LoadedModule { world, .. } = load(1);
    let json = serde_json::to_string(view(&world)).unwrap();
    let back: ModuleView = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, view(&world));
    let report = run_scheduled(world, &player_moves(Position::new(2_000, 3_500, 0)), 60).unwrap();
    let json = serde_json::to_string(&report.snapshot).unwrap();
    assert_eq!(
        serde_json::from_str::<WorldSnapshot>(&json).unwrap(),
        report.snapshot
    );
    let json = serde_json::to_string(&report.events).unwrap();
    assert_eq!(
        serde_json::from_str::<Vec<CoreEvent>>(&json).unwrap(),
        report.events
    );
}

/// Writes the synthetic GIT, IFO and ARE into the fuzz seed corpora when
/// `COTOROID_FUZZ_SEED_DIR` is set (`fuzz/corpus`, git-ignored). A no-op
/// otherwise.
#[test]
fn write_fuzz_seeds_when_asked() {
    let Some(dir) = std::env::var_os("COTOROID_FUZZ_SEED_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    for (name, bytes) in synthetic::module_files() {
        let target = match name.rsplit('.').next() {
            Some("git") => "git",
            Some("ifo") => "ifo",
            Some("are") => "are",
            _ => continue,
        };
        let out = dir.join(target);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join(format!("synthetic-{name}")), bytes).unwrap();
    }
}

#[test]
fn the_area_lighting_reaches_the_module_view() {
    // ADR-0039 (protocol v23): colours as stored, fog in millimetres; the
    // fields the area lacks stay absent.
    let LoadedModule { world, .. } = load(1);
    let l = &view(&world).lighting;
    assert_eq!(l.dynamic_ambient, Some(0x0040_8020));
    assert_eq!(l.sun_ambient, None);
    assert_eq!(l.sun_diffuse, None);
    assert!(l.fog_on);
    assert_eq!(l.fog_near_mm, 4_500);
    assert_eq!(l.fog_far_mm, 30_250);
    assert_eq!(l.fog_color, Some(0x0010_2030));
    // (v24) Lowercased at the load boundary.
    assert_eq!(l.default_envmap.as_deref(), Some("cm_syn"));
}

#[test]
fn the_area_grass_and_wind_reach_the_module_view() {
    // ADR-0039 amendment 2 (D1): the ARE's `Grass_*` fields in fixed point,
    // `WindPower`, and the `surfacemat.2da` rows flagged as grass.
    let LoadedModule { world, .. } = load(1);
    let l = &view(&world).lighting;
    assert_eq!(l.wind_power, 2);
    let g = l.grass.as_ref().expect("the synthetic area has grass");
    assert_eq!(g.tex_name, "syn_grass");
    assert_eq!(g.density_milli, 2_500);
    assert_eq!(g.quad_size_mm, 400);
    assert_eq!(g.ambient, 0x0040_8020);
    assert_eq!(g.diffuse, 0x0010_2030);
    assert_eq!(g.emissive, 0, "KotOR I has no such property");
    assert_eq!(g.probability_milli, [500, 250, 250, 0]);
    assert_eq!(g.materials, vec![3]);
}

#[test]
fn the_grass_of_a_kotor_two_area_has_the_colour_its_file_gives() {
    let mut manager = synthetic::manager().unwrap();
    manager.set_game_for_test(cotoroid_resources::GameId::K2);
    let loaded = cotoroid_core::load_module(&manager, SYNTHETIC_MODULE, 1).unwrap();
    let grass = view(&loaded.world).lighting.grass.clone().unwrap();
    assert_eq!(grass.emissive, 0x0036_563F);
}

#[test]
fn a_room_has_a_floor_if_one_can_stand_on_some_face_of_it() {
    let LoadedModule { world, .. } = load(1);
    let mesh = world.walkmesh().unwrap();
    let rooms = view(&world).rooms.len();
    let floors = mesh.rooms_with_floor(rooms + 1);
    for (room, has) in floors.iter().enumerate() {
        let stands = mesh
            .view()
            .faces
            .iter()
            .any(|f| f.room as usize == room && f.class == FaceClass::Walkable);
        assert_eq!(*has, stands, "room {room}");
    }
    assert!(floors[0] && !floors[rooms], "no room beyond the last");
}
