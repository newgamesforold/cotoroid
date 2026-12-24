// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Saber throw (required lightsaber, 3.0 s caster marker,
//! chained extra targets within 5 m) and the cast timeline. Synthetic module, tables and scripts.

use crate::combat_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_protocol::{CoreEvent, EffectDuration, EffectKind as Tag, EntityId};

use combat_common::{creature, idle, load};
use items_common::{baseitems_table, equip_entry, items_module, set_itemtypes, tag_of, uti};
use scripts_common::{E, St, TestModule, act, call, d, tag};

const SABER: i32 = 8;
const NOT_A_SABER: i32 = 1;

fn spells_2da() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "catchanim",
            "castanim",
            "conjanim",
            "hostilesetting",
            "inate",
        ],
        &[&[
            "Saber", "60", "0", "****", "1", "ip0", "0x1101", "2", "L", "syn_imp", "560", "1940",
            "500", "CATCH", "throw", "throw", "1", "2",
        ]],
    )
    .to_binary()
    .unwrap()
}

fn add_creature(m: &mut TestModule, tag: &str, at: [f32; 3]) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut g = Gff::parse(&m.current(&name).unwrap()).unwrap();
    let mut c = Struct::new(0);
    c.push("TemplateResRef", Value::ResRef(ResRef::new("syn_c")));
    c.push("Tag", Value::ExoString(tag.to_owned()));
    c.push("XOrientation", Value::Float(0.0));
    c.push("YOrientation", Value::Float(1.0));
    c.push("XPosition", Value::Float(at[0]));
    c.push("YPosition", Value::Float(at[1]));
    c.push("ZPosition", Value::Float(at[2]));
    let list = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .unwrap();
    match &mut list.value {
        Value::List(items) => items.push(c),
        _ => panic!("not a list"),
    }
    m.file(&name, g.to_bytes().unwrap());
}

/// The impact script: the thrower applies a 3 s `EffectLightsaberThrow` of
/// the three tags to itself.
fn impact(targets: [&str; 3]) -> Vec<St> {
    vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(1),
            call(
                "EffectLightsaberThrow",
                vec![tag(targets[0]), tag(targets[1]), tag(targets[2]), E::I(0)],
            ),
            E::SelfObj,
            E::F(3.0),
        ],
    )]
}

/// The creature holds `held` and throws at `TP`; `extras` are added
/// creatures (tag, metres); the script names `targets`.
fn world(held: i32, extras: &[(&str, [f32; 3])], targets: [&str; 3]) -> World {
    let mut m = items_module();
    let mut table = baseitems_table();
    for label in ["syn_a", "syn_b", "syn_saber"] {
        let cells = [label, "0x10", "1", "0", "1", "8", "2", "2", "1"];
        table.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
    }
    set_itemtypes(&mut table, &[(8, 41)]);
    m.file("baseitems.2da", table.to_binary().unwrap());
    m.file(
        "syn_held.uti",
        uti(
            "syn_held",
            vec![("BaseItem", Value::Int(held)), ("Tag", tag_of("syn_held"))],
        ),
    );
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![equip_entry(
            slots::flag(slots::RIGHT_WEAPON),
            "syn_held",
        )]),
    );
    for field in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", field, Value::Short(20));
    }
    m.file("repute.2da", combat_common::repute());
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    m.file("spells.2da", spells_2da());
    m.script("syn_imp", impact(targets));
    for (t, at) in extras {
        add_creature(&mut m, t, *at);
    }
    m.script(
        "syn_pw_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d(
                    "ActionCastSpellAtObject",
                    vec![
                        E::I(0),
                        tag("TP"),
                        E::I(0),
                        E::I(0),
                        E::I(0),
                        E::I(0),
                        E::I(0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_pw_load");
    load(&m, 0)
}

fn by_tag(w: &World, t: &str) -> EntityId {
    *w.scripts()
        .unwrap()
        .tags
        .get(&t.to_ascii_lowercase())
        .and_then(|l| l.first())
        .unwrap()
}

fn idx(w: &World, t: &str) -> i32 {
    i32::try_from(by_tag(w, t).index).unwrap()
}

const NEAR: [(&str, [f32; 3]); 4] = [
    ("TP", [1.5, 1.5, 0.0]),
    ("TA", [2.0, 2.5, 0.0]),
    ("TB", [3.0, 1.0, 0.0]),
    ("TF", [9.5, 1.5, 0.0]),
];

/// (duration, values) of every `EffectApplied` saber-throw event on `who`.
fn throws(events: &[CoreEvent], who: EntityId) -> Vec<(EffectDuration, Vec<i32>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectApplied {
                target,
                kind: Tag::LightsaberThrow,
                duration,
                values,
                ..
            } if *target == who => Some((*duration, values.clone())),
            _ => None,
        })
        .collect()
}

fn started(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::CastStarted { .. }))
        .count()
}

#[test]
fn extra_targets_within_five_metres_are_hit() {
    let mut w = world(SABER, &NEAR, ["TP", "TA", "TB"]);
    let ev = idle(&mut w, 120);
    assert_eq!(started(&ev), 1);
    let instant: Vec<_> = throws(&ev, creature())
        .into_iter()
        .filter(|(d, _)| *d == EffectDuration::Instant)
        .collect();
    assert_eq!(
        instant,
        vec![(
            EffectDuration::Instant,
            vec![idx(&w, "TP"), idx(&w, "TA"), idx(&w, "TB"), 0]
        )]
    );
}

#[test]
fn a_chain_target_beyond_five_metres_is_dropped() {
    let mut w = world(SABER, &NEAR, ["TP", "TA", "TF"]);
    let ev = idle(&mut w, 120);
    let instant: Vec<_> = throws(&ev, creature())
        .into_iter()
        .filter(|(d, _)| *d == EffectDuration::Instant)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(instant, vec![vec![idx(&w, "TP"), idx(&w, "TA"), -1, 0]]);
}

#[test]
fn the_thrower_and_a_repeat_are_not_chain_targets() {
    let mut w = world(SABER, &NEAR, ["TP", "TP", "SYN_CREATURE"]);
    let ev = idle(&mut w, 120);
    let instant: Vec<_> = throws(&ev, creature())
        .into_iter()
        .filter(|(d, _)| *d == EffectDuration::Instant)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(instant, vec![vec![idx(&w, "TP"), -1, -1, 0]]);
}

#[test]
fn no_throw_without_a_lightsaber() {
    let mut w = world(NOT_A_SABER, &NEAR, ["TP", "TA", "TB"]);
    let ev = idle(&mut w, 240);
    assert_eq!(started(&ev), 0);
    assert!(throws(&ev, creature()).is_empty());
    assert!(w.effects_of(creature()).is_empty());
}

#[test]
fn the_caster_wears_a_three_second_marker() {
    let mut w = world(SABER, &NEAR, ["TP", "TA", "TB"]);
    let ev = idle(&mut w, 60);
    let marker: Vec<_> = throws(&ev, creature())
        .into_iter()
        .filter(|(d, _)| *d == EffectDuration::Temporary)
        .collect();
    assert!(marker.is_empty() || marker.iter().all(|(_, v)| v[..3] == [-1, -1, -1]));
    let kept = w
        .effects_of(creature())
        .iter()
        .filter(|e| e.kind.tag() == Tag::LightsaberThrow)
        .count();
    assert_eq!(kept, 1, "the marker is kept");
    idle(&mut w, 200);
    assert!(
        w.effects_of(creature())
            .iter()
            .all(|e| e.kind.tag() != Tag::LightsaberThrow),
        "gone after 3 s"
    );
}

// ---- the cast timeline --------------------------------------------

#[test]
fn the_saber_throw_clock_is_560_1940_500() {
    let mut w = world(SABER, &NEAR, ["TP", "TA", "TB"]);
    let ev = idle(&mut w, 200);
    let (start, impact, end) = ev
        .iter()
        .find_map(|e| match e {
            CoreEvent::CastStarted {
                tick,
                impact_tick,
                end_tick,
                ..
            } => Some((tick.0, impact_tick.0, end_tick.0)),
            _ => None,
        })
        .expect("started");
    // Gather 560 ms = 34 ticks; delivery follows it; the action lasts 3 s.
    assert_eq!(impact - start, 35);
    assert_eq!(end - start, 179);
}

#[test]
fn delivery_does_not_wait_for_a_release_pose() {
    // The model has none of the cast clips: no pose is requested, and the
    // power still takes effect at the end of gather.
    let mut w = world(SABER, &NEAR, ["TP", "TA", "TB"]);
    let ev = idle(&mut w, 200);
    let completed = ev
        .iter()
        .filter(|e| matches!(e, CoreEvent::CastCompleted { .. }))
        .count();
    assert_eq!(completed, 1);
}
