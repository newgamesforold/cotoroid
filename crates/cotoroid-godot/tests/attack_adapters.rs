// SPDX-License-Identifier: GPL-3.0-or-later

//! The growth rule of ADR-0013 decision 8 for `Attack` (ADR-0022): the
//! original-style left click on a hostile and the modern contextual key
//! that picks the nearest available entry of `Affordances` produce the same
//! `Attack`, the same result and the same final hash; a scheduled attack
//! matches the core reference run (what `cotoroid-cli module run --attack`
//! does), so the headless Godot hash equals the CLI hash.
//!
//! Synthetic module with the synthetic `nwscript.nss`; the creature is made
//! hostile (`FactionID` 1) with hit points and moved next to the player.
//! No Godot process.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_godot::input::{click_command, contextual_interact};
use cotoroid_godot::stepper::{Stepper, StepperConfig, replay_command_log};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, DefaultAction, EntityId, QueueMode,
};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const CREATURE: EntityId = EntityId::new(1, 0);
const PLAYER: EntityId = EntityId::new(0, 0);

fn set(g: &mut Gff, label: &str, value: Value) {
    match g.root.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => g.root.push(label, value),
    }
}

/// `repute.2da` (ADR-0024): faction 1 is hostile to the player and the player
/// to it. The data columns start at faction 1; the player's column is
/// mirrored from its row.
fn repute() -> Vec<u8> {
    let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["label".into(), "hostile".into()]);
    t.push_row(vec![Some("Player".into()), Some("0".into())]);
    t.push_row(vec![Some("Hostile".into()), Some("100".into())]);
    t.to_binary().expect("2da")
}

fn world() -> World {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    let mut utc = Gff::parse(&files["syn_c.utc"]).expect("utc");
    set(&mut utc, "FactionID", Value::Word(1));
    set(&mut utc, "MaxHitPoints", Value::Short(30));
    set(&mut utc, "CurrentHitPoints", Value::Short(30));
    files.insert("syn_c.utc".into(), utc.to_bytes().expect("utc bytes"));
    let git_name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&files[&git_name]).expect("git");
    if let Some(f) = git
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        && let Value::List(items) = &mut f.value
        && let Some(item) = items.get_mut(0)
    {
        for field in &mut item.fields {
            match field.label.as_str() {
                "XPosition" => field.value = Value::Float(1.5),
                "YPosition" => field.value = Value::Float(0.5),
                _ => {}
            }
        }
    }
    files.insert(git_name, git.to_bytes().expect("git bytes"));
    files.insert("nwscript.nss".into(), NSS.to_vec());
    files.insert("repute.2da".into(), repute());
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(&name).expect("key"), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("synthetic module")
        .world
}

fn stepper() -> Stepper {
    Stepper::with_world(
        world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

fn run(mut s: Stepper, command: CoreCommand) -> Stepper {
    let id = s.queue(command);
    assert_eq!(id.0, 1);
    for _ in 0..1_200 {
        s.advance(DT);
    }
    s
}

#[test]
fn a_click_on_a_hostile_and_the_contextual_key_give_the_same_attack_and_hash() {
    let click = stepper();
    let key = stepper();
    let list = click.affordances();
    let entry = list
        .iter()
        .find(|a| a.target == CREATURE)
        .expect("creature");
    assert_eq!(entry.action, Some(DefaultAction::Attack));
    assert_eq!(entry.hostile, Some(true));
    let clicked = click_command(click.control(), &list, CREATURE).expect("leader");
    let keyed = contextual_interact(key.control(), &key.affordances()).expect("an entry");
    assert_eq!(clicked, keyed, "the same command");
    assert_eq!(
        clicked,
        CoreCommand::Attack {
            actor: PLAYER,
            target: CREATURE,
            queue: QueueMode::Replace,
        }
    );
    let a = run(click, clicked);
    let b = run(key, keyed);
    let id = CommandId(1);
    assert_eq!(a.result(id), b.result(id));
    assert!(matches!(
        a.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
    let hash = a.determinism_hash().unwrap().expect("recorded");
    assert_eq!(b.determinism_hash().unwrap().as_deref(), Some(&*hash));
    let log = a.command_log().to_vec();
    assert_eq!(
        replay_command_log(world(), &log, a.tick().0).unwrap(),
        hash,
        "the recorded command log replays to the live hash"
    );
}

#[test]
fn the_stepper_click_on_a_hostile_queues_attack() {
    let mut s = stepper();
    let index = s.index_of(CREATURE).expect("creature index");
    let id = s.interact(index).expect("queued");
    assert!(matches!(
        s.pending_commands().last().map(|c| &c.body),
        Some(CoreCommand::Attack { target, .. }) if *target == CREATURE
    ));
    s.advance(DT);
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
}

#[test]
fn a_scheduled_attack_matches_the_core_reference() {
    let mut s = stepper();
    let index = s.index_of(CREATURE).expect("creature index");
    s.schedule_attack(3, index, false).expect("scheduled");
    for _ in 0..900 {
        s.advance(DT);
    }
    let reference = cotoroid_core::run_scheduled(
        world(),
        &[cotoroid_core::ScheduledCommand {
            tick: 3,
            id: CommandId(1),
            command: CoreCommand::Attack {
                actor: PLAYER,
                target: CREATURE,
                queue: QueueMode::Replace,
            },
        }],
        s.tick().0,
    )
    .expect("reference");
    assert!(
        reference
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { .. }))
    );
    assert_eq!(
        s.determinism_hash().unwrap().as_deref(),
        Some(&*reference.hash)
    );
}

/// The bars are kept between calls until the world changes: a fight must still move them.
#[test]
fn the_hit_point_bars_are_kept_until_the_world_changes() {
    let s = stepper();
    let before = s.hp_bars();
    assert_eq!(before.len(), 1, "one hostile creature");
    assert_eq!((before[0].hp, before[0].max_hp), (30, 30));
    assert_eq!(s.hp_bars(), before, "asked again in the same tick");
    // The adapter keeps its bar dictionaries by this count and the leader.
    let changes = s.world_changes();
    assert_eq!(s.world_changes(), changes, "asking changes nothing");
    assert!(s.leader_id().is_some());
    let fought = run(
        s,
        CoreCommand::Attack {
            actor: PLAYER,
            target: CREATURE,
            queue: QueueMode::Replace,
        },
    );
    let after = fought.hp_bars();
    assert_ne!(after, before, "the fight hurt or killed the creature");
    assert_ne!(
        fought.world_changes(),
        changes,
        "the fight counted as a change"
    );
    assert_eq!(fought.hp_bars(), after);
}

/// What is only drawn may use affordances a few plain ticks old;
/// a command makes them fresh, and so does anything built from the fresh list.
#[test]
fn the_display_affordances_are_at_most_a_tenth_of_a_second_old() {
    use cotoroid_godot::stepper::DISPLAY_AFFORDANCE_TICKS;
    let mut s = stepper();
    let creature = s.index_of(CREATURE).expect("the creature has an index");
    assert!(s.is_attackable(creature));
    assert_eq!(s.affordance_age(), 0);
    let mut ages = Vec::new();
    for _ in 0..(DISPLAY_AFFORDANCE_TICKS * 3) {
        s.advance(DT);
        assert!(s.is_attackable(creature), "still hostile");
        ages.push(s.affordance_age());
    }
    assert!(
        ages.iter().all(|&a| a <= DISPLAY_AFFORDANCE_TICKS),
        "never older than the limit: {ages:?}"
    );
    assert!(
        ages.iter().any(|&a| a > 0),
        "kept across plain ticks: {ages:?}"
    );
    // A fresh caller works the list out again.
    s.advance(DT);
    assert!(s.affordance_age() > 0);
    let _ = s.affordances();
    assert_eq!(s.affordance_age(), 0);
    // A command empties the list at once.
    s.advance(DT);
    s.queue(CoreCommand::Attack {
        actor: PLAYER,
        target: CREATURE,
        queue: QueueMode::Replace,
    });
    s.advance(DT);
    assert_eq!(s.affordance_age(), 0, "the tick that applied a command");
}
