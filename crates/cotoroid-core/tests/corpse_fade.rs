// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Bodies that fade (ADR-0025 amendment 6, `specs/items.md` section 13,
//! amendment 18) on the synthetic module: the
//! removal 60 s after the death (or after
//! the death animation, a `destroyobjectdelay` row too), the
//! bag that holds the pack, the body
//! that stays (marked not destroyable, or a body-bag row with the corpse
//! flag), a body that is raised or whose conversation is running, a save
//! made while a fade is pending, and determinism. Nothing here comes from
//! game content.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::corpse::CORPSE_REMOVAL_TICKS;

/// Ticks that cover the death, the death animation, the longest removal and a
/// margin.
const SPAN: u64 = CORPSE_REMOVAL_TICKS + 420;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, EntityKind, PresentationChange};
use cotoroid_save::native::NativeSave;

use interact_common::*;
use items_common::*;
use scripts_common::{E, St, TestModule, act, call, d, tag};

/// The items module with the creature killed by an `EffectDeath` at the
/// module load, and `tables` giving its appearance a body-bag row.
fn killing(tables: Option<Bag>) -> TestModule {
    killing_and(tables, Vec::new())
}

/// [`killing`] with more statements in the same module-load script.
fn killing_and(tables: Option<Bag>, extra: Vec<St>) -> TestModule {
    let mut m = items_module();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, cotoroid_formats::gff::Value::Short(10));
    }
    let mut body = vec![d(
        "ApplyEffectToObject",
        vec![E::I(0), call("EffectDeath", vec![]), tag("SYN_CREATURE")],
    )];
    body.extend(extra);
    m.script("t_kill", body);
    m.on_module_load("t_kill");
    if let Some(bag) = tables {
        add_tables(&mut m, bag);
    }
    m
}

/// What the synthetic `bodybag.2da` row of appearance 0 says.
#[derive(Clone, Copy)]
enum Bag {
    /// A bag whose appearance is row 0 of `placeables.2da` (`syn_mp`).
    Backpack,
    /// The corpse flag: the body stays.
    CorpseRow,
    /// The default bag row, and the appearance sets `destroyobjectdelay`.
    Delayed,
}

fn add_tables(m: &mut TestModule, bag: Bag) {
    let table = |cols: &[&str], rows: &[&[&str]]| {
        let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
        for r in rows {
            t.push_row(
                r.iter()
                    .map(|c| (*c != "****").then(|| (*c).to_owned()))
                    .collect(),
            );
        }
        t.to_binary().expect("2da")
    };
    let (row, delayed) = match bag {
        Bag::Backpack => ("1", "****"),
        Bag::CorpseRow => ("2", "****"),
        Bag::Delayed => ("0", "1"),
    };
    m.file(
        "appearance.2da",
        table(
            &[
                "label",
                "modeltype",
                "race",
                "modela",
                "body_bag",
                "destroyobjectdelay",
            ],
            &[&["syn", "F", "syn_mc", "****", row, delayed]],
        ),
    );
    m.file(
        "bodybag.2da",
        table(
            &["label", "name", "appearance", "corpse"],
            &[
                &["default", "38151", "****", "0"],
                &["Backpack", "38151", "0", "0"],
                &["Corpse", "38151", "****", "1"],
            ],
        ),
    );
}

fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

/// Steps `n` ticks and returns every event.
fn run_events(w: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(w.step(&[]).0);
    }
    out
}

fn tick_of(events: &[CoreEvent], pick: impl Fn(&CoreEvent) -> Option<u64>) -> Option<u64> {
    events.iter().find_map(pick)
}

fn destroyed_at(events: &[CoreEvent], id: EntityId) -> Option<u64> {
    tick_of(events, |e| match e {
        CoreEvent::EntityDestroyed { tick, entity } if *entity == id => Some(tick.0),
        _ => None,
    })
}

fn died_at(events: &[CoreEvent]) -> Option<u64> {
    tick_of(events, |e| match e {
        CoreEvent::Died { tick, entity, .. } if *entity == creature() => Some(tick.0),
        _ => None,
    })
}

/// The length of the die animation the death announced.
fn die_ticks(events: &[CoreEvent]) -> u64 {
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                ticks: Some(n),
                looping: false,
                ..
            } if *entity == creature() => Some(*n),
            _ => None,
        })
        .expect("a death animation")
}

fn made(events: &[CoreEvent]) -> Vec<(EntityId, EntityKind, Option<String>)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ObjectCreated { descriptor, .. } => {
                Some((descriptor.id, descriptor.kind, descriptor.model.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_body_without_a_pack_is_removed_three_seconds_after_death() {
    let mut m = killing(None);
    m.set(
        "syn_c.utc",
        "ItemList",
        cotoroid_formats::gff::Value::List(vec![]),
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    let died = died_at(&events).expect("the creature died");
    let gone = destroyed_at(&events, creature()).expect("the body faded");
    assert_eq!(
        gone,
        died + die_ticks(&events).max(CORPSE_REMOVAL_TICKS),
        "3 s after the death, or the end of the death animation if later"
    );
    assert!(!w.contains(creature()));
    assert!(made(&events).is_empty(), "no pack, no bag");
    let c = w.corpse_stats();
    assert_eq!((c.queued, c.faded, c.bags_made), (1, 1, 0));
}

#[test]
fn until_then_the_body_lies_and_can_still_be_looted() {
    let m = killing(None);
    let mut w = load(&m);
    let events = run_events(&mut w, 20);
    assert!(died_at(&events).is_some());
    assert!(w.contains(creature()) && w.is_dead(creature()));
    assert!(
        w.has_remains(creature()),
        "ADR-0025 amendment 4 still holds while it lies"
    );
}

#[test]
fn a_body_with_a_pack_leaves_a_bag_that_holds_it_and_goes_when_emptied() {
    let m = killing(Some(Bag::Backpack));
    let mut w = load(&m);
    let pack = w.inventory_of(creature()).to_vec();
    assert_eq!(pack.len(), 2, "a sword and a medpac");
    let events = run_events(&mut w, SPAN);
    let gone = destroyed_at(&events, creature()).expect("the body faded");
    let bags = made(&events);
    assert_eq!(bags.len(), 1, "one bag");
    let (bag, kind, model) = bags[0].clone();
    assert_eq!(kind, EntityKind::Placeable);
    assert_eq!(
        model.as_deref(),
        Some("syn_mp"),
        "the model of placeables.2da"
    );
    assert!(w.is_floor_item(bag) && w.contains(bag));
    // The bag takes the body's slot with the next generation: no new index,
    // so the handle of every entity made later is what it was without it.
    assert_eq!(bag, EntityId::new(creature().index, 1));
    assert!(!w.contains(creature()), "the body's own handle is stale");
    // The bag appears in the tick the body goes and is where the body lay.
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::ObjectCreated { tick, creator, .. }
            if tick.0 == gone && *creator == Some(creature()))));
    // The removal began 500 ms earlier (the frontend started to fade the
    // body); the bag appears when that time has passed.
    let (begun, hold, _) = fade_out_of(&events, creature()).expect("the fade began");
    assert_eq!(hold, 0);
    assert_eq!(gone, begun + cotoroid_core::corpse::BODY_BAG_DELAY_TICKS);
    assert_eq!(cotoroid_core::corpse::BODY_BAG_DELAY_TICKS, 30, "500 ms");
    // It holds the very items of the pack.
    assert_eq!(w.inventory_of(bag), pack.as_slice());
    let data = w.interactable(bag).unwrap();
    assert!(data.useable && data.has_inventory);
    let c = w.corpse_stats();
    assert_eq!((c.faded, c.bags_made, c.bag_items), (1, 1, 2));
    // Opening it is the existing container path; taking everything empties
    // it, and the floor phase removes it.
    let (first, _) = w.step(&[cmd(1, interact(bag, cotoroid_protocol::QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    let _ = until_outcome(&mut w, action, 3_000);
    let (events, _) = w.step(&[cmd(
        2,
        CoreCommand::TakeAll {
            actor: player(),
            container: bag,
        },
    )]);
    let later = run_events(&mut w, 2);
    assert!(
        events
            .iter()
            .chain(later.iter())
            .any(|e| matches!(e, CoreEvent::EntityDestroyed { entity, .. } if *entity == bag))
    );
    assert!(!w.contains(bag));
    assert!(
        w.inventory_view(player())
            .iter()
            .any(|i| i.base_item == SWORD)
    );
}

#[test]
fn a_profile_without_the_tables_still_fades_the_body_and_makes_a_bag_with_no_model() {
    let m = killing(None);
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    let bags = made(&events);
    assert_eq!(bags.len(), 1);
    assert_eq!(bags[0].2, None);
    assert!(!w.contains(creature()));
}

#[test]
fn a_creature_marked_not_destroyable_stays() {
    let m = killing_and(
        Some(Bag::Backpack),
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![d("SetIsDestroyable", vec![E::I(0), E::I(0), E::I(0)])]),
            ],
        )],
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    assert!(died_at(&events).is_some());
    assert!(
        w.contains(creature()) && w.is_dead(creature()),
        "the body stays"
    );
    assert!(made(&events).is_empty());
    assert!(
        w.has_remains(creature()),
        "and is still looted as a container"
    );
    assert_eq!(w.corpse_stats().kept_flag, 1);
}

#[test]
fn a_bag_row_with_the_corpse_flag_keeps_the_body() {
    let m = killing(Some(Bag::CorpseRow));
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    assert!(died_at(&events).is_some());
    assert!(w.contains(creature()));
    assert!(made(&events).is_empty());
    assert_eq!(w.corpse_stats().kept_corpse_row, 1);
}

#[test]
fn the_player_and_a_living_creature_are_never_faded() {
    // Nothing dies: no fade is queued.
    let mut w = load(&items_module());
    let events = run_events(&mut w, SPAN);
    assert!(destroyed_at(&events, creature()).is_none());
    assert_eq!(w.corpse_stats().queued, 0);
    // A creature raised before the fade falls due is left alone.
    let m = killing_and(
        None,
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(0),
                        call("EffectResurrection", vec![]),
                        tag("SYN_CREATURE"),
                    ],
                )]),
            ],
        )],
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    assert!(died_at(&events).is_some());
    assert!(!w.is_dead(creature()), "the resurrection took effect");
    assert!(w.contains(creature()), "raised, so not faded");
    assert_eq!(w.corpse_stats().revived, 1);
}

#[test]
fn a_pending_fade_survives_a_cotoroid_save() {
    let m = killing(Some(Bag::Backpack));
    let mut w = load(&m);
    run_events(&mut w, 30);
    assert!(w.is_dead(creature()) && w.contains(creature()));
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
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert!(restored.contains(creature()) && restored.is_dead(creature()));
    let a = run_events(&mut w, SPAN);
    let b = run_events(&mut restored, SPAN);
    assert_eq!(a, b, "the restored world fades the body at the same tick");
    assert!(!restored.contains(creature()));
    assert_eq!(made(&b).len(), 1);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).expect("hash"),
        determinism_hash(&b, &restored.snapshot()).expect("hash")
    );
}

#[test]
fn the_fade_is_deterministic() {
    let m = killing(Some(Bag::Backpack));
    let run = || {
        let mut w = load(&m);
        let ev = run_events(&mut w, SPAN);
        determinism_hash(&ev, &w.snapshot()).expect("hash")
    };
    assert_eq!(run(), run());
}

#[test]
fn a_script_that_destroys_a_body_still_works_and_leaves_no_bag() {
    // DestroyObject on a creature is unchanged (a delayed destroy is a job).
    let m = killing_and(
        Some(Bag::Backpack),
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d("DestroyObject", vec![tag("SYN_CREATURE")])]),
            ],
        )],
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    assert!(destroyed_at(&events, creature()).is_some());
    assert!(made(&events).is_empty(), "the fade finds nothing to fade");
    assert_eq!(w.corpse_stats().skipped_other, 1);
}

/// ADR-0025 amendment 7: a worn droppable item goes into the bag at the fade,
/// and the bag keeps the body's slot index, so no later handle moves.
#[test]
fn a_body_whose_pack_has_no_flagged_entry_fades_without_a_bag() {
    use cotoroid_formats::gff::Value;
    let mut m = killing(Some(Bag::Backpack));
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![entry(0, vec![("InventoryRes", rr("syn_armour"))])]),
    );
    m.set("syn_c.utc", "Equip_ItemList", Value::List(vec![]));
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    assert!(
        made(&events).is_empty(),
        "no bag for a pack it does not give up"
    );
    let c = w.corpse_stats();
    assert_eq!((c.bags_made, c.bag_items), (0, 0));
}

#[test]
fn a_bag_holds_the_flagged_entries_of_the_pack_and_not_the_others() {
    use cotoroid_formats::gff::Value;
    let mut m = killing(Some(Bag::Backpack));
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(vec![
            entry(0, vec![("InventoryRes", rr("syn_armour"))]),
            entry(
                1,
                vec![
                    ("InventoryRes", rr("syn_armour")),
                    ("Dropable", Value::Byte(1)),
                ],
            ),
        ]),
    );
    m.set("syn_c.utc", "Equip_ItemList", Value::List(vec![]));
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    let bag = made(&events);
    assert_eq!(bag.len(), 1, "one bag");
    assert_eq!(
        w.inventory_view(bag[0].0).len(),
        1,
        "only the flagged entry"
    );
    let c = w.corpse_stats();
    assert_eq!((c.bags_made, c.bag_items), (1, 1));
}

#[test]
fn a_body_with_only_a_worn_droppable_item_leaves_a_bag_on_its_own_index() {
    use cotoroid_core::items::slots;
    use cotoroid_formats::gff::Value;
    let mut m = killing(Some(Bag::Backpack));
    m.set("syn_c.utc", "ItemList", Value::List(vec![]));
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![entry(
            slots::flag(slots::BODY),
            vec![
                ("EquippedRes", rr("syn_armour")),
                ("Dropable", Value::Byte(1)),
            ],
        )]),
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    let bag = made(&events);
    assert_eq!(bag.len(), 1, "one bag");
    assert_eq!(bag[0].0.index, creature().index, "on the body's index");
    assert_eq!(w.inventory_view(bag[0].0).len(), 1, "it holds the armour");
    let c = w.corpse_stats();
    assert_eq!((c.bags_made, c.bag_items), (1, 1));
}

/// The `FadeOut` presentation change of `id`: `(tick, hold_ticks, position
/// among the events)`.
fn fade_out_of(events: &[CoreEvent], id: EntityId) -> Option<(u64, u64, usize)> {
    events.iter().enumerate().find_map(|(i, e)| match e {
        CoreEvent::Presentation {
            tick,
            change: PresentationChange::FadeOut { entity, hold_ticks },
        } if *entity == id => Some((tick.0, *hold_ticks, i)),
        _ => None,
    })
}

/// `SetLocalNumber(GetModule(), slot, GetIsObjectValid(GetObjectByTag(
/// "SYN_CREATURE")))` run `seconds` after the module load.
fn probe_valid_at(seconds: f32, slot: i32) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(seconds),
            act(vec![d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(slot),
                    call("GetIsObjectValid", vec![tag("SYN_CREATURE")]),
                ],
            )]),
        ],
    )
}

fn module_number(w: &World, slot: u8) -> i8 {
    let s = w.scripts().expect("scripts");
    s.module.locals.numbers.get(&slot).copied().unwrap_or(0)
}

/// A slain ordinary creature is the real body for 60 s and stops resolving
/// by tag at its removal (ADR-0025 amendment 20; the original's
/// 3 s is not followed: content that waited for it is
/// fixed in Cotoroid Fixes). The body fades at the removal, with no hold.
#[test]
fn a_slain_creature_stops_resolving_by_tag_sixty_seconds_after_death_adr25_a20() {
    let mut m = killing_and(None, vec![probe_valid_at(59.0, 0), probe_valid_at(61.0, 1)]);
    m.set(
        "syn_c.utc",
        "ItemList",
        cotoroid_formats::gff::Value::List(vec![]),
    );
    let mut w = load(&m);
    // KotOR II keeps its dead creatures findable until the body goes
    // (ADR-0025 amendment 32 is KotOR I's).
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    let events = run_events(&mut w, CORPSE_REMOVAL_TICKS + 600);
    let died = died_at(&events).expect("the creature died");
    let gone = destroyed_at(&events, creature()).expect("removed");
    assert!(
        die_ticks(&events) <= CORPSE_REMOVAL_TICKS,
        "the synthetic death animation is shorter than the removal"
    );
    assert_eq!(gone, died + CORPSE_REMOVAL_TICKS, "60 s after the death");
    assert_eq!(module_number(&w, 0), 1, "59 s after: still a valid object");
    assert_eq!(
        module_number(&w, 1),
        0,
        "61 s after: the tag no longer resolves"
    );
    let (at, hold, i) = fade_out_of(&events, creature()).expect("a FadeOut");
    assert_eq!(at, gone);
    assert_eq!(hold, 0, "no hold: the body fades at the removal");
    let destroyed = events
        .iter()
        .position(
            |e| matches!(e, CoreEvent::EntityDestroyed { entity, .. } if *entity == creature()),
        )
        .unwrap();
    assert!(
        i < destroyed,
        "the FadeOut comes before the EntityDestroyed"
    );
}

/// An appearance whose `destroyobjectdelay` is set is an ordinary body: it lies
/// 60 s from the end of its death animation and fades as any other
/// (ADR-0025 amendment 21; the 1 s the row names is not followed).
#[test]
fn an_appearance_with_destroyobjectdelay_lies_as_long_as_any_body() {
    let mut m = killing(Some(Bag::Delayed));
    m.set(
        "syn_c.utc",
        "ItemList",
        cotoroid_formats::gff::Value::List(vec![]),
    );
    let mut w = load(&m);
    let events = run_events(&mut w, SPAN);
    let died = died_at(&events).unwrap();
    let gone = destroyed_at(&events, creature()).expect("removed");
    assert_eq!(gone, died + die_ticks(&events).max(CORPSE_REMOVAL_TICKS));
    assert!(fade_out_of(&events, creature()).is_some());
}

/// `SetLocalNumber(GetModule(), slot, expr)` run `seconds` after the load.
fn probe_at(seconds: f32, slot: i32, expr: E) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(seconds),
            act(vec![d(
                "SetLocalNumber",
                vec![call("GetModule", vec![]), E::I(slot), expr],
            )]),
        ],
    )
}

/// The three script queries that find the creature: by tag, nearest by tag
/// and nearest object or creature to the player (the player's tag is empty).
fn finders() -> [E; 4] {
    let valid = |e: E| call("GetIsObjectValid", vec![e]);
    let player = || tag("");
    [
        valid(tag("SYN_CREATURE")),
        valid(call(
            "GetNearestObjectByTag",
            vec![E::S("SYN_CREATURE".into()), player(), E::I(1)],
        )),
        valid(call("GetNearestObject", vec![E::I(1), player(), E::I(1)])),
        valid(call(
            "GetNearestCreature",
            vec![E::I(-1), E::I(-1), player(), E::I(1)],
        )),
    ]
}

/// Probes of every finder at `seconds`, in module slots from `slot0`.
fn probe_all(seconds: f32, slot0: i32) -> Vec<St> {
    finders()
        .into_iter()
        .zip(slot0..)
        .map(|(e, slot)| probe_at(seconds, slot, e))
        .collect()
}

fn found_by_all(w: &World, slot0: u8) -> Vec<i8> {
    (slot0..slot0 + 4).map(|s| module_number(w, s)).collect()
}

fn no_pack(m: &mut TestModule) {
    m.set(
        "syn_c.utc",
        "ItemList",
        cotoroid_formats::gff::Value::List(vec![]),
    );
}

/// KotOR I: from the original's delay (3 s when the appearance sets none) a
/// dead ordinary creature is not found by a lookup or a nearest query, while
/// the body still lies, is lootable and goes at 60 s (ADR-0025 amendment 32).
#[test]
fn a_dead_creature_is_not_found_by_script_queries_after_the_blank_delay_but_still_lies() {
    let mut extra = probe_all(2.0, 0);
    extra.extend(probe_all(4.0, 4));
    extra.extend(probe_all(59.0, 8));
    let m = killing_and(None, extra);
    let mut w = load(&m);
    let events = run_events(&mut w, 4 * 60 + 5);
    assert_eq!(found_by_all(&w, 0), [1, 1, 1, 1], "2 s: still counted");
    assert_eq!(found_by_all(&w, 4), [0, 0, 0, 0], "4 s: no longer counted");
    assert!(w.contains(creature()) && w.is_dead(creature()));
    assert!(
        w.has_remains(creature()),
        "the body still lies and is lootable"
    );
    let events2 = run_events(&mut w, SPAN);
    assert_eq!(found_by_all(&w, 8), [0, 0, 0, 0], "59 s: still not counted");
    let all: Vec<_> = events.into_iter().chain(events2).collect();
    let died = died_at(&all).unwrap();
    assert_eq!(
        destroyed_at(&all, creature()),
        Some(died + CORPSE_REMOVAL_TICKS + cotoroid_core::corpse::BODY_BAG_DELAY_TICKS),
        "the body is removed at 60 s as before (its bag half a second later)"
    );
}

/// A row that sets `destroyobjectdelay` hides the body from scripts at that
/// many seconds, not at 3.
#[test]
fn a_set_delay_cell_moves_the_moment_scripts_lose_the_body() {
    let mut extra = probe_all(0.5, 0);
    extra.extend(probe_all(2.0, 4));
    let mut m = killing_and(Some(Bag::Delayed), extra);
    no_pack(&mut m);
    let mut w = load(&m);
    run_events(&mut w, 3 * 60);
    assert_eq!(found_by_all(&w, 0), [1, 1, 1, 1], "before the 1 s");
    assert_eq!(found_by_all(&w, 4), [0, 0, 0, 0], "after the 1 s");
    assert!(w.contains(creature()) && w.is_dead(creature()));
}

/// A creature the script marked indestructible, or a plot one, is found for
/// as long as its body lies.
#[test]
fn an_indestructible_dead_creature_is_still_found_by_script_queries() {
    let mut extra = vec![d(
        "AssignCommand",
        vec![
            tag("SYN_CREATURE"),
            act(vec![d("SetIsDestroyable", vec![E::I(0), E::I(0), E::I(0)])]),
        ],
    )];
    extra.extend(probe_all(10.0, 0));
    let m = killing_and(None, extra);
    let mut w = load(&m);
    let events = run_events(&mut w, 11 * 60);
    assert!(died_at(&events).is_some());
    assert_eq!(found_by_all(&w, 0), [1, 1, 1, 1]);
    assert!(!w.body_is_gone_to_scripts(creature()));
}

#[test]
fn a_companion_body_is_still_found_where_an_ordinary_one_is_not() {
    use crate::party_common::{B, C, by_tag, module, obj};
    let mut m = module();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, cotoroid_formats::gff::Value::Short(10));
    }
    let kill = |who: &str| {
        d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), obj(who)],
        )
    };
    m.script("pb_kill", vec![kill(B.0), kill(C.0)])
        .on_module_load("pb_kill");
    let mut w = crate::party_common::load(&m);
    let (b, c) = (by_tag(&w, B.0), by_tag(&w, C.0));
    w.party_add_member(2, b).expect("joins");
    w.party_remove_member(2).expect("leaves");
    crate::party_common::run(&mut w, 600);
    assert!(w.is_dead(b) && w.is_dead(c));
    assert!(!w.body_is_gone_to_scripts(b), "a companion's body is found");
    assert!(w.body_is_gone_to_scripts(c), "an ordinary body is not");
}

/// Plot creatures are never ordinary bodies.
#[test]
fn a_dead_plot_creature_is_still_found_by_script_queries() {
    let mut m = killing_and(None, probe_all(10.0, 0));
    m.set("syn_c.utc", "Plot", cotoroid_formats::gff::Value::Byte(1));
    let mut w = load(&m);
    run_events(&mut w, 11 * 60);
    if w.is_dead(creature()) {
        assert_eq!(found_by_all(&w, 0), [1, 1, 1, 1]);
    }
    assert!(!w.body_is_gone_to_scripts(creature()));
}

/// The body the scripts no longer find keeps its id and its pack: the
/// player can still loot it until the real removal (a script that holds the
/// id keeps a valid object, the handle is the body's own).
#[test]
fn a_body_scripts_no_longer_find_keeps_its_id_and_pack_until_removal() {
    let m = killing_and(None, probe_all(10.0, 0));
    let mut w = load(&m);
    run_events(&mut w, 11 * 60);
    assert_eq!(found_by_all(&w, 0), [0, 0, 0, 0], "queries do not find it");
    assert!(w.body_is_gone_to_scripts(creature()));
    assert!(w.contains(creature()) && w.is_dead(creature()));
    assert!(w.has_remains(creature()), "lootable");
    assert_eq!(w.inventory_of(creature()).len(), 2, "its pack is with it");
    let events = run_events(&mut w, SPAN);
    assert!(
        destroyed_at(&events, creature()).is_some(),
        "removed at 60 s"
    );
}

/// A save made between the delay and the removal keeps the rule.
#[test]
fn a_save_between_the_delay_and_the_removal_keeps_scripts_from_finding_the_body() {
    let mut extra = probe_all(20.0, 0);
    extra.extend(probe_all(4.0, 4));
    let m = killing_and(None, extra);
    let mut w = load(&m);
    run_events(&mut w, 10 * 60);
    assert_eq!(found_by_all(&w, 4), [0, 0, 0, 0]);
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
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert!(restored.contains(creature()) && restored.is_dead(creature()));
    assert!(restored.body_is_gone_to_scripts(creature()));
    run_events(&mut restored, 11 * 60);
    assert_eq!(found_by_all(&restored, 0), [0, 0, 0, 0]);
}

/// KotOR II keeps today's rule: its dead are found until the body goes.
#[test]
fn kotor_two_scripts_still_find_a_dead_creature_until_its_body_goes() {
    let m = killing_and(None, probe_all(20.0, 0));
    let mut w = load(&m);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    run_events(&mut w, 21 * 60);
    assert!(!w.body_is_gone_to_scripts(creature()));
    let n = found_by_all(&w, 0);
    // The nearest-object and nearest-creature queries find the body; the
    // tag lookups too.
    assert_eq!(n, [1, 1, 1, 1]);
}

#[test]
fn a_beam_and_a_disguise_on_a_body_are_saved_and_go_with_it() {
    use cotoroid_core::EffectKind;
    use cotoroid_protocol::EffectDuration;
    let mut m = killing(Some(Bag::Backpack));
    m.script("t_kill", Vec::new());
    let mut w = load(&m);
    run_events(&mut w, 5);
    for kind in [
        EffectKind::Disguise { appearance: 0 },
        EffectKind::Beam {
            vfx: 2026,
            effector: creature(),
            body_part: 0,
            miss: false,
        },
    ] {
        w.test_apply_effect(creature(), kind, EffectDuration::Permanent, 0, None)
            .expect("kept");
    }
    w.test_apply_effect(
        creature(),
        EffectKind::Death,
        EffectDuration::Instant,
        0,
        None,
    );
    run_events(&mut w, 5);
    assert!(w.is_dead(creature()));
    assert_eq!(w.effects_of(creature()).len(), 2);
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
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(restored.effects_of(creature()), w.effects_of(creature()));
    let a = run_events(&mut w, SPAN);
    assert_eq!(a, run_events(&mut restored, SPAN));
    assert!(
        destroyed_at(&a, creature()).is_some(),
        "the body still goes"
    );
    assert!(w.effects_of(creature()).is_empty());
    assert!(w.snapshot().presentation.kept_visuals.is_empty());
}
