// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Binder tests against a small synthetic registry.

use cotoroid_ncs::{ActionRegistry, BindError, Binder, NssType, Signature};

const SRC: &[u8] = b"\
int AddNumbers(int nA, int nB);\n\
void Alpha();\n\
float Scale(float fValue, float fFactor = 1.0);\n\
";

fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(SRC).unwrap()
}

fn sig(ret: NssType, params: &[NssType]) -> Signature {
    Signature {
        ret,
        params: params.to_vec(),
    }
}

fn add_sig() -> Signature {
    sig(NssType::Int, &[NssType::Int, NssType::Int])
}

fn alpha_sig() -> Signature {
    sig(NssType::Void, &[])
}

fn scale_sig() -> Signature {
    sig(NssType::Float, &[NssType::Float, NssType::Float])
}

#[test]
fn exact_bind() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    binder.register("Scale", scale_sig(), "scale").unwrap();
    binder.register("AddNumbers", add_sig(), "add").unwrap();
    assert_eq!(binder.len(), 3);
    assert!(!binder.is_empty());
    let binding = binder.bind(&registry());
    assert!(binding.report().is_exact());
    assert!(!binding.report().has_errors());
    assert_eq!(binding.bound_count(), 3);
    assert_eq!(binding.handler(0), Some(&"add"));
    assert_eq!(binding.handler(1), Some(&"alpha"));
    assert_eq!(binding.handler(2), Some(&"scale"));
    assert_eq!(binding.handler(3), None);
    assert_eq!(binding.handler(u16::MAX), None);
}

#[test]
fn missing_handler_is_reported_with_id() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    let binding = binder.bind(&registry());
    let report = binding.report();
    assert_eq!(
        report.missing,
        [(0, "AddNumbers".to_owned()), (2, "Scale".to_owned())]
    );
    assert!(report.extra.is_empty());
    assert!(report.mismatched.is_empty());
    assert!(!report.is_exact());
    // Missing handlers alone are not an error during development.
    assert!(!report.has_errors());
    assert_eq!(binding.bound_count(), 1);
    assert_eq!(binding.handler(0), None);
    assert_eq!(binding.handler(1), Some(&"alpha"));
}

#[test]
fn extra_handler_is_reported_in_name_order() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Zeta", alpha_sig(), "z").unwrap();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    binder.register("Beta", alpha_sig(), "b").unwrap();
    binder.register("AddNumbers", add_sig(), "add").unwrap();
    binder.register("Scale", scale_sig(), "scale").unwrap();
    let binding = binder.bind(&registry());
    let report = binding.report();
    assert_eq!(report.extra, ["Beta".to_owned(), "Zeta".to_owned()]);
    assert!(report.missing.is_empty());
    assert!(!report.is_exact());
    assert!(report.has_errors());
    assert_eq!(binding.bound_count(), 3);
}

#[test]
fn signature_mismatch_is_reported_and_not_bound() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    // Wrong return type.
    binder
        .register(
            "AddNumbers",
            sig(NssType::Float, &[NssType::Int, NssType::Int]),
            "add",
        )
        .unwrap();
    binder.register("Scale", scale_sig(), "scale").unwrap();
    let binding = binder.bind(&registry());
    let report = binding.report();
    assert_eq!(report.mismatched.len(), 1);
    let m = &report.mismatched[0];
    assert_eq!(m.id, 0);
    assert_eq!(m.name, "AddNumbers");
    assert_eq!(m.expected, add_sig());
    assert_eq!(m.got, sig(NssType::Float, &[NssType::Int, NssType::Int]));
    assert!(report.missing.is_empty());
    assert!(report.extra.is_empty());
    assert!(report.has_errors());
    assert!(!report.is_exact());
    assert_eq!(binding.handler(0), None);
    assert_eq!(binding.bound_count(), 2);
}

#[test]
fn parameter_count_mismatch_is_reported() {
    let mut binder: Binder<u32> = Binder::new();
    binder
        .register("Scale", sig(NssType::Float, &[NssType::Float]), 7)
        .unwrap();
    let binding = binder.bind(&registry());
    assert_eq!(binding.report().mismatched.len(), 1);
    assert_eq!(binding.handler(2), None);
}

#[test]
fn duplicate_registration_is_an_error() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "one").unwrap();
    let err = binder.register("Alpha", alpha_sig(), "two").unwrap_err();
    assert_eq!(err, BindError::DuplicateHandler("Alpha".to_owned()));
    assert!(err.to_string().contains("Alpha"));
    // The first registration survives.
    let binding = binder.bind(&registry());
    assert_eq!(binding.handler(1), Some(&"one"));
}

#[test]
fn fn_pointer_handlers_work() {
    fn add(a: i32, b: i32) -> i32 {
        a + b
    }
    let mut binder: Binder<fn(i32, i32) -> i32> = Binder::new();
    binder.register("AddNumbers", add_sig(), add).unwrap();
    let binding = binder.bind(&registry());
    let f = binding.handler(0).unwrap();
    assert_eq!(f(2, 3), 5);
}

#[test]
fn empty_binder_against_empty_registry_is_exact() {
    let reg = ActionRegistry::from_nss_bytes(b"").unwrap();
    let binder: Binder<()> = Binder::default();
    let binding = binder.bind(&reg);
    assert!(binding.report().is_exact());
    assert_eq!(binding.bound_count(), 0);
}

#[test]
fn registry_signature_matches_handler_signature_helpers() {
    let reg = registry();
    assert_eq!(reg.routine(0).unwrap().signature(), add_sig());
    assert_eq!(reg.routine(2).unwrap().signature(), scale_sig());
}

// ---- variants: one routine, one prototype per game ----------------------------------

fn scale_one_param_sig() -> Signature {
    sig(NssType::Float, &[NssType::Float])
}

#[test]
fn a_variant_binds_when_it_matches_the_registry() {
    // The registry has the two-parameter prototype; the primary handler is
    // the one-parameter shape of another game.
    let mut binder: Binder<&'static str> = Binder::new();
    binder
        .register("Scale", scale_one_param_sig(), "one")
        .unwrap();
    binder
        .register_variant("Scale", scale_sig(), "two")
        .unwrap();
    let binding = binder.bind(&registry());
    assert_eq!(binding.handler(2), Some(&"two"));
    assert!(binding.report().mismatched.is_empty());
    assert!(binding.report().extra.is_empty());
    assert!(!binding.report().has_errors());
}

#[test]
fn the_primary_binds_when_it_matches_and_the_variant_is_dropped_quietly() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Scale", scale_sig(), "two").unwrap();
    binder
        .register_variant("Scale", scale_one_param_sig(), "one")
        .unwrap();
    let binding = binder.bind(&registry());
    assert_eq!(binding.handler(2), Some(&"two"));
    // An unused variant is neither extra nor mismatched.
    assert!(!binding.report().has_errors());
}

#[test]
fn no_variant_matching_reports_the_primary_as_mismatched() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Scale", alpha_sig(), "primary").unwrap();
    binder
        .register_variant("Scale", scale_one_param_sig(), "one")
        .unwrap();
    let binding = binder.bind(&registry());
    assert_eq!(binding.handler(2), None);
    let m = &binding.report().mismatched;
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].name, "Scale");
    assert_eq!(m[0].expected, scale_sig());
    assert_eq!(m[0].got, alpha_sig());
}

#[test]
fn a_variant_with_the_same_signature_is_a_duplicate() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Scale", scale_sig(), "a").unwrap();
    let err = binder
        .register_variant("Scale", scale_sig(), "b")
        .unwrap_err();
    assert_eq!(err, BindError::DuplicateHandler("Scale".to_owned()));
    // Variants do not add names.
    binder
        .register_variant("Scale", scale_one_param_sig(), "c")
        .unwrap();
    assert_eq!(binder.len(), 1);
    assert_eq!(binder.names().collect::<Vec<_>>(), ["Scale"]);
    assert_eq!(binder.signatures().count(), 1);
}

#[test]
fn an_optional_handler_missing_from_the_registry_is_absent_not_extra() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    binder.register("OtherGame", alpha_sig(), "other").unwrap();
    binder.mark_optional("OtherGame");
    let binding = binder.bind(&registry());
    let report = binding.report();
    assert!(report.extra.is_empty());
    assert_eq!(report.absent, vec!["OtherGame".to_owned()]);
    assert!(!report.has_errors());
    assert!(!report.is_exact(), "routines are still missing");
}

#[test]
fn a_name_not_marked_optional_is_still_extra() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpah", alpha_sig(), "typo").unwrap();
    binder.mark_optional("OtherGame");
    let report = binder.bind(&registry()).report().clone();
    assert_eq!(report.extra, vec!["Alpah".to_owned()]);
    assert!(report.absent.is_empty());
    assert!(report.has_errors());
}

#[test]
fn an_optional_handler_the_registry_declares_binds_and_is_checked() {
    let mut binder: Binder<&'static str> = Binder::new();
    binder.register("Alpha", alpha_sig(), "alpha").unwrap();
    binder.mark_optional("Alpha");
    let binding = binder.bind(&registry());
    assert_eq!(binding.handler(1), Some(&"alpha"));
    assert!(binding.report().absent.is_empty());

    let mut wrong: Binder<&'static str> = Binder::new();
    wrong.register("Alpha", add_sig(), "alpha").unwrap();
    wrong.mark_optional("Alpha");
    let report = wrong.bind(&registry()).report().clone();
    assert_eq!(report.mismatched.len(), 1);
    assert!(report.has_errors());
}
