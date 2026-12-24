// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Registry tests against the hand-written synthetic fixture.

use cotoroid_ncs::{ActionRegistry, ConstValue, DefaultValue, Fingerprint, NssType, Signature};
use sha2::{Digest, Sha256};

const FIXTURE: &[u8] = include_bytes!("fixtures/synthetic_nwscript.nss");

fn lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        if b != b'\r' {
            out.push(b);
        }
    }
    out
}

fn crlf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 20);
    for &b in &lf(bytes) {
        if b == b'\n' {
            out.push(b'\r');
        }
        out.push(b);
    }
    out
}

fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(FIXTURE).unwrap()
}

#[test]
fn ids_equal_declaration_order() {
    let reg = registry();
    assert_eq!(reg.routines().len(), 12);
    for (i, r) in reg.routines().iter().enumerate() {
        assert_eq!(usize::from(r.id), i);
    }
    let names: Vec<&str> = reg.routines().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Alpha",
            "AddNumbers",
            "SynthObjectCount",
            "Scale",
            "Greet",
            "Move",
            "Later",
            "MakeEffect",
            "MakeEvent",
            "MakeLocation",
            "MakeTalent",
            "Spread"
        ]
    );
}

#[test]
fn lookup_by_id_and_name() {
    let reg = registry();
    let add = reg.routine(1).unwrap();
    assert_eq!(add.name, "AddNumbers");
    assert_eq!(reg.routine_by_name("AddNumbers").unwrap().id, 1);
    assert_eq!(add.signature_string(), "int AddNumbers(int, int)");
    assert_eq!(add.signature().to_string(), "int (int, int)");
    assert_eq!(reg.routine(0).unwrap().signature_string(), "void Alpha()");
    assert_eq!(reg.routine(0).unwrap().signature().to_string(), "void ()");
    assert!(reg.routine(12).is_none());
    assert!(reg.routine(u16::MAX).is_none());
    assert!(reg.routine_by_name("Nope").is_none());
    // Names are case sensitive.
    assert!(reg.routine_by_name("alpha").is_none());
    // Block-comment contents are not declarations.
    assert!(reg.routine_by_name("Hidden").is_none());
}

#[test]
fn all_types_and_param_counts() {
    let reg = registry();
    let later = reg.routine_by_name("Later").unwrap();
    assert_eq!(later.ret, NssType::Void);
    assert_eq!(later.params[1].ty, NssType::Action);
    assert_eq!(
        reg.routine_by_name("MakeEffect").unwrap().ret,
        NssType::Effect
    );
    assert_eq!(
        reg.routine_by_name("MakeEvent").unwrap().ret,
        NssType::Event
    );
    assert_eq!(
        reg.routine_by_name("MakeLocation").unwrap().ret,
        NssType::Location
    );
    assert_eq!(
        reg.routine_by_name("MakeTalent").unwrap().ret,
        NssType::Talent
    );
    assert_eq!(reg.routine_by_name("Alpha").unwrap().params.len(), 0);
    assert_eq!(reg.routine_by_name("Spread").unwrap().params.len(), 7);
}

#[test]
fn defaults_of_every_kind() {
    let reg = registry();
    let scale = reg.routine_by_name("Scale").unwrap();
    assert_eq!(scale.params[0].default, None);
    assert_eq!(scale.params[1].default, Some(DefaultValue::Float(1.0)));
    assert_eq!(scale.params[2].default, Some(DefaultValue::Float(-0.5)));
    let greet = reg.routine_by_name("Greet").unwrap();
    assert_eq!(
        greet.params[0].default,
        Some(DefaultValue::Str(String::new()))
    );
    assert_eq!(greet.params[1].default, Some(DefaultValue::Str("!".into())));
    let mv = reg.routine_by_name("Move").unwrap();
    assert_eq!(mv.params[0].default, Some(DefaultValue::Vector([0.0; 3])));
    assert_eq!(
        mv.params[1].default,
        Some(DefaultValue::Vector([1.0, 2.0, 3.0]))
    );
    let count = reg.routine_by_name("SynthObjectCount").unwrap();
    assert_eq!(
        count.params[0].default,
        Some(DefaultValue::Ident("SYNTH_NOBODY".into()))
    );
    let eff = reg.routine_by_name("MakeEffect").unwrap();
    assert_eq!(eff.params[1].default, Some(DefaultValue::Int(-1)));
}

#[test]
fn constants_of_every_kind() {
    let reg = registry();
    assert_eq!(reg.constants().len(), 15);
    let c = |n: &str| reg.constant(n).unwrap();
    assert_eq!(c("SYNTH_FALSE").value, ConstValue::Int(0));
    assert_eq!(c("SYNTH_TRUE").value, ConstValue::Int(1));
    assert_eq!(c("SYNTH_NO").value, ConstValue::Ident("SYNTH_FALSE".into()));
    assert_eq!(c("SYNTH_FLAG_A").value, ConstValue::Int(1));
    assert_eq!(c("SYNTH_NEG").value, ConstValue::Int(-5));
    assert_eq!(c("SYNTH_HALF").value, ConstValue::Float(0.5));
    assert_eq!(c("SYNTH_RATIO").value, ConstValue::Float(1.67));
    assert_eq!(c("SYNTH_NEG_F").value, ConstValue::Float(-1.5));
    assert_eq!(c("SYNTH_LEAD").value, ConstValue::Float(0.25));
    assert_eq!(
        c("SYNTH_GREETING").value,
        ConstValue::Str("hello \"synth\"".into())
    );
    assert_eq!(c("SYNTH_EMPTY").value, ConstValue::Str(String::new()));
    assert_eq!(c("SYNTH_ORIGIN").value, ConstValue::Vector([0.0; 3]));
    assert_eq!(c("SYNTH_UP").value, ConstValue::Vector([0.0, 1.0, -2.5]));
    assert_eq!(c("SYNTH_NOBODY").ty, NssType::Object);
    assert_eq!(c("SYNTH_NOBODY").value, ConstValue::Int(0x7F00_0000));
    assert!(reg.constant("synth_false").is_none());
}

#[test]
fn resolve_const_follows_chains() {
    let reg = registry();
    assert_eq!(reg.resolve_const("SYNTH_NO"), Some(&ConstValue::Int(0)));
    assert_eq!(
        reg.resolve_const("SYNTH_ALIAS"),
        Some(&ConstValue::Int(0x7F00_0000))
    );
    assert_eq!(reg.resolve_const("SYNTH_TRUE"), Some(&ConstValue::Int(1)));
    assert_eq!(reg.resolve_const("SYNTH_MISSING"), None);
}

#[test]
fn resolve_const_handles_cycles_and_unknown_targets() {
    let src = b"int A = B;\nint B = A;\nint C = C;\nint D = NOT_DEFINED;\nint E = 3;\nint F = E;\n";
    let reg = ActionRegistry::from_nss_bytes(src).unwrap();
    assert_eq!(reg.resolve_const("A"), None);
    assert_eq!(reg.resolve_const("B"), None);
    assert_eq!(reg.resolve_const("C"), None);
    assert_eq!(reg.resolve_const("D"), None);
    assert_eq!(reg.resolve_const("F"), Some(&ConstValue::Int(3)));
}

#[test]
fn resolve_const_depth_limit_is_bounded() {
    // A chain longer than the limit resolves to None instead of recursing.
    let mut src = String::from("int C0 = 1;\n");
    for i in 1..200 {
        src.push_str(&format!("int C{i} = C{};\n", i - 1));
    }
    let reg = ActionRegistry::from_nss_bytes(src.as_bytes()).unwrap();
    assert_eq!(reg.resolve_const("C5"), Some(&ConstValue::Int(1)));
    assert_eq!(reg.resolve_const("C199"), None);
}

#[test]
fn crlf_and_lf_variants_parse_identically() {
    let a = ActionRegistry::from_nss_bytes(&lf(FIXTURE)).unwrap();
    let b = ActionRegistry::from_nss_bytes(&crlf(FIXTURE)).unwrap();
    assert_eq!(a.routines(), b.routines());
    assert_eq!(a.constants(), b.constants());
    assert_eq!(a.summary(), b.summary());
    // Different bytes, different fingerprints.
    assert_ne!(a.fingerprint(), b.fingerprint());
}

#[test]
fn fingerprint_is_sha256_of_source() {
    let reg = registry();
    let expected: [u8; 32] = Sha256::digest(FIXTURE).into();
    assert_eq!(reg.fingerprint().as_bytes(), &expected);
    let hex: String = expected.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(reg.fingerprint().to_hex(), hex);
    assert_eq!(reg.fingerprint().to_string(), hex);
    assert_eq!(Fingerprint::from_hex(&hex), Some(reg.fingerprint()));
    assert_eq!(
        Fingerprint::from_hex(&hex.to_uppercase()),
        Some(reg.fingerprint())
    );
    assert_eq!(Fingerprint::from_hex("abc"), None);
    assert_eq!(Fingerprint::from_hex(&"zz".repeat(32)), None);
}

#[test]
fn fingerprint_changes_with_one_byte() {
    let original = registry().fingerprint();
    // Change a byte inside a comment so the file still parses.
    let mut bytes = FIXTURE.to_vec();
    let pos = bytes.windows(9).position(|w| w == b"Synthetic").unwrap();
    bytes[pos] = b's';
    let changed = ActionRegistry::from_nss_bytes(&bytes).unwrap();
    assert_ne!(original, changed.fingerprint());
    assert!(changed.verify_fingerprint(&original).is_err());
}

#[test]
fn verify_fingerprint_ok_and_mismatch() {
    let reg = registry();
    let good = Fingerprint::of(FIXTURE);
    assert!(reg.verify_fingerprint(&good).is_ok());
    let bad = Fingerprint::of(b"something else");
    let err = reg.verify_fingerprint(&bad).unwrap_err();
    assert_eq!(err.expected, bad);
    assert_eq!(err.actual, good);
    assert!(err.to_string().contains(&good.to_hex()));
}

#[test]
fn summary_counts() {
    let s = registry().summary();
    assert_eq!(s.constants, 15);
    assert_eq!(s.routines, 12);
    assert_eq!(s.max_params, 7);
    let by_const: Vec<(&str, usize)> = s
        .constants_by_type
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    assert_eq!(
        by_const,
        [
            ("float", 4),
            ("int", 5),
            ("object", 2),
            ("string", 2),
            ("vector", 2)
        ]
    );
    let by_ret: Vec<(&str, usize)> = s
        .routines_by_return_type
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    assert_eq!(
        by_ret,
        [
            ("effect", 1),
            ("event", 1),
            ("float", 1),
            ("int", 3),
            ("location", 1),
            ("string", 1),
            ("talent", 1),
            ("vector", 1),
            ("void", 2),
        ]
    );
}

#[test]
fn json_is_deterministic_and_ordered() {
    let a = serde_json::to_string(&registry()).unwrap();
    let b = serde_json::to_string(&registry()).unwrap();
    assert_eq!(a, b);
    let pretty_a = serde_json::to_string_pretty(&registry()).unwrap();
    let pretty_b = serde_json::to_string_pretty(&registry()).unwrap();
    assert_eq!(pretty_a, pretty_b);

    let value: serde_json::Value = serde_json::from_str(&a).unwrap();
    assert_eq!(
        value["fingerprint"].as_str().unwrap(),
        registry().fingerprint().to_hex()
    );
    let routines = value["routines"].as_array().unwrap();
    assert_eq!(routines.len(), 12);
    for (i, r) in routines.iter().enumerate() {
        assert_eq!(r["id"].as_u64().unwrap(), i as u64);
    }
    assert_eq!(routines[2]["name"], "SynthObjectCount");
    assert_eq!(routines[2]["ret"], "int");
    assert_eq!(routines[2]["params"][0]["ty"], "object");
    assert_eq!(routines[2]["params"][0]["default"]["kind"], "ident");
    assert_eq!(routines[2]["params"][0]["default"]["value"], "SYNTH_NOBODY");
    assert!(routines[0]["params"].as_array().unwrap().is_empty());
    let constants = value["constants"].as_array().unwrap();
    assert_eq!(constants.len(), 15);
    assert_eq!(constants[0]["name"], "SYNTH_FALSE");
    assert_eq!(constants[0]["value"]["kind"], "int");
}

#[test]
fn empty_input_is_an_empty_registry() {
    let reg = ActionRegistry::from_nss_bytes(b"").unwrap();
    assert!(reg.routines().is_empty());
    assert!(reg.constants().is_empty());
    assert_eq!(reg.summary().max_params, 0);
    assert_eq!(reg.fingerprint(), Fingerprint::of(b""));
}

#[test]
fn signature_ordering_and_equality() {
    let a = Signature {
        ret: NssType::Int,
        params: vec![NssType::Object],
    };
    let b = Signature {
        ret: NssType::Int,
        params: vec![NssType::Object],
    };
    let c = Signature {
        ret: NssType::Int,
        params: vec![NssType::Int],
    };
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert!(a < c || c < a);
    assert_eq!(a.to_string(), "int (object)");
}
