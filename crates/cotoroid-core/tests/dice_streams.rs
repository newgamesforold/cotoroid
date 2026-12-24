// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR-0051: a change in one fight, or anything that draws a die elsewhere,
//! must not change the rolls of a later, unrelated fight. On the synthetic
//! module with hand-assembled scripts. Nothing here comes from game content.

use crate::combat_common;
use crate::party_common;
use crate::scripts_common;

use std::collections::BTreeMap;

use combat_common::{attack, cmd, load, module, player};
use cotoroid_core::World;
use cotoroid_core::combat::dice::{CombatDice, StreamDomain, VariantStream, stream_key, text_id};
use cotoroid_core::script::CoreRng;
use cotoroid_formats::gff::Value;
use cotoroid_ncs::actions::ScriptRng;
use cotoroid_protocol::{Command, CoreEvent, EntityId, QueueMode};
use proptest::prelude::*;
use scripts_common::{E, St, TestModule, call, d, s};

const FOE_A: &str = "SYN_CREATURE";
const FOE_B: &str = "SYN_FOE_B";

/// Long enough for many rounds with nobody dying.
fn tough(m: &mut TestModule, template: &str) {
    for field in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set(template, field, Value::Short(3000));
    }
}

/// The player and two foes that never die or answer.
fn two_foes() -> TestModule {
    let mut m = module();
    tough(&mut m, "syn_c.utc");
    party_common::add_creature(&mut m, FOE_B, [2.0, 1.5, 0.0]);
    m
}

fn tagged(world: &World, tag: &str) -> EntityId {
    world
        .module_view()
        .expect("a module")
        .entities
        .iter()
        .find(|e| e.tag.as_deref() == Some(tag))
        .unwrap_or_else(|| panic!("no {tag}"))
        .id
}

/// One attack's dice: the d20, the confirmation and the damage dice.
fn faces(e: &CoreEvent) -> Option<(EntityId, EntityId, u32, String)> {
    let CoreEvent::AttackResolved {
        attacker,
        target,
        roll,
        ..
    } = e
    else {
        return None;
    };
    Some((*attacker, *target, *roll, format!("{e:?}")))
}

/// The natural d20s of `attacker` against `target`, in order.
fn rolls_of(events: &[CoreEvent], attacker: EntityId, target: EntityId) -> Vec<u32> {
    events
        .iter()
        .filter_map(faces)
        .filter(|(a, t, ..)| *a == attacker && *t == target)
        .map(|(_, _, r, _)| r)
        .collect()
}

/// Steps `world` to `end`, giving the commands of each tick.
fn play(world: &mut World, end: u64, script: &dyn Fn(u64) -> Vec<Command>) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    while world.tick().0 < end {
        let t = world.tick().0 + 1;
        let (events, _) = world.step(&script(t));
        out.extend(events);
    }
    out
}

/// The player fights `first` from tick 5, then `second` from `switch` to
/// `end`. Returns everything that happened.
fn two_fights(m: &TestModule, seed: u64, switch: u64, end: u64) -> (World, Vec<CoreEvent>) {
    let mut world = load(m, seed);
    let (a, b) = (tagged(&world, FOE_A), tagged(&world, FOE_B));
    let events = play(&mut world, end, &|t| {
        if t == 5 {
            vec![cmd(1, attack(a, QueueMode::Replace))]
        } else if t == switch {
            vec![cmd(2, attack(b, QueueMode::Replace))]
        } else {
            Vec::new()
        }
    });
    (world, events)
}

#[test]
fn more_rounds_in_the_first_fight_move_no_roll_of_the_second() {
    let m = two_foes();
    let (short_world, short) = two_fights(&m, 7, 400, 3000);
    let (_, long) = two_fights(&m, 7, 1300, 3900);
    let (a, b) = (tagged(&short_world, FOE_A), tagged(&short_world, FOE_B));
    let first_short = rolls_of(&short, player(), a);
    let first_long = rolls_of(&long, player(), a);
    assert!(
        first_long.len() > first_short.len(),
        "more dice in the first"
    );
    assert_eq!(first_short, first_long[..first_short.len()]);
    let second_short = rolls_of(&short, player(), b);
    let second_long = rolls_of(&long, player(), b);
    assert!(second_short.len() >= 10, "a real second fight");
    assert_eq!(second_short.len(), second_long.len());
    assert_eq!(
        second_short, second_long,
        "the second fight rolled the same"
    );
}

#[test]
fn one_extra_die_in_the_first_fight_moves_no_roll_of_the_second() {
    let m = two_foes();
    let run = |perturb: bool| {
        let mut world = load(&m, 11);
        let (a, b) = (tagged(&world, FOE_A), tagged(&world, FOE_B));
        let mut events = play(&mut world, 200, &|t| {
            if t == 5 {
                vec![cmd(1, attack(a, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        });
        if perturb {
            // A rule that draws one more die in this fight, and a saving
            // throw, and a Force resistance.
            world.test_draw_combat_streams(20, 4);
            let _ = world.saving_throw(player(), cotoroid_protocol::SaveKind::Will, 10, 0);
            let _ = world.resist_force(Some(player()), a);
        }
        events.extend(play(&mut world, 3000, &|t| {
            if t == 400 {
                vec![cmd(2, attack(b, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        }));
        rolls_of(&events, player(), b)
    };
    let plain = run(false);
    assert!(plain.len() >= 10);
    assert_eq!(plain, run(true));
}

#[test]
fn the_same_fight_later_rolls_the_same() {
    let m = two_foes();
    let run = |start: u64| {
        let mut world = load(&m, 3);
        let a = tagged(&world, FOE_A);
        let events = play(&mut world, start + 2000, &|t| {
            if t == start {
                vec![cmd(1, attack(a, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        });
        rolls_of(&events, player(), a)
    };
    let early = run(5);
    assert!(early.len() >= 8);
    assert_eq!(early, run(5 + 317), "no tick in the key");
}

/// Forcing the first attack's d20 to 1 makes it a miss, which draws fewer dice
/// than a hit: the next rounds roll what they would have.
#[test]
fn a_miss_or_a_hit_moves_no_later_attack_of_the_same_fight() {
    let m = two_foes();
    let run = |force: &[u32]| {
        let mut world = load(&m, 21);
        let a = tagged(&world, FOE_A);
        world.force_combat_rolls(force);
        let events = play(&mut world, 1500, &|t| {
            if t == 5 {
                vec![cmd(1, attack(a, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        });
        rolls_of(&events, player(), a)
    };
    let (miss, hit) = (run(&[1]), run(&[20, 1, 1]));
    assert_eq!((miss[0], hit[0]), (1, 20));
    assert_eq!(miss.len(), hit.len());
    assert_eq!(miss[1..], hit[1..]);
}

/// `PrintString(IntToString(Random(1000000)))`.
fn print_random() -> St {
    d(
        "PrintString",
        vec![call(
            "IntToString",
            vec![call("Random", vec![E::I(1_000_000)])],
        )],
    )
}

/// A script's `Random` beforehand moves neither a roll of a fight nor another
/// script's numbers.
#[test]
fn an_extra_random_in_a_script_moves_no_other_script_and_no_roll() {
    let run = |extra: usize| {
        let mut m = two_foes();
        m.script("t_other", vec![print_random(), print_random()]);
        let mut body: Vec<St> = (0..extra).map(|_| print_random()).collect();
        body.push(d("ExecuteScript", vec![s("t_other"), E::SelfObj]));
        m.script("t_load", body);
        m.on_module_load("t_load");
        let mut world = load(&m, 5);
        let a = tagged(&world, FOE_A);
        let events = play(&mut world, 1500, &|t| {
            if t == 5 {
                vec![cmd(1, attack(a, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        });
        let log: Vec<String> = world
            .scripts()
            .expect("scripts")
            .log
            .iter()
            .map(|(_, t)| t.clone())
            .collect();
        let other = log[log.len() - 2..].to_vec();
        assert_eq!(log.len(), extra + 2);
        (other, rolls_of(&events, player(), a))
    };
    let plain = run(0);
    assert!(plain.1.len() >= 5);
    assert_eq!(plain, run(1));
    assert_eq!(plain, run(4));
}

/// Scripts of two objects: the `Random` of one is not the other's, while one
/// script on one object still gets a sequence, not one number.
#[test]
fn a_scripts_numbers_are_a_sequence_of_its_own() {
    let mut m = two_foes();
    m.script(
        "t_load",
        vec![print_random(), print_random(), print_random()],
    );
    m.on_module_load("t_load");
    let mut world = load(&m, 5);
    play(&mut world, 2, &|_| Vec::new());
    let log = &world.scripts().expect("scripts").log;
    assert_eq!(log.len(), 3);
    assert!(log[0].1 != log[1].1 && log[1].1 != log[2].1, "it advances");
}

/// `n` creatures of another template made first shift every later handle, and
/// not the rolls against the creature made after them.
#[test]
fn objects_spawned_earlier_shift_handles_and_not_rolls() {
    let run = |others_first: usize| {
        let mut m = module();
        tough(&mut m, "syn_c.utc");
        let base = m.current("syn_c.utc").expect("template");
        m.file("t_other.utc", base);
        let create = |template: &str| {
            d(
                "CreateObject",
                vec![
                    E::I(1),
                    s(template),
                    call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]),
                    E::I(0),
                ],
            )
        };
        let mut body: Vec<St> = (0..others_first).map(|_| create("t_other")).collect();
        body.push(create("syn_c"));
        m.script("t_load", body);
        m.on_module_load("t_load");
        let mut world = load(&m, 13);
        play(&mut world, 2, &|_| Vec::new());
        let made = world
            .created_objects()
            .iter()
            .find(|r| r.template == "syn_c")
            .expect("made")
            .id;
        let events = play(&mut world, 1500, &|t| {
            if t == 5 {
                vec![cmd(1, attack(made, QueueMode::Replace))]
            } else {
                Vec::new()
            }
        });
        (made, rolls_of(&events, player(), made))
    };
    let (handle_a, plain) = run(0);
    let (handle_b, shifted) = run(3);
    assert_ne!(handle_a, handle_b, "the handles did shift");
    assert!(plain.len() >= 5);
    assert_eq!(plain, shifted);
}

#[test]
fn the_seed_still_decides_every_roll() {
    let m = two_foes();
    let rolls = |seed: u64| two_fights(&m, seed, 400, 3000).1;
    let d20s = |e: &[CoreEvent]| e.iter().filter_map(faces).map(|f| f.2).collect::<Vec<_>>();
    assert_eq!(rolls(1), rolls(1), "the same seed replays exactly");
    assert_ne!(
        d20s(&rolls(1)),
        d20s(&rolls(2)),
        "another seed rolls others"
    );
}

/// Two fighters with no stream between them but the key: the two directions
/// of a pair are different streams.
#[test]
fn the_keys_of_a_pair_are_ordered() {
    let (x, y) = (text_id("x"), text_id("y"));
    assert_ne!(
        stream_key(StreamDomain::AttackRounds, &[x, y]),
        stream_key(StreamDomain::AttackRounds, &[y, x])
    );
}

proptest! {
    /// Whatever order events of many scopes come in, each scope gets the same
    /// faces it gets alone.
    #[test]
    fn a_scope_rolls_the_same_in_any_interleaving(
        seed in any::<u64>(),
        plan in proptest::collection::vec((0u64..6, 1u32..5), 1..120),
    ) {
        let scope = |s: u64| stream_key(StreamDomain::Save, &[s]);
        let mut mixed = CombatDice::new(seed);
        let mut got: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
        for (s, dice) in &plan {
            mixed.open_next(scope(*s));
            let e = got.entry(*s).or_default();
            for _ in 0..*dice {
                e.push(mixed.roll(20));
            }
        }
        for (s, faces) in got {
            let mut alone = CombatDice::new(seed);
            let mut want = Vec::new();
            for (_, dice) in plan.iter().filter(|(t, _)| *t == s) {
                alone.open_next(scope(s));
                for _ in 0..*dice {
                    want.push(alone.roll(20));
                }
            }
            prop_assert_eq!(faces, want);
        }
    }

    /// The same for the scripts' generator and the variant picks, with a
    /// clone (what a save and a restore keep) taken anywhere.
    #[test]
    fn a_position_survives_moves_and_a_copy(
        seed in any::<u64>(),
        plan in proptest::collection::vec(0u64..5, 1..200),
        cut in 0usize..200,
    ) {
        let key = |s: u64| stream_key(StreamDomain::Script, &[s]);
        let mut live = CoreRng::new(seed);
        let mut variants = VariantStream::new(seed);
        let mut got: BTreeMap<u64, Vec<(u32, usize)>> = BTreeMap::new();
        for (i, s) in plan.iter().enumerate() {
            if i == cut {
                live = live.clone();
                variants = variants.clone();
            }
            live.select(key(*s));
            variants.select(key(*s));
            got.entry(*s).or_default().push((live.next_u32(), variants.pick(7)));
        }
        for (s, seen) in got {
            let mut alone = CoreRng::new(seed);
            let mut alone_v = VariantStream::new(seed);
            alone.select(key(s));
            alone_v.select(key(s));
            let want: Vec<(u32, usize)> =
                seen.iter().map(|_| (alone.next_u32(), alone_v.pick(7))).collect();
            prop_assert_eq!(seen, want);
        }
    }
}
