// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Entity words resolved at the tick they fire
//! (`module_deferred`) on the synthetic module: a creature that a script
//! makes during the run is named by index or by tag in `--attack` and the
//! other entity words. No game content.

// The core's synthetic script module and statement compiler (test-only).
use crate::scripts_common;

use crate::items_common;

use cotoroid_cli::module_combat::parse_attack;
use cotoroid_cli::module_deferred::{
    Pending, Probe, Resolution, godot_word, is_placeholder, resolve, resolve_probing,
};
use cotoroid_cli::module_interact::parse_interact;
use cotoroid_cli::module_party::parse_set_leader;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::{
    LoadedModule, RunReport, ScheduledCommand, World, number_commands, run_scheduled_keep,
};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId};
use scripts_common::{E, TestModule, act, call, d, s};

/// A script-made creature appears this many ticks after the load (the
/// module load script delays the `CreateObject` by one second).
const MADE_BY: u64 = 200;

fn make() -> E {
    let at = call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]);
    call("CreateObject", vec![E::I(1), s("t_new"), at, E::I(0)])
}

/// The synthetic module whose load script makes a creature tagged `T_NEW`
/// (template `t_new`) one second later.
fn module() -> LoadedModule {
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
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d("SetLocalNumber", vec![make(), E::I(0), E::I(7)])]),
            ],
        )],
    );
    m.on_module_load("t_make");
    m.load(ScriptMode::Strict)
}

/// The same run the CLI makes for a plain script: a clone of the start
/// world, stepped with the commands found so far.
fn run_to(world: World, script: &[ScheduledCommand], ticks: u64) -> anyhow::Result<World> {
    Ok(run_scheduled_keep(world, script, ticks)?.1)
}

fn resolve_all(
    script: &[ScheduledCommand],
    pending: &Pending,
    world: &World,
) -> anyhow::Result<Resolution> {
    resolve(script, pending, world, run_to, &|_| None)
}

/// The handle the script-made creature gets (found by running the module).
fn made_id(loaded: &LoadedModule) -> EntityId {
    let (report, world) = run_scheduled_keep(loaded.world.clone(), &[], MADE_BY + 50).unwrap();
    let _ = report;
    world.created_descriptors()[0].id
}

fn attack_of(c: &ScheduledCommand) -> (EntityId, EntityId) {
    match c.command {
        CoreCommand::Attack { actor, target, .. } => (actor, target),
        ref other => panic!("not an attack: {other:?}"),
    }
}

#[test]
fn the_made_creature_is_not_in_the_load_view_so_a_strict_lookup_fails() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    assert!(cotoroid_cli::module_interact::resolve_target(view, "T_NEW").is_err());
    let id = made_id(&loaded);
    assert!(
        cotoroid_cli::module_interact::resolve_target(view, &format!("#{}", id.index)).is_err()
    );
}

#[test]
fn an_attack_names_a_creature_made_at_run_time_by_tag() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let player = view.player;
    let made = made_id(&loaded);
    let mut pending = Pending::default();
    let mut script = vec![parse_attack("300:#0:t_new", view, &mut pending).unwrap()];
    number_commands(&mut script, 1);
    assert!(!pending.is_empty());
    assert!(is_placeholder(attack_of(&script[0]).1));
    assert_eq!(attack_of(&script[0]).0, player);

    let r = resolve_all(&script, &pending, &loaded.world).unwrap();
    assert_eq!((r.resolved, r.refused), (1, 0));
    assert_eq!(r.script.len(), 1);
    assert_eq!(r.script[0].id, script[0].id, "the id is the one numbered");
    assert_eq!(r.script[0].tick, 300);
    assert_eq!(attack_of(&r.script[0]), (player, made));
    assert_eq!(r.lines.len(), 1);
    assert!(
        r.lines[0].starts_with("deferred: --attack at tick 300: `t_new` -> #"),
        "{:?}",
        r.lines
    );

    // The core receives the command in the real run.
    let (report, _) = run_scheduled_keep(loaded.world.clone(), &r.script, 320).unwrap();
    assert!(
        report.events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult { id, outcome, .. }
                if *id == script[0].id
                    && matches!(outcome, CommandOutcome::Accepted { .. } | CommandOutcome::Rejected { .. })
        )),
        "no result for the deferred attack"
    );
}

#[test]
fn an_attack_names_a_creature_made_at_run_time_by_index() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let made = made_id(&loaded);
    let mut pending = Pending::default();
    let word = format!("300:#0:#{}", made.index);
    let mut script = vec![parse_attack(&word, view, &mut pending).unwrap()];
    number_commands(&mut script, 1);
    let r = resolve_all(&script, &pending, &loaded.world).unwrap();
    assert_eq!((r.resolved, r.refused), (1, 0));
    assert_eq!(attack_of(&r.script[0]).1, made);
    // An interact and a tag-named set-leader share the machinery.
    let mut pending = Pending::default();
    let mut script = vec![
        parse_interact("300:T_NEW", view, view.player, &mut pending).unwrap(),
        parse_set_leader("310:T_NEW", view, &mut pending).unwrap(),
    ];
    number_commands(&mut script, 1);
    let r = resolve_all(&script, &pending, &loaded.world).unwrap();
    assert_eq!((r.resolved, r.refused), (2, 0));
    assert!(matches!(
        r.script[0].command,
        CoreCommand::Interact { target, .. } if target == made
    ));
    assert!(matches!(
        r.script[1].command,
        CoreCommand::SetLeader { actor } if actor == made
    ));
}

#[test]
fn a_word_that_names_nothing_at_its_tick_is_one_refusal_line_and_the_run_goes_on() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let mut pending = Pending::default();
    let mut script = vec![
        // Never exists.
        parse_attack("300:#0:NO_SUCH_TAG", view, &mut pending).unwrap(),
        // Exists, but only from about tick 200: not yet at tick 5.
        parse_attack("5:#0:T_NEW", view, &mut pending).unwrap(),
        // Fine.
        parse_attack("300:#0:T_NEW", view, &mut pending).unwrap(),
    ];
    number_commands(&mut script, 1);
    let r = resolve_all(&script, &pending, &loaded.world).unwrap();
    assert_eq!((r.resolved, r.refused), (1, 2));
    // Only the third is left, with the id it was numbered with: a refused
    // word still uses its id, so the ids of the others do not move.
    assert_eq!(r.script.len(), 1);
    assert_eq!(r.script[0].id.0, 3);
    let refused: Vec<&String> = r
        .lines
        .iter()
        .filter(|l| l.starts_with("refused:"))
        .collect();
    assert_eq!(refused.len(), 2, "{:?}", r.lines);
    assert!(
        refused.iter().any(|l| l.contains("--attack at tick 300: `NO_SUCH_TAG` names no entity at that tick; command 1 is not sent")),
        "{refused:?}"
    );
    assert!(
        refused
            .iter()
            .any(|l| l
                .contains("--attack at tick 5: `T_NEW` names no entity at that tick; command 2")),
        "{refused:?}"
    );
}

#[test]
fn a_chain_of_deferred_commands_is_resolved_tick_by_tick() {
    // The second command is resolved against the world in which the first
    // (resolved earlier) has been sent.
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let mut pending = Pending::default();
    let mut script = vec![
        parse_attack("400:#0:T_NEW", view, &mut pending).unwrap(),
        parse_attack("300:#0:T_NEW", view, &mut pending).unwrap(),
    ];
    number_commands(&mut script, 1);
    let mut probes: Vec<u64> = Vec::new();
    let r = resolve(
        &script,
        &pending,
        &loaded.world,
        |w, s, t| {
            probes.push(t);
            run_to(w, s, t)
        },
        &|_| None,
    )
    .unwrap();
    assert_eq!(probes, vec![299, 399]);
    assert_eq!((r.resolved, r.refused), (2, 0));
    // The script keeps the order the words were given in.
    assert_eq!(r.script[0].tick, 400);
    assert_eq!(r.script[1].tick, 300);
    assert_eq!(r.script[0].id.0, 1);
    assert_eq!(r.script[1].id.0, 2);
}

#[test]
fn words_that_name_load_time_entities_are_not_deferred_and_nothing_runs() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let mut pending = Pending::default();
    let mut script = vec![
        parse_attack("12:#0:#1", view, &mut pending).unwrap(),
        parse_attack("13:0:syn_creature:append", view, &mut pending).unwrap(),
        parse_interact("14:#2", view, view.player, &mut pending).unwrap(),
    ];
    number_commands(&mut script, 1);
    let before = script.clone();
    assert!(pending.is_empty());
    // With nothing waiting, resolving is the identity and never runs a probe.
    let r = resolve(
        &script,
        &pending,
        &loaded.world,
        |_, _, _| panic!("no probe is needed"),
        &|_| None,
    )
    .unwrap();
    assert_eq!(r.script, before);
    assert!(r.lines.is_empty());
    // The commands are exactly what the strict resolution gave.
    let ids: Vec<(EntityId, EntityId)> = before[..2].iter().map(attack_of).collect();
    assert_eq!(ids[0], (EntityId::new(0, 0), EntityId::new(1, 0)));
    assert_eq!(ids[1], (EntityId::new(0, 0), EntityId::new(1, 0)));
}

#[test]
fn the_godot_word_of_a_deferred_command_is_unavailable_until_the_view_has_the_entity() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let mut pending = Pending::default();
    let mut script = vec![parse_attack("300:#0:T_NEW", view, &mut pending).unwrap()];
    number_commands(&mut script, 1);
    let r = resolve(&script, &pending, &loaded.world, run_to, &|c| {
        godot_word(c, view)
    })
    .unwrap();
    assert!(
        r.lines[0]
            .contains("no Godot word (the entity has no descriptor index in the load-time view)"),
        "{:?}",
        r.lines
    );
    // A command on a load-time entity has its word.
    let on_load = parse_attack("12:#0:#1", view, &mut Pending::default()).unwrap();
    assert_eq!(godot_word(&on_load, view).as_deref(), Some("--attack=12:1"));
}

#[test]
fn the_deferred_run_is_deterministic() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let go = || -> RunReport {
        let mut pending = Pending::default();
        let mut script = vec![parse_attack("300:#0:T_NEW", view, &mut pending).unwrap()];
        number_commands(&mut script, 1);
        let r = resolve_all(&script, &pending, &loaded.world).unwrap();
        run_scheduled_keep(loaded.world.clone(), &r.script, 400)
            .unwrap()
            .0
    };
    assert_eq!(go().hash, go().hash);
}

#[test]
fn a_word_naming_a_faded_body_names_the_bag_in_its_slot() {
    // ADR-0025 amendment 6: the creature dies, fades, and a bag takes its
    // slot with the next generation; `#N` names what is there now.
    let mut m = items_common::items_module();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, Value::Short(10));
    }
    m.script(
        "t_kill",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDeath", vec![]),
                call("GetObjectByTag", vec![s("SYN_CREATURE")]),
            ],
        )],
    );
    m.on_module_load("t_kill");
    let loaded = m.load(ScriptMode::Strict);
    let body = EntityId::new(scripts_common::h::CREATURE, 0);
    let word = format!("#{}", body.index);
    // While it lies, the word names the body.
    let (_, lying) = run_scheduled_keep(loaded.world.clone(), &[], 30).unwrap();
    assert_eq!(
        cotoroid_cli::module_deferred::resolve_at(&lying, &word),
        Some(body)
    );
    // After the fade it names the bag, which is not the body's handle.
    let (_, faded) = run_scheduled_keep(
        loaded.world.clone(),
        &[],
        cotoroid_core::corpse::CORPSE_REMOVAL_TICKS + 420,
    )
    .unwrap();
    assert!(!faded.contains(body));
    let named = cotoroid_cli::module_deferred::resolve_at(&faded, &word).unwrap();
    assert_eq!(named, EntityId::new(body.index, 1));
    assert!(faded.contains(named) && faded.is_floor_item(named));
}

/// Steps `world` from its tick to tick `t` with the commands of `script`
/// (a run continued, as a save-mode probe does).
fn advance(mut world: World, script: &[ScheduledCommand], t: u64) -> World {
    for tick in world.tick().0 + 1..=t {
        let commands: Vec<_> = script
            .iter()
            .filter(|c| c.tick == tick)
            .map(ScheduledCommand::envelope)
            .collect();
        world.step(&commands);
    }
    world
}

/// The probes of many deferred ticks cost one run to the last
/// tick when each continues the one before it (a probe that returns its
/// driver), not one run per tick from the start, which is quadratic in the
/// number of deferred ticks (a resume with six stretches of words took 100 s
/// for 500 ticks). The work is counted in ticks stepped, so the test is
/// stable; the resolution is the same as with fresh probes.
#[test]
fn continued_probes_step_each_tick_once_and_resolve_the_same_as_fresh_probes() {
    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let mut pending = Pending::default();
    let ticks = [300_u64, 340, 380, 420, 460, 500, 540, 580];
    let mut script: Vec<ScheduledCommand> = ticks
        .iter()
        .map(|t| parse_attack(&format!("{t}:#0:T_NEW"), view, &mut pending).unwrap())
        .collect();
    number_commands(&mut script, 1);

    let (mut fresh_work, mut fresh_calls) = (0_u64, 0_u32);
    let fresh = resolve(
        &script,
        &pending,
        &loaded.world,
        |w, s, t| {
            fresh_work += t - w.tick().0;
            fresh_calls += 1;
            run_to(w, s, t)
        },
        &|_| None,
    )
    .unwrap();

    let (mut work, mut calls) = (0_u64, 0_u32);
    let continued = resolve_probing(
        &script,
        &pending,
        &loaded.world,
        |p, s, t| {
            work += t - p.world.tick().0;
            calls += 1;
            Ok(Probe {
                world: advance(p.world, s, t),
                driver: Some(cotoroid_core::world_save::DriverState::default()),
            })
        },
        &|_| None,
    )
    .unwrap();

    assert_eq!(continued.script, fresh.script);
    assert_eq!(continued.lines, fresh.lines);
    assert_eq!((continued.resolved, continued.refused), (8, 0));
    assert_eq!(calls, fresh_calls, "one probe per distinct tick either way");
    // Continued: the last probe ends at 579 and every tick is stepped once.
    assert_eq!(work, 579);
    // Fresh probes step 299 + 339 + ... + 579 ticks.
    assert_eq!(fresh_work, ticks.iter().map(|t| t - 1).sum::<u64>());
    assert!(fresh_work > 5 * work);
}

#[test]
fn member_words_for_equip_unequip_stealth_and_level_up_are_deferred_to_their_tick() {
    use cotoroid_cli::module_inventory::{parse_equip, parse_unequip};
    use cotoroid_cli::module_party::parse_stealth;
    use cotoroid_protocol::ItemId;

    let loaded = module();
    let view = loaded.world.module_view().unwrap();
    let player = view.player;
    let made = made_id(&loaded);
    let mut pending = Pending::default();
    let mut script = vec![
        parse_equip(
            "300:#5:body@t_new",
            &loaded.world,
            view,
            player,
            &mut pending,
        )
        .unwrap(),
        parse_unequip("301:#5@t_new", &loaded.world, view, player, &mut pending).unwrap(),
        parse_stealth("302:on@t_new", view, player, &mut pending).unwrap(),
        // The player's own words are not deferred.
        parse_equip("303:#6:body", &loaded.world, view, player, &mut pending).unwrap(),
    ];
    script.push(ScheduledCommand {
        tick: 304,
        id: cotoroid_protocol::CommandId(0),
        command: CoreCommand::LevelUp {
            actor: pending.entity(view, "t_new").unwrap(),
            choices: cotoroid_protocol::LevelUpChoices::default(),
        },
    });
    number_commands(&mut script, 1);
    let described = cotoroid_cli::module_deferred::describe(&script, &pending).unwrap();
    assert!(described.contains("(4,"), "{described}");
    assert!(!described.contains("--equip 303"), "{described}");

    let r = resolve_all(&script, &pending, &loaded.world).unwrap();
    assert_eq!((r.resolved, r.refused), (4, 0), "{:?}", r.lines);
    assert_eq!(r.script.len(), 5);
    match &r.script[0].command {
        CoreCommand::Equip { actor, item, .. } => assert_eq!((*actor, *item), (made, ItemId(5))),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        r.script[1].command,
        CoreCommand::Unequip { actor, .. } if actor == made
    ));
    assert!(matches!(
        r.script[2].command,
        CoreCommand::SetStealth { actor, enabled: true } if actor == made
    ));
    assert!(matches!(
        r.script[4].command,
        CoreCommand::LevelUp { actor, .. } if actor == made
    ));
    assert!(
        r.lines
            .iter()
            .any(|l| l.starts_with("deferred: --equip at tick 300"))
    );
    assert!(
        r.lines
            .iter()
            .any(|l| l.starts_with("deferred: --stealth at tick 302"))
    );
}
