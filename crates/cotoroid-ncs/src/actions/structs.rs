// SPDX-License-Identifier: GPL-3.0-or-later

//! The constructors and pure accessors of the four engine structures
//! (`effect`, `event`, `location`, `talent`).
//!
//! A constructor routine (`EffectDamage(...)`, `EventUserDefined(n)`,
//! `Location(v, f)`, `TalentFeat(n)`, ...) does nothing but make a value.
//! Here it stores a [`StructRecord`] (engine type, constructor name, the
//! arguments in declaration order with defaults filled in) in the host's
//! [`StructStore`] and returns the handle. Applying an
//! effect, signalling an event or casting a talent is the simulation's job
//! and reads the record; nothing here knows what any effect means.
//!
//! # Which routines are constructors
//!
//! The set is a rule over the registry ([`is_structure_constructor`]), not a
//! list of names, so it follows the profile's `nwscript.nss`:
//!
//! 1. every routine that returns `effect` and whose name starts with
//!    `Effect` (this includes `EffectLinkEffects`);
//! 2. the effect wrappers `MagicalEffect`, `SupernaturalEffect`,
//!    `ExtraordinaryEffect`, `VersusAlignmentEffect`,
//!    `VersusRacialTypeEffect`, `VersusTrapEffect` and `SetEffectIcon`: each
//!    takes an effect and returns a **new** record whose first argument is the
//!    handle of the inner effect (the inner record is not modified);
//! 3. every routine that returns `event` and whose name starts with `Event`;
//! 4. `TalentSpell`, `TalentFeat` and `TalentSkill`;
//! 5. `Location`.
//!
//! Routines that return these types from the world (`GetFirstEffect`,
//! `GetLocation`, `GetCreatureTalentBest`, `GetSpellTargetLocation`, ...) are
//! not constructors and are not registered here.
//!
//! The constructor handler reads its engine type and name from the call's
//! routine, so one function serves all of them. If the store is full the
//! handler fails and the script aborts.
//!
//! # Record conventions hosts must follow
//!
//! The accessors below read records by convention, because the world makes
//! some of the same values (`GetLocation`, `GetCreatureTalentBest`):
//!
//! * a **location** record has `args[0]` = [`HostValue::Vector`] (position)
//!   and `args[1]` = [`HostValue::Float`] (facing, in degrees as scripts see
//!   it), whatever its `constructor` is. Further arguments (an area, say) are
//!   ignored by the accessors here;
//! * a **talent** record's `constructor` is `TalentSpell`, `TalentFeat` or
//!   `TalentSkill`, and `args[0]` is [`HostValue::Int`] (the id).
//!
//! # Decisions
//!
//! * `GetIsEffectValid` and `GetIsTalentValid` are true exactly when the
//!   handle is not [`EngineHandle::EMPTY`] and the store holds a record of
//!   that type. (KotOR.js and reone also test for existence.) A handle the
//!   store does not know is invalid, never a panic.
//! * `GetTypeFromTalent` returns [`TALENT_TYPE_SPELL`], [`TALENT_TYPE_FEAT`]
//!   or [`TALENT_TYPE_SKILL`] from the constructor name; for an invalid
//!   talent (or an unknown constructor) it returns `0`, and
//!   `GetIdFromTalent` returns `0`, as KotOR.js does. The prototype comments
//!   give no error value.
//! * `GetPositionFromLocation` and `GetFacingFromLocation` of an invalid
//!   location are the zero vector and `0.0` (the default-constructed
//!   location; KotOR.js does the same).
//! * `GetDistanceBetweenLocations` is the Euclidean distance between the two
//!   positions and `GetDistanceBetweenLocations2D` ignores `z`. NWN returns
//!   -1.0 for locations in different areas; the KotOR prototype comments say
//!   nothing about areas and the reference engines ignore them, so areas are
//!   ignored. (The 3D routine in KotOR.js and the 2D routine are the same
//!   there; that is taken to be a shortcut.) An invalid location is the
//!   origin. Both distances are `sqrt` of a sum of squares in single
//!   precision ([`math::sqrt`]).

use crate::binding::BindError;
use crate::nss::{NssType, Routine};
use crate::registry::ActionRegistry;
use crate::vm::{ActionCall, EngineHandle, EngineType, HostError, HostValue, Vector};

use super::{ActionBinder, ActionEnv, StructRecord, StructStore, add, engine_arg, failed, math};

/// `TALENT_TYPE_SPELL` (also `TALENT_TYPE_FORCE`), the type of a
/// `TalentSpell` talent. Value of the constant in the game's `nwscript.nss`.
pub const TALENT_TYPE_SPELL: i32 = 0;
/// `TALENT_TYPE_FEAT`, the type of a `TalentFeat` talent.
pub const TALENT_TYPE_FEAT: i32 = 1;
/// `TALENT_TYPE_SKILL`, the type of a `TalentSkill` talent.
pub const TALENT_TYPE_SKILL: i32 = 2;

/// Effect-returning routines that do not start with `Effect` but construct
/// an effect from another one.
const EFFECT_WRAPPERS: [&str; 7] = [
    "MagicalEffect",
    "SupernaturalEffect",
    "ExtraordinaryEffect",
    "VersusAlignmentEffect",
    "VersusRacialTypeEffect",
    "VersusTrapEffect",
    "SetEffectIcon",
];

/// The talent constructors.
const TALENT_CONSTRUCTORS: [&str; 3] = ["TalentSpell", "TalentFeat", "TalentSkill"];

/// Whether `routine` is a structure constructor registered by this module
/// (see the module documentation for the rule).
#[must_use]
pub fn is_structure_constructor(routine: &Routine) -> bool {
    let name = routine.name.as_str();
    match routine.ret {
        NssType::Effect => name.starts_with("Effect") || EFFECT_WRAPPERS.contains(&name),
        NssType::Event => name.starts_with("Event"),
        NssType::Talent => TALENT_CONSTRUCTORS.contains(&name),
        NssType::Location => name == "Location",
        _ => false,
    }
}

/// The position and facing of a location record, by the convention in the
/// module documentation; the default location (origin, 0.0) when the handle
/// is empty, unknown, of another type, or the record has other arguments.
#[must_use]
pub fn location_parts(store: &dyn StructStore, handle: EngineHandle) -> (Vector, f32) {
    if handle == EngineHandle::EMPTY {
        return (Vector::default(), 0.0);
    }
    let Some(record) = store.get(EngineType::Location, handle) else {
        return (Vector::default(), 0.0);
    };
    let position = match record.args.first() {
        Some(HostValue::Vector(v)) => *v,
        _ => Vector::default(),
    };
    let facing = match record.args.get(1) {
        Some(HostValue::Float(f)) => *f,
        _ => 0.0,
    };
    (position, facing)
}

/// The record of a valid (non-empty, stored) structure.
fn valid_record(
    store: &dyn StructStore,
    ty: EngineType,
    handle: EngineHandle,
) -> Option<&StructRecord> {
    if handle == EngineHandle::EMPTY {
        None
    } else {
        store.get(ty, handle)
    }
}

/// The constructor handler for every routine selected by
/// [`is_structure_constructor`].
fn construct<S: ActionEnv>(env: &mut S, call: ActionCall<'_>) -> Result<HostValue, HostError> {
    let Some(ty) = EngineType::from_nss_type(call.routine.ret) else {
        return Err(failed(
            &call,
            "constructor routine does not return an engine type",
        ));
    };
    let record = StructRecord {
        ty,
        constructor: call.routine.name.clone(),
        args: call.args,
    };
    match env.structs().create(record) {
        Some(handle) => Ok(HostValue::Engine(ty, handle)),
        None => Err(HostError::Failed {
            routine: call.routine.id,
            message: "engine structure store is full".to_owned(),
        }),
    }
}

fn int_result(value: bool) -> HostValue {
    HostValue::Int(i32::from(value))
}

fn get_is_effect_valid<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Effect)?;
    Ok(int_result(
        valid_record(env.structs(), EngineType::Effect, handle).is_some(),
    ))
}

fn get_is_talent_valid<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Talent)?;
    Ok(int_result(
        valid_record(env.structs(), EngineType::Talent, handle).is_some(),
    ))
}

fn get_type_from_talent<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Talent)?;
    let value = match valid_record(env.structs(), EngineType::Talent, handle) {
        Some(r) => match r.constructor.as_str() {
            "TalentSpell" => TALENT_TYPE_SPELL,
            "TalentFeat" => TALENT_TYPE_FEAT,
            "TalentSkill" => TALENT_TYPE_SKILL,
            _ => 0,
        },
        None => 0,
    };
    Ok(HostValue::Int(value))
}

fn get_id_from_talent<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Talent)?;
    let value = match valid_record(env.structs(), EngineType::Talent, handle) {
        Some(r) => match r.args.first() {
            Some(HostValue::Int(id)) => *id,
            _ => 0,
        },
        None => 0,
    };
    Ok(HostValue::Int(value))
}

fn get_position_from_location<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Location)?;
    Ok(HostValue::Vector(location_parts(env.structs(), handle).0))
}

fn get_facing_from_location<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    let handle = engine_arg(&call, 0, EngineType::Location)?;
    Ok(HostValue::Float(location_parts(env.structs(), handle).1))
}

/// Distance between two positions, optionally ignoring `z`.
#[must_use]
pub fn distance(a: Vector, b: Vector, planar: bool) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    if planar {
        math::sqrt(dx * dx + dy * dy)
    } else {
        let dz = a.z - b.z;
        math::sqrt(dx * dx + dy * dy + dz * dz)
    }
}

fn distance_between<S: ActionEnv>(
    env: &mut S,
    call: &ActionCall<'_>,
    planar: bool,
) -> Result<HostValue, HostError> {
    let a = engine_arg(call, 0, EngineType::Location)?;
    let b = engine_arg(call, 1, EngineType::Location)?;
    let store = env.structs();
    let pa = location_parts(store, a).0;
    let pb = location_parts(store, b).0;
    Ok(HostValue::Float(distance(pa, pb, planar)))
}

fn get_distance_between_locations<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    distance_between(env, &call, false)
}

fn get_distance_between_locations_2d<S: ActionEnv>(
    env: &mut S,
    call: ActionCall<'_>,
) -> Result<HostValue, HostError> {
    distance_between(env, &call, true)
}

pub(super) fn register<S: ActionEnv>(
    binder: &mut ActionBinder<S>,
    registry: &ActionRegistry,
) -> Result<(), BindError> {
    // Constructors: the registry's own signature, so they always match.
    for routine in registry.routines() {
        if is_structure_constructor(routine) {
            let signature = routine.signature();
            add(
                binder,
                &routine.name,
                signature.ret,
                &signature.params,
                construct::<S>,
            )?;
        }
    }

    // Accessors: the game's signature, only for routines the registry has.
    use NssType::{Float, Int, Location, Talent, Vector as Vec3};
    let mut accessor = |name: &str,
                        ret: NssType,
                        params: &[NssType],
                        handler: super::ActionHandler<S>|
     -> Result<(), BindError> {
        if registry.routine_by_name(name).is_some() {
            add(binder, name, ret, params, handler)
        } else {
            Ok(())
        }
    };
    accessor(
        "GetIsEffectValid",
        Int,
        &[NssType::Effect],
        get_is_effect_valid::<S>,
    )?;
    accessor("GetIsTalentValid", Int, &[Talent], get_is_talent_valid::<S>)?;
    accessor(
        "GetTypeFromTalent",
        Int,
        &[Talent],
        get_type_from_talent::<S>,
    )?;
    accessor("GetIdFromTalent", Int, &[Talent], get_id_from_talent::<S>)?;
    accessor(
        "GetPositionFromLocation",
        Vec3,
        &[Location],
        get_position_from_location::<S>,
    )?;
    accessor(
        "GetFacingFromLocation",
        Float,
        &[Location],
        get_facing_from_location::<S>,
    )?;
    accessor(
        "GetDistanceBetweenLocations",
        Float,
        &[Location, Location],
        get_distance_between_locations::<S>,
    )?;
    accessor(
        "GetDistanceBetweenLocations2D",
        Float,
        &[Location, Location],
        get_distance_between_locations_2d::<S>,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::VecStructStore;

    fn routine(proto: &str) -> Routine {
        let reg = ActionRegistry::from_nss_bytes(proto.as_bytes()).unwrap();
        reg.routines()[0].clone()
    }

    #[test]
    fn the_constructor_rule() {
        for (proto, want) in [
            ("effect EffectDamage(int a);", true),
            ("effect EffectLinkEffects(effect a, effect b);", true),
            ("effect MagicalEffect(effect a);", true),
            ("effect SupernaturalEffect(effect a);", true),
            ("effect ExtraordinaryEffect(effect a);", true),
            (
                "effect VersusAlignmentEffect(effect a, int b = 0, int c = 0);",
                true,
            ),
            ("effect VersusRacialTypeEffect(effect a, int b);", true),
            ("effect VersusTrapEffect(effect a);", true),
            ("effect SetEffectIcon(effect a, int b);", true),
            ("effect GetFirstEffect(object a);", false),
            ("effect GetNextEffect(object a);", false),
            ("effect SomethingElse(int a);", false),
            ("int EffectLooksLikeOne(int a);", false),
            ("event EventUserDefined(int a);", true),
            ("event EventConversation();", true),
            ("event SignalLike(int a);", false),
            ("int EventNumber();", false),
            ("talent TalentSpell(int a);", true),
            ("talent TalentFeat(int a);", true),
            ("talent TalentSkill(int a);", true),
            ("talent GetCreatureTalentBest(int a);", false),
            ("location Location(vector a, float b);", true),
            ("location GetLocation(object a);", false),
            ("location GetStartingLocation();", false),
            ("vector Location2(vector a);", false),
        ] {
            assert_eq!(is_structure_constructor(&routine(proto)), want, "{proto}");
        }
    }

    fn store_with(records: Vec<StructRecord>) -> (VecStructStore, Vec<EngineHandle>) {
        let mut store = VecStructStore::default();
        let handles = records
            .into_iter()
            .map(|r| store.create(r).unwrap())
            .collect();
        (store, handles)
    }

    fn location(args: Vec<HostValue>) -> StructRecord {
        StructRecord {
            ty: EngineType::Location,
            constructor: "Location".to_owned(),
            args,
        }
    }

    #[test]
    fn location_parts_reads_the_first_two_arguments_or_defaults() {
        let (store, h) = store_with(vec![
            location(vec![
                HostValue::Vector(Vector::new(1.0, 2.0, 3.0)),
                HostValue::Float(4.0),
                HostValue::Int(99),
            ]),
            location(vec![HostValue::Float(1.0)]),
            StructRecord {
                ty: EngineType::Talent,
                constructor: "TalentFeat".to_owned(),
                args: vec![HostValue::Vector(Vector::new(9.0, 9.0, 9.0))],
            },
        ]);
        assert_eq!(
            location_parts(&store, h[0]),
            (Vector::new(1.0, 2.0, 3.0), 4.0)
        );
        assert_eq!(location_parts(&store, h[1]), (Vector::default(), 0.0));
        // Another type, the empty handle and an unknown handle.
        assert_eq!(location_parts(&store, h[2]), (Vector::default(), 0.0));
        assert_eq!(
            location_parts(&store, EngineHandle::EMPTY),
            (Vector::default(), 0.0)
        );
        assert_eq!(
            location_parts(&store, EngineHandle(u64::MAX)),
            (Vector::default(), 0.0)
        );
    }

    #[test]
    fn planar_distance_ignores_z() {
        let a = Vector::new(0.0, 0.0, 0.0);
        let b = Vector::new(3.0, 4.0, 1000.0);
        let flat = distance(a, b, true);
        assert!((flat - 5.0).abs() < 1e-5, "{flat}");
        assert!(distance(a, b, false) > 999.0);
    }

    #[test]
    fn talent_type_constants_follow_the_game_constants() {
        // TALENT_TYPE_SPELL = TALENT_TYPE_FORCE = 0, FEAT = 1, SKILL = 2 in
        // the game's own constants.
        assert_eq!(
            [TALENT_TYPE_SPELL, TALENT_TYPE_FEAT, TALENT_TYPE_SKILL],
            [0, 1, 2]
        );
    }
}
