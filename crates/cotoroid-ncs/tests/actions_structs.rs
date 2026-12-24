// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The engine-structure constructors and accessors of `actions::structs`,
//! against a synthetic registry (invented names plus the accessor prototypes
//! the handlers expect).

mod actions_common;

use actions_common::{action, binding, cf, ci, ctx, invoke_with, n, synth_source};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_ncs::actions::{SimpleEnv, StructRecord, StructStore, VecStructStore};
use cotoroid_ncs::vm::{
    BoundHost, EngineHandle, EngineType, HostError, HostValue, ObjectId, Outcome, Program,
    RunReport, Value, Vector, Vm, VmError,
};
use cotoroid_ncs::{ActionRegistry, NssType};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

type V3 = (f32, f32, f32);

// ---- the synthetic registry -------------------------------------------------------------

/// Constructors the rule must pick up.
const CONSTRUCTORS: &str = "\
effect EffectFoo(int nA, float fB = 1.0);
effect EffectBar();
effect EffectLinkEffects(effect eChild, effect eParent);
effect EffectTakesObjects(object oA, string sB, vector vC, location lD, talent tE);
effect MagicalEffect(effect eEffect);
effect SupernaturalEffect(effect eEffect);
effect ExtraordinaryEffect(effect eEffect);
effect VersusAlignmentEffect(effect eEffect, int nLawChaos = 0, int nGoodEvil = 0);
effect VersusRacialTypeEffect(effect eEffect, int nRacialType);
effect VersusTrapEffect(effect eEffect);
effect SetEffectIcon(effect eEffect, int nIcon);
event EventUserDefined(int nNumber);
event EventConversation();
event EventSpellCastAt(object oCaster, int nSpell, int bHarmful = 1);
event EventActivateItem(object oItem, location lTarget, object oTarget = OBJECT_INVALID);
talent TalentSpell(int nSpell);
talent TalentFeat(int nFeat);
talent TalentSkill(int nSkill);
location Location(vector vPosition, float fOrientation);
";

/// Routines that return the structure types but are not constructors.
const NOT_CONSTRUCTORS: &str = "\
effect GetFirstEffect(object oCreature);
effect GetNextEffect(object oCreature);
effect NotAnEffectConstructor(int nA);
effect LookLikeEffect(int nA);
int EventLikeButInt(int nA);
int EffectLikeButInt(int nA);
event SomeOtherEvent(int nA);
location GetLocation(object oObject);
location GetSpellTargetLocation();
location GetGlobalLocation(string sId);
talent GetCreatureTalentBest(int nCategory, object oCreature);
talent TalentLookalike(int nA);
";

const ACCESSORS: &str = "\
int GetIsEffectValid(effect eEffect);
int GetIsTalentValid(talent tTalent);
int GetTypeFromTalent(talent tTalent);
int GetIdFromTalent(talent tTalent);
vector GetPositionFromLocation(location lLocation);
float GetFacingFromLocation(location lLocation);
float GetDistanceBetweenLocations(location lLocationA, location lLocationB);
float GetDistanceBetweenLocations2D(location lLocationA, location lLocationB);
";

const CONSTRUCTOR_NAMES: [&str; 19] = [
    "EffectFoo",
    "EffectBar",
    "EffectLinkEffects",
    "EffectTakesObjects",
    "MagicalEffect",
    "SupernaturalEffect",
    "ExtraordinaryEffect",
    "VersusAlignmentEffect",
    "VersusRacialTypeEffect",
    "VersusTrapEffect",
    "SetEffectIcon",
    "EventUserDefined",
    "EventConversation",
    "EventSpellCastAt",
    "EventActivateItem",
    "TalentSpell",
    "TalentFeat",
    "TalentSkill",
    "Location",
];

const NOT_CONSTRUCTOR_NAMES: [&str; 12] = [
    "GetFirstEffect",
    "GetNextEffect",
    "NotAnEffectConstructor",
    "LookLikeEffect",
    "EventLikeButInt",
    "EffectLikeButInt",
    "SomeOtherEvent",
    "GetLocation",
    "GetSpellTargetLocation",
    "GetGlobalLocation",
    "GetCreatureTalentBest",
    "TalentLookalike",
];

const ACCESSOR_NAMES: [&str; 8] = [
    "GetIsEffectValid",
    "GetIsTalentValid",
    "GetTypeFromTalent",
    "GetIdFromTalent",
    "GetPositionFromLocation",
    "GetFacingFromLocation",
    "GetDistanceBetweenLocations",
    "GetDistanceBetweenLocations2D",
];

fn registry_with(extra: &[&str]) -> ActionRegistry {
    let extra = extra.concat();
    ActionRegistry::from_nss_bytes(synth_source(&extra).as_bytes()).unwrap()
}

fn full_registry() -> ActionRegistry {
    registry_with(&[CONSTRUCTORS, NOT_CONSTRUCTORS, ACCESSORS])
}

// ---- helpers ------------------------------------------------------------------------------

fn engine(ty: EngineType, h: u64) -> HostValue {
    HostValue::Engine(ty, EngineHandle(h))
}

fn handle_of(v: &HostValue, ty: EngineType) -> EngineHandle {
    match v {
        HostValue::Engine(t, h) if *t == ty => *h,
        other => panic!("expected a {ty:?} handle, got {other:?}"),
    }
}

fn int_of(v: HostValue) -> i32 {
    match v {
        HostValue::Int(i) => i,
        other => panic!("expected an int, got {other:?}"),
    }
}

fn float_of(v: HostValue) -> f32 {
    match v {
        HostValue::Float(f) => f,
        other => panic!("expected a float, got {other:?}"),
    }
}

fn vector_of(v: HostValue) -> Vector {
    match v {
        HostValue::Vector(v) => v,
        other => panic!("expected a vector, got {other:?}"),
    }
}

fn vec3(x: f32, y: f32, z: f32) -> HostValue {
    HostValue::Vector(Vector::new(x, y, z))
}

fn record(env: &SimpleEnv, ty: EngineType, h: EngineHandle) -> &StructRecord {
    env.structs.get(ty, h).expect("record exists")
}

/// A location record made the way a host does: position, facing, then
/// anything else.
fn host_location(
    env: &mut SimpleEnv,
    position: Vector,
    facing: f32,
    rest: Vec<HostValue>,
) -> HostValue {
    let mut args = vec![HostValue::Vector(position), HostValue::Float(facing)];
    args.extend(rest);
    let h = env
        .structs
        .create(StructRecord {
            ty: EngineType::Location,
            constructor: "GetLocation".to_owned(),
            args,
        })
        .unwrap();
    HostValue::Engine(EngineType::Location, h)
}

fn call(
    reg: &ActionRegistry,
    env: &mut SimpleEnv,
    name: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    invoke_with(reg, env, name, args)
}

fn run_with_env(
    reg: &ActionRegistry,
    env: SimpleEnv,
    ops: Vec<(Opcode, Operands)>,
) -> (RunReport, SimpleEnv) {
    let ncs = Ncs::assemble(ops).unwrap();
    let program = Program::from_ncs("synthetic", ncs).unwrap();
    let binding = binding(reg);
    let mut host = BoundHost::new(&binding, env);
    let report = Vm::new(reg).run(&program, &ctx(), &mut host);
    (report, host.state)
}

// ---- which routines are constructors -----------------------------------------------------------

#[test]
fn the_rule_registers_exactly_the_constructors_and_accessors() {
    let reg = full_registry();
    let b = binding(&reg);
    for name in CONSTRUCTOR_NAMES.iter().chain(ACCESSOR_NAMES.iter()) {
        let id = reg.routine_by_name(name).unwrap().id;
        assert!(b.handler(id).is_some(), "{name} should be bound");
    }
    for name in NOT_CONSTRUCTOR_NAMES {
        let id = reg.routine_by_name(name).unwrap().id;
        assert!(b.handler(id).is_none(), "{name} must not be bound");
    }
    let report = b.report();
    assert!(report.mismatched.is_empty(), "{:?}", report.mismatched);
    assert!(report.extra.is_empty(), "{:?}", report.extra);
    for name in NOT_CONSTRUCTOR_NAMES {
        assert!(
            report.missing.iter().any(|(_, n)| n == name),
            "{name} is reported missing"
        );
    }
}

#[test]
fn constructors_use_the_registrys_own_signatures() {
    let reg = full_registry();
    let b = binding(&reg);
    for name in CONSTRUCTOR_NAMES {
        let routine = reg.routine_by_name(name).unwrap();
        assert!(b.handler(routine.id).is_some());
        assert!(
            !b.report().mismatched.iter().any(|m| m.name == name),
            "{name} matches"
        );
        assert!(matches!(
            routine.ret,
            NssType::Effect | NssType::Event | NssType::Talent | NssType::Location
        ));
    }
}

#[test]
fn accessors_are_registered_only_when_the_registry_has_them() {
    // No accessor prototypes: no handler for them, so no `extra` error.
    let reg = registry_with(&[CONSTRUCTORS]);
    let report = binding(&reg).report().clone();
    assert!(report.extra.is_empty(), "{:?}", report.extra);
    assert!(report.mismatched.is_empty());
    // Only some of them: only those are bound.
    let reg = registry_with(&[CONSTRUCTORS, "int GetIsEffectValid(effect eEffect);\n"]);
    let b = binding(&reg);
    assert!(b.report().extra.is_empty());
    assert!(
        b.handler(reg.routine_by_name("GetIsEffectValid").unwrap().id)
            .is_some()
    );
}

#[test]
fn an_accessor_with_another_signature_is_reported_not_bound() {
    let reg = registry_with(&[CONSTRUCTORS, "float GetIsEffectValid(effect eEffect);\n"]);
    let b = binding(&reg);
    assert!(b.report().has_errors());
    assert_eq!(b.report().mismatched.len(), 1);
    assert_eq!(b.report().mismatched[0].name, "GetIsEffectValid");
    assert!(
        b.handler(reg.routine_by_name("GetIsEffectValid").unwrap().id)
            .is_none()
    );
}

#[test]
fn a_registry_without_constructors_binds_cleanly() {
    let reg = registry_with(&[]);
    let b = binding(&reg);
    assert!(b.report().extra.is_empty());
    assert!(b.report().mismatched.is_empty());
}

// ---- constructors ------------------------------------------------------------------------------

#[test]
fn a_constructor_stores_its_arguments_and_returns_the_handle() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let r = call(
        &reg,
        &mut env,
        "EffectFoo",
        vec![HostValue::Int(5), HostValue::Float(2.5)],
    )
    .unwrap();
    let h = handle_of(&r, EngineType::Effect);
    assert_eq!(h, EngineHandle(1), "the first record has handle 1");
    let rec = record(&env, EngineType::Effect, h);
    assert_eq!(rec.ty, EngineType::Effect);
    assert_eq!(rec.constructor, "EffectFoo");
    assert_eq!(rec.args, vec![HostValue::Int(5), HostValue::Float(2.5)]);
}

#[test]
fn handles_are_sequential_never_empty_and_records_are_independent() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let mut handles = Vec::new();
    for i in 0..5 {
        let r = call(
            &reg,
            &mut env,
            "EffectFoo",
            vec![HostValue::Int(i), HostValue::Float(0.0)],
        )
        .unwrap();
        handles.push(handle_of(&r, EngineType::Effect));
    }
    assert_eq!(handles, (1..=5).map(EngineHandle).collect::<Vec<_>>());
    assert!(!handles.contains(&EngineHandle::EMPTY));
    for (i, h) in handles.iter().enumerate() {
        assert_eq!(
            record(&env, EngineType::Effect, *h).args[0],
            HostValue::Int(i32::try_from(i).unwrap())
        );
    }
    assert_eq!(env.structs.len(), 5);
}

#[test]
fn every_constructor_makes_a_record_of_its_return_type() {
    let reg = full_registry();
    for name in CONSTRUCTOR_NAMES {
        let routine = reg.routine_by_name(name).unwrap();
        let mut env = SimpleEnv::default();
        // One inner effect for the wrappers to take.
        let inner = call(&reg, &mut env, "EffectBar", vec![]).unwrap();
        let args: Vec<HostValue> = routine
            .params
            .iter()
            .map(|p| match p.ty {
                NssType::Int => HostValue::Int(3),
                NssType::Float => HostValue::Float(1.5),
                NssType::String => HostValue::String("s".into()),
                NssType::Object => HostValue::Object(ObjectId(9)),
                NssType::Vector => vec3(1.0, 2.0, 3.0),
                NssType::Effect => inner.clone(),
                ty => engine(EngineType::from_nss_type(ty).unwrap(), 0),
            })
            .collect();
        let got = call(&reg, &mut env, name, args.clone()).unwrap();
        let ty = EngineType::from_nss_type(routine.ret).unwrap();
        let h = handle_of(&got, ty);
        let rec = record(&env, ty, h);
        assert_eq!(rec.constructor, name);
        assert_eq!(rec.args, args, "{name}: arguments in declaration order");
        assert_eq!(rec.ty, ty);
    }
}

#[test]
fn effect_wrappers_make_a_new_record_that_holds_the_inner_handle() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let inner = call(
        &reg,
        &mut env,
        "EffectFoo",
        vec![HostValue::Int(1), HostValue::Float(0.0)],
    )
    .unwrap();
    let inner_h = handle_of(&inner, EngineType::Effect);
    let inner_before = record(&env, EngineType::Effect, inner_h).clone();

    for name in [
        "MagicalEffect",
        "SupernaturalEffect",
        "ExtraordinaryEffect",
        "VersusTrapEffect",
    ] {
        let outer = call(&reg, &mut env, name, vec![inner.clone()]).unwrap();
        let oh = handle_of(&outer, EngineType::Effect);
        assert_ne!(oh, inner_h, "{name} returns a new effect");
        let rec = record(&env, EngineType::Effect, oh);
        assert_eq!(rec.constructor, name);
        assert_eq!(rec.args, vec![inner.clone()]);
    }
    let icon = call(
        &reg,
        &mut env,
        "SetEffectIcon",
        vec![inner.clone(), HostValue::Int(12)],
    )
    .unwrap();
    assert_eq!(
        record(
            &env,
            EngineType::Effect,
            handle_of(&icon, EngineType::Effect)
        )
        .args,
        vec![inner.clone(), HostValue::Int(12)]
    );
    let vs = call(
        &reg,
        &mut env,
        "VersusAlignmentEffect",
        vec![inner.clone(), HostValue::Int(1), HostValue::Int(2)],
    )
    .unwrap();
    assert_eq!(
        record(&env, EngineType::Effect, handle_of(&vs, EngineType::Effect)).args,
        vec![inner.clone(), HostValue::Int(1), HostValue::Int(2)]
    );
    // The inner effect is untouched.
    assert_eq!(*record(&env, EngineType::Effect, inner_h), inner_before);
}

#[test]
fn link_effects_keeps_child_then_parent() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let child = call(&reg, &mut env, "EffectBar", vec![]).unwrap();
    let parent = call(
        &reg,
        &mut env,
        "EffectFoo",
        vec![HostValue::Int(0), HostValue::Float(0.0)],
    )
    .unwrap();
    let link = call(
        &reg,
        &mut env,
        "EffectLinkEffects",
        vec![child.clone(), parent.clone()],
    )
    .unwrap();
    let rec = record(
        &env,
        EngineType::Effect,
        handle_of(&link, EngineType::Effect),
    );
    assert_eq!(rec.constructor, "EffectLinkEffects");
    assert_eq!(rec.args, vec![child.clone(), parent.clone()]);
    // Nested again.
    let outer = call(
        &reg,
        &mut env,
        "EffectLinkEffects",
        vec![link.clone(), child.clone()],
    )
    .unwrap();
    let rec = record(
        &env,
        EngineType::Effect,
        handle_of(&outer, EngineType::Effect),
    );
    assert_eq!(rec.args, vec![link, child]);
}

#[test]
fn a_full_store_fails_the_call_and_stores_nothing() {
    let reg = full_registry();
    let mut env = SimpleEnv {
        structs: VecStructStore::with_capacity(2),
        ..SimpleEnv::default()
    };
    call(&reg, &mut env, "EffectBar", vec![]).unwrap();
    call(&reg, &mut env, "EventConversation", vec![]).unwrap();
    let err = call(&reg, &mut env, "EffectBar", vec![]).unwrap_err();
    assert!(matches!(err, HostError::Failed { .. }), "{err:?}");
    assert_eq!(env.structs.len(), 2);
    // Accessors still work on what is there.
    let ok = call(
        &reg,
        &mut env,
        "GetIsEffectValid",
        vec![engine(EngineType::Effect, 1)],
    )
    .unwrap();
    assert_eq!(int_of(ok), 1);
}

#[test]
fn constructors_with_wrong_argument_kinds_do_not_panic() {
    // The VM never lets this happen; a direct caller still gets a record,
    // not a panic.
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let r = call(&reg, &mut env, "EffectFoo", vec![]).unwrap();
    assert_eq!(
        record(&env, EngineType::Effect, handle_of(&r, EngineType::Effect)).args,
        Vec::<HostValue>::new()
    );
}

// ---- GetIsEffectValid / GetIsTalentValid -----------------------------------------------------------

#[test]
fn effect_validity() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let made = call(&reg, &mut env, "EffectBar", vec![]).unwrap();
    let talent = call(&reg, &mut env, "TalentFeat", vec![HostValue::Int(1)]).unwrap();
    let host = env
        .structs
        .create(StructRecord {
            ty: EngineType::Effect,
            constructor: "GetFirstEffect".to_owned(),
            args: vec![],
        })
        .unwrap();
    let cases = [
        (made, 1, "constructed"),
        (engine(EngineType::Effect, 0), 0, "empty"),
        (engine(EngineType::Effect, 999), 0, "unknown"),
        (engine(EngineType::Effect, u64::MAX), 0, "huge"),
        (engine(EngineType::Effect, 2), 0, "a talent's handle"),
        (
            HostValue::Engine(EngineType::Effect, host),
            1,
            "host-created",
        ),
    ];
    let _ = talent;
    for (arg, want, what) in cases {
        let got = int_of(call(&reg, &mut env, "GetIsEffectValid", vec![arg]).unwrap());
        assert_eq!(got, want, "{what}");
    }
}

#[test]
fn talent_validity() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let effect = call(&reg, &mut env, "EffectBar", vec![]).unwrap(); // handle 1
    let talent = call(&reg, &mut env, "TalentSkill", vec![HostValue::Int(4)]).unwrap(); // 2
    let _ = effect;
    let cases = [
        (talent, 1, "constructed"),
        (engine(EngineType::Talent, 0), 0, "empty"),
        (engine(EngineType::Talent, 1), 0, "an effect's handle"),
        (engine(EngineType::Talent, 77), 0, "unknown"),
    ];
    for (arg, want, what) in cases {
        let got = int_of(call(&reg, &mut env, "GetIsTalentValid", vec![arg]).unwrap());
        assert_eq!(got, want, "{what}");
    }
}

// ---- talents ---------------------------------------------------------------------------------------

#[test]
fn talent_type_and_id() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    // TALENT_TYPE_SPELL (= TALENT_TYPE_FORCE) 0, FEAT 1, SKILL 2.
    for (name, ty) in [("TalentSpell", 0), ("TalentFeat", 1), ("TalentSkill", 2)] {
        for id in [0, 5, 1234, -1, i32::MAX, i32::MIN] {
            let t = call(&reg, &mut env, name, vec![HostValue::Int(id)]).unwrap();
            assert_eq!(
                int_of(call(&reg, &mut env, "GetTypeFromTalent", vec![t.clone()]).unwrap()),
                ty
            );
            assert_eq!(
                int_of(call(&reg, &mut env, "GetIdFromTalent", vec![t]).unwrap()),
                id
            );
        }
    }
}

#[test]
fn invalid_talents_have_type_zero_and_id_zero() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    for arg in [
        engine(EngineType::Talent, 0),
        engine(EngineType::Talent, 40),
    ] {
        assert_eq!(
            int_of(call(&reg, &mut env, "GetTypeFromTalent", vec![arg.clone()]).unwrap()),
            0
        );
        assert_eq!(
            int_of(call(&reg, &mut env, "GetIdFromTalent", vec![arg]).unwrap()),
            0
        );
    }
    // A host-created talent with an unknown constructor name or no id.
    let h = env
        .structs
        .create(StructRecord {
            ty: EngineType::Talent,
            constructor: "GetCreatureTalentBest".to_owned(),
            args: vec![HostValue::Float(1.0)],
        })
        .unwrap();
    let arg = HostValue::Engine(EngineType::Talent, h);
    assert_eq!(
        int_of(call(&reg, &mut env, "GetTypeFromTalent", vec![arg.clone()]).unwrap()),
        0
    );
    assert_eq!(
        int_of(call(&reg, &mut env, "GetIdFromTalent", vec![arg]).unwrap()),
        0
    );
    // A host-created talent that follows the convention.
    let h = env
        .structs
        .create(StructRecord {
            ty: EngineType::Talent,
            constructor: "TalentFeat".to_owned(),
            args: vec![HostValue::Int(42)],
        })
        .unwrap();
    let arg = HostValue::Engine(EngineType::Talent, h);
    assert_eq!(
        int_of(call(&reg, &mut env, "GetTypeFromTalent", vec![arg.clone()]).unwrap()),
        1
    );
    assert_eq!(
        int_of(call(&reg, &mut env, "GetIdFromTalent", vec![arg]).unwrap()),
        42
    );
}

// ---- locations ------------------------------------------------------------------------------------

#[test]
fn location_round_trip() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    for (v, f) in [
        (Vector::new(1.0, 2.0, 3.0), 90.0),
        (Vector::new(-10.5, 0.0, 7.25), -45.0),
        (Vector::new(0.0, 0.0, 0.0), 0.0),
        (Vector::new(f32::NAN, f32::INFINITY, -0.0), f32::NAN),
    ] {
        let loc = call(
            &reg,
            &mut env,
            "Location",
            vec![HostValue::Vector(v), HostValue::Float(f)],
        )
        .unwrap();
        let pos =
            vector_of(call(&reg, &mut env, "GetPositionFromLocation", vec![loc.clone()]).unwrap());
        let facing = float_of(call(&reg, &mut env, "GetFacingFromLocation", vec![loc]).unwrap());
        assert_eq!(pos, v, "position keeps every bit");
        assert_eq!(facing.to_bits(), f.to_bits(), "facing keeps every bit");
    }
}

#[test]
fn host_created_locations_follow_the_args_convention() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let loc = host_location(
        &mut env,
        Vector::new(4.0, 5.0, 6.0),
        180.0,
        vec![
            HostValue::Object(ObjectId(0x77)),
            HostValue::String("area".into()),
        ],
    );
    let pos =
        vector_of(call(&reg, &mut env, "GetPositionFromLocation", vec![loc.clone()]).unwrap());
    assert_eq!(pos, Vector::new(4.0, 5.0, 6.0));
    assert_eq!(
        float_of(call(&reg, &mut env, "GetFacingFromLocation", vec![loc]).unwrap()),
        180.0
    );
}

#[test]
fn invalid_locations_are_the_default_location() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let talent = call(&reg, &mut env, "TalentFeat", vec![HostValue::Int(1)]).unwrap(); // handle 1
    let _ = talent;
    // A malformed record: wrong argument types.
    let bad = env
        .structs
        .create(StructRecord {
            ty: EngineType::Location,
            constructor: "Location".to_owned(),
            args: vec![HostValue::Int(1), HostValue::Int(2)],
        })
        .unwrap();
    let empty_record = env
        .structs
        .create(StructRecord {
            ty: EngineType::Location,
            constructor: "Location".to_owned(),
            args: vec![],
        })
        .unwrap();
    for arg in [
        engine(EngineType::Location, 0),
        engine(EngineType::Location, 1), // a talent's handle
        engine(EngineType::Location, 12_345),
        engine(EngineType::Location, u64::MAX),
        HostValue::Engine(EngineType::Location, bad),
        HostValue::Engine(EngineType::Location, empty_record),
    ] {
        let pos =
            vector_of(call(&reg, &mut env, "GetPositionFromLocation", vec![arg.clone()]).unwrap());
        assert_eq!(pos, Vector::default(), "{arg:?}");
        let f = float_of(call(&reg, &mut env, "GetFacingFromLocation", vec![arg]).unwrap());
        assert_eq!(f.to_bits(), 0.0f32.to_bits());
    }
}

fn loc(reg: &ActionRegistry, env: &mut SimpleEnv, x: f32, y: f32, z: f32) -> HostValue {
    call(
        reg,
        env,
        "Location",
        vec![vec3(x, y, z), HostValue::Float(0.0)],
    )
    .unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-6 + 1e-5 * b.abs()
}

#[test]
fn distances_between_locations() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let cases: [(V3, V3, f32, f32); 6] = [
        ((0.0, 0.0, 0.0), (3.0, 4.0, 12.0), 13.0, 5.0),
        ((1.0, 1.0, 1.0), (1.0, 1.0, 1.0), 0.0, 0.0),
        ((-3.0, -4.0, 0.0), (0.0, 0.0, 0.0), 5.0, 5.0),
        ((0.0, 0.0, 0.0), (0.0, 0.0, 9.0), 9.0, 0.0),
        ((10.0, 20.0, 30.0), (10.0, 23.0, 34.0), 5.0, 3.0),
        ((1000.0, 0.0, 0.0), (-1000.0, 0.0, 0.0), 2000.0, 2000.0),
    ];
    for ((ax, ay, az), (bx, by, bz), d3, d2) in cases {
        let a = loc(&reg, &mut env, ax, ay, az);
        let b = loc(&reg, &mut env, bx, by, bz);
        let got3 = float_of(
            call(
                &reg,
                &mut env,
                "GetDistanceBetweenLocations",
                vec![a.clone(), b.clone()],
            )
            .unwrap(),
        );
        let got2 =
            float_of(call(&reg, &mut env, "GetDistanceBetweenLocations2D", vec![a, b]).unwrap());
        assert!(close(got3, d3), "3D {got3} vs {d3}");
        assert!(close(got2, d2), "2D {got2} vs {d2}");
    }
}

#[test]
fn distances_ignore_areas_and_treat_invalid_locations_as_the_origin() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let a = host_location(
        &mut env,
        Vector::new(3.0, 4.0, 0.0),
        0.0,
        vec![HostValue::Object(ObjectId(1))],
    );
    let b = host_location(
        &mut env,
        Vector::new(0.0, 0.0, 0.0),
        0.0,
        vec![HostValue::Object(ObjectId(2))],
    );
    let d = float_of(
        call(
            &reg,
            &mut env,
            "GetDistanceBetweenLocations",
            vec![a.clone(), b],
        )
        .unwrap(),
    );
    assert!(
        close(d, 5.0),
        "different areas still give the geometric distance, got {d}"
    );
    let empty = engine(EngineType::Location, 0);
    let d = float_of(
        call(
            &reg,
            &mut env,
            "GetDistanceBetweenLocations2D",
            vec![a, empty.clone()],
        )
        .unwrap(),
    );
    assert!(close(d, 5.0));
    let d = float_of(
        call(
            &reg,
            &mut env,
            "GetDistanceBetweenLocations",
            vec![empty.clone(), empty],
        )
        .unwrap(),
    );
    assert_eq!(d, 0.0);
}

#[test]
fn distances_are_symmetric() {
    let reg = full_registry();
    let mut env = SimpleEnv::default();
    let a = loc(&reg, &mut env, 1.5, -2.0, 3.25);
    let b = loc(&reg, &mut env, -7.0, 8.0, 0.5);
    for name in [
        "GetDistanceBetweenLocations",
        "GetDistanceBetweenLocations2D",
    ] {
        let ab = float_of(call(&reg, &mut env, name, vec![a.clone(), b.clone()]).unwrap());
        let ba = float_of(call(&reg, &mut env, name, vec![b.clone(), a.clone()]).unwrap());
        assert_eq!(ab.to_bits(), ba.to_bits(), "{name}");
    }
}

// ---- property tests -------------------------------------------------------------------------------------

fn arg_for(ty: NssType, w: u64) -> Option<HostValue> {
    Some(match ty {
        NssType::Int => HostValue::Int(w as i32),
        NssType::Float => HostValue::Float(f32::from_bits((w >> 3) as u32)),
        NssType::String => HostValue::String(w.to_le_bytes()[..(w % 9) as usize].to_vec().into()),
        NssType::Object => HostValue::Object(ObjectId(w as u32)),
        NssType::Vector => HostValue::Vector(Vector::new(
            f32::from_bits(w as u32),
            f32::from_bits((w >> 32) as u32),
            f32::from_bits((w >> 16) as u32),
        )),
        NssType::Effect | NssType::Event | NssType::Location | NssType::Talent => {
            // Mostly small handles (some of which exist), sometimes huge.
            let h = if w & 8 == 0 { (w >> 4) % 8 } else { w };
            HostValue::Engine(EngineType::from_nss_type(ty).unwrap(), EngineHandle(h))
        }
        NssType::Void | NssType::Action => return None,
    })
}

#[test]
fn proptest_every_bound_routine_survives_arbitrary_arguments() {
    let reg = full_registry();
    let b = binding(&reg);
    let ids: Vec<u16> = b.bound_ids().collect();
    let mut runner = TestRunner::new(Config {
        cases: 128,
        ..Config::default()
    });
    let strategy = (
        prop::collection::vec(any::<u64>(), 0..12),
        prop::collection::vec(any::<u64>(), 9),
        any::<u64>(),
    );
    runner
        .run(&strategy, |(setup, words, seed)| {
            let mut env = SimpleEnv::with_seed(seed);
            // Make some records first so that small handles exist.
            for (i, w) in setup.iter().enumerate() {
                let name = CONSTRUCTOR_NAMES[(*w as usize) % CONSTRUCTOR_NAMES.len()];
                let routine = reg.routine_by_name(name).unwrap();
                let args: Vec<HostValue> = routine
                    .params
                    .iter()
                    .enumerate()
                    .map(|(j, p)| {
                        arg_for(p.ty, w.rotate_left(u32::try_from(i + j).unwrap())).unwrap()
                    })
                    .collect();
                call(&reg, &mut env, name, args).unwrap();
            }
            for id in &ids {
                let routine = reg.routine(*id).unwrap();
                let args: Option<Vec<HostValue>> = routine
                    .params
                    .iter()
                    .enumerate()
                    .map(|(j, p)| {
                        arg_for(
                            p.ty,
                            words[j % words.len()].rotate_left(u32::try_from(j).unwrap()),
                        )
                    })
                    .collect();
                let Some(args) = args else { continue };
                let result = call(&reg, &mut env, &routine.name, args);
                let value =
                    result.map_err(|e| TestCaseError::fail(format!("{}: {e}", routine.name)))?;
                prop_assert_eq!(value.ty(), routine.ret, "{}", routine.name);
            }
            Ok(())
        })
        .unwrap();
}

// ---- VM level ---------------------------------------------------------------------------------------

fn top(report: &RunReport) -> Option<Value> {
    match &report.outcome {
        Outcome::Completed { return_value } => return_value.clone(),
        other => panic!("expected completion, got {other:?}"),
    }
}

#[test]
fn vm_constructor_defaults_and_validity() {
    let reg = full_registry();
    // EffectFoo(5) with the second argument omitted: the prototype's default.
    let (report, env) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![
            ci(5),
            action(&reg, "EffectFoo", 1),
            action(&reg, "GetIsEffectValid", 1),
        ],
    );
    assert_eq!(top(&report), Some(Value::Int(1)));
    let rec = record(&env, EngineType::Effect, EngineHandle(1));
    assert_eq!(rec.args, vec![HostValue::Int(5), HostValue::Float(1.0)]);
}

#[test]
fn vm_default_constructed_effect_is_invalid() {
    let reg = full_registry();
    let (report, env) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![n(Opcode::RsAddEff), action(&reg, "GetIsEffectValid", 1)],
    );
    assert_eq!(top(&report), Some(Value::Int(0)));
    assert!(env.structs.is_empty());
    let (report, _) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![n(Opcode::RsAddTal), action(&reg, "GetIsTalentValid", 1)],
    );
    assert_eq!(top(&report), Some(Value::Int(0)));
}

#[test]
fn vm_talent_type_and_id() {
    let reg = full_registry();
    let (report, _) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![
            ci(33),
            action(&reg, "TalentFeat", 1),
            action(&reg, "GetTypeFromTalent", 1),
        ],
    );
    assert_eq!(top(&report), Some(Value::Int(1)));
    let (report, _) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![
            ci(33),
            action(&reg, "TalentSkill", 1),
            action(&reg, "GetIdFromTalent", 1),
        ],
    );
    assert_eq!(top(&report), Some(Value::Int(33)));
}

#[test]
fn vm_location_position_and_facing() {
    let reg = full_registry();
    // Location(vPosition, fOrientation): the vector is parameter 0, so it is
    // pushed last (x deepest, z on top), after the float.
    let make = |tail: &str| -> Vec<(Opcode, Operands)> {
        vec![
            cf(270.0),
            cf(1.0),
            cf(2.0),
            cf(3.0),
            action(&reg, "Location", 2),
            action(&reg, tail, 1),
        ]
    };
    let (report, _) = run_with_env(&reg, SimpleEnv::default(), make("GetPositionFromLocation"));
    assert_eq!(
        report.stack,
        vec![Value::Float(1.0), Value::Float(2.0), Value::Float(3.0)]
    );
    let (report, _) = run_with_env(&reg, SimpleEnv::default(), make("GetFacingFromLocation"));
    assert_eq!(top(&report), Some(Value::Float(270.0)));
}

#[test]
fn vm_effect_link_nests_handles() {
    let reg = full_registry();
    let (report, env) = run_with_env(
        &reg,
        SimpleEnv::default(),
        vec![
            // eParent first (pushed first), then eChild on top.
            action(&reg, "EffectBar", 0),
            action(&reg, "EffectBar", 0),
            action(&reg, "EffectLinkEffects", 2),
        ],
    );
    assert!(matches!(report.outcome, Outcome::Completed { .. }));
    assert_eq!(env.structs.len(), 3);
    let link = record(&env, EngineType::Effect, EngineHandle(3));
    assert_eq!(link.constructor, "EffectLinkEffects");
    assert_eq!(
        link.args,
        vec![
            HostValue::Engine(EngineType::Effect, EngineHandle(2)),
            HostValue::Engine(EngineType::Effect, EngineHandle(1)),
        ],
        "the top of the stack is the first parameter (the child)"
    );
}

#[test]
fn vm_full_store_aborts_the_script_with_an_action_error() {
    let reg = full_registry();
    let env = SimpleEnv {
        structs: VecStructStore::with_capacity(1),
        ..SimpleEnv::default()
    };
    let (report, env) = run_with_env(
        &reg,
        env,
        vec![action(&reg, "EffectBar", 0), action(&reg, "EffectBar", 0)],
    );
    match &report.outcome {
        Outcome::Aborted {
            error: VmError::Host { error, .. },
        } => assert!(matches!(error, HostError::Failed { .. })),
        other => panic!("expected a host error, got {other:?}"),
    }
    assert_eq!(report.outcome.kind(), "action_failed");
    assert_eq!(env.structs.len(), 1);
}
