// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Objects the module's own script makes at run time (`CreateObject`,
//! ADR-0012 amendment 5, protocol v11) reach the frontend through the
//! stepper: each gets the next entity index and a descriptor, so the scene
//! can draw it (`module.gd` builds a node whenever `entity_count` grows).
//! Synthetic, hand-built content only.

// The core's synthetic script module and statement compiler (test-only,
// hand-built; no game content).
use crate::scripts_common;

use cotoroid_core::determinism_hash;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_godot::stepper::{Stepper, StepperConfig};
use cotoroid_protocol::{CoreEvent, EntityKind};
use scripts_common::{E, TestModule, call, d, s};

const DT: f64 = 1.0 / 60.0;
const CREATURE: i32 = 1;
const WAYPOINT: i32 = 32;
const PLACEABLE: i32 = 64;

fn create(kind: i32, template: &str, at: (f32, f32, f32)) -> E {
    let location = call("Location", vec![E::V(at.0, at.1, at.2), E::F(0.0)]);
    call(
        "CreateObject",
        vec![E::I(kind), s(template), location, E::I(0)],
    )
}

/// On module load: make a creature from a template (a copy of the synthetic
/// creature with its own tag), a placeable and a waypoint.
fn module() -> TestModule {
    let mut m = TestModule::new();
    let base = m.current("syn_c.utc").expect("template");
    m.file("t_new.utc", base);
    m.set(
        "t_new.utc",
        "TemplateResRef",
        Value::ResRef(ResRef::new("t_new")),
    );
    m.set("t_new.utc", "Tag", Value::ExoString("T_NEW".to_owned()));
    m.script(
        "t_make",
        vec![
            d(
                "SetLocalNumber",
                vec![create(CREATURE, "t_new", (2.0, 1.0, 0.0)), E::I(0), E::I(1)],
            ),
            d(
                "SetLocalNumber",
                vec![
                    create(PLACEABLE, "syn_p", (1.5, 2.5, 0.0)),
                    E::I(0),
                    E::I(2),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    create(WAYPOINT, "T_WP_NEW", (3.0, 3.0, 0.0)),
                    E::I(0),
                    E::I(3),
                ],
            ),
        ],
    );
    m.on_module_load("t_make");
    m
}

fn stepper(m: &TestModule) -> Stepper {
    Stepper::with_world(
        m.load(ScriptMode::Strict).world,
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

#[test]
fn a_created_entity_gets_an_index_and_its_descriptor() {
    let mut s = stepper(&module());
    let before = s.entity_count();
    let old_ids: Vec<_> = (0..before).map(|i| s.entity_id(i)).collect();
    assert!(
        (0..before).all(|i| s.entity_descriptor(i).is_some()),
        "module entities have descriptors"
    );

    let mut announced = Vec::new();
    for _ in 0..3 {
        announced.extend(s.advance(DT).events);
    }
    let made: Vec<_> = announced
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ObjectCreated { descriptor, .. } => Some(descriptor.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(made.len(), 3, "a creature, a placeable and a waypoint");

    // Three more indices, at the end, in creation order; the old ones stay.
    assert_eq!(s.entity_count(), before + 3);
    for (i, id) in old_ids.iter().enumerate() {
        assert_eq!(s.entity_id(i), *id, "index {i} still names its entity");
    }
    for (k, descriptor) in made.iter().enumerate() {
        let index = before + k;
        assert_eq!(s.entity_id(index), Some(descriptor.id));
        // The lookup behind `entity_tag`, `entity_model`, `entity_head` and
        // `entity_kind` finds the run-time object, not the module view.
        assert_eq!(s.entity_descriptor(index), Some(descriptor));
        assert_eq!(s.entity_kind(index), Some(descriptor.kind));
        assert!(
            s.module_view()
                .unwrap()
                .entities
                .iter()
                .all(|e| e.id != descriptor.id),
            "the module view does not list it"
        );
        assert!(s.entity_alive(index), "it is in the snapshot");
    }
    let creature = &made[0];
    assert_eq!(creature.kind, EntityKind::Creature);
    assert_eq!(creature.tag.as_deref(), Some("T_NEW"));
    assert_eq!(creature.template.as_deref(), Some("t_new"));
    assert_eq!(creature.git_index, None);
    let view = s.entity_view(before).expect("in the snapshot");
    assert_eq!(view.id, creature.id);
    assert_eq!(view.kind, EntityKind::Creature);
    assert_eq!(made[1].kind, EntityKind::Placeable);
    assert_eq!(made[2].kind, EntityKind::Waypoint);
    assert_eq!(made[2].tag.as_deref(), Some("T_WP_NEW"));

    // Later ticks add nothing.
    for _ in 0..30 {
        s.advance(DT);
    }
    assert_eq!(s.entity_count(), before + 3);
}

#[test]
fn indexing_created_entities_does_not_change_the_hash() {
    let m = module();
    let mut core = m.load(ScriptMode::Strict).world;
    let mut events = Vec::new();
    let mut last = core.snapshot();
    for _ in 0..120 {
        let (e, snap) = core.step(&[]);
        events.extend(e);
        last = snap;
    }
    let expected = determinism_hash(&events, &last).expect("hash");

    let mut s = Stepper::with_world(
        m.load(ScriptMode::Strict).world,
        StepperConfig {
            record: true,
            tick_limit: Some(120),
            ..StepperConfig::new(0)
        },
    );
    while s.tick().0 < 120 {
        s.advance(DT);
    }
    assert_eq!(s.determinism_hash().expect("hash"), Some(expected));
    assert!(s.entity_count() > 3);
}

/// A world restored from a Cotoroid save (ADR-0031) already holds the
/// objects the core made at run time, and no `ObjectCreated` event will
/// announce them: the stepper over it gives them the same indices the
/// stepper that watched them being made gave.
#[test]
fn a_stepper_over_a_restored_world_indexes_the_objects_made_before_the_save() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    let m = module();
    let mut watched = stepper(&m);
    for _ in 0..30 {
        watched.advance(DT);
    }
    assert_eq!(
        watched.entity_count(),
        watched.module_view().unwrap().entities.len() + 3,
        "the module's entities and three more"
    );
    let mut core = m.load(ScriptMode::Strict).world;
    for _ in 0..watched.tick().0 {
        core.step(&[]);
    }
    assert_eq!(core.created_descriptors().len(), 3);

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let save = save_world(&core, &info).expect("saves");
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores");
    let s = Stepper::with_world(restored.world, StepperConfig::new(0));
    assert_eq!(s.entity_count(), watched.entity_count());
    for i in 0..watched.entity_count() {
        assert_eq!(s.entity_id(i), watched.entity_id(i), "index {i}");
        assert_eq!(s.entity_descriptor(i), watched.entity_descriptor(i));
        assert_eq!(s.entity_kind(i), watched.entity_kind(i));
    }
}
