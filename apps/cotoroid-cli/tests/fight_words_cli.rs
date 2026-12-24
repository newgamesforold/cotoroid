// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The standing words of `module run`: `fight=`, `patch=`, goals
//! with `@fight=`, a grenade thrown beside its target, on the synthetic combat
//! module. No game content.

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use std::cell::RefCell;
use std::rc::Rc;

use cotoroid_cli::live_words::{
    Engine, Rewriter, Shared, State, is_live_tick, resolve_command, summarize,
};
use cotoroid_cli::module_actions::parse_use_item;
use cotoroid_cli::module_cmd::parse_move;
use cotoroid_cli::module_combat::parse_attack;
use cotoroid_cli::module_deferred::Pending;
use cotoroid_cli::module_state::render_state;
use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::world_save::DriverState;
use cotoroid_core::world_save::run::{RunOutcome, RunPlan, run_resumable_watched};
use cotoroid_core::{ItemProp, ScheduledCommand, number_commands};
use cotoroid_protocol::{CoreCommand, CoreEvent, ItemId, WorldSnapshot};

use combat_common::{creature, player};
use scripts_common::TestModule;
use use_common::{ACTIVATE, GRENADE, MEDPAC, load, module};

/// The combat module with sight, so that the party sees the creature.
fn seeing() -> TestModule {
    let mut m = module();
    m.file("ranges.2da", perception_common::ranges());
    m.file("surfacemat.2da", perception_common::surfacemat());
    m
}

fn pack(world: &mut World, tag: &str, spell: i32, stack: u32) -> ItemId {
    item_at(world, tag, spell, stack, ItemLocation::Inventory(player()))
}

fn item_at(world: &mut World, tag: &str, spell: i32, stack: u32, location: ItemLocation) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: tag.into(),
            base_item: 0,
            stack_size: stack,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: ACTIVATE,
                subtype: spell,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location,
        })
        .unwrap()
}

fn build(world: &World, words: &[(&str, &str)]) -> (Vec<ScheduledCommand>, Shared) {
    let view = world.module_view().unwrap();
    let mut rw = Rewriter::default();
    let mut pending = Pending::default();
    let mut script = Vec::new();
    for (flag, word) in words {
        let w = rw.word(word).unwrap();
        script.push(match *flag {
            "--attack" => parse_attack(&w, view, &mut pending).unwrap(),
            "--move" => parse_move(&w, view.player, view.entry.z_mm).unwrap(),
            other => panic!("{other}"),
        });
    }
    let (live, mut plain): (Vec<_>, Vec<_>) =
        script.into_iter().partition(|c| is_live_tick(c.tick));
    number_commands(&mut plain, 1);
    let mut engine = Engine::new(&rw.specs, &live, pending).unwrap();
    engine.chatty = false;
    (plain, Rc::new(RefCell::new(engine)))
}

fn run(world: World, script: &[ScheduledCommand], engine: &Shared, end: u64) -> RunOutcome {
    let e1 = engine.clone();
    let mut frontend = move |t: u64, w: &World, _: &WorldSnapshot| e1.borrow_mut().step(t, w);
    let e2 = engine.clone();
    let mut watch = move |t: u64, ev: &[CoreEvent]| e2.borrow_mut().watch(t, ev);
    run_resumable_watched::<cotoroid_core::CoreError>(
        world,
        RunPlan {
            script,
            end_tick: end,
            plan: None,
            forced: &[],
            tick_hashes: false,
        },
        DriverState::starting_at(1),
        &mut frontend,
        &mut watch,
        &mut |_, _, _| Ok(()),
    )
    .unwrap()
}

fn locations(events: &[CoreEvent]) -> Vec<cotoroid_protocol::Position> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                location: Some(p), ..
            } => Some(*p),
            _ => None,
        })
        .collect()
}

fn mm(a: cotoroid_protocol::Position, b: cotoroid_protocol::Position) -> f64 {
    let (x, y) = ((a.x_mm - b.x_mm) as f64, (a.y_mm - b.y_mm) as f64);
    (x * x + y * y).sqrt()
}

#[test]
fn a_fight_word_attacks_what_the_party_sees_and_its_orders_are_not_words() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 2_000);
    let attacked =
        out.report.events.iter().any(
            |e| matches!(e, CoreEvent::AttackResolved { attacker, .. } if *attacker == player()),
        );
    assert!(attacked);
    let e = engine.borrow();
    assert!(e.fight_orders > 0);
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 2_000);
    assert_eq!(sum.bad, 0, "{}", sum.text);
}

#[test]
fn a_fight_that_outlasts_its_limit_fails_the_word_and_the_run() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,quiet=5000,max=100",
        )],
    );
    let out = run(world, &script, &engine, 300);
    let e = engine.borrow();
    assert!(
        matches!(e.words[0].state, State::Failed { .. }),
        "{:?}",
        e.words[0].state
    );
    let sum = summarize(&script, &out.driven, Some(&e), &out.report.events, 300);
    assert!(
        sum.fails(0, true),
        "a short run does not excuse a failed word"
    );
}

#[test]
fn an_aside_grenade_lands_beside_the_target_and_the_thrower_is_out_of_the_blast() {
    let mut world = load(&seeing());
    pack(&mut world, "g_w_fraggren01", GRENADE, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,frags=1,aside=1,quiet=60,max=6000",
        )],
    );
    // Both stand still at the start of this module: the creature is in reach at the throw.
    let from = world.entity_position(player()).unwrap();
    let at = world.entity_position(creature()).unwrap();
    let out = run(world, &script, &engine, 600);
    let thrown = locations(&out.report.events);
    assert_eq!(thrown.len(), 1, "the count of frags holds");
    assert!(mm(thrown[0], at) <= 3_800.0, "the target is in the blast");
    assert!(mm(thrown[0], from) >= 4_300.0, "the thrower is not");
}

#[test]
fn an_aside_stun_grenade_lands_beside_a_target_in_melee_and_spares_the_thrower() {
    let mut world = load(&seeing());
    pack(&mut world, "g_w_stungren01", GRENADE, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,stun=1,aside=1,quiet=60,max=6000",
        )],
    );
    // The creature starts in reach: never clear of the party, so only `aside` throws.
    let from = world.entity_position(player()).unwrap();
    let at = world.entity_position(creature()).unwrap();
    let out = run(world, &script, &engine, 600);
    let thrown = locations(&out.report.events);
    assert_eq!(thrown.len(), 1, "the count of stun grenades holds");
    assert!(mm(thrown[0], at) <= 3_800.0, "the target is in the blast");
    assert!(mm(thrown[0], from) >= 4_300.0, "the thrower is not");
}

#[test]
fn a_stun_grenade_is_not_thrown_at_a_target_already_held() {
    let mut world = load(&seeing());
    pack(&mut world, "g_w_stungren01", GRENADE, 3);
    world
        .test_apply_effect(
            creature(),
            cotoroid_core::EffectKind::State(cotoroid_core::effects::StateKind::Stunned),
            cotoroid_protocol::EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,stun=1,aside=1,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 600);
    assert!(
        locations(&out.report.events).is_empty(),
        "the stunned target takes no second stun"
    );
}

#[test]
fn a_stun_grenade_without_aside_is_not_thrown_at_a_target_in_melee() {
    let mut world = load(&seeing());
    pack(&mut world, "g_w_stungren01", GRENADE, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,stun=1,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 600);
    let thrown = out
        .report
        .events
        .iter()
        .any(|e| matches!(e, CoreEvent::CastStarted { caster, .. } if *caster == player()));
    assert!(!thrown, "a blast on the target would take the thrower too");
}

#[test]
fn a_cast_of_a_fight_word_is_finished_before_the_next_is_ordered() {
    let mut world = load(&seeing());
    pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    pack(&mut world, "g_w_fraggren01", GRENADE, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,heal=101,frags=3,aside=1,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 1_200);
    let casts: Vec<u64> = out
        .report
        .events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { caster, tick, .. } if *caster == player() => Some(tick.0),
            _ => None,
        })
        .collect();
    assert!(casts.len() >= 2, "{casts:?}");
    for pair in casts.windows(2) {
        assert!(pair[1] - pair[0] >= 180, "one cast at a time: {casts:?}");
    }
}

#[test]
fn a_goal_word_is_done_on_arrival_unless_it_must_change_module() {
    let world = load(&seeing());
    let p = world.entity_position(player()).unwrap();
    let there = format!("{},{}", p.x_mm, p.y_mm + 1_500);
    let done = format!("after:prev+1@o=1@fight=0,max=900:{there}");
    let (script, engine) = build(&world, &[("--move", done.as_str())]);
    run(world, &script, &engine, 400);
    assert!(
        matches!(engine.borrow().words[0].state, State::Fired(_)),
        "{:?}",
        engine.borrow().words[0].state
    );
    let world = load(&seeing());
    let go = format!("after:prev+1@o=1@fight=0,go=1,max=200:{there}");
    let (script, engine) = build(&world, &[("--move", go.as_str())]);
    run(world, &script, &engine, 400);
    assert!(
        matches!(engine.borrow().words[0].state, State::Failed { .. }),
        "{:?}",
        engine.borrow().words[0].state
    );
}

#[test]
fn a_goal_whose_order_is_always_refused_fails_on_the_refusal_not_on_its_limit() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--move",
            "after:prev+1@o=1@fight=0,max=100000:9000000,9000000",
        )],
    );
    let out = run(world, &script, &engine, 4_000);
    let e = engine.borrow();
    match &e.words[0].state {
        State::Failed { tick, reason } => {
            assert!(reason.contains("refused 60 times"), "{reason}");
            assert!(*tick < 4_000, "{tick}");
        }
        other => panic!("{other:?}"),
    }
    assert!(summarize(&script, &out.driven, Some(&e), &out.report.events, 4_000).fails(0, true));
}

#[test]
fn a_rest_word_needs_someone_who_knows_cure_and_ends_when_nobody_is_hurt() {
    // No ranges.2da: nobody perceives the module's creature, so it is not a hostile in reach
    // and the rest is judged on the party alone. (With `seeing()` the 200 ms perception pass,
    // finds it before the rest starts, and the rest rightly waits.)
    let mut world = load(&module());
    let p = player();
    let hp = world.sheet(p).unwrap().max_hit_points;
    world.set_test_hit_points(p, hp / 2);
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:rest=90")],
    );
    run(world, &script, &engine, 400);
    match &engine.borrow().words[0].state {
        State::Failed { reason, .. } => assert!(reason.contains("Cure"), "{reason}"),
        other => panic!("{other:?}"),
    }
    let world = load(&module());
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:rest=50")],
    );
    run(world, &script, &engine, 400);
    assert!(matches!(engine.borrow().words[0].state, State::Fired(_)));
}

/// A rest cannot begin with a hostile in reach: after a minute the word fails and names it,
/// rather than wait for ever (plot guards beside a rest once stalled the chain silently).
#[test]
fn a_rest_word_with_a_hostile_in_reach_fails_and_names_it() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+300@o=1:role=leader:rest=50")],
    );
    run(world, &script, &engine, 4_000);
    match &engine.borrow().words[0].state {
        State::Failed { reason, .. } => {
            assert!(reason.contains("hostiles within 30 m"), "{reason}");
            assert!(
                reason.contains(&format!("#{}", creature().index)),
                "{reason}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_fight_word_takes_the_team_option_with_no_follower_to_heal() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,heal=50,team=1,quiet=60,max=6000",
        )],
    );
    run(world, &script, &engine, 600);
    assert!(!matches!(engine.borrow().words[0].state, State::Waiting));
}

#[test]
fn a_loot_word_ends_when_nothing_is_in_reach() {
    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:loot=25")],
    );
    run(world, &script, &engine, 400);
    assert!(matches!(engine.borrow().words[0].state, State::Fired(_)));
}

#[test]
fn a_patch_word_leaves_what_it_is_told_to_keep() {
    let mut world = load(&seeing());
    let item = pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:patch=101,keep=1")],
    );
    let out = run(world, &script, &engine, 1_500);
    let used = out
        .report
        .events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ItemUsed { item: i, .. } if *i == item))
        .count();
    assert_eq!(used, 2, "three in the pack, one kept");
}

#[test]
fn the_state_report_names_the_party_the_pack_and_the_hostiles() {
    let mut world = load(&seeing());
    pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    let snapshot = world.snapshot();
    let text = render_state(&world, &snapshot, true);
    assert!(text.contains("state: member #0"), "{text}");
    assert!(text.contains("g_i_medeqpmnt01 3"), "{text}");
    assert!(text.contains("state: hostile 1:"), "{text}");
    assert!(text.contains("state: objects"), "{text}");
    assert!(text.contains("state: triggers"), "{text}");
    let brief = render_state(&world, &snapshot, false);
    assert!(!brief.contains("state: objects"), "{brief}");
}

#[test]
fn a_word_finds_a_worn_item_by_name_and_a_take_is_the_leaders() {
    let mut world = load(&seeing());
    let worn = item_at(
        &mut world,
        "g_a_worn_shield",
        MEDPAC,
        1,
        ItemLocation::Equipped {
            owner: player(),
            slot: slots::BODY,
        },
    );
    let view = world.module_view().unwrap();
    let mut rw = Rewriter::default();
    let mut pending = Pending::default();
    let word = rw
        .word("after:prev+1@o=1:role=player:item=g_a_worn_shield")
        .unwrap();
    let scheduled = parse_use_item(&word, &world, view, &mut pending).unwrap();
    let CoreCommand::UseItem { item, .. } =
        resolve_command(&world, &pending, &scheduled.command).unwrap()
    else {
        panic!("not a use");
    };
    assert_eq!(item, worn);

    let take = CoreCommand::TakeAll {
        actor: creature(),
        container: creature(),
    };
    let CoreCommand::TakeAll { actor, .. } = resolve_command(&world, &pending, &take).unwrap()
    else {
        panic!("not a take");
    };
    assert_eq!(Some(actor), world.control().leader());
}

/// A fight word that goes quiet with one of its targets standing did not do what it
/// was for, unless it says so. The word has fought the creature before the save it resumes from,
/// and nothing is in sight yet when it goes quiet.
#[test]
fn a_fight_that_goes_quiet_with_a_target_standing_fails_unless_it_says_so() {
    let go = |spec: &str, target: &cotoroid_protocol::EntityId| {
        let world = load(&seeing());
        let word = format!("after:prev+1@o=1:role=leader:{spec}");
        let (script, engine) = build(&world, &[("--attack", &word)]);
        let text = engine.borrow().words[0].text.clone();
        let mut side = serde_json::to_value(engine.borrow().sidecar(0)).unwrap();
        side["engaged"] = serde_json::json!({ text: [target] });
        let side = serde_json::from_value(side).unwrap();
        engine.borrow_mut().begin(0, Some(&side)).unwrap();
        let _ = run(world, &script, &engine, 100);
        engine.borrow().words[0].state.clone()
    };
    let state = go("fight=25,quiet=5", &creature());
    assert!(
        matches!(&state, State::Failed { reason, .. } if reason.contains("standing")),
        "{state:?}"
    );
    let state = go("fight=25,quiet=5,left=1", &creature());
    assert!(matches!(state, State::Fired(_)), "{state:?}");
}

/// The module with a synthetic `spells.2da`: row 1 hostile (5 points), row 2 on oneself (3).
fn with_powers() -> World {
    let mut m = seeing();
    let table = cotoroid_rules::testing::table(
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
        ],
        &[
            &[
                "Nil", "49", "0", "****", "-2", "ip", "****", "1", "P", "****", "0", "0", "0",
                "****", "****", "****", "0",
            ],
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "****", "170", "170",
                "0", "****", "up", "hand", "1",
            ],
            &[
                "Mend", "51", "3", "****", "1", "ip1", "0x1808", "6", "P", "****", "170", "170",
                "0", "****", "up", "up", "0",
            ],
        ],
    );
    m.file("spells.2da", table.to_binary().unwrap());
    let mut world = load(&m);
    let hp = world.sheet(player()).unwrap().hit_points;
    world.test_set_points(player(), hp, 20, 20);
    assert!(world.learn_power(player(), 1));
    assert!(world.learn_power(player(), 2));
    world
}

fn casts(events: &[CoreEvent]) -> Vec<(i32, cotoroid_protocol::EntityId)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted {
                caster,
                spell,
                target: Some(t),
                ..
            } if *caster == player() => Some((*spell, *t)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_fight_word_casts_a_hostile_power_at_its_target_up_to_its_limit() {
    let world = with_powers();
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,power=1,casts=2,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    assert_eq!(
        casts(&out.report.events),
        vec![(1, creature()), (1, creature())]
    );
    assert_eq!(out.world.sheet(player()).unwrap().force_points, 10);
    let attacked =
        out.report.events.iter().any(
            |e| matches!(e, CoreEvent::AttackResolved { attacker, .. } if *attacker == player()),
        );
    assert!(attacked, "it fights on when the casts are spent");
}

#[test]
fn a_fight_word_stops_casting_when_the_points_run_out() {
    let mut world = with_powers();
    let hp = world.sheet(player()).unwrap().hit_points;
    world.test_set_points(player(), hp, 7, 20);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,power=1,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    assert_eq!(casts(&out.report.events), vec![(1, creature())]);
    assert_eq!(out.world.sheet(player()).unwrap().force_points, 2);
}

#[test]
fn a_mode_word_attacks_in_the_mode_each_round_and_a_missing_feat_fails_the_word() {
    let mut world = load(&seeing());
    world.grant_test_feats(player(), &[28]);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,mode=power,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    let modes = out
        .report
        .events
        .iter()
        .filter(|e| matches!(e, CoreEvent::AttackResolved { attacker, mode: Some(_), .. } if *attacker == player()))
        .count();
    assert!(modes >= 2, "the mode lasts past the first round: {modes}");

    let world = load(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,mode=power,quiet=60,max=6000,left=1",
        )],
    );
    run(world, &script, &engine, 4_000);
    assert!(matches!(
        engine.borrow().words[0].state,
        State::Failed { .. }
    ));
}

/// `shield=1` switches on the worn energy shield and `stims=N` takes N stims,
/// best first, once the fight has a target; a stim beyond N stays in the pack.
#[test]
fn a_fight_word_switches_on_the_worn_shield_and_takes_its_stims_best_first() {
    let mut world = load(&seeing());
    let shield = item_at(
        &mut world,
        "g_i_frarmbnds01",
        MEDPAC,
        1,
        ItemLocation::Equipped {
            owner: player(),
            slot: slots::LEFT_ARM,
        },
    );
    let weak = pack(&mut world, "g_i_adrnaline001", MEDPAC, 1);
    let strong = pack(&mut world, "g_i_cmbtshot002", MEDPAC, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,stims=2,shield=1,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    let used: Vec<ItemId> = out
        .report
        .events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemUsed { actor, item, .. } if *actor == player() => Some(*item),
            _ => None,
        })
        .collect();
    assert_eq!(used, vec![shield, strong, strong]);
    assert!(
        out.world.item(weak).is_some(),
        "the third stim is not taken"
    );
}

/// `shield=N`: a member who wears a shield and has none on takes the lead and
/// switches it on; the count bounds the uses in the fight.
#[test]
fn a_shield_word_counts_its_uses_and_needs_a_worn_shield() {
    let mut world = load(&seeing());
    let shield = item_at(
        &mut world,
        "g_i_frarmbnds03",
        MEDPAC,
        3,
        ItemLocation::Equipped {
            owner: player(),
            slot: slots::LEFT_ARM,
        },
    );
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,shield=2,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    let used = out
        .report
        .events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ItemUsed { item, .. } if *item == shield))
        .count();
    // The synthetic power puts no shield effect on, so the word uses its whole count (a stack of
    // three, as the synthetic item has no charges), and no more.
    assert_eq!(used, 2);
}

/// The Verpine prototype shield (`g_i_frarmbnds09`) is a shield too; before, a
/// `shield=` word passed it by.
#[test]
fn a_shield_word_switches_on_the_verpine_prototype_shield() {
    let mut world = load(&seeing());
    let shield = item_at(
        &mut world,
        "g_i_frarmbnds09",
        MEDPAC,
        1,
        ItemLocation::Equipped {
            owner: player(),
            slot: slots::LEFT_ARM,
        },
    );
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,shield=1,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    assert!(
        out.report
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::ItemUsed { item, .. } if *item == shield))
    );
}

/// The second life support pack and advanced medpac templates (`g_i_medeqpmnt07`,
/// `06`) heal, the better first; before, a `heal` word passed them by.
#[test]
fn a_heal_word_takes_the_second_life_support_template_first() {
    let mut world = load(&seeing());
    let basic = pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    let life = pack(&mut world, "g_i_medeqpmnt07", MEDPAC, 1);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,heal=101,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    let used: Vec<ItemId> = out
        .report
        .events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemUsed { actor, item, .. } if *actor == player() => Some(*item),
            _ => None,
        })
        .collect();
    assert_eq!(used.first(), Some(&life), "{used:?}");
    assert!(used.contains(&basic), "{used:?}");
}

/// `flee=P`: a party below P percent of its hit points breaks off the fight, and
/// the word is done, not failed, with its target standing.
#[test]
fn a_flee_word_breaks_off_when_the_party_is_low() {
    let mut world = load(&seeing());
    world.test_set_points(player(), 1, 0, 0);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,flee=50,quiet=60,max=1500",
        )],
    );
    run(world, &script, &engine, 200);
    assert!(matches!(engine.borrow().words[0].state, State::Fired(_)));
}

// ---- (ADR-0030 amendment 10) a droid heals with repair kits ---------------------------------

/// In `m`, the synthetic player made a droid at half its hit points, with two repair kits and three
/// medpacs in its pack: (world, kit, medpac).
fn hurt_droid(m: &TestModule) -> (World, ItemId, ItemId) {
    let mut world = load(m);
    let p = player();
    assert!(world.test_edit_sheet(p, |s| s.race = 5));
    assert!(world.is_droid(p));
    let hp = world.sheet(p).unwrap().max_hit_points;
    world.set_test_hit_points(p, hp / 2);
    let kit = pack(&mut world, "g_i_drdrepeqp001", MEDPAC, 2);
    let medpac = pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    (world, kit, medpac)
}

fn uses(out: &RunOutcome, item: ItemId) -> usize {
    out.report
        .events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ItemUsed { item: i, .. } if *i == item))
        .count()
}

#[test]
fn a_patch_word_heals_a_droid_with_its_repair_kits_not_medpacs_adr30_a10() {
    let (world, kit, medpac) = hurt_droid(&seeing());
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:patch=101,keep=0")],
    );
    let out = run(world, &script, &engine, 1_500);
    assert_eq!(uses(&out, kit), 2, "both kits, not limited by keep");
    assert_eq!(uses(&out, medpac), 0, "a droid takes no medpac");
    assert!(matches!(engine.borrow().words[0].state, State::Fired(_)));
}

#[test]
fn a_patch_word_reads_the_derived_maximum_not_the_stored_one() {
    // A Constitution effect raises the derived maximum above the stored one;
    // at the stored maximum the player is still hurt, so a medpac is used.
    let mut world = load(&seeing());
    let p = player();
    world
        .test_apply_effect(
            p,
            cotoroid_core::EffectKind::AbilityIncrease {
                ability: 2,
                amount: 4,
            },
            cotoroid_protocol::EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
    let stored = world.sheet(p).unwrap().max_hit_points;
    let (derived, _) = world.max_vitality(p).unwrap();
    assert!(derived > stored, "{derived} > {stored}");
    world.set_test_hit_points(p, stored);
    let medpac = pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 1);
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:patch=100,keep=0")],
    );
    let out = run(world, &script, &engine, 1_500);
    assert_eq!(uses(&out, medpac), 1);
}

#[test]
fn a_rest_word_repairs_a_droid_with_a_kit_and_does_not_wait_on_it_without_one_adr30_a10() {
    let (world, kit, medpac) = hurt_droid(&module());
    let (script, engine) = build(
        &world,
        &[("--attack", "after:prev+1@o=1:role=leader:rest=101")],
    );
    let out = run(world, &script, &engine, 1_500);
    assert_eq!(uses(&out, kit), 2);
    assert_eq!(uses(&out, medpac), 0);
    // Out of kits and still below 101 percent: nobody knows Cure, but a droid is not waited
    // on, so the word ends rather than failing.
    assert!(
        matches!(engine.borrow().words[0].state, State::Fired(_)),
        "{:?}",
        engine.borrow().words[0].state
    );
}

#[test]
fn a_fight_word_heals_a_droid_leader_with_a_repair_kit_adr30_a10() {
    let (world, kit, medpac) = hurt_droid(&seeing());
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,heal=101,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 1_200);
    assert!(uses(&out, kit) >= 1);
    assert_eq!(uses(&out, medpac), 0);
}

/// A `fight=` word's medpac is a free item (ADR-0047 section 2), one a round,
/// and the attack goes on around it: no cast, no lost round.
#[test]
fn a_fight_word_heals_with_a_free_item_once_a_round_and_keeps_attacking() {
    let mut world = load(&seeing());
    let medpac = pack(&mut world, "g_i_medeqpmnt01", MEDPAC, 3);
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,heal=101,quiet=60,max=6000",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    let healed: Vec<u64> = out
        .report
        .events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ItemUsed { item, tick, .. } if *item == medpac => Some(tick.0),
            _ => None,
        })
        .collect();
    assert_eq!(healed.len(), 3, "{healed:?}");
    // The first may come before the fight begins (no limit out of combat); the rest are in it.
    for pair in healed[1..].windows(2) {
        assert!(
            pair[1] - pair[0] >= 180,
            "one free item a round: {healed:?}"
        );
    }
    assert!(
        !out.report
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::CastStarted { caster, .. } if *caster == player())),
        "a free item is no cast"
    );
    let attacks = out
        .report
        .events
        .iter()
        .filter(|e| {
            matches!(e, CoreEvent::AttackResolved { attacker, tick, .. }
                if *attacker == player() && tick.0 < healed[2])
        })
        .count();
    assert!(
        attacks >= 2,
        "the attack goes on between the medpacs: {attacks}"
    );
}

/// A hostile power is not cast again on a target that still has an effect of it (a
/// stun on the stunned); with no other target the points are kept and the fight goes on.
#[test]
fn a_fight_word_does_not_cast_a_power_on_a_target_that_still_has_its_effect() {
    let mut world = with_powers();
    world
        .test_apply_power_effect(
            creature(),
            cotoroid_core::EffectKind::AbilityIncrease {
                ability: 0,
                amount: 1,
            },
            6_000,
            1,
        )
        .expect("kept");
    let (script, engine) = build(
        &world,
        &[(
            "--attack",
            "after:prev+1@o=1:role=leader:fight=25,power=1,casts=2,quiet=60,max=1500,left=1",
        )],
    );
    let out = run(world, &script, &engine, 1_000);
    assert!(casts(&out.report.events).is_empty());
    let attacked =
        out.report.events.iter().any(
            |e| matches!(e, CoreEvent::AttackResolved { attacker, .. } if *attacker == player()),
        );
    assert!(attacked);
}

#[test]
fn hints_report_changes_no_order_of_a_fight() {
    let orders = |word: &str| {
        let mut world = load(&seeing());
        pack(&mut world, "g_w_fraggren01", GRENADE, 3);
        let (script, engine) = build(&world, &[("--attack", word)]);
        let out = run(world, &script, &engine, 1_200);
        let sum = summarize(
            &script,
            &out.driven,
            Some(&engine.borrow()),
            &out.report.events,
            1_200,
        );
        assert_eq!(sum.bad, 0, "{}", sum.text);
        assert!(sum.text.contains("hints "), "{}", sum.text);
        out.driven
    };
    let plain = orders("after:prev+1@o=1:role=leader:fight=25,frags=1,aside=1,quiet=60,max=6000");
    let report = orders(
        "after:prev+1@o=1:role=leader:fight=25,frags=1,aside=1,quiet=60,max=6000,hints=report",
    );
    assert!(!plain.is_empty());
    assert_eq!(
        plain, report,
        "the default is report, and it orders nothing"
    );
}
