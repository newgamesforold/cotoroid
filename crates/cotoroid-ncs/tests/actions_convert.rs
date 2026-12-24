// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The conversion handlers: `IntToFloat`, `FloatToInt`, `IntToString`,
//! `FloatToString`, `StringToInt`, `StringToFloat`, `IntToHexString` and
//! `ObjectToString`. Every input is synthetic. Each table row pins a decision
//! recorded in `src/actions/convert.rs`.

mod actions_common;

use std::sync::OnceLock;

use actions_common::{action, cf, ci, cs, invoke, registry, run_script};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::actions::convert::{self, MAX_TEXT_LEN};
use cotoroid_ncs::actions::{SimpleEnv, world_free_binding};
use cotoroid_ncs::vm::{HostError, HostValue, ObjectId, Outcome, ScriptString, Value};
use proptest::prelude::*;

fn reg() -> &'static ActionRegistry {
    static REG: OnceLock<ActionRegistry> = OnceLock::new();
    REG.get_or_init(registry)
}

fn call(name: &str, args: Vec<HostValue>) -> Result<HostValue, HostError> {
    invoke(reg(), name, args)
}

fn s(text: &[u8]) -> HostValue {
    HostValue::String(ScriptString::new(text))
}

fn text(v: HostValue) -> Vec<u8> {
    match v {
        HostValue::String(s) => s.as_bytes().to_vec(),
        other => panic!("expected a string, got {other:?}"),
    }
}

fn to_str(name: &str, args: Vec<HostValue>) -> Vec<u8> {
    text(call(name, args).unwrap())
}

fn float_to_string(v: f32, width: i32, decimals: i32) -> String {
    let out = to_str(
        "FloatToString",
        vec![
            HostValue::Float(v),
            HostValue::Int(width),
            HostValue::Int(decimals),
        ],
    );
    assert_eq!(out, convert::format_float(v, width, decimals));
    String::from_utf8(out).unwrap()
}

fn str_to_int(t: &[u8]) -> i32 {
    match call("StringToInt", vec![s(t)]).unwrap() {
        HostValue::Int(v) => v,
        other => panic!("{other:?}"),
    }
}

fn str_to_float(t: &[u8]) -> f32 {
    match call("StringToFloat", vec![s(t)]).unwrap() {
        HostValue::Float(v) => v,
        other => panic!("{other:?}"),
    }
}

// ---- FloatToString ------------------------------------------------------------

#[test]
fn float_to_string_table() {
    let cases: &[(f32, i32, i32, &str)] = &[
        // rounding: exact decimal expansion, ties to even
        (0.125, 0, 2, "0.12"),
        (0.375, 0, 2, "0.38"),
        (0.625, 0, 2, "0.62"),
        (2.5, 0, 0, "2."),
        (3.5, 0, 0, "4."),
        (0.5, 0, 0, "0."),
        (1.5, 0, 0, "2."),
        (-2.5, 0, 0, "-2."),
        (-0.5, 0, 0, "-0."),
        // not ties: the f32 nearest 0.15 is a little above it, 0.35 a little below
        (0.15, 0, 1, "0.2"),
        (0.25, 0, 1, "0.2"),
        (0.35, 0, 1, "0.3"),
        // field width: right-aligned, spaces
        (1.0, 18, 9, "       1.000000000"),
        (7.12345, 10, 3, "     7.123"),
        (-1.5, 8, 1, "    -1.5"),
        (1.0, 2, 1, "1.0"),
        (1.0, 3, 1, "1.0"),
        (1.0, 4, 1, " 1.0"),
        (7.0, 5, 0, "   7."),
        // no decimals keeps the point (C `%#.0f`): the swoop races build clip names
        // from FloatToString(x, 1, 0) and drop its last character
        (5.0, 1, 0, "5."),
        (0.0, 1, 0, "0."),
        // a negative width left-justifies, as in C
        (1.0, -8, 1, "1.0     "),
        (-1.0, -6, 0, "-1.   "),
        // a negative number of decimals is the C default of 6
        (1.0, 0, -1, "1.000000"),
        (2.5, 0, i32::MIN, "2.500000"),
        // sign of zero and of values that round to zero
        (0.0, 0, 2, "0.00"),
        (-0.0, 0, 2, "-0.00"),
        (-0.001, 0, 2, "-0.00"),
        (0.004, 0, 2, "0.00"),
        // magnitudes
        (1e10, 0, 0, "10000000000."),
        (1e10, 0, 2, "10000000000.00"),
        (1e-10, 0, 9, "0.000000000"),
        (1e-10, 0, 10, "0.0000000001"),
        (16_777_216.0, 0, 0, "16777216."),
        (123_456_789.0, 0, 0, "123456792."),
        (0.1, 0, 9, "0.100000001"),
        (0.1, 0, 20, "0.10000000149011611938"),
        (f32::MAX, 0, 0, "340282346638528859811704183484516925440."),
        (f32::MIN_POSITIVE, 0, 9, "0.000000000"),
        (f32::from_bits(1), 0, 9, "0.000000000"),
        // non-finite numbers
        (f32::NAN, 0, 2, "nan"),
        (-f32::NAN, 0, 2, "nan"),
        (f32::NAN, 6, 2, "   nan"),
        (f32::NAN, -6, 2, "nan   "),
        (f32::INFINITY, 0, 9, "inf"),
        (f32::NEG_INFINITY, 0, 9, "-inf"),
        (f32::INFINITY, 5, 0, "  inf"),
    ];
    for &(v, w, d, want) in cases {
        assert_eq!(
            float_to_string(v, w, d),
            want,
            "FloatToString({v:?}, {w}, {d})"
        );
    }
}

#[test]
fn float_to_string_defaults_are_width_18_decimals_9() {
    // The VM fills the defaults from the prototype (the synthesised registry
    // has none, so this one declares them as nwscript.nss does); the handler
    // sees them.
    let with_defaults = ActionRegistry::from_nss_bytes(
        b"string FloatToString(float f, int w=18, int d=9);
",
    )
    .unwrap();
    let (report, _) = run_script(
        &with_defaults,
        vec![cf(1.5), action(&with_defaults, "FloatToString", 1)],
    );
    let Outcome::Completed { return_value } = report.outcome else {
        panic!("{:?}", report.outcome);
    };
    assert_eq!(
        return_value,
        Some(Value::String(ScriptString::from("       1.500000000")))
    );
}

#[test]
fn float_to_string_smallest_subnormal_is_expanded_exactly() {
    // 2^-149 = 1.401298464324817...e-45
    let want = format!("0.{}1401", "0".repeat(44));
    assert_eq!(float_to_string(f32::from_bits(1), 0, 48), want);
    let want = format!("0.{}14012984643", "0".repeat(44));
    assert_eq!(float_to_string(f32::from_bits(1), 0, 55), want);
}

#[test]
fn float_to_string_absurd_width_and_decimals_are_capped() {
    for (v, w, d) in [
        (1.0, i32::MAX, 0),
        (1.0, i32::MIN, 0),
        (1.0, 0, i32::MAX),
        (-f32::MAX, 0, i32::MAX),
        (-f32::MAX, i32::MAX, i32::MAX),
        (f32::NAN, i32::MAX, i32::MAX),
    ] {
        let out = convert::format_float(v, w, d);
        assert!(out.len() <= MAX_TEXT_LEN, "{v} {w} {d}: {}", out.len());
    }
    let wide = convert::format_float(1.0, i32::MAX, 0);
    assert_eq!(wide.len(), MAX_TEXT_LEN);
    assert_eq!(wide.last(), Some(&b'.'));
    let wide = convert::format_float(1.0, i32::MIN, 0);
    assert_eq!(wide.len(), MAX_TEXT_LEN);
    assert_eq!(wide.first(), Some(&b'1'));
    let long = convert::format_float(1.0, 0, i32::MAX);
    assert!(long.starts_with(b"1.0000"));
    assert!(long[2..].iter().all(|b| *b == b'0'));
    assert!(long.len() > 60_000);
}

/// An independent reference for finite values with a binary exponent in
/// [-100, 100]: integer arithmetic only, half to even.
fn reference(bits: u32, decimals: u32) -> String {
    let exp_field = (bits >> 23) & 0xff;
    let mant = u128::from((bits & 0x7f_ffff) | 0x80_0000);
    let e = i32::try_from(exp_field).unwrap() - 150;
    let negative = bits >> 31 == 1;
    let p10 = 10u128.pow(decimals);
    let (int_part, frac_part) = if e >= 0 {
        ((mant << e), 0)
    } else {
        let sh = u32::try_from(-e).unwrap();
        let scaled = mant * p10;
        let q = scaled >> sh;
        let rem = scaled & ((1u128 << sh) - 1);
        let half = 1u128 << (sh - 1);
        let q = if rem > half || (rem == half && q & 1 == 1) {
            q + 1
        } else {
            q
        };
        (q / p10, q % p10)
    };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&int_part.to_string());
    // The point stays with no decimals (C `%#.0f`).
    out.push('.');
    if decimals > 0 {
        out.push_str(&format!("{:0>w$}", frac_part, w = decimals as usize));
    }
    out
}

proptest! {
    #[test]
    fn float_to_string_matches_integer_reference(
        sign in 0u32..2,
        exp_field in 50u32..=250,
        mant in 0u32..0x80_0000,
        decimals in 0u32..=9,
    ) {
        let bits = (sign << 31) | (exp_field << 23) | mant;
        let v = f32::from_bits(bits);
        let got = String::from_utf8(convert::format_float(v, 0, i32::try_from(decimals).unwrap())).unwrap();
        prop_assert_eq!(got, reference(bits, decimals));
    }

    #[test]
    fn float_to_string_ties_are_even(k in 0u32..100_000) {
        // k + 0.5 is exact in an f32 and is a tie at zero decimals.
        let v = f32::from_bits(0x3f00_0000) + k as f32;
        let got = String::from_utf8(convert::format_float(v, 0, 0)).unwrap();
        let want = if k % 2 == 0 { k } else { k + 1 };
        prop_assert_eq!(got, format!("{want}."));
    }

    #[test]
    fn float_to_string_pad_and_cap(
        bits in any::<u32>(), width in any::<i32>(), decimals in any::<i32>(),
    ) {
        let v = f32::from_bits(bits);
        let out = convert::format_float(v, width, decimals);
        prop_assert!(out.len() <= MAX_TEXT_LEN);
        let w = usize::try_from(width.unsigned_abs()).unwrap().min(MAX_TEXT_LEN);
        prop_assert!(out.len() >= w);
        let trimmed: Vec<u8> = out.iter().copied().filter(|b| *b != b' ').collect();
        let plain = convert::format_float(v, 0, decimals);
        prop_assert_eq!(trimmed, plain);
    }
}

// ---- IntToString / IntToHexString / ObjectToString ----------------------------

#[test]
fn int_to_string_table() {
    for (v, want) in [
        (0, "0"),
        (42, "42"),
        (-42, "-42"),
        (i32::MAX, "2147483647"),
        (i32::MIN, "-2147483648"),
    ] {
        assert_eq!(
            to_str("IntToString", vec![HostValue::Int(v)]),
            want.as_bytes()
        );
    }
}

#[test]
fn int_to_hex_string_table() {
    for (v, want) in [
        (0, "0x00000000"),
        (255, "0x000000ff"),
        (0x1234_abcd, "0x1234abcd"),
        (-1, "0xffffffff"),
        (i32::MIN, "0x80000000"),
        (i32::MAX, "0x7fffffff"),
    ] {
        assert_eq!(
            to_str("IntToHexString", vec![HostValue::Int(v)]),
            want.as_bytes()
        );
    }
}

#[test]
fn object_to_string_table() {
    for (id, want) in [
        (ObjectId::INVALID, "7f000000"),
        (ObjectId(0), "0"),
        (ObjectId(0x1234), "1234"),
        (ObjectId(0xdead_beef), "deadbeef"),
        (ObjectId(u32::MAX), "ffffffff"),
    ] {
        assert_eq!(
            to_str("ObjectToString", vec![HostValue::Object(id)]),
            want.as_bytes()
        );
        assert_eq!(convert::object_to_string(id), want.as_bytes());
    }
}

// ---- IntToFloat / FloatToInt --------------------------------------------------

#[test]
fn int_to_float_table() {
    for (v, want) in [
        (0, 0.0f32),
        (-5, -5.0),
        (16_777_216, 16_777_216.0),
        (16_777_217, 16_777_216.0), // tie: to even
        (16_777_219, 16_777_220.0), // tie: to even
        (i32::MAX, 2_147_483_648.0),
        (i32::MIN, -2_147_483_648.0),
    ] {
        match call("IntToFloat", vec![HostValue::Int(v)]).unwrap() {
            HostValue::Float(got) => assert_eq!(got.to_bits(), want.to_bits(), "{v}"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn float_to_int_table() {
    for (v, want) in [
        (0.0f32, 0),
        (-0.0, 0),
        (1.9, 1),
        (-1.9, -1),
        (0.5, 0),
        (-0.5, 0),
        (1e-40, 0),
        (2.0, 2),
        (-7.999, -7),
        (2_147_483_520.0, 2_147_483_520),
        (2_147_483_648.0, i32::MAX),
        (3e9, i32::MAX),
        (-2_147_483_648.0, i32::MIN),
        (-3e9, i32::MIN),
        (f32::MAX, i32::MAX),
        (f32::MIN, i32::MIN),
        (f32::INFINITY, i32::MAX),
        (f32::NEG_INFINITY, i32::MIN),
        (f32::NAN, 0),
        (-f32::NAN, 0),
    ] {
        match call("FloatToInt", vec![HostValue::Float(v)]).unwrap() {
            HostValue::Int(got) => assert_eq!(got, want, "FloatToInt({v:?})"),
            other => panic!("{other:?}"),
        }
    }
}

proptest! {
    #[test]
    fn float_to_int_truncates_in_range(v in -2.0e9f32..2.0e9) {
        let got = convert::float_to_int(v);
        // |got| <= |v| < |got| + 1, same sign (or zero).
        let g = f64::from(got);
        let x = f64::from(v);
        prop_assert!(g.abs() <= x.abs());
        prop_assert!(x.abs() < g.abs() + 1.0);
        prop_assert!(got == 0 || (got < 0) == (v < 0.0));
    }

    #[test]
    fn int_to_float_to_int_is_exact_below_2_pow_24(v in -16_777_216i32..=16_777_216) {
        prop_assert_eq!(convert::float_to_int(convert::int_to_float(v)), v);
    }
}

// ---- StringToInt --------------------------------------------------------------

#[test]
fn string_to_int_table() {
    let cases: &[(&[u8], i32)] = &[
        (b"42", 42),
        (b"-42", -42),
        (b"+7", 7),
        (b"007", 7),
        (b"-0", 0),
        (b"  \t\n\x0b\x0c\r12", 12),
        (b"12abc", 12),
        (b"1 2", 1),
        (b"12\0 34", 12),
        (b"abc", 0),
        (b"", 0),
        (b"   ", 0),
        (b"-", 0),
        (b"+", 0),
        (b"+-5", 0),
        (b"--5", 0),
        (b"- 5", 0),
        (b"\0 5", 0),
        (b"0x1F", 0),
        (b"1e3", 1),
        (b"3.9", 3),
        (b"\xb9" as &[u8], 0),
        (b"2147483647", i32::MAX),
        (b"2147483648", i32::MAX),
        (b"-2147483648", i32::MIN),
        (b"-2147483649", i32::MIN),
        (b"99999999999999999999999999", i32::MAX),
        (b"-99999999999999999999999999", i32::MIN),
        (b"00000000000000000000000000000042", 42),
    ];
    for &(t, want) in cases {
        assert_eq!(str_to_int(t), want, "{t:?}");
        assert_eq!(convert::string_to_int(t), want);
    }
}

#[test]
fn string_to_int_long_input_is_bounded() {
    let digits = vec![b'9'; 65_536];
    assert_eq!(convert::string_to_int(&digits), i32::MAX);
    let mut neg = vec![b'-'];
    neg.extend_from_slice(&digits);
    assert_eq!(convert::string_to_int(&neg), i32::MIN);
}

proptest! {
    #[test]
    fn int_string_round_trip(v in any::<i32>()) {
        let t = to_str("IntToString", vec![HostValue::Int(v)]);
        prop_assert_eq!(str_to_int(&t), v);
    }

    #[test]
    fn hex_string_round_trip(v in any::<i32>()) {
        let t = to_str("IntToHexString", vec![HostValue::Int(v)]);
        prop_assert_eq!(t.len(), 10);
        prop_assert!(t.starts_with(b"0x"));
        let n = u32::from_str_radix(std::str::from_utf8(&t[2..]).unwrap(), 16).unwrap();
        prop_assert_eq!(n, v as u32);
    }

    #[test]
    fn object_string_round_trip(v in any::<u32>()) {
        let t = to_str("ObjectToString", vec![HostValue::Object(ObjectId(v))]);
        prop_assert_eq!(u32::from_str_radix(std::str::from_utf8(&t).unwrap(), 16).unwrap(), v);
    }
}

// ---- StringToFloat ------------------------------------------------------------

#[test]
fn string_to_float_table() {
    let cases: &[(&[u8], f32)] = &[
        (b"1.5", 1.5),
        (b"  -2.25", -2.25),
        (b"+3", 3.0),
        (b"42", 42.0),
        (b"1e3", 1000.0),
        (b"1E-2", 0.01),
        (b"2.5e+1", 25.0),
        (b".5", 0.5),
        (b"-.5", -0.5),
        (b"5.", 5.0),
        (b"1.5abc", 1.5),
        (b"1,5", 1.0),
        (b"1e", 1.0),
        (b"1e+", 1.0),
        (b"1ex", 1.0),
        (b"1.5.5", 1.5),
        (b"e5", 0.0),
        (b".", 0.0),
        (b"-", 0.0),
        (b"", 0.0),
        (b"abc", 0.0),
        (b"\0 1", 0.0),
        // not numbers here
        (b"inf", 0.0),
        (b"-inf", 0.0),
        (b"infinity", 0.0),
        (b"nan", 0.0),
        (b"NaN", 0.0),
        (b"0x10", 0.0),
        (b"0x1p4", 0.0),
        // correct rounding to f32 and the range
        (b"3.4028235e38", f32::MAX),
        (b"1e999", f32::MAX),
        (b"-1e999", -f32::MAX),
        (b"1e-999", 0.0),
        (b"16777217", 16_777_216.0),
        (b"0.1", 0.1),
        (b"1e99999999999999999999", f32::MAX),
        (b"1e-99999999999999999999", 0.0),
    ];
    for &(t, want) in cases {
        let got = str_to_float(t);
        assert_eq!(got.to_bits(), want.to_bits(), "{t:?}: {got:?} vs {want:?}");
        assert_eq!(convert::string_to_float(t).to_bits(), want.to_bits());
    }
}

#[test]
fn string_to_float_keeps_negative_zero() {
    assert_eq!(str_to_float(b"-0").to_bits(), (-0.0f32).to_bits());
    assert_eq!(str_to_float(b"-0.0e5").to_bits(), (-0.0f32).to_bits());
    assert_eq!(str_to_float(b"0").to_bits(), 0);
}

#[test]
fn string_to_float_long_input_is_bounded() {
    let mut t = vec![b'1'; 65_000];
    t.extend_from_slice(b".5");
    assert_eq!(convert::string_to_float(&t), f32::MAX);
    let tiny = format!("0.{}1", "0".repeat(65_000));
    assert_eq!(convert::string_to_float(tiny.as_bytes()), 0.0);
}

proptest! {
    #[test]
    fn string_to_float_inverts_float_to_string(
        sign in 0u32..2, exp_field in 120u32..=140, mant in 0u32..0x80_0000,
    ) {
        // 40 decimals print a finite f32 in this range exactly.
        let v = f32::from_bits((sign << 31) | (exp_field << 23) | mant);
        let t = convert::format_float(v, 0, 60);
        prop_assert_eq!(convert::string_to_float(&t).to_bits(), v.to_bits());
    }

    #[test]
    fn string_to_float_is_always_finite(t in proptest::collection::vec(any::<u8>(), 0..80)) {
        prop_assert!(convert::string_to_float(&t).is_finite());
    }
}

// ---- no handler panics --------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn handlers_are_total(
        i in any::<i32>(),
        bits in any::<u32>(),
        w in any::<i32>(),
        d in any::<i32>(),
        id in any::<u32>(),
        bytes in proptest::collection::vec(any::<u8>(), 0..200),
    ) {
        let f = f32::from_bits(bits);
        call("IntToFloat", vec![HostValue::Int(i)]).unwrap();
        call("FloatToInt", vec![HostValue::Float(f)]).unwrap();
        call("IntToString", vec![HostValue::Int(i)]).unwrap();
        call("IntToHexString", vec![HostValue::Int(i)]).unwrap();
        call("ObjectToString", vec![HostValue::Object(ObjectId(id))]).unwrap();
        call("StringToInt", vec![s(&bytes)]).unwrap();
        call("StringToFloat", vec![s(&bytes)]).unwrap();
        let out = text(call(
            "FloatToString",
            vec![HostValue::Float(f), HostValue::Int(w), HostValue::Int(d)],
        ).unwrap());
        prop_assert!(out.len() <= MAX_TEXT_LEN);
    }
}

// ---- through the VM -----------------------------------------------------------

fn completed(report: cotoroid_ncs::vm::RunReport) -> Option<Value> {
    match report.outcome {
        Outcome::Completed { return_value } => return_value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn vm_int_to_string() {
    let (report, _) = run_script(reg(), vec![ci(42), action(reg(), "IntToString", 1)]);
    assert_eq!(
        completed(report),
        Some(Value::String(ScriptString::from("42")))
    );
}

#[test]
fn vm_float_to_int_truncates() {
    let (report, _) = run_script(reg(), vec![cf(-2.7), action(reg(), "FloatToInt", 1)]);
    assert_eq!(completed(report), Some(Value::Int(-2)));
}

#[test]
fn vm_string_to_float_then_to_int() {
    let (report, _) = run_script(
        reg(),
        vec![
            cs("  12.75xyz"),
            action(reg(), "StringToFloat", 1),
            action(reg(), "FloatToInt", 1),
        ],
    );
    assert_eq!(completed(report), Some(Value::Int(12)));
}

#[test]
fn vm_int_to_hex_string() {
    let (report, _) = run_script(reg(), vec![ci(-2), action(reg(), "IntToHexString", 1)]);
    assert_eq!(
        completed(report),
        Some(Value::String(ScriptString::from("0xfffffffe")))
    );
}

// ---- binding ------------------------------------------------------------------

#[test]
fn a_registry_with_another_prototype_reports_a_mismatch() {
    let other = ActionRegistry::from_nss_bytes(
        b"int IntToString(int a);\nstring FloatToString(float a);\nint Unrelated(int a);\n",
    )
    .unwrap();
    let binding = world_free_binding::<SimpleEnv>(&other).unwrap();
    let mismatched: Vec<&str> = binding
        .report()
        .mismatched
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert!(mismatched.contains(&"IntToString"), "{mismatched:?}");
    assert!(mismatched.contains(&"FloatToString"), "{mismatched:?}");
    assert!(binding.report().has_errors());
    // The mismatched handlers are not bound.
    let id = other.routine_by_name("IntToString").unwrap().id;
    assert!(binding.handler(id).is_none());
}

#[test]
fn the_convert_handlers_match_the_synthesised_registry() {
    let binding = actions_common::binding(reg());
    let report = binding.report();
    assert!(report.mismatched.is_empty(), "{:?}", report.mismatched);
    for name in [
        "IntToFloat",
        "FloatToInt",
        "IntToString",
        "FloatToString",
        "StringToInt",
        "StringToFloat",
        "IntToHexString",
        "ObjectToString",
    ] {
        let id = reg().routine_by_name(name).unwrap().id;
        assert!(binding.handler(id).is_some(), "{name}");
    }
}
