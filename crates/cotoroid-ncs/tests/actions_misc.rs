// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The dice and logging routines of `actions::random` and `actions::log`.
//! (The vector routines and unit conversions are in `actions_vector.rs`.)

mod actions_common;

use actions_common::{action, ci, cs, ctx, invoke_with, registry};

use cotoroid_formats::ncs::{Ncs, Opcode};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::actions::log::{MAX_LOG_ENTRY_BYTES, PRINT_VECTOR_PREFIX};
use cotoroid_ncs::actions::{
    ActionEnv, DEFAULT_LOG_CAPACITY, LogEntry, LogKind, ScriptRng, SeededRng, SimpleEnv,
    StructStore, VecStructStore, convert, world_free_binder,
};
use cotoroid_ncs::vm::{
    ActionCall, BoundHost, HostError, HostValue, ObjectId, Outcome, Program, RunReport, Value,
    Vector, Vm,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

/// Dice cap, pinned independently of the implementation constant.
const MAX_DICE: i32 = 10_000;

// ---- helpers ------------------------------------------------------------------------

fn int_of(v: HostValue) -> i32 {
    match v {
        HostValue::Int(i) => i,
        other => panic!("expected an int, got {other:?}"),
    }
}

fn seeded_call(
    reg: &ActionRegistry,
    seed: u64,
    name: &str,
    args: Vec<HostValue>,
) -> (Result<HostValue, HostError>, SimpleEnv) {
    let mut env = SimpleEnv::with_seed(seed);
    let result = invoke_with(reg, &mut env, name, args);
    (result, env)
}

/// A scripted generator that counts how many numbers were drawn.
#[derive(Debug, Clone)]
struct ScriptedRng {
    outputs: Vec<u32>,
    draws: usize,
}

impl ScriptedRng {
    fn new(outputs: &[u32]) -> Self {
        Self {
            outputs: outputs.to_vec(),
            draws: 0,
        }
    }
}

impl ScriptRng for ScriptedRng {
    fn next_u32(&mut self) -> u32 {
        let v = self.outputs[self.draws % self.outputs.len()];
        self.draws += 1;
        v
    }
}

/// A host state with a scripted generator.
#[derive(Debug)]
struct TestEnv {
    rng: ScriptedRng,
    logs: Vec<LogEntry>,
    structs: VecStructStore,
}

impl TestEnv {
    fn new(outputs: &[u32]) -> Self {
        Self {
            rng: ScriptedRng::new(outputs),
            logs: Vec::new(),
            structs: VecStructStore::default(),
        }
    }
}

impl ActionEnv for TestEnv {
    fn rng(&mut self) -> &mut dyn ScriptRng {
        &mut self.rng
    }
    fn write_log(&mut self, entry: LogEntry) {
        self.logs.push(entry);
    }
    fn structs(&mut self) -> &mut dyn StructStore {
        &mut self.structs
    }
}

fn call_test_env(
    reg: &ActionRegistry,
    env: &mut TestEnv,
    name: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let binding = world_free_binder::<TestEnv>(reg).unwrap().bind(reg);
    let routine = reg.routine_by_name(name).unwrap();
    let context = ctx();
    let call = ActionCall {
        routine,
        supplied: u8::try_from(args.len()).unwrap(),
        args,
        extra: Vec::new(),
        context: &context,
    };
    binding.handler(routine.id).unwrap()(env, call)
}

const DICE: [(&str, u32); 9] = [
    ("d2", 2),
    ("d3", 3),
    ("d4", 4),
    ("d6", 6),
    ("d8", 8),
    ("d10", 10),
    ("d12", 12),
    ("d20", 20),
    ("d100", 100),
];

// ---- Random ---------------------------------------------------------------------------

#[test]
fn random_is_in_range_and_covers_every_value() {
    let reg = registry();
    for n in [1, 2, 3, 5, 6, 7, 10, 100] {
        let mut env = SimpleEnv::with_seed(7);
        let mut seen = vec![false; usize::try_from(n).unwrap()];
        for _ in 0..(n * 200) {
            let v = int_of(invoke_with(&reg, &mut env, "Random", vec![HostValue::Int(n)]).unwrap());
            assert!((0..n).contains(&v), "Random({n}) = {v}");
            seen[usize::try_from(v).unwrap()] = true;
        }
        assert!(seen.iter().all(|s| *s), "Random({n}) reaches every value");
    }
}

#[test]
fn random_with_a_non_positive_bound_is_zero_and_draws_nothing() {
    let reg = registry();
    for n in [0, -1, -100, i32::MIN] {
        let (result, env) = seeded_call(&reg, 5, "Random", vec![HostValue::Int(n)]);
        assert_eq!(int_of(result.unwrap()), 0, "Random({n})");
        assert_eq!(env.rng, SeededRng::new(5), "Random({n}) must not draw");
    }
}

#[test]
fn random_handles_the_largest_bounds() {
    let reg = registry();
    for n in [i32::MAX, i32::MAX - 1, 1 << 30, (1 << 30) + 1] {
        let (result, _) = seeded_call(&reg, 3, "Random", vec![HostValue::Int(n)]);
        let v = int_of(result.unwrap());
        assert!((0..n).contains(&v), "Random({n}) = {v}");
    }
}

#[test]
fn random_draw_counts_are_pinned() {
    let reg = registry();
    // Random(n) is one `below(n)`: one draw, plus one per rejected draw.
    // For n = 10 the rejection threshold is 2^32 mod 10 = 6.
    let mut env = TestEnv::new(&[7]);
    assert_eq!(
        int_of(call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(10)]).unwrap()),
        7
    );
    assert_eq!(env.rng.draws, 1);

    let mut env = TestEnv::new(&[0, 5, 6]);
    assert_eq!(
        int_of(call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(10)]).unwrap()),
        6
    );
    assert_eq!(
        env.rng.draws, 3,
        "0 and 5 are below the threshold and rejected"
    );

    // Even Random(1) consumes one number.
    let mut env = TestEnv::new(&[123]);
    assert_eq!(
        int_of(call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(1)]).unwrap()),
        0
    );
    assert_eq!(env.rng.draws, 1);

    // Random(n <= 0) consumes nothing.
    let mut env = TestEnv::new(&[123]);
    call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(0)]).unwrap();
    assert_eq!(env.rng.draws, 0);
}

#[test]
fn random_is_unbiased_by_rejection() {
    let reg = registry();
    // 2^32 mod 3 = 1: only the value 0 is rejected for a bound of 3.
    let mut env = TestEnv::new(&[0, 1]);
    assert_eq!(
        int_of(call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(3)]).unwrap()),
        1
    );
    assert_eq!(env.rng.draws, 2);
    // The top of the range is accepted and wraps modulo the bound.
    let mut env = TestEnv::new(&[u32::MAX]);
    assert_eq!(
        int_of(call_test_env(&reg, &mut env, "Random", vec![HostValue::Int(3)]).unwrap()),
        i32::try_from(u32::MAX % 3).unwrap()
    );

    // Over many seeded draws every residue is about equally likely.
    let mut counts = [0usize; 3];
    let mut env = SimpleEnv::with_seed(99);
    for _ in 0..30_000 {
        let v = int_of(invoke_with(&reg, &mut env, "Random", vec![HostValue::Int(3)]).unwrap());
        counts[usize::try_from(v).unwrap()] += 1;
    }
    for c in counts {
        assert!((9_000..11_000).contains(&c), "{counts:?}");
    }
}

// ---- dice -----------------------------------------------------------------------------

#[test]
fn every_die_reaches_every_face_and_never_leaves_its_range() {
    let reg = registry();
    for (name, sides) in DICE {
        let mut env = SimpleEnv::with_seed(11);
        let mut seen = vec![false; usize::try_from(sides).unwrap()];
        for _ in 0..(sides * 100) {
            let v = int_of(invoke_with(&reg, &mut env, name, vec![HostValue::Int(1)]).unwrap());
            let sides_i = i32::try_from(sides).unwrap();
            assert!((1..=sides_i).contains(&v), "{name}(1) = {v}");
            seen[usize::try_from(v - 1).unwrap()] = true;
        }
        assert!(seen.iter().all(|s| *s), "{name} reaches every face");
    }
}

#[test]
fn d6_faces_are_roughly_uniform() {
    let reg = registry();
    let mut counts = [0usize; 6];
    let mut env = SimpleEnv::with_seed(2024);
    for _ in 0..60_000 {
        let v = int_of(invoke_with(&reg, &mut env, "d6", vec![HostValue::Int(1)]).unwrap());
        counts[usize::try_from(v - 1).unwrap()] += 1;
    }
    for c in counts {
        assert!((9_000..11_000).contains(&c), "{counts:?}");
    }
}

#[test]
fn dice_totals_stay_within_the_possible_range() {
    let reg = registry();
    for (name, sides) in DICE {
        let sides = i32::try_from(sides).unwrap();
        for count in [1, 2, 3, 10, 50] {
            let mut env = SimpleEnv::with_seed(5);
            for _ in 0..20 {
                let v =
                    int_of(invoke_with(&reg, &mut env, name, vec![HostValue::Int(count)]).unwrap());
                assert!(
                    (count..=count * sides).contains(&v),
                    "{name}({count}) = {v}"
                );
            }
        }
    }
}

#[test]
fn dice_map_a_draw_to_a_face_as_one_plus_remainder() {
    let reg = registry();
    // d6: threshold 2^32 mod 6 = 4. Draws 4, 5, 6, 7 are accepted and give
    // faces 5, 6, 1, 2.
    let mut env = TestEnv::new(&[4, 5, 6, 7]);
    let total = int_of(call_test_env(&reg, &mut env, "d6", vec![HostValue::Int(4)]).unwrap());
    assert_eq!(total, 5 + 6 + 1 + 2);
    assert_eq!(env.rng.draws, 4);

    // A rejected draw costs one more number and does not change the face.
    let mut env = TestEnv::new(&[0, 9]);
    let total = int_of(call_test_env(&reg, &mut env, "d6", vec![HostValue::Int(1)]).unwrap());
    assert_eq!(total, 9 % 6 + 1);
    assert_eq!(env.rng.draws, 2);
}

#[test]
fn a_dice_count_below_one_rolls_once() {
    let reg = registry();
    for count in [0, -1, -1000, i32::MIN] {
        for (name, _) in DICE {
            let mut env = TestEnv::new(&[1_000_003]);
            let total =
                int_of(call_test_env(&reg, &mut env, name, vec![HostValue::Int(count)]).unwrap());
            assert!(total >= 1, "{name}({count}) = {total}");
            assert_eq!(env.rng.draws, 1, "{name}({count}) rolls exactly one die");
        }
    }
}

#[test]
fn a_huge_dice_count_is_capped() {
    let reg = registry();
    assert_eq!(MAX_DICE, 10_000);
    for count in [10_000, 10_001, 1_000_000, i32::MAX] {
        // Every draw is the largest face, so the total is the cap times
        // the number of sides, with no overflow.
        let mut env = TestEnv::new(&[u32::MAX]);
        let total =
            int_of(call_test_env(&reg, &mut env, "d100", vec![HostValue::Int(count)]).unwrap());
        // u32::MAX mod 100 = 95, so each roll is 96.
        assert_eq!(total, 96 * 10_000, "d100({count})");
        assert_eq!(env.rng.draws, 10_000, "d100({count}) draws");
    }
    let mut env = TestEnv::new(&[5]);
    let total =
        int_of(call_test_env(&reg, &mut env, "d6", vec![HostValue::Int(i32::MAX)]).unwrap());
    assert_eq!(total, 6 * 10_000);
    assert_eq!(env.rng.draws, 10_000);
}

#[test]
fn the_same_seed_gives_the_same_rolls_and_a_different_seed_does_not() {
    let reg = registry();
    let sequence = |seed: u64| -> Vec<i32> {
        let mut env = SimpleEnv::with_seed(seed);
        let mut out = Vec::new();
        for i in 0..50 {
            let name = DICE[i % DICE.len()].0;
            out.push(int_of(
                invoke_with(
                    &reg,
                    &mut env,
                    name,
                    vec![HostValue::Int(1 + (i as i32 % 4))],
                )
                .unwrap(),
            ));
            out.push(int_of(
                invoke_with(&reg, &mut env, "Random", vec![HostValue::Int(1000)]).unwrap(),
            ));
        }
        out
    };
    assert_eq!(sequence(1234), sequence(1234));
    assert_ne!(sequence(1234), sequence(1235));
}

#[test]
fn dice_and_random_share_one_stream_in_call_order() {
    let reg = registry();
    // d6(2) then Random(100) is three below() calls in a row; replaying the
    // same stream by hand gives the same answers.
    let mut env = SimpleEnv::with_seed(77);
    let a = int_of(invoke_with(&reg, &mut env, "d6", vec![HostValue::Int(2)]).unwrap());
    let b = int_of(invoke_with(&reg, &mut env, "Random", vec![HostValue::Int(100)]).unwrap());

    let mut rng = SeededRng::new(77);
    let r1 = i32::try_from(rng.below(6)).unwrap() + 1;
    let r2 = i32::try_from(rng.below(6)).unwrap() + 1;
    let r3 = i32::try_from(rng.below(100)).unwrap();
    assert_eq!((a, b), (r1 + r2, r3));
    assert_eq!(env.rng, rng, "the same number of draws was consumed");
}

// ---- logging ---------------------------------------------------------------------------

fn text(entry: &LogEntry) -> &[u8] {
    entry.text.as_bytes()
}

#[test]
fn print_string_logs_the_raw_bytes_once() {
    let reg = registry();
    for bytes in [b"hello".to_vec(), Vec::new(), vec![0xE9, 0x00, 0xFF, b'\n']] {
        let (result, env) = seeded_call(
            &reg,
            0,
            "PrintString",
            vec![HostValue::String(bytes.clone().into())],
        );
        assert_eq!(result.unwrap(), HostValue::Void);
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].kind, LogKind::Print);
        assert_eq!(text(&env.logs[0]), bytes.as_slice());
    }
}

#[test]
fn print_integer_is_decimal() {
    let reg = registry();
    for n in [0, 1, -1, 42, i32::MAX, i32::MIN] {
        let (result, env) = seeded_call(&reg, 0, "PrintInteger", vec![HostValue::Int(n)]);
        assert_eq!(result.unwrap(), HostValue::Void);
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].kind, LogKind::Print);
        assert_eq!(text(&env.logs[0]), n.to_string().as_bytes());
    }
}

#[test]
fn print_float_uses_the_float_formatter_with_the_given_width_and_decimals() {
    let reg = registry();
    for (v, w, d) in [
        (1.5f32, 18, 9),
        (1.5, 0, 2),
        (-0.25, 10, 3),
        (f32::NAN, 18, 9),
        (f32::INFINITY, 5, 1),
        (123_456.79, 0, 0),
        (1.0, -1, -1),
        (1.0, i32::MAX, i32::MAX),
    ] {
        let (result, env) = seeded_call(
            &reg,
            0,
            "PrintFloat",
            vec![HostValue::Float(v), HostValue::Int(w), HostValue::Int(d)],
        );
        assert_eq!(result.unwrap(), HostValue::Void);
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].kind, LogKind::Print);
        let full = convert::format_float(v, w, d);
        let want = &full[..full.len().min(MAX_LOG_ENTRY_BYTES)];
        assert_eq!(text(&env.logs[0]), want);
    }
}

#[test]
fn print_object_uses_the_object_formatter() {
    let reg = registry();
    for o in [
        ObjectId::INVALID,
        ObjectId(0),
        ObjectId(0x1234),
        ObjectId(u32::MAX),
    ] {
        let (result, env) = seeded_call(&reg, 0, "PrintObject", vec![HostValue::Object(o)]);
        assert_eq!(result.unwrap(), HostValue::Void);
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].kind, LogKind::Print);
        assert_eq!(text(&env.logs[0]), convert::object_to_string(o).as_slice());
    }
}

#[test]
fn print_vector_prefixes_only_when_asked() {
    let reg = registry();
    let v = Vector::new(1.0, -2.5, 0.0);
    let components = {
        let mut s = Vec::new();
        for (label, c) in [("x=", v.x), ("y=", v.y), ("z=", v.z)] {
            if !s.is_empty() {
                s.push(b' ');
            }
            s.extend_from_slice(label.as_bytes());
            s.extend_from_slice(&convert::format_float(c, 0, 6));
        }
        s
    };
    for prepend in [0, 1, 2, -1, i32::MIN] {
        let (result, env) = seeded_call(
            &reg,
            0,
            "PrintVector",
            vec![HostValue::Vector(v), HostValue::Int(prepend)],
        );
        assert_eq!(result.unwrap(), HostValue::Void);
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].kind, LogKind::Print);
        let got = text(&env.logs[0]);
        if prepend == 0 {
            assert_eq!(got, components.as_slice());
        } else {
            let mut want = PRINT_VECTOR_PREFIX.to_vec();
            want.push(b' ');
            want.extend_from_slice(&components);
            assert_eq!(got, want.as_slice(), "bPrepend = {prepend}");
        }
    }
    assert_eq!(PRINT_VECTOR_PREFIX, b"PRINTVECTOR:");
}

#[test]
fn timestamped_entries_have_their_own_kind() {
    let reg = registry();
    let (result, env) = seeded_call(
        &reg,
        0,
        "WriteTimestampedLogEntry",
        vec![HostValue::String("module loaded".into())],
    );
    assert_eq!(result.unwrap(), HostValue::Void);
    assert_eq!(env.logs.len(), 1);
    assert_eq!(env.logs[0].kind, LogKind::Timestamped);
    assert_eq!(text(&env.logs[0]), b"module loaded");
}

#[test]
fn log_entries_arrive_in_call_order() {
    let reg = registry();
    let mut env = SimpleEnv::default();
    invoke_with(
        &reg,
        &mut env,
        "PrintString",
        vec![HostValue::String("a".into())],
    )
    .unwrap();
    invoke_with(&reg, &mut env, "PrintInteger", vec![HostValue::Int(2)]).unwrap();
    invoke_with(
        &reg,
        &mut env,
        "WriteTimestampedLogEntry",
        vec![HostValue::String("c".into())],
    )
    .unwrap();
    invoke_with(
        &reg,
        &mut env,
        "PrintString",
        vec![HostValue::String("d".into())],
    )
    .unwrap();
    let kinds: Vec<LogKind> = env.logs.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            LogKind::Print,
            LogKind::Print,
            LogKind::Timestamped,
            LogKind::Print
        ]
    );
    let texts: Vec<&[u8]> = env.logs.iter().map(text).collect();
    assert_eq!(texts, [&b"a"[..], b"2", b"c", b"d"]);
}

#[test]
fn long_strings_are_cut_to_the_entry_limit() {
    let reg = registry();
    assert_eq!(MAX_LOG_ENTRY_BYTES, 4096);
    let long = vec![b'x'; 65_536];
    for name in ["PrintString", "WriteTimestampedLogEntry"] {
        let (result, env) =
            seeded_call(&reg, 0, name, vec![HostValue::String(long.clone().into())]);
        result.unwrap();
        assert_eq!(env.logs.len(), 1);
        assert_eq!(env.logs[0].text.len(), MAX_LOG_ENTRY_BYTES);
    }
    // A string exactly at the limit is kept whole.
    let exact = vec![b'y'; MAX_LOG_ENTRY_BYTES];
    let (_, env) = seeded_call(
        &reg,
        0,
        "PrintString",
        vec![HostValue::String(exact.clone().into())],
    );
    assert_eq!(text(&env.logs[0]), exact.as_slice());
}

#[test]
fn a_full_sink_does_not_make_the_call_fail() {
    let reg = registry();
    let mut env = SimpleEnv::default();
    for _ in 0..DEFAULT_LOG_CAPACITY + 3 {
        invoke_with(&reg, &mut env, "PrintInteger", vec![HostValue::Int(1)]).unwrap();
    }
    assert_eq!(env.logs.len(), DEFAULT_LOG_CAPACITY);
    assert_eq!(env.dropped_logs, 3);
}

#[test]
fn logging_does_not_touch_the_generator_or_the_struct_store() {
    let reg = registry();
    let (_, env) = seeded_call(&reg, 9, "PrintString", vec![HostValue::String("x".into())]);
    assert_eq!(env.rng, SeededRng::new(9));
    assert!(env.structs.is_empty());
}

// ---- binding ---------------------------------------------------------------------------

#[test]
fn dice_and_log_handlers_bind_exactly() {
    let reg = registry();
    let binding = actions_common::binding(&reg);
    let report = binding.report();
    assert!(report.mismatched.is_empty(), "{:?}", report.mismatched);
    assert!(report.extra.is_empty(), "{:?}", report.extra);
    for name in [
        "Random",
        "d2",
        "d3",
        "d4",
        "d6",
        "d8",
        "d10",
        "d12",
        "d20",
        "d100",
        "PrintString",
        "PrintInteger",
        "PrintFloat",
        "PrintObject",
        "PrintVector",
        "WriteTimestampedLogEntry",
    ] {
        let id = reg.routine_by_name(name).unwrap().id;
        assert!(binding.handler(id).is_some(), "{name} is bound");
    }
}

// ---- property tests --------------------------------------------------------------------------

fn runner() -> TestRunner {
    TestRunner::new(Config {
        cases: 512,
        ..Config::default()
    })
}

fn any_float() -> impl Strategy<Value = f32> {
    prop_oneof![
        3 => any::<u32>().prop_map(f32::from_bits),
        1 => prop::sample::select(vec![
            0.0f32, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN,
            f32::from_bits(1),
        ]),
        2 => -1000.0f32..1000.0,
    ]
}

fn any_int() -> impl Strategy<Value = i32> {
    prop_oneof![
        4 => any::<i32>(),
        2 => prop::sample::select(vec![0, 1, -1, 2, 6, 100, i32::MAX, i32::MIN, 10_000, 10_001]),
        2 => -20i32..200,
    ]
}

#[test]
fn proptest_random_and_dice_never_fail_and_stay_bounded() {
    let reg = registry();
    runner()
        .run(&(any_int(), any::<u64>()), |(n, seed)| {
            let mut env = SimpleEnv::with_seed(seed);
            let r = int_of(invoke_with(&reg, &mut env, "Random", vec![HostValue::Int(n)]).unwrap());
            if n > 0 {
                prop_assert!((0..n).contains(&r));
            } else {
                prop_assert_eq!(r, 0);
            }
            for (name, sides) in DICE {
                let before = env.rng.clone();
                let v = int_of(invoke_with(&reg, &mut env, name, vec![HostValue::Int(n)]).unwrap());
                let rolls = i64::from(n.clamp(1, MAX_DICE));
                prop_assert!(
                    (rolls..=rolls * i64::from(sides)).contains(&i64::from(v)),
                    "{name}({n}) = {v}"
                );
                prop_assert_ne!(before, env.rng.clone(), "{} consumed numbers", name);
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn proptest_logging_never_fails_and_logs_exactly_one_entry() {
    let reg = registry();
    let bytes = prop::collection::vec(any::<u8>(), 0..6000);
    runner()
        .run(
            &(
                bytes,
                any_int(),
                any_float(),
                any_int(),
                any_int(),
                any::<u32>(),
                (any_float(), any_float(), any_float()),
            ),
            |(s, i, f, w, d, o, (x, y, z))| {
                let calls: Vec<(&str, Vec<HostValue>, LogKind)> = vec![
                    (
                        "PrintString",
                        vec![HostValue::String(s.clone().into())],
                        LogKind::Print,
                    ),
                    ("PrintInteger", vec![HostValue::Int(i)], LogKind::Print),
                    (
                        "PrintFloat",
                        vec![HostValue::Float(f), HostValue::Int(w), HostValue::Int(d)],
                        LogKind::Print,
                    ),
                    (
                        "PrintObject",
                        vec![HostValue::Object(ObjectId(o))],
                        LogKind::Print,
                    ),
                    (
                        "PrintVector",
                        vec![HostValue::Vector(Vector::new(x, y, z)), HostValue::Int(i)],
                        LogKind::Print,
                    ),
                    (
                        "WriteTimestampedLogEntry",
                        vec![HostValue::String(s.into())],
                        LogKind::Timestamped,
                    ),
                ];
                for (name, args, kind) in calls {
                    let (result, env) = seeded_call(&reg, 0, name, args);
                    prop_assert_eq!(result.unwrap(), HostValue::Void);
                    prop_assert_eq!(env.logs.len(), 1, "{}", name);
                    prop_assert_eq!(env.logs[0].kind, kind);
                    prop_assert!(env.logs[0].text.len() <= MAX_LOG_ENTRY_BYTES);
                }
                Ok(())
            },
        )
        .unwrap();
}

// ---- VM level ----------------------------------------------------------------------------

fn run_seeded(
    reg: &ActionRegistry,
    seed: u64,
    ops: Vec<(Opcode, cotoroid_formats::ncs::Operands)>,
) -> (RunReport, SimpleEnv) {
    let ncs = Ncs::assemble(ops).unwrap();
    let program = Program::from_ncs("synthetic", ncs).unwrap();
    let binding = actions_common::binding(reg);
    let mut host = BoundHost::new(&binding, SimpleEnv::with_seed(seed));
    let report = Vm::new(reg).run(&program, &ctx(), &mut host);
    (report, host.state)
}

fn top_int(report: &RunReport) -> i32 {
    match &report.outcome {
        Outcome::Completed {
            return_value: Some(Value::Int(i)),
        } => *i,
        other => panic!("expected an int result, got {other:?}"),
    }
}

#[test]
fn vm_random_is_bounded_for_many_seeds() {
    let reg = registry();
    for seed in 0..64 {
        let (report, _) = run_seeded(&reg, seed, vec![ci(10), action(&reg, "Random", 1)]);
        assert!((0..10).contains(&top_int(&report)), "seed {seed}");
    }
}

#[test]
fn vm_random_of_zero_is_zero() {
    let reg = registry();
    let (report, env) = run_seeded(&reg, 3, vec![ci(0), action(&reg, "Random", 1)]);
    assert_eq!(top_int(&report), 0);
    assert_eq!(env.rng, SeededRng::new(3));
}

#[test]
fn vm_dice_match_the_direct_call_for_the_same_seed() {
    let reg = registry();
    for seed in [1u64, 2, 3] {
        let (report, _) = run_seeded(&reg, seed, vec![ci(3), action(&reg, "d6", 1)]);
        let mut env = SimpleEnv::with_seed(seed);
        let direct = int_of(invoke_with(&reg, &mut env, "d6", vec![HostValue::Int(3)]).unwrap());
        assert_eq!(top_int(&report), direct);
        assert!((3..=18).contains(&direct));
    }
}

#[test]
fn vm_omitted_dice_count_rolls_one_die() {
    let reg = registry();
    let (report, env) = run_seeded(&reg, 4, vec![action(&reg, "d20", 0)]);
    assert!((1..=20).contains(&top_int(&report)));
    let mut rng = SeededRng::new(4);
    rng.below(20);
    assert_eq!(env.rng, rng, "exactly one die was rolled");
}

#[test]
fn vm_print_string_and_integer_reach_the_sink() {
    let reg = registry();
    let (report, env) = run_seeded(
        &reg,
        0,
        vec![
            cs("hello"),
            action(&reg, "PrintString", 1),
            ci(7),
            action(&reg, "PrintInteger", 1),
            cs("stamp"),
            action(&reg, "WriteTimestampedLogEntry", 1),
        ],
    );
    assert!(
        matches!(report.outcome, Outcome::Completed { .. }),
        "{:?}",
        report.outcome
    );
    assert_eq!(env.logs.len(), 3);
    assert_eq!(
        (env.logs[0].kind, text(&env.logs[0])),
        (LogKind::Print, &b"hello"[..])
    );
    assert_eq!(
        (env.logs[1].kind, text(&env.logs[1])),
        (LogKind::Print, &b"7"[..])
    );
    assert_eq!(
        (env.logs[2].kind, text(&env.logs[2])),
        (LogKind::Timestamped, &b"stamp"[..])
    );
    assert!(report.stack.is_empty(), "void routines leave nothing");
}
