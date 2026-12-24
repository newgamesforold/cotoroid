// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `CreateObject`, `ApplyEffectAtLocation` and `GivePlotXP` (ADR-0012
//! amendment 5, `specs/scheduler.md` sections 15 and 18) on the synthetic
//! module with hand-assembled scripts. Nothing here comes from game content.

use crate::combat_common;
use crate::items_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::{CreatedRecord, LoadedModule, World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, EntityId, EntityKind, Facing, Position, PresentationChange};
use perception_common::{by_tag, load, module, probe, run, twoda};
use scripts_common::{E, St, TestModule, act, call, d, h, print, s};

fn loc(x: f32, y: f32, z: f32) -> E {
    call("Location", vec![E::V(x, y, z), E::F(0.0)])
}

fn create(kind: i32, template: &str, at: (f32, f32, f32)) -> E {
    call(
        "CreateObject",
        vec![E::I(kind), s(template), loc(at.0, at.1, at.2), E::I(0)],
    )
}

const CREATURE: i32 = 1;
const ITEM: i32 = 2;
const WAYPOINT: i32 = 32;
const PLACEABLE: i32 = 64;
const STORE: i32 = 128;

/// A template `name` (a copy of the synthetic creature) with tag `tag`.
fn template(m: &mut TestModule, name: &str, tag: &str) {
    let file = format!("{name}.utc");
    let base = m.current("syn_c.utc").expect("template");
    m.file(&file, base);
    m.set(
        &file,
        "TemplateResRef",
        Value::ResRef(cotoroid_formats::gff::ResRef::new(name)),
    );
    m.set(&file, "Tag", Value::ExoString(tag.to_owned()));
}

/// Marks the object an expression returns with local number 0 = `k`.
fn mark(object: E, k: i32) -> St {
    d("SetLocalNumber", vec![object, E::I(0), E::I(k)])
}

fn run_script(mut m: TestModule, body: Vec<St>, ticks: u64) -> LoadedModule {
    m.script("t_make", body);
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, ticks);
    loaded
}

fn entity_count(world: &World) -> u32 {
    u32::try_from(world.snapshot().entities.len()).expect("small")
}

#[test]
fn a_created_creature_is_made_from_its_template_and_takes_the_next_handle() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    let loaded = run_script(
        m,
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 5)],
        2,
    );
    let w = &loaded.world;
    // The module placed 12 entities (the synthetic 11 and none added); the
    // created one is the next handle, generation 0.
    let id = by_tag(w, "T_NEW");
    assert_eq!(id.generation, 0);
    assert_eq!(id.index, entity_count(w) - 1);
    assert_eq!(w.created_objects().len(), 1);
    assert_eq!(w.created_objects()[0].id, id);
    assert_eq!(w.created_objects()[0].kind, EntityKind::Creature);
    assert_eq!(w.created_objects()[0].template, "t_new");
    // Its sheet, perception and name come from the template like a placed
    // creature's.
    let placed = by_tag(w, "SYN_CREATURE");
    assert_eq!(
        w.sheet(id).map(|s| s.faction),
        w.sheet(placed).map(|s| s.faction)
    );
    assert!(w.perceiver(id).is_some());
    assert_eq!(
        w.scripts().unwrap().objects[&id].locals.numbers.get(&0),
        Some(&5)
    );
    // The position is the location's, on the walkmesh.
    let (at, _) = w.placement(id).expect("placed");
    assert_eq!((at.x_mm, at.y_mm), (2000, 1000));
    // The descriptor a frontend needs.
    let d = w.descriptor_of(id).expect("descriptor");
    assert_eq!(d.kind, EntityKind::Creature);
    assert_eq!(d.template.as_deref(), Some("t_new"));
    assert_eq!(d.tag.as_deref(), Some("T_NEW"));
    assert_eq!(d.git_index, None);
    assert_eq!(w.created_descriptors().len(), 1);
}

/// A created creature whose template writes `CurrentHitPoints` at its
/// base (`HitPoints`, no bonus) starts at its derived maximum, as the
/// Shadowlands Mandalorians must.
#[test]
fn a_created_creature_written_at_its_base_starts_full() {
    let mut m = module();
    template(&mut m, "t_hurt", "T_HURT");
    m.set("t_hurt.utc", "HitPoints", Value::Short(12));
    m.set("t_hurt.utc", "CurrentHitPoints", Value::Short(12));
    m.set("t_hurt.utc", "MaxHitPoints", Value::Short(18));
    m.set("t_hurt.utc", "Con", Value::Byte(14));
    m.set(
        "t_hurt.utc",
        "ClassList",
        Value::List(vec![{
            let mut c = cotoroid_formats::gff::Struct::new(0);
            c.push("Class", Value::Int(1));
            c.push("ClassLevel", Value::Short(3));
            c
        }]),
    );
    let loaded = run_script(
        m,
        vec![mark(create(CREATURE, "t_hurt", (2.0, 1.0, 0.0)), 5)],
        2,
    );
    let w = &loaded.world;
    let id = by_tag(w, "T_HURT");
    let (max, _) = w.max_vitality(id).expect("a sheet");
    assert_eq!(max, 18, "12 and three levels of Con +2");
    assert_eq!(w.sheet(id).map(|s| s.hit_points), Some(18));
    assert!(
        w.sheet(id).unwrap().template_wound.is_none(),
        "settled once"
    );
}

#[test]
fn the_creation_is_an_event_with_the_descriptor_and_the_creator() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script(
        "t_make",
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1)],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, snapshot) = loaded.world.step(&[]);
    let created: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ObjectCreated {
                tick,
                descriptor,
                creator,
            } => Some((tick.0, descriptor.clone(), *creator)),
            _ => None,
        })
        .collect();
    assert_eq!(created.len(), 1);
    let (tick, descriptor, creator) = &created[0];
    assert_eq!(*tick, 1);
    assert_eq!(descriptor.tag.as_deref(), Some("T_NEW"));
    // The module's script made it: the creator is not an entity.
    assert_eq!(*creator, None);
    assert!(snapshot.entities.iter().any(|e| e.id == descriptor.id));
}

#[test]
fn on_spawn_runs_after_the_creating_script_and_the_heartbeat_follows() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script("t_spawn", vec![print("spawned")]);
    m.script("t_beat", vec![print("beat")]);
    m.hook("t_new.utc", "ScriptSpawn", "t_spawn");
    m.hook("t_new.utc", "ScriptHeartbeat", "t_beat");
    let loaded = run_script(
        m,
        vec![
            mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1),
            print("made"),
        ],
        400,
    );
    let log: Vec<(u64, String)> = loaded.world.scripts().unwrap().log.clone();
    let texts: Vec<&str> = log.iter().map(|(_, t)| t.as_str()).collect();
    // The creating script runs to its end, then the spawn script, in the
    // same tick; the first heartbeat is 180..=251 ticks after the creation.
    let made = log.iter().find(|(_, t)| t == "made").expect("made").0;
    let spawned = log.iter().find(|(_, t)| t == "spawned").expect("spawned").0;
    let beat = log.iter().find(|(_, t)| t == "beat").expect("beat").0;
    assert_eq!(made, 1);
    assert_eq!(spawned, 1);
    // A creature draws 180..=251 ticks after the creation.
    assert!((181..=252).contains(&beat), "{beat}");
    assert!(
        texts.iter().position(|t| *t == "made") < texts.iter().position(|t| *t == "spawned"),
        "{texts:?}"
    );
}

#[test]
fn a_created_creature_perceives_and_is_perceived() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script("t_notice", vec![print("noticed")]);
    m.hook("t_new.utc", "ScriptOnNotice", "t_notice");
    // Range row 0: 10 m sight, 5 m hearing.
    m.set("t_new.utc", "PerceptionRange", Value::Byte(0));
    let loaded = run_script(
        m,
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1)],
        130,
    );
    let w = &loaded.world;
    let id = by_tag(w, "T_NEW");
    let player = EntityId::new(h::PLAYER, 0);
    assert!(
        w.object_seen(id, player),
        "the new creature sees the player"
    );
    let texts: Vec<String> = w
        .scripts()
        .unwrap()
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect();
    assert!(texts.iter().any(|t| t == "noticed"), "{texts:?}");
}

#[test]
fn a_created_hostile_creature_fights_from_its_queue() {
    let mut m = combat_common::module();
    template(&mut m, "t_new", "T_NEW");
    m.set("t_new.utc", "FactionID", Value::Word(1));
    m.set("t_new.utc", "MaxHitPoints", Value::Short(20));
    m.set("t_new.utc", "CurrentHitPoints", Value::Short(20));
    m.set("t_new.utc", "HitPoints", Value::Short(20));
    m.script(
        "t_make",
        vec![
            St::Local(create(CREATURE, "t_new", (1.5, 1.5, 0.0))),
            d(
                "AssignCommand",
                vec![
                    E::Var(0),
                    act(vec![d("ActionAttack", vec![call("GetFirstPC", vec![])])]),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut world = combat_common::load(&m, 7);
    let mut events = Vec::new();
    for _ in 0..400 {
        events.extend(world.step(&[]).0);
    }
    let created = world
        .created_objects()
        .first()
        .map(|r| r.id)
        .expect("created");
    let attacks: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker, target, ..
            } => Some((*attacker, *target)),
            _ => None,
        })
        .collect();
    assert!(
        attacks
            .iter()
            .any(|(a, t)| *a == created && *t == combat_common::player()),
        "the created creature attacked the player: {attacks:?}"
    );
}

#[test]
fn a_created_creature_has_the_items_its_template_lists() {
    let mut m = items_common::items_module();
    template(&mut m, "t_new", "T_NEW");
    let loaded = run_script(
        m,
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1)],
        2,
    );
    let w = &loaded.world;
    let id = by_tag(w, "T_NEW");
    let placed = by_tag(w, "SYN_CREATURE");
    // Same lists as the placed creature: two in the pack, one worn.
    assert_eq!(w.inventory_view(id).len(), w.inventory_view(placed).len());
    assert!(!w.inventory_view(id).is_empty());
    assert_eq!(w.equipment_view(id).len(), w.equipment_view(placed).len());
    assert_eq!(w.equipment_view(id).len(), 1);
    assert!(w.objects_stats().items_loaded >= 3);
}

#[test]
fn a_placeable_and_a_waypoint_are_made_and_found_by_tag() {
    let mut m = module();
    m.script(
        "t_make",
        vec![
            mark(create(PLACEABLE, "syn_p", (1.5, 2.5, 0.0)), 1),
            mark(create(WAYPOINT, "T_WP_NEW", (3.0, 3.0, 0.0)), 2),
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetWaypointByTag", vec![s("t_wp_new")])],
                    ),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let w = &loaded.world;
    let made: Vec<_> = w.created_objects().to_vec();
    assert_eq!(made.len(), 2);
    assert_eq!(made[0].kind, EntityKind::Placeable);
    assert_eq!(made[1].kind, EntityKind::Waypoint);
    assert_eq!(made[1].template, "T_WP_NEW");
    assert_eq!(w.scripts().unwrap().globals.numbers["syn_num"], 1);
    // The placeable has the interaction data of its template and no
    // blocking footprint (counted).
    assert!(w.interactable(made[0].id).is_some());
    assert_eq!(w.objects_stats().placeables_unblocked, 1);
    let wp = w.descriptor_of(made[1].id).expect("descriptor");
    assert_eq!(wp.kind, EntityKind::Waypoint);
    assert_eq!(wp.template, None);
    assert_eq!(wp.tag.as_deref(), Some("T_WP_NEW"));
}

/// A waypoint bears its template's tag: both games name `g_lastlocal` and look
/// for `K_LAST_LOCATION`. The name may reach the call
/// through a variable.
#[test]
fn a_waypoint_bears_the_tag_of_its_template() {
    let mut m = module();
    let base = m.current("syn_w.utw").expect("template");
    m.file("t_last.utw", base);
    m.set("t_last.utw", "Tag", Value::ExoString("T_LAST_PLACE".into()));
    m.script(
        "t_make",
        vec![
            mark(create(WAYPOINT, "T_Last", (3.0, 3.0, 0.0)), 2),
            d(
                "SetGlobalNumber",
                vec![
                    s("syn_num"),
                    call(
                        "GetIsObjectValid",
                        vec![call("GetWaypointByTag", vec![s("t_last_place")])],
                    ),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let w = &loaded.world;
    assert_eq!(w.scripts().unwrap().globals.numbers["syn_num"], 1);
    let made = &w.created_objects()[0];
    assert_eq!(made.template, "T_LAST_PLACE", "what a save restores it by");
    let wp = w.descriptor_of(made.id).expect("descriptor");
    assert_eq!(wp.tag.as_deref(), Some("T_LAST_PLACE"));
}

/// A waypoint made before a save is found by its template's tag after the
/// load, and one made after the load bears it too.
#[test]
fn a_restored_world_knows_the_tags_of_waypoint_templates() {
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, restore_world_with, save_world,
    };
    use cotoroid_save::native::NativeSave;

    let mut m = module();
    let base = m.current("syn_w.utw").expect("template");
    m.file("t_last.utw", base);
    m.set("t_last.utw", "Tag", Value::ExoString("T_LAST_PLACE".into()));
    m.script(
        "t_make",
        vec![
            mark(create(WAYPOINT, "t_last", (3.0, 3.0, 0.0)), 2),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![d(
                        "CreateObject",
                        vec![E::I(WAYPOINT), s("t_last"), loc(2.0, 1.0, 0.0), E::I(0)],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut w = load(&m).world;
    run(&mut w, 2);
    assert_eq!(w.created_objects().len(), 1);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut back = restore_world_with(
        &save,
        RestoreContext {
            manager: &mut m.manager(),
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
        RestoreMode::Exact,
    )
    .expect("restores")
    .world;
    for world in [&mut w, &mut back] {
        run(world, 200);
        let tags: Vec<_> = world
            .created_objects()
            .iter()
            .map(|r| world.descriptor_of(r.id).expect("descriptor").tag.clone())
            .collect();
        assert_eq!(tags, vec![Some("T_LAST_PLACE".to_owned()); 2]);
    }
}

/// A placeable a script creates starts in its template's `AnimationState`, as
/// one the area places does: a scripted kill that
/// replaces a creature with a destroyed body placeable shows it lying dead,
/// not in the ordinary state a creature body has no clip for.
#[test]
fn a_created_placeable_starts_in_its_templates_animation_state() {
    for (state, open, kept, is_open) in [
        (3, None, 3, false),
        (4, None, 4, false),
        (1, None, 1, true),
        (2, None, 0, false),
        (0, None, 0, false),
        (3, Some(1), 0, true),
    ] {
        let mut m = module();
        let base = m.current("syn_p.utp").expect("template");
        m.file("syn_body.utp", base);
        m.set(
            "syn_body.utp",
            "TemplateResRef",
            Value::ResRef(cotoroid_formats::gff::ResRef::new("syn_body")),
        );
        m.set("syn_body.utp", "AnimationState", Value::Byte(state));
        if let Some(open) = open {
            m.set("syn_body.utp", "Open", Value::Byte(open));
        }
        let loaded = run_script(
            m,
            vec![mark(create(PLACEABLE, "syn_body", (1.5, 2.5, 0.0)), 1)],
            2,
        );
        let w = &loaded.world;
        let made = w.created_objects();
        assert_eq!(made.len(), 1, "{state} {open:?}");
        let id = made[0].id;
        assert_eq!(w.placeable_animation_state(id), kept, "{state} {open:?}");
        assert_eq!(
            w.interactable(id).map(|i| i.open),
            Some(is_open),
            "{state} {open:?}"
        );
        // The area's own placeable keeps its content state.
        assert_eq!(w.placeable_animation_state(EntityId::new(h::PLC, 0)), 0);
    }
}

#[test]
fn unknown_items_stores_and_unknown_templates_make_nothing_and_are_counted() {
    let mut m = module();
    let (loaded, numbers) = probe(
        &mut m,
        vec![
            call(
                "GetIsObjectValid",
                vec![create(ITEM, "syn_item", (2.0, 1.0, 0.0))],
            ),
            call(
                "GetIsObjectValid",
                vec![create(STORE, "syn_m", (2.0, 1.0, 0.0))],
            ),
            call(
                "GetIsObjectValid",
                vec![create(CREATURE, "not_a_template", (2.0, 1.0, 0.0))],
            ),
            call(
                "GetIsObjectValid",
                vec![create(CREATURE, "syn_p", (2.0, 1.0, 0.0))],
            ),
            call("GetIsObjectValid", vec![create(999, "x", (2.0, 1.0, 0.0))]),
            call(
                "GetIsObjectValid",
                vec![call(
                    "CreateObject",
                    vec![
                        E::I(CREATURE),
                        s("syn_c"),
                        call("GetLocation", vec![E::Invalid]),
                        E::I(0),
                    ],
                )],
            ),
        ],
    );
    assert_eq!(numbers, vec![0, 0, 0, 0, 0, 0]);
    let stats = loaded.world.objects_stats();
    assert_eq!(stats.create_calls, 6);
    assert!(loaded.world.created_objects().is_empty());
    // The synthetic module has no item template of that name.
    assert_eq!(stats.refused["not_in_catalog:syn_item"], 1);
    // A location that is not valid is its own reason, not a type.
    assert_eq!(stats.refused["invalid_location"], 1);
    assert_eq!(stats.refused["store"], 1);
    assert_eq!(stats.refused["not_in_catalog:not_a_template"], 1);
    assert_eq!(stats.refused["not_in_catalog:syn_p"], 1);
    assert_eq!(stats.refused["unsupported_type"], 1);
    // Nothing changed in the world.
    assert_eq!(
        entity_count(&loaded.world),
        entity_count(&load(&module()).world)
    );
}

#[test]
fn a_template_chosen_at_run_time_is_found_through_its_string_constant() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script(
        "t_make",
        vec![
            St::Local(s("t_new")),
            mark(
                call(
                    "CreateObject",
                    vec![E::I(CREATURE), E::Var(0), loc(2.0, 1.0, 0.0), E::I(0)],
                ),
                1,
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let report = &loaded.report.scripts.spawn;
    assert_eq!(report.sites, 1);
    assert_eq!(report.sites_computed, 1);
    assert_eq!(report.probe_hits, 1);
    assert_eq!(loaded.world.created_objects().len(), 1);
}

#[test]
fn a_template_built_from_a_prefix_and_a_number_is_found_by_its_prefix() {
    let mut m = module();
    template(&mut m, "t_hound2", "T_HOUND2");
    m.script(
        "t_make",
        vec![mark(
            call(
                "CreateObject",
                vec![
                    E::I(CREATURE),
                    E::AddS(
                        Box::new(s("t_hound")),
                        Box::new(call("IntToString", vec![E::I(2)])),
                    ),
                    loc(2.0, 1.0, 0.0),
                    E::I(0),
                ],
            ),
            1,
        )],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let report = &loaded.report.scripts.spawn;
    assert_eq!(report.sites_computed, 1);
    assert_eq!(report.prefix_hits, 1);
    let made = loaded.world.created_objects();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].template, "t_hound2");
    assert!(loaded.world.objects_stats().refused.is_empty());
}

/// A template name built as `"prefix_" + name + "_suffix"`, the name held in
/// a variable (a party member's tag, say): found through the program's own
/// constants, so its `CreateObject` makes the creature. Without the affix
/// probe it was refused `not_in_catalog`.
#[test]
fn a_template_built_from_a_prefix_a_name_and_a_suffix_is_found() {
    let mut m = module();
    template(&mut m, "t_bob_st", "T_BOB_ST");
    template(&mut m, "t_ann_st", "T_ANN_ST");
    m.script(
        "t_make",
        vec![
            St::Local(s("Bob")),
            mark(
                call(
                    "CreateObject",
                    vec![
                        E::I(CREATURE),
                        E::AddS(
                            Box::new(E::AddS(Box::new(s("t_")), Box::new(E::Var(0)))),
                            Box::new(s("_st")),
                        ),
                        loc(2.0, 1.0, 0.0),
                        E::I(0),
                    ],
                ),
                1,
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let report = &loaded.report.scripts.spawn;
    assert_eq!(report.sites_computed, 1);
    assert_eq!(report.affix_hits, 1, "only the name the program holds");
    let made = loaded.world.created_objects();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].template, "t_bob_st");
    assert!(loaded.world.objects_stats().refused.is_empty());
}

/// ADR-0012 amendment 30: the front of the name is known only at run time
/// (the tag of an object), its ending is a constant of the program.
#[test]
fn a_template_named_by_an_objects_tag_and_a_suffix_is_found() {
    let mut m = module();
    template(&mut m, "t_ann_st", "T_ANN_ST");
    template(&mut m, "t_ann_sx", "T_ANN_SX");
    m.script(
        "t_make",
        vec![
            St::Local(E::I(0)),
            mark(
                call(
                    "CreateObject",
                    vec![
                        E::I(CREATURE),
                        E::AddS(
                            Box::new(call("GetTag", vec![E::Invalid])),
                            Box::new(s("_st")),
                        ),
                        loc(2.0, 1.0, 0.0),
                        E::I(0),
                    ],
                ),
                1,
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    assert_eq!(loaded.report.scripts.spawn.suffix_hits, 1);
    let catalog: Vec<&str> = loaded
        .world
        .spawn_catalog()
        .templates()
        .map(|(_, n)| n)
        .collect();
    assert!(catalog.contains(&"t_ann_st"));
    assert!(!catalog.contains(&"t_ann_sx"));
}

#[test]
fn a_constant_that_is_a_template_is_not_also_probed_as_a_prefix() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    template(&mut m, "t_new1", "T_NEW1");
    m.script(
        "t_make",
        vec![
            St::Local(s("t_new")),
            d(
                "CreateObject",
                vec![E::I(CREATURE), E::Var(0), loc(2.0, 1.0, 0.0), E::I(0)],
            ),
        ],
    );
    m.on_module_load("t_make");
    let loaded = load(&m);
    let report = &loaded.report.scripts.spawn;
    assert_eq!(report.probe_hits, 1);
    assert_eq!(report.prefix_hits, 0);
}

#[test]
fn the_appear_animation_flag_is_counted() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    let loaded = run_script(
        m,
        vec![d(
            "CreateObject",
            vec![E::I(CREATURE), s("t_new"), loc(2.0, 1.0, 0.0), E::I(1)],
        )],
        2,
    );
    assert_eq!(loaded.world.objects_stats().appear_animation_ignored, 1);
}

#[test]
fn the_catalog_is_built_at_load_and_the_load_report_counts_it() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script(
        "t_make",
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1)],
    );
    m.on_module_load("t_make");
    let loaded = load(&m);
    assert_eq!(loaded.world.spawn_catalog().len(), 1);
    assert_eq!(loaded.report.objects.prepared, 1);
    let spawn = &loaded.report.scripts.spawn;
    assert_eq!(
        (spawn.sites, spawn.sites_constant, spawn.templates),
        (1, 1, 1)
    );
    // The catalog says what it holds.
    let names: Vec<_> = loaded.world.spawn_catalog().templates().collect();
    assert_eq!(names, vec![(EntityKind::Creature, "t_new")]);
}

#[test]
fn creation_is_deterministic_and_the_records_round_trip_through_serde() {
    let build = || {
        let mut m = module();
        template(&mut m, "t_new", "T_NEW");
        m.script(
            "t_make",
            vec![
                mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1),
                mark(create(CREATURE, "t_new", (2.5, 1.0, 0.0)), 2),
            ],
        );
        m.on_module_load("t_make");
        m
    };
    let hash_of = |m: &TestModule| {
        let mut loaded = load(m);
        let mut events = Vec::new();
        for _ in 0..50 {
            events.extend(loaded.world.step(&[]).0);
        }
        (
            determinism_hash(&events, &loaded.world.snapshot()).expect("hash"),
            loaded,
        )
    };
    let m = build();
    let (h1, a) = hash_of(&m);
    let (h2, _) = hash_of(&m);
    assert_eq!(h1, h2);

    let records = a.world.created_objects().to_vec();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].id.index, records[0].id.index + 1);
    let json = serde_json::to_string(&records).expect("serialises");
    let back: Vec<CreatedRecord> = serde_json::from_str(&json).expect("reads");
    assert_eq!(back, records);

    // A fresh module plus the records gives the same entities at the same
    // handles; nothing is announced and no job is queued.
    let mut fresh = load(&m);
    let queued = fresh.world.scripts().unwrap().queue.len();
    assert_eq!(fresh.world.restore_created(&back), 2);
    assert_eq!(fresh.world.scripts().unwrap().queue.len(), queued);
    for r in &records {
        assert!(fresh.world.contains(r.id));
        assert_eq!(
            fresh.world.placement(r.id).map(|p| p.0),
            a.world.placement(r.id).map(|p| p.0)
        );
    }
    assert_eq!(fresh.world.created_objects(), &records[..]);
    // Restoring twice does not duplicate.
    assert_eq!(fresh.world.restore_created(&back), 0);
}

#[test]
fn a_world_creates_at_most_the_limit() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script(
        "t_make",
        vec![mark(create(CREATURE, "t_new", (2.0, 1.0, 0.0)), 1)],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    run(&mut loaded.world, 1);
    let mut made = loaded.world.created_objects().len();
    let mut refusal = None;
    for _ in 0..cotoroid_core::spawn::MAX_CREATED + 2 {
        match loaded.world.create_object(
            EntityKind::Creature,
            "t_new",
            Position::new(2000, 1000, 0),
            Facing(0),
            None,
        ) {
            Ok(_) => made += 1,
            Err(why) => {
                refusal = Some(why);
                break;
            }
        }
    }
    assert_eq!(made, cotoroid_core::spawn::MAX_CREATED);
    assert_eq!(refusal, Some(cotoroid_core::CreateRefusal::LimitReached));
}

#[test]
fn a_creature_made_by_a_creature_names_it_as_the_creator() {
    let mut m = module();
    template(&mut m, "t_new", "T_NEW");
    m.script(
        "t_make",
        vec![d(
            "AssignCommand",
            vec![
                call("GetObjectByTag", vec![s("SYN_CREATURE")]),
                act(vec![d(
                    "CreateObject",
                    vec![E::I(CREATURE), s("t_new"), loc(2.0, 1.0, 0.0), E::I(0)],
                )]),
            ],
        )],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    let creator = events.iter().find_map(|e| match e {
        CoreEvent::ObjectCreated { creator, .. } => Some(*creator),
        _ => None,
    });
    assert_eq!(creator, Some(Some(EntityId::new(h::CREATURE, 0))));
}

// ---- ApplyEffectAtLocation ------------------------------------------------------

fn presentation(events: &[CoreEvent]) -> Vec<PresentationChange> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { change, .. } => Some(change.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_visual_effect_at_a_location_is_a_presentation_event() {
    let mut m = module();
    let vfx = |n: i32| call("EffectVisualEffect", vec![E::I(n)]);
    m.script(
        "t_make",
        vec![
            // instant
            d(
                "ApplyEffectAtLocation",
                vec![E::I(0), vfx(1019), loc(1.0, 2.0, 0.0)],
            ),
            // temporary, 2 s
            d(
                "ApplyEffectAtLocation",
                vec![E::I(1), vfx(1020), loc(3.0, 4.0, 0.0), E::F(2.0)],
            ),
            // permanent, linked with a damage effect that does nothing here
            d(
                "ApplyEffectAtLocation",
                vec![
                    E::I(2),
                    call(
                        "EffectLinkEffects",
                        vec![vfx(1021), call("EffectDeath", vec![])],
                    ),
                    loc(5.0, 1.0, 0.0),
                ],
            ),
            // not visual at all
            d(
                "ApplyEffectAtLocation",
                vec![E::I(0), call("EffectDeath", vec![]), loc(1.0, 1.0, 0.0)],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    let seen = presentation(&events);
    let at = |x: i64, y: i64| Position::new(x, y, 0);
    assert_eq!(
        seen,
        vec![
            PresentationChange::VisualEffectAtLocation {
                effect: 1019,
                position: at(1000, 2000),
                permanent: false,
                ticks: 0,
                spell: None,
                creator: None
            },
            PresentationChange::VisualEffectAtLocation {
                effect: 1020,
                position: at(3000, 4000),
                permanent: false,
                ticks: 120,
                spell: None,
                creator: None
            },
            PresentationChange::VisualEffectAtLocation {
                effect: 1021,
                position: at(5000, 1000),
                permanent: true,
                ticks: 0,
                spell: None,
                creator: None
            },
        ]
    );
    let stats = loaded.world.objects_stats();
    assert_eq!(stats.effect_at_location_calls, 4);
    assert_eq!(stats.visual_effects, 3);
    // The damage effect has nothing to act on at a place: counted by name.
    assert_eq!(stats.effect_at_location_other["EffectDeath"], 2);
}

// ---- GivePlotXP -------------------------------------------------------------------

fn plot_module() -> TestModule {
    let mut m = module();
    m.file(
        "plot.2da",
        twoda(
            &["xp", "label"],
            &[
                &["300", "Plot_A"],
                &["1000", "plot_b"],
                &["notanumber", "plot_c"],
            ],
        ),
    );
    m
}

#[test]
fn plot_experience_is_a_percentage_of_the_table_row_for_the_party() {
    let mut m = plot_module();
    m.script(
        "t_make",
        vec![
            d("GivePlotXP", vec![s("PLOT_A"), E::I(50)]),
            d("GivePlotXP", vec![s("plot_b"), E::I(25)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(0)]),
            d("GivePlotXP", vec![s("no_such_plot"), E::I(100)]),
            d("GivePlotXP", vec![s("plot_c"), E::I(100)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(-5)]),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    let w = &loaded.world;
    let player = EntityId::new(h::PLAYER, 0);
    // 300 * 50 % + 1000 * 25 % = 150 + 250.
    assert_eq!(w.sheet(player).expect("sheet").progression.experience, 400);
    let changes: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged { change, .. } => Some(*change),
            _ => None,
        })
        .collect();
    assert_eq!(changes, vec![150, 250]);
    let stats = w.objects_stats();
    assert_eq!(stats.plot_calls, 6);
    assert_eq!(stats.plot_xp_given, 400);
    assert_eq!(stats.plot_unknown["no_such_plot"], 1);
    // A row with no number is not in the table.
    assert_eq!(stats.plot_unknown["plot_c"], 1);
    assert_eq!(w.plot_table().len(), 2);
    assert_eq!(loaded.report.objects.plot_rows, 2);
}

#[test]
fn without_a_plot_table_nothing_is_given_and_the_calls_are_counted() {
    let mut m = module();
    m.script(
        "t_make",
        vec![d("GivePlotXP", vec![s("plot_a"), E::I(100)])],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    loaded.world.step(&[]);
    assert!(loaded.report.objects.plot_table_missing);
    assert_eq!(loaded.world.objects_stats().plot_unknown["plot_a"], 1);
}

#[test]
fn plot_experience_is_deterministic() {
    let build = || {
        let mut m = plot_module();
        m.script(
            "t_make",
            vec![d("GivePlotXP", vec![s("plot_a"), E::I(100)])],
        );
        m.on_module_load("t_make");
        let mut loaded = load(&m);
        let mut events = Vec::new();
        for _ in 0..5 {
            events.extend(loaded.world.step(&[]).0);
        }
        determinism_hash(&events, &loaded.world.snapshot()).expect("hash")
    };
    assert_eq!(build(), build());
}

#[test]
fn a_visual_effect_on_an_object_is_a_presentation_event() {
    let mut m = module();
    let vfx = |n: i32| call("EffectVisualEffect", vec![E::I(n)]);
    let target = || call("GetObjectByTag", vec![s("SYN_CREATURE")]);
    m.script(
        "t_make",
        vec![
            // instant, on a creature of the module
            d("ApplyEffectToObject", vec![E::I(0), vfx(1019), target()]),
            // temporary 2 s on a creature, linked with a death effect: kept as an
            // effect, so its look names it
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(1),
                    call(
                        "EffectLinkEffects",
                        vec![vfx(1020), call("EffectDeath", vec![])],
                    ),
                    target(),
                    E::F(2.0),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    let made = by_tag(&loaded.world, "SYN_CREATURE");
    let seen = presentation(&events);
    let visual = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::EffectApplied {
                effect,
                kind: cotoroid_protocol::EffectKind::Visual,
                ..
            } => Some(*effect),
            _ => None,
        })
        .expect("the timed visual on a creature is kept");
    assert_eq!(
        seen,
        vec![
            PresentationChange::VisualEffectOnObject {
                effect: 1019,
                entity: made,
                permanent: false,
                ticks: 0,
                kept: None,
                spell: None,
                creator: None
            },
            PresentationChange::VisualEffectOnObject {
                effect: 1020,
                entity: made,
                permanent: false,
                ticks: 120,
                kept: Some(visual),
                spell: None,
                creator: None
            },
        ]
    );
}

#[test]
fn plot_experience_floors_to_the_whole_point() {
    let mut m = module();
    m.file("plot.2da", twoda(&["xp", "label"], &[&["250", "plot_a"]]));
    m.script(
        "t_make",
        vec![
            // 250 x 33 / 100 = 82.5 pays 82; 250 x 1 / 100 = 2.5 pays 2;
            // 250 x 125 / 100 = 312.5 pays 312 (over 100 scales).
            d("GivePlotXP", vec![s("plot_a"), E::I(33)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(1)]),
            d("GivePlotXP", vec![s("plot_a"), E::I(125)]),
            // Nothing for 0 per cent.
            d("GivePlotXP", vec![s("plot_a"), E::I(0)]),
        ],
    );
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    let changes: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged { change, .. } => Some(*change),
            _ => None,
        })
        .collect();
    assert_eq!(changes, vec![82, 2, 312]);
}

/// (ADR-0031 amendment 36) A save brought forward finds its `CreateObject`
/// templates again with the current scan: a template the content gained
/// after the save (here a mod adds it; in one real save the scan gained
/// the probe that finds it) is made by a creation still to come. Without
/// the rescan the restored catalog is the saved one and the creation is
/// refused `not_in_catalog`.
#[test]
fn a_save_brought_forward_finds_its_create_object_templates_again() {
    use std::sync::Arc;

    use cotoroid_core::TalkTable;
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, restore_world_with, save_world,
    };
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    use cotoroid_save::native::NativeSave;

    fn talk(text: &str) -> Arc<TalkTable> {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text(text).expect("record"));
        Arc::new(TalkTable::parse(t.to_bytes().expect("tlk bytes")).expect("talk table"))
    }
    let made = |w: &World| {
        w.created_objects()
            .iter()
            .filter(|r| r.template == "t_late")
            .count()
    };
    // The name is built as `"t_" + "late"` a second after the load.
    let mut m = module();
    m.script(
        "t_make",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "CreateObject",
                    vec![
                        E::I(CREATURE),
                        E::AddS(Box::new(s("t_")), Box::new(s("late"))),
                        loc(2.0, 1.0, 0.0),
                        E::I(0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("t_make");
    let mut w = load(&m).world;
    w.attach_talk_table(talk("old words"));
    run(&mut w, 2);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    // The run that was never saved has no such template.
    let mut never_saved = w.clone();
    run(&mut never_saved, 200);
    assert_eq!(made(&never_saved), 0);
    assert_eq!(
        never_saved
            .objects_stats()
            .refused
            .get("not_in_catalog:t_late"),
        Some(&1)
    );

    // The content gains the template; another talk table makes the restore
    // a bring-forward.
    let mut gained = m.clone();
    template(&mut gained, "t_late", "T_LATE");
    let save = NativeSave::parse(&bytes).expect("parses");
    let restored = restore_world_with(
        &save,
        RestoreContext {
            manager: &mut gained.manager(),
            profile: "synthetic",
            talk: Some(talk("new words")),
            module_source: None,
        },
        RestoreMode::BringForward,
    )
    .expect("brought forward");
    assert!(restored.brought_forward.is_some());
    let mut back = restored.world;
    run(&mut back, 200);
    assert_eq!(made(&back), 1, "{:?}", back.objects_stats().refused);
    assert!(back.objects_stats().refused.is_empty());
}

/// (ADR-0031 amendment 37) Asked before a load, a save the exact restore
/// accepts fits exactly, even though bringing it forward would report the
/// template its rescan adds (amendment 36). A real save was offered
/// the bring-forward choice for 49 such additions while it restored exactly.
/// A save the exact restore refuses is still reported with what differs.
#[test]
fn a_save_that_restores_exactly_needs_no_bring_forward() {
    use std::sync::Arc;

    use cotoroid_core::TalkTable;
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, SaveInfo, fit_check, restore_world_with, save_world,
    };
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    use cotoroid_save::native::NativeSave;

    fn talk(text: &str) -> Arc<TalkTable> {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text(text).expect("record"));
        Arc::new(TalkTable::parse(t.to_bytes().expect("tlk bytes")).expect("talk table"))
    }
    // A name only the rescan finds, as in the test above.
    let mut m = module();
    m.script(
        "t_make",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "CreateObject",
                    vec![
                        E::I(CREATURE),
                        E::AddS(Box::new(s("t_")), Box::new(s("late"))),
                        loc(2.0, 1.0, 0.0),
                        E::I(0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("t_make");
    let mut w = load(&m).world;
    w.attach_talk_table(talk("words"));
    run(&mut w, 2);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut gained = m.clone();
    template(&mut gained, "t_late", "T_LATE");
    let ctx = |manager, text: &str| RestoreContext {
        manager,
        profile: "synthetic",
        talk: Some(talk(text)),
        module_source: None,
    };

    let (mut first, mut second, mut third) = (gained.manager(), gained.manager(), gained.manager());
    // Brought forward, the rescan's template is a change.
    let forward = restore_world_with(&save, ctx(&mut first, "words"), RestoreMode::BringForward)
        .expect("brought forward");
    let report = forward.brought_forward.expect("the rescan reports");
    assert_eq!(report.summary(), "1 creature or placeable template");
    // Asked first, it is the exact restore it is.
    assert!(
        fit_check(&save, ctx(&mut second, "words"))
            .expect("fits")
            .is_none()
    );
    // Content the exact restore refuses is reported with what differs.
    let differs = fit_check(&save, ctx(&mut third, "other words"))
        .expect("fits brought forward")
        .expect("differs");
    assert!(
        differs.summary().contains("talk table"),
        "{}",
        differs.summary()
    );
}
