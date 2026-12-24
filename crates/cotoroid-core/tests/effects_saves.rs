// SPDX-License-Identifier: GPL-3.0-or-later

//! Saved effects, feats and skills of an original save (ADR-0026 decision
//! 7, ADR-0021) on a synthetic save of the synthetic module. No game
//! content.

use crate::save_common;

use cotoroid_core::{EffectKind, LoadOptions, load_from_save};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag};
use cotoroid_save::{OriginalSave, SaveImage};

fn feat_entry(n: u16) -> Struct {
    let mut s = Struct::new(1);
    s.push("Feat", Value::Word(n));
    s
}

fn rank_entry(n: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("Rank", Value::Byte(n));
    s
}

fn effect(ty: u32, sub: u32, duration: f32, ints: &[i32]) -> Struct {
    let mut s = Struct::new(2);
    s.push("Type", Value::Dword(ty));
    s.push("SubType", Value::Dword(sub));
    s.push("Duration", Value::Float(duration));
    s.push("SkipOnLoad", Value::Byte(0));
    s.push("CreatorId", Value::Dword(0x7F00_0000));
    s.push("SpellId", Value::Dword(u32::MAX));
    s.push(
        "IntList",
        Value::List(
            ints.iter()
                .map(|v| {
                    let mut e = Struct::new(3);
                    e.push("Value", Value::Int(*v));
                    e
                })
                .collect(),
        ),
    );
    s
}

fn removed(events: &[CoreEvent]) -> Vec<(u64, Tag, EffectEnd)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick, kind, reason, ..
            } => Some((tick.0, *kind, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn saved_effects_feats_and_skills_are_applied_from_a_save() {
    let m = save_common::content();
    let mut state = save_common::module_state(&m, true);
    if let Some(ifo) = state.ifo.as_mut()
        && let Some(f) = ifo
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == "Mod_PlayerList")
        && let Value::List(players) = &mut f.value
        && let Some(p) = players.first_mut()
    {
        p.push(
            "EffectList",
            Value::List(vec![
                // AbilityIncrease Str +2, permanent and magical.
                effect(0x24, 2 | 8, 0.0, &[0, 2]),
                // SetState paralyse, temporary, 1 s left.
                effect(0x08, 1, 1.0, &[5]),
                // From an item: counted.
                effect(0x24, 3, 0.0, &[1, 1]),
                // A type that is not read: counted by number.
                effect(0x02, 2, 0.0, &[7]),
                // A lasting look.
                effect(0x1E, 2, 0.0, &[1007]),
            ]),
        );
        p.push("FeatList", Value::List(vec![feat_entry(2)]));
        p.push("SkillList", Value::List(vec![rank_entry(3)]));
    }
    let dir = tempfile::tempdir().expect("tmp");
    let path = state
        .write_save(&save_common::save(), dir.path())
        .expect("writes");
    let image = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect("image");
    let started = load_from_save(&m.manager(), &image, 0, &LoadOptions::default()).expect("starts");
    let r = &started.report;
    assert_eq!(
        r.rules.effects_applied.get("EffectAbilityIncrease"),
        Some(&1)
    );
    assert_eq!(r.rules.effects_applied.get("EffectParalyze"), Some(&1));
    assert_eq!(r.rules.effects_not_applied.get("equipped"), Some(&1));
    assert_eq!(r.rules.effects_not_applied.get("type_2"), Some(&1));
    assert_eq!(r.not_applied.get("effects.equipped"), Some(&1));
    assert!(!r.not_applied.contains_key("player.effect_list"));
    assert_eq!(r.rules.player_experience, 1234);
    let mut world = started.loaded.world;
    let p = world.player().expect("player");
    assert!(world.has_feat(p, 2));
    assert_eq!(world.sheet(p).expect("sheet").progression.skills, vec![3]);
    let list = world.effects_of(p);
    assert_eq!(list.len(), 3);
    assert_eq!(list[2].kind, EffectKind::Visual { vfx: 1007 });
    assert_eq!(
        (list[0].sub_type, list[0].duration),
        (8, EffectDuration::Permanent)
    );
    assert_eq!(list[1].expires, Some(60));
    let events: Vec<CoreEvent> = (0..60).flat_map(|_| world.step(&[]).0).collect();
    assert_eq!(
        removed(&events),
        vec![(60, Tag::Paralyze, EffectEnd::Expired)]
    );
}

#[test]
fn the_lasting_looks_of_saved_placeables_and_doors_are_applied_to_the_right_ones() {
    let m = save_common::content();
    let mut state = save_common::module_state(&m, true);
    let beam = |ty: u32, skip: u8, from: u32| {
        let mut s = effect(ty, 2 | 8, 0.0, &[609, 2, 0]);
        s.fields.retain(|f| f.label != "SkipOnLoad");
        s.push("SkipOnLoad", Value::Byte(skip));
        let mut object = Struct::new(6);
        object.push("Value", Value::Dword(from));
        s.push("ObjectList", Value::List(vec![object]));
        s
    };
    let mut list = |label: &str, edit: &mut dyn FnMut(&mut Vec<Struct>)| {
        let field = state
            .git
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == label)
            .expect("the list");
        let Value::List(items) = &mut field.value else {
            panic!("{label} is a list");
        };
        edit(items);
    };
    list("Door List", &mut |doors| {
        doors[0].push("ObjectId", Value::Dword(40));
        doors[0].push(
            "EffectList",
            Value::List(vec![effect(0x1E, 1, 2.0, &[1005])]),
        );
    });
    list("Placeable List", &mut |placeables| {
        // The save has one the content lacks, first: the saved order is its own.
        let mut other = placeables[0].clone();
        for f in &mut other.fields {
            if f.label == "Tag" {
                f.value = Value::ExoString("SYN_OTHER".into());
            }
        }
        placeables[0].push("ObjectId", Value::Dword(41));
        placeables[0].push(
            "EffectList",
            Value::List(vec![
                // The beam, and the copy of it that is not to be loaded.
                beam(0x1E, 1, 40),
                beam(0x20, 0, 40),
                // From an object that is not there: counted.
                beam(0x20, 0, 99),
                // Not a look: an object does not take it.
                effect(0x24, 2, 0.0, &[0, 2]),
            ]),
        );
        placeables.insert(0, other);
    });
    let dir = tempfile::tempdir().expect("tmp");
    let path = state
        .write_save(&save_common::save(), dir.path())
        .expect("writes");
    let image = SaveImage::read(&OriginalSave::open(&path).expect("opens")).expect("image");
    let started = load_from_save(&m.manager(), &image, 0, &LoadOptions::default()).expect("starts");
    let r = &started.report;
    let world = started.loaded.world;
    let of = |tag: &str| {
        world
            .module_view()
            .expect("view")
            .entities
            .iter()
            .find(|d| {
                d.tag
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(tag))
            })
            .expect("entity")
            .id
    };
    let (door, placeable, other) = (of("SYN_DOOR"), of("SYN_PLC"), of("SYN_OTHER"));
    assert!(
        world.effects_of(other).is_empty(),
        "matched by the saved order"
    );
    let kinds: Vec<EffectKind> = world.effects_of(placeable).iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![EffectKind::Beam {
            vfx: 609,
            effector: door,
            body_part: 2,
            miss: false
        }]
    );
    let on_door = world.effects_of(door);
    assert_eq!(on_door.len(), 1);
    assert_eq!(on_door[0].kind, EffectKind::Visual { vfx: 1005 });
    assert_eq!(on_door[0].expires, Some(120));
    assert_eq!(r.rules.effects_not_applied.get("skip_on_load"), Some(&1));
    assert_eq!(
        r.rules.effects_not_applied.get("beam_no_effector"),
        Some(&1)
    );
    assert_eq!(r.not_applied.get("effects.not_a_creature"), Some(&1));
    assert_eq!(world.snapshot().presentation.kept_visuals.len(), 2);
}
