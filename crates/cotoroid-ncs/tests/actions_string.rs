// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The string handlers: `GetStringLength`, `GetStringUpperCase`,
//! `GetStringLowerCase`, `GetStringRight`, `GetStringLeft`, `InsertString`,
//! `GetSubString` and `FindSubString`. Every string is synthetic. Each table
//! row pins a decision recorded in `src/actions/string.rs`.

mod actions_common;

use std::sync::OnceLock;

use actions_common::{action, ci, cs, invoke, registry, run_script};
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::actions::string::{self, MAX_STRING_LEN};
use cotoroid_ncs::vm::{HostError, HostValue, Outcome, ScriptString, Value};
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

fn str_of(v: HostValue) -> Vec<u8> {
    match v {
        HostValue::String(s) => s.as_bytes().to_vec(),
        other => panic!("expected a string, got {other:?}"),
    }
}

fn int_of(v: HostValue) -> i32 {
    match v {
        HostValue::Int(i) => i,
        other => panic!("expected an int, got {other:?}"),
    }
}

fn left(t: &[u8], n: i32) -> Vec<u8> {
    str_of(call("GetStringLeft", vec![s(t), HostValue::Int(n)]).unwrap())
}
fn right(t: &[u8], n: i32) -> Vec<u8> {
    str_of(call("GetStringRight", vec![s(t), HostValue::Int(n)]).unwrap())
}
fn sub(t: &[u8], start: i32, n: i32) -> Vec<u8> {
    str_of(
        call(
            "GetSubString",
            vec![s(t), HostValue::Int(start), HostValue::Int(n)],
        )
        .unwrap(),
    )
}
fn insert(dest: &[u8], ins: &[u8], pos: i32) -> Result<Vec<u8>, HostError> {
    call("InsertString", vec![s(dest), s(ins), HostValue::Int(pos)]).map(str_of)
}
fn find(hay: &[u8], needle: &[u8]) -> i32 {
    int_of(call("FindSubString", vec![s(hay), s(needle)]).unwrap())
}

#[test]
fn length_counts_bytes() {
    for (t, want) in [
        (&b""[..], 0),
        (b"hello", 5),
        (b"a\0b", 3),
        (b"\xe9\xff\x80", 3),
        ("h\u{e9}llo".as_bytes(), 6), // UTF-8 bytes, not characters
    ] {
        assert_eq!(int_of(call("GetStringLength", vec![s(t)]).unwrap()), want);
    }
    let long = vec![b'x'; MAX_STRING_LEN];
    assert_eq!(
        int_of(call("GetStringLength", vec![s(&long)]).unwrap()),
        65_536
    );
}

#[test]
fn case_mapping_is_ascii_only() {
    let input: &[u8] = b"Hello, World 123 \xe9\xc9\xff\x80\0z";
    assert_eq!(
        str_of(call("GetStringUpperCase", vec![s(input)]).unwrap()),
        b"HELLO, WORLD 123 \xe9\xc9\xff\x80\0Z"
    );
    assert_eq!(
        str_of(call("GetStringLowerCase", vec![s(input)]).unwrap()),
        b"hello, world 123 \xe9\xc9\xff\x80\0z"
    );
    // Multi-byte UTF-8 passes through untouched.
    let utf8 = "\u{e9}a".as_bytes();
    assert_eq!(
        str_of(call("GetStringUpperCase", vec![s(utf8)]).unwrap()),
        "\u{e9}A".as_bytes()
    );
    assert_eq!(
        str_of(call("GetStringUpperCase", vec![s(b"")]).unwrap()),
        b""
    );
}

#[test]
fn left_table() {
    let cases: &[(&[u8], i32, &[u8])] = &[
        (b"hello", 2, b"he"),
        (b"hello", 1, b"h"),
        (b"hello", 5, b"hello"), // the whole string is not an error
        (b"hello", 0, b""),
        (b"hello", 6, b""), // longer than the string is an error
        (b"hello", i32::MAX, b""),
        (b"hello", -1, b""),
        (b"hello", i32::MIN, b""),
        (b"", 0, b""),
        (b"", 1, b""),
        (b"a\0b", 2, b"a\0"),
        (b"\xe9\xe8", 1, b"\xe9"),
    ];
    for &(t, n, want) in cases {
        assert_eq!(left(t, n), want, "GetStringLeft({t:?}, {n})");
    }
}

#[test]
fn right_table() {
    let cases: &[(&[u8], i32, &[u8])] = &[
        (b"hello", 2, b"lo"),
        (b"hello", 1, b"o"),
        (b"hello", 5, b"hello"),
        (b"hello", 0, b""),
        (b"hello", 6, b""),
        (b"hello", i32::MAX, b""),
        (b"hello", -1, b""),
        (b"hello", i32::MIN, b""),
        (b"", 0, b""),
        (b"", 1, b""),
        (b"a\0b", 2, b"\0b"),
        (b"\xe9\xe8", 1, b"\xe8"),
    ];
    for &(t, n, want) in cases {
        assert_eq!(right(t, n), want, "GetStringRight({t:?}, {n})");
    }
}

#[test]
fn sub_string_table() {
    let cases: &[(&[u8], i32, i32, &[u8])] = &[
        (b"hello", 0, 2, b"he"),
        (b"hello", 1, 3, b"ell"),
        (b"hello", 4, 1, b"o"),
        (b"hello", 0, 5, b"hello"),
        (b"hello", 2, 100, b"llo"), // a count past the end is cut
        (b"hello", 2, i32::MAX, b"llo"),
        (b"hello", 4, i32::MAX, b"o"),
        (b"hello", 0, 0, b""),
        (b"hello", 0, -1, b""),
        (b"hello", 0, i32::MIN, b""),
        (b"hello", -1, 3, b""), // negative start is an error (not "from the end")
        (b"hello", i32::MIN, i32::MAX, b""),
        (b"hello", 5, 1, b""), // start at the end
        (b"hello", 6, 1, b""),
        (b"hello", i32::MAX, 1, b""),
        (b"", 0, 1, b""),
        (b"a\0b", 1, 2, b"\0b"),
    ];
    for &(t, start, n, want) in cases {
        assert_eq!(sub(t, start, n), want, "GetSubString({t:?}, {start}, {n})");
    }
}

type InsertCase = (&'static [u8], &'static [u8], i32, &'static [u8]);

#[test]
fn insert_table() {
    let cases: &[InsertCase] = &[
        (b"hello", b"XY", 0, b"XYhello"),
        (b"hello", b"XY", 2, b"heXYllo"),
        (b"hello", b"XY", 5, b"helloXY"),
        (b"hello", b"XY", 6, b"helloXY"), // past the end appends
        (b"hello", b"XY", i32::MAX, b"helloXY"),
        (b"hello", b"XY", -1, b""), // negative position is an error
        (b"hello", b"XY", i32::MIN, b""),
        (b"hello", b"", 2, b"hello"),
        (b"", b"XY", 0, b"XY"),
        (b"", b"XY", 3, b"XY"),
        (b"", b"", 0, b""),
        (b"a\0", b"\xff", 1, b"a\xff\0"),
    ];
    for &(d, i, pos, want) in cases {
        assert_eq!(
            insert(d, i, pos).unwrap(),
            want,
            "InsertString({d:?}, {i:?}, {pos})"
        );
    }
}

#[test]
fn insert_result_over_the_limit_is_a_host_error() {
    let big = vec![b'a'; 40_000];
    let err = insert(&big, &big, 0).unwrap_err();
    assert!(matches!(err, HostError::Failed { .. }), "{err:?}");
    // The message carries no script text.
    assert!(!err.to_string().contains("aaaa"));
    // Exactly at the limit is fine; one byte more is not.
    let half = vec![b'b'; MAX_STRING_LEN / 2];
    assert_eq!(insert(&half, &half, 7).unwrap().len(), MAX_STRING_LEN);
    let mut over = half.clone();
    over.push(b'c');
    assert!(insert(&over, &half, 0).is_err());
    // A negative position stays "" even when the strings are long.
    assert_eq!(insert(&big, &big, -1).unwrap(), b"");
}

#[test]
fn find_table() {
    let cases: &[(&[u8], &[u8], i32)] = &[
        (b"hello", b"l", 2),
        (b"hello", b"lo", 3),
        (b"hello", b"hello", 0),
        (b"hello", b"h", 0),
        (b"hello", b"o", 4),
        (b"hello", b"hello!", -1),
        (b"hello", b"x", -1),
        (b"hello", b"L", -1), // case-sensitive
        (b"hello", b"", 0),   // the empty needle is found at 0
        (b"", b"", 0),
        (b"", b"a", -1),
        (b"aaab", b"aab", 1),
        (b"abababc", b"ababc", 2),
        (b"a\0b\0", b"\0b", 1),
        (b"\xe9\xe8", b"\xe8", 1),
    ];
    for &(h, n, want) in cases {
        assert_eq!(find(h, n), want, "FindSubString({h:?}, {n:?})");
    }
}

#[test]
fn find_is_linear_on_worst_case_input() {
    // A quadratic search would take about 10^9 steps here.
    let hay = vec![b'a'; 65_536];
    let mut needle = vec![b'a'; 32_768];
    needle.push(b'b');
    assert_eq!(find(&hay, &needle), -1);
    let mut hay2 = hay.clone();
    let n = hay2.len();
    hay2[n - 1] = b'b';
    assert_eq!(find(&hay2, b"ab"), i32::try_from(n - 2).unwrap());
}

fn small_ab() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(prop_oneof![Just(b'a'), Just(b'b')], 0..14)
}

proptest! {
    #[test]
    fn find_matches_a_naive_search(h in small_ab(), n in small_ab()) {
        let naive = if n.is_empty() {
            Some(0)
        } else {
            h.windows(n.len()).position(|w| w == n.as_slice())
        };
        let want = naive.map_or(-1, |i| i32::try_from(i).unwrap());
        prop_assert_eq!(find(&h, &n), want);
    }

    #[test]
    fn find_agrees_with_sub_string(
        h in proptest::collection::vec(any::<u8>(), 0..64),
        a in 0usize..64, b in 0usize..8,
    ) {
        // Take a needle out of the haystack itself: it must be found, at or
        // before where it was taken, and GetSubString at the answer returns it.
        let a = a.min(h.len());
        let end = (a + b).min(h.len());
        let needle = &h[a..end];
        let at = find(&h, needle);
        prop_assert!(at >= 0);
        prop_assert!(usize::try_from(at).unwrap() <= a);
        if !needle.is_empty() {
            prop_assert_eq!(sub(&h, at, i32::try_from(needle.len()).unwrap()), needle);
        }
    }

    #[test]
    fn left_and_right_partition_the_string(
        t in proptest::collection::vec(any::<u8>(), 0..64), n in 0usize..70,
    ) {
        if n <= t.len() {
            let n32 = i32::try_from(n).unwrap();
            let rest = i32::try_from(t.len() - n).unwrap();
            let mut joined = left(&t, n32);
            joined.extend(right(&t, rest));
            prop_assert_eq!(joined, t.clone());
            prop_assert_eq!(sub(&t, 0, n32).len(), n.min(t.len()));
        } else {
            prop_assert!(left(&t, i32::try_from(n).unwrap()).is_empty());
            prop_assert!(right(&t, i32::try_from(n).unwrap()).is_empty());
        }
    }

    #[test]
    fn insert_then_cut_gives_the_original(
        d in proptest::collection::vec(any::<u8>(), 0..40),
        i in proptest::collection::vec(any::<u8>(), 0..40),
        pos in 0usize..50,
    ) {
        let out = insert(&d, &i, i32::try_from(pos).unwrap()).unwrap();
        prop_assert_eq!(out.len(), d.len() + i.len());
        let p = pos.min(d.len());
        prop_assert_eq!(&out[..p], &d[..p]);
        prop_assert_eq!(&out[p..p + i.len()], i.as_slice());
        prop_assert_eq!(&out[p + i.len()..], &d[p..]);
    }

    #[test]
    fn case_mapping_properties(t in proptest::collection::vec(any::<u8>(), 0..64)) {
        let up = str_of(call("GetStringUpperCase", vec![s(&t)]).unwrap());
        let lo = str_of(call("GetStringLowerCase", vec![s(&t)]).unwrap());
        prop_assert_eq!(up.len(), t.len());
        prop_assert_eq!(lo.len(), t.len());
        for (k, &b) in t.iter().enumerate() {
            if b >= 0x80 {
                prop_assert_eq!(up[k], b);
                prop_assert_eq!(lo[k], b);
            }
            prop_assert_eq!(up[k], b.to_ascii_uppercase());
            prop_assert_eq!(lo[k], b.to_ascii_lowercase());
        }
        // Idempotent.
        let up2 = str_of(call("GetStringUpperCase", vec![s(&up)]).unwrap());
        prop_assert_eq!(up2, up);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn handlers_are_total_and_bounded(
        a in proptest::collection::vec(any::<u8>(), 0..300),
        b in proptest::collection::vec(any::<u8>(), 0..300),
        x in any::<i32>(),
        y in any::<i32>(),
    ) {
        let len = int_of(call("GetStringLength", vec![s(&a)]).unwrap());
        prop_assert_eq!(usize::try_from(len).unwrap(), a.len());
        for name in ["GetStringUpperCase", "GetStringLowerCase"] {
            let out = str_of(call(name, vec![s(&a)]).unwrap());
            prop_assert_eq!(out.len(), a.len());
        }
        for name in ["GetStringLeft", "GetStringRight"] {
            let out = str_of(call(name, vec![s(&a), HostValue::Int(x)]).unwrap());
            prop_assert!(out.len() <= a.len());
        }
        let out = str_of(
            call("GetSubString", vec![s(&a), HostValue::Int(x), HostValue::Int(y)]).unwrap(),
        );
        prop_assert!(out.len() <= a.len());
        let out = insert(&a, &b, x).unwrap();
        prop_assert!(out.len() <= a.len() + b.len() && out.len() <= MAX_STRING_LEN);
        let at = find(&a, &b);
        prop_assert!(at >= -1);
        prop_assert!(usize::try_from(at.max(0)).unwrap() <= a.len());
    }

    #[test]
    fn library_helpers_never_panic_on_any_count(
        t in proptest::collection::vec(any::<u8>(), 0..32), x in any::<i32>(), y in any::<i32>(),
    ) {
        prop_assert!(string::left(&t, x).len() <= t.len());
        prop_assert!(string::right(&t, x).len() <= t.len());
        prop_assert!(string::sub_string(&t, x, y).len() <= t.len());
    }
}

// ---- through the VM -----------------------------------------------------------
//
// ACTION pops the arguments in declaration order, so the script pushes the
// last argument first.

fn completed(report: cotoroid_ncs::vm::RunReport) -> Option<Value> {
    match report.outcome {
        Outcome::Completed { return_value } => return_value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn vm_get_string_left() {
    let (report, _) = run_script(
        reg(),
        vec![ci(2), cs("hello"), action(reg(), "GetStringLeft", 2)],
    );
    assert_eq!(
        completed(report),
        Some(Value::String(ScriptString::from("he")))
    );
}

#[test]
fn vm_find_sub_string_not_found_is_minus_one() {
    let (report, _) = run_script(
        reg(),
        vec![cs("zz"), cs("hello"), action(reg(), "FindSubString", 2)],
    );
    assert_eq!(completed(report), Some(Value::Int(-1)));
}

#[test]
fn vm_insert_then_length() {
    let (report, _) = run_script(
        reg(),
        vec![
            ci(1),
            cs("XY"),
            cs("abc"),
            action(reg(), "InsertString", 3),
            action(reg(), "GetStringLength", 1),
        ],
    );
    assert_eq!(completed(report), Some(Value::Int(5)));
}

#[test]
fn vm_insert_over_the_limit_aborts_the_script() {
    let big = "a".repeat(40_000);
    let (report, _) = run_script(
        reg(),
        vec![ci(0), cs(&big), cs(&big), action(reg(), "InsertString", 3)],
    );
    match report.outcome {
        Outcome::Aborted { error } => assert_eq!(error.kind(), "action_failed"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn vm_upper_case() {
    let (report, _) = run_script(
        reg(),
        vec![cs("abC1"), action(reg(), "GetStringUpperCase", 1)],
    );
    assert_eq!(
        completed(report),
        Some(Value::String(ScriptString::from("ABC1")))
    );
}

// ---- binding ------------------------------------------------------------------

#[test]
fn a_registry_with_another_prototype_reports_a_mismatch() {
    let other = ActionRegistry::from_nss_bytes(
        b"int GetStringLeft(string a);\nstring FindSubString(string a, string b);\n",
    )
    .unwrap();
    let binding =
        cotoroid_ncs::actions::world_free_binding::<cotoroid_ncs::actions::SimpleEnv>(&other)
            .unwrap();
    let mismatched: Vec<&str> = binding
        .report()
        .mismatched
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert!(mismatched.contains(&"GetStringLeft"), "{mismatched:?}");
    assert!(mismatched.contains(&"FindSubString"), "{mismatched:?}");
    assert!(binding.report().has_errors());
}

#[test]
fn the_string_handlers_are_all_bound_by_the_synthesised_registry() {
    let binding = actions_common::binding(reg());
    assert!(binding.report().mismatched.is_empty());
    for name in [
        "GetStringLength",
        "GetStringUpperCase",
        "GetStringLowerCase",
        "GetStringRight",
        "GetStringLeft",
        "InsertString",
        "GetSubString",
        "FindSubString",
    ] {
        let id = reg().routine_by_name(name).unwrap().id;
        assert!(binding.handler(id).is_some(), "{name}");
    }
}
