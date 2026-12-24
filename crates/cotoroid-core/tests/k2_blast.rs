// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Blasting a lock open with a mine in KotOR II (ADR-0030 amendment 27,
//! lock grades) on the synthetic combat module with a synthetic
//! `traps.2da` whose row numbers are those of the game's mine kinds.

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    ItemProp, LoadOptions, PlayerSpec, World, determinism_hash, load_module_with_player,
};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, Difficulty, EntityId, ExtraAction, ItemId, LockRefusal,
    ObjectAction, Query, QueryResult, QueueMode, RejectReason, ScriptHook, ScriptSource,
    SkillEffect, TrapRefusal, UnlockMethod,
};
use cotoroid_resources::{GameId, ResourceManager};
use cotoroid_save::native::NativeSave;

use crate::combat_common::{cmd, creature, player};
use crate::interact_common::{door, move_object, plc};
use crate::scripts_common::{E, TestModule, call, d};
use crate::traps::{DEMOLITIONS, TRAP_KIT, TRAP_PROP, skills_2da};
use crate::use_common::{
    hp, locked_container, locked_door, module, rejected, run, script_runs, send,
};

/// Rows of the game's table: a flash mine and fragmentation mines.
const FLASH: i32 = 2;
const MINOR: i32 = 3;
const AVERAGE: i32 = 4;
const DEADLY: i32 = 5;
const DEVASTATING: i32 = 20;

/// 27 rows: `setdc` 10, the deadly ones 25 and the devastating one 60.
fn traps_2da() -> Vec<u8> {
    let rows: Vec<Vec<String>> = (0..27)
        .map(|row| {
            let dc = match row {
                DEADLY | FLASH => "25",
                DEVASTATING => "60",
                _ => "10",
            };
            [
                "T", "syn_mine", dc, "5", "5", "1", "****", "****", "1", "v_mine", "****",
            ]
            .iter()
            .map(|v| (*v).to_owned())
            .collect()
        })
        .collect();
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let rows: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "trapscript",
            "setdc",
            "detectdcmod",
            "disarmdcmod",
            "trapname",
            "resref",
            "iconresref",
            "name",
            "model",
            "explosionsound",
        ],
        &rows,
    )
    .to_binary()
    .expect("2da")
}

/// A locked door and a locked container of grade 4 with the difficulty `own`.
fn content(own: u8) -> TestModule {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, 40.0, 40.0);
    m.file("skills.2da", skills_2da());
    m.file("traps.2da", traps_2da());
    m.script(
        "syn_mine",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(9)]),
                call("GetEnteringObject", vec![]),
                E::F(0.0),
            ],
        )],
    );
    locked_door(&mut m);
    locked_container(&mut m);
    for file in ["syn_d.utd", "syn_p.utp"] {
        m.set(file, "OpenLockDC", Value::Byte(own));
        m.set(file, "OpenLockDiff", Value::Byte(4));
        m.set(file, "NotBlastable", Value::Byte(1));
    }
    m
}

fn manager(m: &TestModule, game: GameId) -> ResourceManager {
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    manager
}

/// The module entered with `ranks` of Demolitions.
fn enter(m: &TestModule, game: GameId, ranks: i32) -> World {
    let mut spec = PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    spec.skills = vec![(DEMOLITIONS, ranks)];
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Strict,
            ..ScriptConfig::default()
        },
    };
    load_module_with_player(&manager(m, game), SYNTHETIC_MODULE, 0, &options, &spec)
        .expect("loads")
        .world
}

fn mine(w: &mut World, row: i32) -> ItemId {
    w.add_item(Item {
        template: None,
        tag: "SYN_KIT".into(),
        base_item: TRAP_KIT,
        stack_size: 2,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 1,
        props: vec![ItemProp {
            name: TRAP_PROP,
            subtype: row,
            ..Default::default()
        }],
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(player()),
    })
    .expect("the player holds items")
}

fn attach(item: ItemId, target: EntityId) -> CoreCommand {
    CoreCommand::AttachMine {
        actor: player(),
        item,
        target,
        queue: QueueMode::Replace,
    }
}

fn skill(w: &World) -> i32 {
    w.skill_value(player(), DEMOLITIONS).unwrap()
}

fn left(w: &World, item: ItemId) -> Option<u32> {
    w.item(item).map(|i| i.stack_size)
}

/// Each Demolitions check: `(tick, roll, bonus, dc, effect)`.
fn checks(events: &[CoreEvent]) -> Vec<(u64, u32, i32, i32, SkillEffect)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SkillUsed {
                tick,
                roll,
                bonus,
                dc,
                effect,
                ..
            } => Some((tick.0, roll.unwrap(), *bonus, *dc, *effect)),
            _ => None,
        })
        .collect()
}

/// Each blast: `(tick, roll, bonus, strength, dc, success)`.
fn blasts(events: &[CoreEvent]) -> Vec<(u64, u32, i32, i32, i32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::UnlockAttempted {
                tick,
                method: UnlockMethod::Mine { strength },
                roll,
                bonus,
                dc,
                success,
                ..
            } => Some((tick.0, roll.unwrap(), *bonus, *strength, *dc, *success)),
            _ => None,
        })
        .collect()
}

fn opened(events: &[CoreEvent], id: EntityId) -> Option<u64> {
    events.iter().find_map(|e| match e {
        CoreEvent::OpenStateChanged {
            tick,
            entity,
            open: true,
            ..
        } if *entity == id => Some(tick.0),
        _ => None,
    })
}

fn hook(events: &[CoreEvent], hook: ScriptHook) -> Vec<u64> {
    script_runs(events)
        .into_iter()
        .filter(|(_, s)| *s == ScriptSource::Hook(hook))
        .map(|(t, _)| t)
        .collect()
}

/// Sends the mine and runs past the blast and the opening.
fn blast(w: &mut World, item: ItemId, target: EntityId) -> Vec<CoreEvent> {
    let (o, mut events) = send(w, 1, attach(item, target));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(w, 600));
    events
}

fn extras(w: &World, target: EntityId) -> Vec<ExtraAction> {
    let answer = w.query(&[Query::Affordances { actor: player() }]);
    let Some(QueryResult::Affordances(list)) = answer.into_iter().next() else {
        panic!("no affordances");
    };
    list.into_iter()
        .find(|a| a.target == target)
        .map(|a| a.extra)
        .unwrap_or_default()
}

fn offered(w: &World, target: EntityId) -> Option<(ItemId, bool, Option<RejectReason>)> {
    extras(w, target).into_iter().find_map(|e| match e.action {
        ObjectAction::AttachMine { item, opens } => Some((item, opens, e.unavailable)),
        _ => None,
    })
}

#[test]
fn a_mine_unlocks_a_door_after_three_seconds_and_opens_it_after_one_more() {
    let m = content(25);
    let mut w = enter(&m, GameId::K2, 4);
    let item = mine(&mut w, DEADLY);
    let half = skill(&w) / 2;
    let xp = w.sheet(player()).unwrap().progression.experience;
    let events = blast(&mut w, item, door());
    let check = checks(&events);
    assert_eq!(check.len(), 1);
    let (at, roll, bonus, dc, effect) = check[0];
    assert_eq!((roll, bonus, dc), (20, skill(&w), 25));
    assert_eq!(effect, SkillEffect::MineAttached);
    assert_eq!(left(&w, item), Some(1), "one mine is spent");
    assert_eq!(blasts(&events), vec![(at + 180, 20, half, 9, 25, true)]);
    assert_eq!(opened(&events, door()), Some(at + 240));
    assert_eq!(hook(&events, ScriptHook::Unlock), vec![at + 180]);
    assert_eq!(hook(&events, ScriptHook::Open), vec![at + 240]);
    assert!(!w.is_locked(door()));
    assert_eq!(w.sheet(player()).unwrap().progression.experience, xp);
}

#[test]
fn a_blast_under_the_difficulty_spends_the_mine_and_opens_nothing() {
    let m = content(60);
    let mut w = enter(&m, GameId::K2, 4);
    let item = mine(&mut w, AVERAGE);
    let half = skill(&w) / 2;
    let events = blast(&mut w, item, door());
    let at = checks(&events)[0].0;
    assert_eq!(blasts(&events), vec![(at + 180, 20, half, 3, 60, false)]);
    assert_eq!(left(&w, item), Some(1));
    assert!(w.is_locked(door()));
    assert_eq!(opened(&events, door()), None);
    assert!(hook(&events, ScriptHook::Unlock).is_empty());
    assert!(hook(&events, ScriptHook::FailToOpen).is_empty());
}

#[test]
fn a_container_counts_a_twentieth_of_the_skill_and_stays_shut() {
    for (own, opens) in [(23, true), (24, false)] {
        let m = content(own);
        let mut w = enter(&m, GameId::K2, 5);
        assert!((2..20).contains(&skill(&w)));
        let item = mine(&mut w, AVERAGE);
        let events = blast(&mut w, item, plc());
        let b = blasts(&events);
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].2, b[0].5), (0, opens));
        assert_eq!(w.is_locked(plc()), !opens);
        assert_eq!(opened(&events, plc()), None, "it only unlocks");
    }
}

#[test]
fn the_check_follows_the_setting_and_a_small_miss_keeps_the_mine() {
    let m = content(25);
    for (difficulty, step) in [
        (Difficulty::Easy, -5),
        (Difficulty::Normal, 0),
        (Difficulty::Difficult, 5),
    ] {
        let mut w = enter(&m, GameId::K2, 1);
        w.step(&[cmd(900, CoreCommand::SetDifficulty { difficulty })]);
        let item = mine(&mut w, MINOR);
        assert_eq!(checks(&blast(&mut w, item, door()))[0].3, 10 + step);
    }
    // In combat a die: ten under the difficulty keeps the mine, eleven sets it off.
    for (under, effect, kept) in [
        (10, SkillEffect::Failed, 2),
        (11, SkillEffect::TrapSetOff, 1),
    ] {
        let mut w = enter(&m, GameId::K2, 1);
        let item = mine(&mut w, DEADLY);
        let before = hp(&w, player());
        w.force_in_combat(player());
        w.force_trap_rolls([u32::try_from(25 - under - skill(&w)).unwrap()]);
        let events = blast(&mut w, item, door());
        assert_eq!(checks(&events)[0].4, effect);
        assert_eq!(left(&w, item), Some(kept));
        assert_eq!(hp(&w, player()) < before, kept == 1);
        assert!(blasts(&events).is_empty() && w.is_locked(door()));
    }
}

#[test]
fn the_offer_names_the_weakest_mine_that_opens_the_lock() {
    let m = content(22);
    let mut w = enter(&m, GameId::K2, 1);
    assert_eq!(offered(&w, door()), None, "no mine, no entry");
    let minor = mine(&mut w, MINOR);
    assert_eq!(offered(&w, door()), Some((minor, false, None)));
    let average = mine(&mut w, AVERAGE);
    let deadly = mine(&mut w, DEADLY);
    assert_eq!(offered(&w, door()), Some((average, true, None)));
    assert_eq!(extras(&w, door()).len(), 3);
    // None is enough: the strongest the actor can attach.
    let m = content(60);
    let mut w2 = enter(&m, GameId::K2, 5);
    let _ = (mine(&mut w2, MINOR), mine(&mut w2, DEVASTATING));
    let strong = mine(&mut w2, DEADLY);
    assert_eq!(offered(&w2, door()), Some((strong, false, None)));
    let _ = deadly;
}

#[test]
fn what_refuses_a_mine() {
    let m = content(25);
    let no = |w: &mut World, id, item, target| {
        let (o, _) = send(w, id, attach(item, target));
        rejected(o)
    };
    let mut w = enter(&m, GameId::K2, 4);
    let item = mine(&mut w, DEADLY);
    let lock = RejectReason::CannotUnlock;
    let trap = RejectReason::CannotTrap;
    assert_eq!(
        no(&mut w, 1, item, creature()),
        lock(LockRefusal::NotLockable)
    );
    let wrong = trap(TrapRefusal::WrongItem);
    assert_eq!(no(&mut w, 2, ItemId(9_999), door()), wrong);
    // One mine at a time.
    let (_, _) = send(&mut w, 3, attach(item, door()));
    run(&mut w, 200);
    assert_eq!(left(&w, item), Some(1));
    let mined = trap(TrapRefusal::AlreadyMined);
    assert_eq!(offered(&w, door()), Some((item, true, Some(mined))));
    assert_eq!(no(&mut w, 4, item, door()), mined);
    run(&mut w, 300);
    assert_eq!(no(&mut w, 5, item, door()), lock(LockRefusal::NotLocked));
    // Untrained, a lock that needs its key, and the other game.
    let mut w = enter(&m, GameId::K2, 0);
    let item = mine(&mut w, DEADLY);
    assert_eq!(no(&mut w, 1, item, door()), trap(TrapRefusal::Untrained));
    let mut keyed = content(25);
    keyed.set("syn_d.utd", "KeyRequired", Value::Byte(1));
    let mut w = enter(&keyed, GameId::K2, 4);
    let item = mine(&mut w, DEADLY);
    assert_eq!(no(&mut w, 1, item, door()), lock(LockRefusal::KeyRequired));
    let mut w = enter(&m, GameId::K1, 4);
    let item = mine(&mut w, DEADLY);
    let refused = no(&mut w, 1, item, door());
    assert_eq!(refused, RejectReason::UnsupportedCommand);
    assert_eq!(offered(&w, door()), None);
}

#[test]
fn a_waiting_mine_survives_a_save() {
    let m = content(25);
    let mut w = enter(&m, GameId::K2, 4);
    let item = mine(&mut w, DEADLY);
    send(&mut w, 1, attach(item, door()));
    run(&mut w, 200);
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
    let mut back = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager(&m, GameId::K2),
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    let (a, b) = (run(&mut w, 300), run(&mut back, 300));
    assert_eq!(blasts(&a).len(), 1);
    assert_eq!(a, b);
    assert!(opened(&b, door()).is_some());
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&b, &back.snapshot()).unwrap()
    );
}
