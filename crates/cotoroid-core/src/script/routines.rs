// SPDX-License-Identifier: GPL-3.0-or-later

//! The world-dependent engine actions the core implements (ADR-0012
//! section 7), bound by name and signature (ADR-0009 decision 5).
//!
//! Every handler reads and writes world state only. Floats that come from a
//! script are quantised on the way in (`quantise_mm` for metres, half-to-even
//! ticks for delays, half-to-even binary angles for facings); floats handed
//! to a script are produced with IEEE basic operations from integers
//! (ADR-0006). Nothing here names a module, area, tag or resref of the game.

use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, Continuation, EngineHandle, EngineType, HostError, HostValue,
    ObjectId, ScriptString, Vector,
};
use cotoroid_ncs::{Binder, NssType, Signature};
use cotoroid_protocol::{DropReason, EntityKind, Position, ScriptHook, ScriptObject, ScriptSource};

use super::animation;
use super::host::bump;
use super::objects;
use super::scheduler::{delay_ticks, facing_to_script_degrees, script_degrees_to_facing};
use super::state::{
    Action, EventData, EventValue, Job, LocationValue, MoveGoal, QueuedAction, ScriptState,
};
use crate::geometry::{quantise_mm, round_half_even_saturating};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{
    Action as A, Event as Evt, Float as F, Int as I, Location as L, Object as O, String as S,
    Vector as V, Void,
};

/// `(name, return type, parameter types, handler)` of every implemented
/// routine. The signatures are those of KotOR I's `nwscript.nss` (checked
/// against the profile's file when the engine is built; a mismatch refuses
/// the engine, ADR-0009).
const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    // object lookup
    ("GetObjectByTag", O, &[S, I], get_object_by_tag),
    ("GetWaypointByTag", O, &[S], get_waypoint_by_tag),
    (
        "GetNearestObjectByTag",
        O,
        &[S, O, I],
        get_nearest_object_by_tag,
    ),
    ("GetFirstPC", O, &[], get_first_pc),
    ("GetIsPC", I, &[O], get_is_pc),
    ("GetIsObjectValid", I, &[O], get_is_object_valid),
    ("GetTag", S, &[O], get_tag),
    ("GetArea", O, &[O], get_area),
    ("GetModule", O, &[], get_module),
    ("GetEnteringObject", O, &[], get_entering_object),
    ("GetExitingObject", O, &[], get_exiting_object),
    // locals and globals
    ("GetLocalBoolean", I, &[O, I], get_local_boolean),
    ("SetLocalBoolean", Void, &[O, I, I], set_local_boolean),
    ("GetLocalNumber", I, &[O, I], get_local_number),
    ("SetLocalNumber", Void, &[O, I, I], set_local_number),
    ("GetGlobalNumber", I, &[S], get_global_number),
    ("SetGlobalNumber", Void, &[S, I], set_global_number),
    ("GetGlobalBoolean", I, &[S], get_global_boolean),
    ("SetGlobalBoolean", Void, &[S, I], set_global_boolean),
    ("GetGlobalString", S, &[S], get_global_string),
    ("SetGlobalString", Void, &[S, S], set_global_string),
    ("GetGlobalLocation", L, &[S], get_global_location),
    ("SetGlobalLocation", Void, &[S, L], set_global_location),
    // positions
    ("GetPosition", V, &[O], get_position),
    ("GetLocation", L, &[O], get_location),
    ("GetFacing", F, &[O], get_facing),
    ("SetFacing", Void, &[F], set_facing),
    ("SetFacingPoint", Void, &[V], set_facing_point),
    ("GetDistanceToObject", F, &[O], get_distance_to_object),
    ("GetDistanceToObject2D", F, &[O], get_distance_to_object_2d),
    ("GetDistanceBetween", F, &[O, O], get_distance_between),
    ("GetDistanceBetween2D", F, &[O, O], get_distance_between_2d),
    ("Location", L, &[V, F], location),
    (
        "GetPositionFromLocation",
        V,
        &[L],
        get_position_from_location,
    ),
    ("GetFacingFromLocation", F, &[L], get_facing_from_location),
    (
        "GetDistanceBetweenLocations",
        F,
        &[L, L],
        get_distance_between_locations,
    ),
    (
        "GetDistanceBetweenLocations2D",
        F,
        &[L, L],
        get_distance_between_locations_2d,
    ),
    // commands and action queues
    ("AssignCommand", Void, &[O, A], assign_command),
    ("DelayCommand", Void, &[F, A], delay_command),
    ("ActionDoCommand", Void, &[A], action_do_command),
    ("ClearAllActions", Void, &[], clear_all_actions),
    (
        "ActionPlayAnimation",
        Void,
        &[I, F, F],
        action_play_animation,
    ),
    ("PlayAnimation", Void, &[I, F, F], play_animation),
    ("ActionWait", Void, &[F], action_wait),
    (
        "ActionMoveToObject",
        Void,
        &[O, I, F],
        action_move_to_object,
    ),
    (
        "ActionMoveToLocation",
        Void,
        &[L, I],
        action_move_to_location,
    ),
    ("ActionJumpToLocation", Void, &[L], action_jump_to_location),
    ("ActionJumpToObject", Void, &[O, I], action_jump_to_object),
    ("JumpToLocation", Void, &[L], jump_to_location),
    ("JumpToObject", Void, &[O, I], jump_to_object),
    ("SetCommandable", Void, &[I, O], set_commandable),
    ("GetCommandable", I, &[O], get_commandable),
    // control authority (ADR-0014)
    ("NoClicksFor", Void, &[F], no_clicks_for),
    (
        "SetPlayerRestrictMode",
        Void,
        &[I],
        set_player_restrict_mode,
    ),
    ("GetPlayerRestrictMode", I, &[O], get_player_restrict_mode),
    // events
    ("SignalEvent", Void, &[O, Evt], signal_event),
    ("EventUserDefined", Evt, &[I], event_user_defined),
    (
        "GetUserDefinedEventNumber",
        I,
        &[],
        get_user_defined_event_number,
    ),
    // objects
    ("DestroyObject", Void, &[O, F, I, F], destroy_object),
    ("GetIsEncounterCreature", I, &[O], get_is_encounter_creature),
    ("SetLocked", Void, &[O, I], set_locked),
    ("GetLocked", I, &[O], get_locked),
    // conversations and the journal (ADR-0018)
    (
        "ActionStartConversation",
        Void,
        &[O, S, I, I, I, S, S, S, S, S, S, I],
        action_start_conversation,
    ),
    (
        "ActionPauseConversation",
        Void,
        &[],
        action_pause_conversation,
    ),
    (
        "ActionResumeConversation",
        Void,
        &[],
        action_resume_conversation,
    ),
    ("BeginConversation", I, &[S, O], begin_conversation),
    ("GetPCSpeaker", O, &[], get_pc_speaker),
    ("GetLastSpeaker", O, &[], get_last_speaker),
    ("GetIsInConversation", I, &[O], get_is_in_conversation),
    (
        "GetIsConversationActive",
        I,
        &[],
        get_is_conversation_active,
    ),
    ("GetLastConversation", S, &[], get_last_conversation),
    ("SetCustomToken", Void, &[I, S], set_custom_token),
    (
        "SetLockOrientationInDialog",
        Void,
        &[O, I],
        set_lock_orientation_in_dialog,
    ),
    (
        "SetLockHeadFollowInDialog",
        Void,
        &[O, I],
        set_lock_head_follow_in_dialog,
    ),
    (
        "SetDialogPlaceableCamera",
        Void,
        &[I],
        set_dialog_placeable_camera,
    ),
    (
        "AddJournalQuestEntry",
        Void,
        &[S, I, I],
        add_journal_quest_entry,
    ),
    (
        "RemoveJournalQuestEntry",
        Void,
        &[S],
        remove_journal_quest_entry,
    ),
    ("GetJournalEntry", I, &[S], get_journal_entry),
    // log sink
    ("PrintString", Void, &[S], print_string),
    ("AurPostString", Void, &[S, I, I, F], aur_post_string),
    ("SendMessageToPC", Void, &[O, S], send_message_to_pc),
];

/// Every handler table: this file's and the creature sheet's (ADR-0019).
fn all_tables() -> impl Iterator<
    Item = &'static (
        &'static str,
        NssType,
        &'static [NssType],
        ActionHandler<World>,
    ),
> {
    TABLE
        .iter()
        .chain(super::sheet::TABLE.iter())
        .chain(super::perception_routines::TABLE.iter())
        .chain(super::interact_routines::TABLE.iter())
        .chain(super::item_routines::TABLE.iter())
        .chain(super::item_hook_routines::TABLE.iter())
        .chain(super::store_routines::TABLE.iter())
        .chain(super::upgrade_routines::TABLE.iter())
        .chain(super::execute::TABLE.iter())
        .chain(super::combat_routines::TABLE.iter())
        .chain(super::transition_routines::TABLE.iter())
        .chain(super::party_routines::TABLE.iter())
        .chain(super::galaxy_routines::TABLE.iter())
        .chain(super::effect_routines::TABLE.iter())
        .chain(super::ai_routines::TABLE.iter())
        .chain(super::power_routines::TABLE.iter())
        .chain(super::levelup_routines::TABLE.iter())
        .chain(super::presentation_routines::TABLE.iter())
        .chain(super::use_routines::TABLE.iter())
        .chain(super::object_routines::TABLE.iter())
        .chain(super::shape_routines::TABLE.iter())
        .chain(super::move_routines::TABLE.iter())
        .chain(super::loose_end_routines::TABLE.iter())
        .chain(super::minigame_routines::TABLE.iter())
        .chain(super::faction_routines::TABLE.iter())
        .chain(super::map_routines::TABLE.iter())
        .chain(super::small_routines::TABLE.iter())
        .chain(super::skill_routines::TABLE.iter())
        .chain(super::stealth_routines::TABLE.iter())
        .chain(super::trap_routines::TABLE.iter())
        .chain(super::pazaak_routines::TABLE.iter())
        .chain(super::remaining_routines::TABLE.iter())
        .chain(super::k2_ai_routines::TABLE.iter())
        .chain(super::k2_batch_routines::TABLE.iter())
        .chain(super::puppet_routines::TABLE.iter())
        .chain(super::swoop_routines::TABLE.iter())
        .chain(super::force_form_routines::TABLE.iter())
        .chain(super::craft_routines::TABLE.iter())
        .chain(super::audit_routines::TABLE.iter())
        .chain(super::dialogue_param_routines::TABLE.iter())
        .chain(super::plain_routines::TABLE.iter())
        .chain(super::k2_world_routines::TABLE.iter())
}

/// The KotOR II prototypes of the routines that kept their name and took
/// trailing parameters there (ADR-0064): `(name, return type, parameter
/// types)`. Each is a *variant* of the routine's row in the tables above:
/// the same handler is registered a second time under this signature, and
/// the binder takes whichever equals the profile's `nwscript.nss`. A
/// handler reads an argument by position and, for a parameter its game does
/// not declare, finds none and keeps its KotOR I behaviour; the VM pops
/// exactly the registry routine's declared parameters, so the stack stays
/// balanced in both shapes. The registry remains the authority for ids and
/// signatures; no game is named in the engine.
const K2_SHAPES: &[(&str, NssType, &[NssType])] = &[
    (
        "ActionStartConversation",
        Void,
        &[O, S, I, I, I, S, S, S, S, S, S, I, I, I, I],
    ),
    ("AdjustAlignment", Void, &[O, I, I, I]),
    ("BarkString", Void, &[O, I, I, I]),
    ("CreateItemOnObject", O, &[S, O, I, I]),
    ("DestroyObject", Void, &[O, F, I, F, I]),
    ("GetIsInCombat", I, &[O, I]),
    ("MusicBackgroundChangeDay", Void, &[O, I, I]),
    ("MusicBackgroundChangeNight", Void, &[O, I, I]),
    ("PlayMovie", Void, &[S, I]),
    ("ShowPartySelectionGUI", Void, &[S, I, I, I]),
    ("ShowUpgradeScreen", Void, &[O, O, I, I, S]),
    // The original answers an integer although the game's
    // file declares `void`: a corrected `int` prototype is bound too.
    ("GetBonusForcePoints", I, &[O]),
];

/// The implemented routines that only one game's `nwscript.nss` declares
/// (ADR-0064): a registry without one leaves its handler unbound and lists
/// it as absent ([`cotoroid_ncs::BindReport::absent`]) rather than refusing
/// the engine. Every other handler must name a routine of the registry, so
/// a misspelt name is still refused in either game. Tested: every name here
/// has a row in the tables, and the synthetic test file declares them
/// all. Which game lacks a name is the content's business, not the engine's.
pub(crate) const ONE_GAME_ROUTINES: &[&str] = &[
    "YavinHackCloseDoor",
    "GetScriptParameter",
    "GetScriptStringParameter",
    // plain_routines.rs: KotOR II's, and four of KotOR I's that the shared
    // synthetic file does not declare.
    "GetPartyLeader",
    "GetIsPartyLeader",
    "IncrementGlobalNumber",
    "DecrementGlobalNumber",
    "GetModuleName",
    "GetIsXBox",
    "GetFeatAcquired",
    "GetSpellAcquired",
    "GrantFeat",
    "GrantSpell",
    "IsStealthed",
    "IsRunning",
    "HasLineOfSight",
    "GetSkillRankBase",
    "AdjustCreatureSkills",
    "ModifyFortitudeSavingThrowBase",
    "ModifyReflexSavingThrowBase",
    "ModifyWillSavingThrowBase",
    "GetObjectPersonalSpace",
    "GetRandomDestination",
    "GetCombatActionsPending",
    "GetIsPlayerMadeCharacter",
    "GetGameDifficulty",
    "GetItemHasItemProperty",
    "FaceObjectAwayFromObject",
    "RemoveHeartbeat",
    "SetFadeUntilScript",
    "DisableHealthRegen",
    // k2_world_routines.rs
    "AdjustCreatureAttributes",
    "SetForfeitConditions",
    "GetLastForfeitViolation",
    "SpawnMine",
    "GetOwnerDemolitionsSkill",
    "DetonateMine",
    "RemoveEffectByID",
    "RemoveEffectByExactMatch",
    "SetDisableTransit",
    // item_routines.rs
    "GetLastWeaponUsed",
    // party_routines.rs: KotOR II only (provisional).
    "GetInfluence",
    "SetInfluence",
    "ModifyInfluence",
    "RemoveNPCFromPartyToBase",
    // Both games declare it (id 763), but the synthetic base file the
    // saved-world fixtures fingerprint does not: optional, like the rest
    // (v46, ADR-0066).
    "SuppressStatusSummaryEntry",
    // k2_ai_routines.rs
    "ForceHeartbeat",
    "SetHealTarget",
    "GetHealTarget",
    "ActionSwitchWeapons",
    "SetCreatureAILevel",
    "ResetCreatureAILevel",
    "SetForceAlwaysUpdate",
    "CreatureFlourishWeapon",
    "SetOrientOnClick",
    "SetKeepStealthInDialog",
    "SetFakeCombatState",
    // k2_batch_routines.rs
    "IsMeditating",
    "DisableMap",
    "SetInputClass",
    "ChangeObjectAppearance",
    "PlayOverlayAnimation",
    "RebuildPartyTable",
    // puppet_routines.rs
    "AddAvailablePUPByTemplate",
    "AddAvailablePUPByObject",
    "AssignPUP",
    "SpawnAvailablePUP",
    "AddPartyPuppet",
    "GetPUPOwner",
    "GetIsPuppet",
    "ActionFollowOwner",
    "SavePUPByObject",
    // swoop_routines.rs
    "SWMG_GetSwoopUpgrade",
    "ShowSwoopUpgradeScreen",
    "SWMG_SetJumpSpeed",
    "SWMG_PlayerApplyForce",
    "SWMG_GetTrackPosition",
    "SWMG_SetFollowerPosition",
    "SWMG_DestroyMiniGameObject",
    // craft_routines.rs (ADR-0065, provisional)
    "ShowChemicalUpgradeScreen",
    "GetItemComponent",
    "GetItemComponentPieceValue",
    "GetChemicals",
    "GetChemicalPieceValue",
    // force_form_routines.rs
    "GetSpellForcePointCost",
    "SetBonusForcePoints",
    "AddBonusForcePoints",
    "GetBonusForcePoints",
    "IsFormActive",
    "GetSpellFormMask",
    "GetSpellBaseForcePointCost",
    "SetCurrentForm",
    // Both games declare these three (ids 167, 374, 416); the synthetic file
    // does not.
    "ActionForceFollowObject",
    "SendMessageToPC",
    "SoundObjectSetPosition",
    // remaining_routines.rs: KotOR II's name of `YavinHackCloseDoor`.
    "YavinHackDoorClose",
    // k2_batch_routines.rs (ADR-0029 amendment 28)
    "UnlockAllSongs",
    "DisplayMessageBox",
    "DisplayDatapad",
    "EnableRendering",
];

/// A binder with every handler of the tables.
pub(crate) fn binder() -> Binder<ActionHandler<World>> {
    let mut b = Binder::new();
    for (name, ret, params, handler) in all_tables() {
        // Names in the tables are distinct (tested), so this cannot fail.
        let _ = b.register(
            name,
            Signature {
                ret: *ret,
                params: params.to_vec(),
            },
            *handler,
        );
    }
    for (name, ret, params) in K2_SHAPES {
        // The handler of the routine's own row serves the other prototype
        // too (tested: every name is in the tables, once).
        if let Some((_, _, _, handler)) = all_tables().find(|t| t.0 == *name) {
            let _ = b.register_variant(
                name,
                Signature {
                    ret: *ret,
                    params: params.to_vec(),
                },
                *handler,
            );
        }
    }
    for name in ONE_GAME_ROUTINES {
        b.mark_optional(name);
    }
    b
}

/// The implemented routine names, sorted.
pub(crate) fn names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = all_tables().map(|t| t.0).collect();
    v.sort_unstable();
    v
}

// ---- argument helpers ---------------------------------------------------------

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn string(c: &ActionCall<'_>, i: usize) -> ScriptString {
    match c.args.get(i) {
        Some(HostValue::String(s)) => s.clone(),
        _ => ScriptString::default(),
    }
}

fn object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn vector(c: &ActionCall<'_>, i: usize) -> Vector {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => *v,
        _ => Vector::default(),
    }
}

fn engine(c: &ActionCall<'_>, i: usize) -> EngineHandle {
    match c.args.get(i) {
        Some(HostValue::Engine(_, h)) => *h,
        _ => EngineHandle::EMPTY,
    }
}

fn take_action(c: &mut ActionCall<'_>, i: usize) -> Option<Box<Continuation>> {
    match c
        .args
        .get_mut(i)
        .map(|a| std::mem::replace(a, HostValue::Void))
    {
        Some(HostValue::Action(k)) => Some(k),
        _ => None,
    }
}

fn lower(s: &ScriptString) -> String {
    String::from_utf8_lossy(s.as_bytes()).to_ascii_lowercase()
}

fn b(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

fn obj(o: Option<ScriptObject>) -> HostValue {
    HostValue::Object(o.map_or(ObjectId::INVALID, objects::encode))
}

fn no_state() -> HostError {
    HostError::Failed {
        routine: 0,
        message: "scripts are not enabled on this world".into(),
    }
}

pub(super) fn state(w: &mut World) -> Result<&mut ScriptState, HostError> {
    w.script.as_deref_mut().ok_or_else(no_state)
}

/// A live script object, or `None` for `OBJECT_INVALID`, stale and unknown
/// handles.
fn live(w: &World, id: ObjectId) -> Option<ScriptObject> {
    objects::decode(id).filter(|o| w.object_exists(*o))
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    live(w, c.context.caller)
}

fn metres(mm: i64) -> f32 {
    // Integer millimetres to metres: one correctly rounded division.
    (mm as f64 / 1000.0) as f32
}

pub(super) fn vec_of(p: Position) -> HostValue {
    HostValue::Vector(Vector::new(metres(p.x_mm), metres(p.y_mm), metres(p.z_mm)))
}

pub(super) fn quantise(v: Vector) -> Position {
    Position::new(
        i64::from(quantise_mm(v.x)),
        i64::from(quantise_mm(v.y)),
        i64::from(quantise_mm(v.z)),
    )
}

/// Distance in metres, the millimetre length rounded to the nearest
/// integer (`isqrt`; exact halves cannot occur for integer squares).
fn distance(a: Position, b: Position, three_d: bool) -> f32 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    let dz = if three_d {
        i128::from(a.z_mm) - i128::from(b.z_mm)
    } else {
        0
    };
    let sq = dx * dx + dy * dy + dz * dz;
    let r = sq.isqrt();
    let mm = if sq - r * r > r { r + 1 } else { r };
    metres(i64::try_from(mm).unwrap_or(i64::MAX))
}

fn location_handle(w: &mut World, value: LocationValue) -> R {
    let h = state(w)?.locations.intern(value);
    Ok(HostValue::Engine(EngineType::Location, EngineHandle(h)))
}

fn location_value(w: &World, h: EngineHandle) -> Option<LocationValue> {
    w.script.as_ref()?.locations.get(h.0).copied()
}

/// Whether an uncommandable object takes `action` all the same: only a move
/// to a point (`ActionMoveToLocation`, `ActionForceMoveToLocation`), which has
/// no gate at queue entry. Jumps, moves to an object, waits
/// and timed animations are refused (ADR-0012 amendment 28).
pub(super) fn admitted_uncommandable(action: &Action) -> bool {
    matches!(
        action,
        Action::MoveTo {
            goal: MoveGoal::Point(_),
            ..
        }
    )
}

/// Whether `o` is commandable; one that is not has the refusal counted. The
/// gate of the immediate jumps (`JumpToLocation`, `JumpToObject`), which
/// `AssignCommand` does not bypass.
fn jump_allowed(w: &mut World, o: ScriptObject) -> bool {
    let Some(s) = w.script.as_deref_mut() else {
        return true;
    };
    let allowed = s.obj(o).is_none_or(|x| x.commandable);
    if !allowed {
        s.stats.refused_uncommandable += 1;
    }
    allowed
}

/// Queue an action on `owner`, unless it is not commandable and the action
/// has a gate ([`admitted_uncommandable`]).
pub(super) fn queue_action(w: &mut World, owner: Option<ScriptObject>, action: Action) {
    let Some(owner) = owner else {
        return;
    };
    let kind = crate::debug_actions::watched_kind(&action);
    let Some(s) = w.script.as_deref_mut() else {
        return;
    };
    match s.obj(owner).map(|o| o.commandable) {
        None => return,
        Some(false) if !admitted_uncommandable(&action) => {
            s.stats.refused_uncommandable += 1;
            w.debug_action_refused(owner, kind, "not_commandable");
            return;
        }
        Some(_) => {}
    }
    if s.obj(owner)
        .is_some_and(|o| o.actions.len() >= animation::MAX_QUEUED_ACTIONS)
    {
        s.animation_counters.queue_cap_refused += 1;
        w.debug_action_refused(owner, kind, "queue_full");
        return;
    }
    let id = w.next_action_id();
    if let Some(o) = w.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
        o.actions.push_back(QueuedAction {
            id,
            action,
            started: false,
            user: false,
        });
    }
    w.debug_action_queued(owner, id, kind);
}

/// Puts an action of an original save's queue back on `owner`'s queue
/// (`saveload::queues`), whether or not it takes orders now: it was admitted
/// when it was given.
pub(crate) fn restore_action(w: &mut World, owner: ScriptObject, action: Action) {
    let id = w.next_action_id();
    if let Some(o) = w.script.as_deref_mut().and_then(|s| s.obj_mut(owner)) {
        o.actions.push_back(QueuedAction {
            id,
            action,
            started: false,
            user: false,
        });
    }
}

// ---- object lookup --------------------------------------------------------------

fn tagged(w: &World, tag: &ScriptString) -> (Vec<cotoroid_protocol::EntityId>, bool) {
    let Some(s) = w.script.as_ref() else {
        return (Vec::new(), false);
    };
    // A body the original would have removed is no object to a lookup
    // (ADR-0025 amendment 32).
    let ids: Vec<_> = s
        .tags
        .get(&lower(tag))
        .map(|list| {
            list.iter()
                .copied()
                .filter(|id| !w.body_is_gone_to_scripts(*id))
                .collect()
        })
        .unwrap_or_default();
    let exact = ids.first().is_none_or(|id| {
        s.objects
            .get(id)
            .is_some_and(|o| o.tag.as_bytes() == tag.as_bytes())
    });
    (ids, exact)
}

fn note_case(w: &mut World, exact: bool, found: bool) {
    if found
        && !exact
        && let Some(s) = w.script.as_mut()
    {
        s.stats.tag_case_mismatches += 1;
    }
}

fn get_object_by_tag(w: &mut World, c: ActionCall<'_>) -> R {
    let tag = string(&c, 0);
    // The player's tag is empty, and an empty tag finds the player whatever
    // `nNth` is (reone; register). Content relies on it: the opening's
    // `ActionMoveToObject(GetObjectByTag(""))` walks an NPC to the player.
    if tag.as_bytes().is_empty() {
        return Ok(obj(w.player().map(ScriptObject::Entity)));
    }
    let (ids, exact) = tagged(w, &tag);
    let nth = usize::try_from(int(&c, 1)).ok();
    let found = nth.and_then(|n| ids.get(n).copied());
    // An item counts too, whoever or whatever holds it: after the objects that
    // stand in the module, the party's items first.
    if found.is_none()
        && let Some(item) = nth.and_then(|n| n.checked_sub(ids.len())).and_then(|n| {
            super::item_routines::items_tagged(w, &tag)
                .into_iter()
                .nth(n)
        })
    {
        return Ok(HostValue::Object(super::objects::encode_item(item)));
    }
    note_case(w, exact, found.is_some());
    Ok(obj(found.map(ScriptObject::Entity)))
}

fn get_waypoint_by_tag(w: &mut World, c: ActionCall<'_>) -> R {
    let (ids, exact) = tagged(w, &string(&c, 0));
    let found = ids.into_iter().find(|id| {
        w.entities
            .get(id)
            .is_some_and(|e| e.kind == EntityKind::Waypoint)
    });
    note_case(w, exact, found.is_some());
    Ok(obj(found.map(ScriptObject::Entity)))
}

fn get_nearest_object_by_tag(w: &mut World, c: ActionCall<'_>) -> R {
    let (ids, exact) = tagged(w, &string(&c, 0));
    let target = live(w, object(&c, 1));
    let nth = usize::try_from(int(&c, 2))
        .ok()
        .and_then(|n| n.checked_sub(1));
    let (Some(ScriptObject::Entity(from)), Some(nth)) = (target, nth) else {
        return Ok(obj(None));
    };
    let Some(origin) = w.entities.get(&from).map(|e| e.position) else {
        return Ok(obj(None));
    };
    let mut ranked: Vec<(i128, cotoroid_protocol::EntityId)> = ids
        .into_iter()
        .filter(|id| *id != from)
        .filter_map(|id| {
            let p = w.entities.get(&id)?.position;
            let d = |a: i64, b: i64| i128::from(a) - i128::from(b);
            let (dx, dy, dz) = (
                d(p.x_mm, origin.x_mm),
                d(p.y_mm, origin.y_mm),
                d(p.z_mm, origin.z_mm),
            );
            Some((dx * dx + dy * dy + dz * dz, id))
        })
        .collect();
    ranked.sort_unstable();
    let found = ranked.get(nth).map(|r| r.1);
    note_case(w, exact, found.is_some());
    Ok(obj(found.map(ScriptObject::Entity)))
}

fn get_first_pc(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(obj(w.player().map(ScriptObject::Entity)))
}

fn player_object(w: &World) -> Option<ScriptObject> {
    w.player().map(ScriptObject::Entity)
}

/// `GetIsPC(o)`: whether `o` is the creature under the player's direct
/// control, the party leader: after a switch to a companion
/// it is true for the companion and false for the main character, while
/// `GetFirstPC` keeps answering the main character. Without a leader
/// it falls back to the player.
///
/// A follower crossing a trigger is not the player in its `OnEnter`
/// (ADR-0027 amendment 21): only the leader answers true.
///
/// In the scripts an arrival runs the main character answers true as well
/// ([`arrives_as_player`]).
fn get_is_pc(w: &mut World, c: ActionCall<'_>) -> R {
    let o = live(w, object(&c, 0));
    Ok(b(
        o.is_some() && (o == controlled_object(w) || arrives_as_player(w, o))
    ))
}

/// Whether `o` is the creature an area's `OnEnter` or the module's
/// `OnClientEnter` runs for now (ADR-0027 amendment 32, our rule). That is
/// always the main character. Half the content there asks whether the player
/// controls it, half whether it is `GetFirstPC`; both hold whoever leads, or
/// the area would not be set up when a companion leads the party in.
pub(super) fn arrives_as_player(w: &World, o: Option<ScriptObject>) -> bool {
    w.script
        .as_deref()
        .and_then(|s| s.frames.last())
        .is_some_and(|f| {
            matches!(f.caller, ScriptObject::Area | ScriptObject::Module)
                && f.data.entering.is_some()
                && f.data.entering == o
        })
}

/// The creature under the player's direct control: the party leader, or the
/// player without one.
fn controlled_object(w: &World) -> Option<ScriptObject> {
    w.control()
        .leader()
        .map(ScriptObject::Entity)
        .or_else(|| player_object(w))
}

fn get_is_object_valid(w: &mut World, c: ActionCall<'_>) -> R {
    let raw = object(&c, 0);
    Ok(b(
        live(w, raw).is_some() || super::item_routines::is_live_item(w, raw)
    ))
}

fn get_tag(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(tag) = super::item_routines::tag_of(w, object(&c, 0)) {
        return Ok(HostValue::String(ScriptString::from(tag.as_str())));
    }
    let o = live(w, object(&c, 0));
    let tag = o
        .and_then(|o| w.script.as_ref()?.obj(o).map(|s| s.tag.clone()))
        .unwrap_or_default();
    Ok(HostValue::String(ScriptString::from(tag.as_str())))
}

fn get_area(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(obj(match live(w, object(&c, 0)) {
        Some(ScriptObject::Entity(_) | ScriptObject::Area) => Some(ScriptObject::Area),
        _ => None,
    }))
}

fn get_module(_w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(obj(Some(ScriptObject::Module)))
}

fn get_entering_object(w: &mut World, _c: ActionCall<'_>) -> R {
    let o = w.script.as_ref().and_then(|s| s.current_data().entering);
    Ok(obj(o.filter(|o| w.object_exists(*o))))
}

fn get_exiting_object(w: &mut World, _c: ActionCall<'_>) -> R {
    let o = w.script.as_ref().and_then(|s| s.current_data().exiting);
    Ok(obj(o.filter(|o| w.object_exists(*o))))
}

// ---- locals and globals -----------------------------------------------------------

fn get_local_boolean(w: &mut World, c: ActionCall<'_>) -> R {
    let (o, i) = (live(w, object(&c, 0)), int(&c, 1));
    let count = w.game.traits().local_booleans;
    let s = state(w)?;
    if !(0..count).contains(&i) {
        *s.stats.local_boolean_out_of_range.entry(i).or_insert(0) += 1;
        return Ok(b(false));
    }
    let v = o
        .and_then(|o| s.obj(o))
        .is_some_and(|x| x.locals.boolean(i));
    Ok(b(v))
}

fn set_local_boolean(w: &mut World, c: ActionCall<'_>) -> R {
    let (o, i, v) = (live(w, object(&c, 0)), int(&c, 1), int(&c, 2));
    let count = w.game.traits().local_booleans;
    let s = state(w)?;
    if !(0..count).contains(&i) {
        *s.stats.local_boolean_out_of_range.entry(i).or_insert(0) += 1;
        return Ok(HostValue::Void);
    }
    if let Some(x) = o.and_then(|o| s.obj_mut(o)) {
        x.locals.set_boolean(i, v != 0);
    }
    Ok(HostValue::Void)
}

fn number_index(s: &mut ScriptState, count: i32, i: i32) -> Option<u8> {
    if !(0..count).contains(&i) {
        s.stats.local_number_out_of_range += 1;
        return None;
    }
    if i > 0 {
        *s.stats.local_number_beyond_declared.entry(i).or_insert(0) += 1;
    }
    u8::try_from(i).ok()
}

fn get_local_number(w: &mut World, c: ActionCall<'_>) -> R {
    let (o, i) = (live(w, object(&c, 0)), int(&c, 1));
    let count = w.game.traits().local_numbers;
    let s = state(w)?;
    let Some(i) = number_index(s, count, i) else {
        return Ok(HostValue::Int(0));
    };
    let v = o
        .and_then(|o| s.obj(o))
        .and_then(|x| x.locals.numbers.get(&i).copied())
        .unwrap_or(0);
    Ok(HostValue::Int(i32::from(v)))
}

fn set_local_number(w: &mut World, c: ActionCall<'_>) -> R {
    let (o, i, v) = (live(w, object(&c, 0)), int(&c, 1), int(&c, 2));
    let count = w.game.traits().local_numbers;
    let s = state(w)?;
    let Some(i) = number_index(s, count, i) else {
        return Ok(HostValue::Void);
    };
    // A signed byte, like the saves' `ByteArray` and global numbers; other
    // values keep their low byte and are counted.
    let stored = v.to_le_bytes()[0] as i8;
    if i32::from(stored) != v {
        s.stats.local_number_wrapped += 1;
    }
    if let Some(x) = o.and_then(|o| s.obj_mut(o)) {
        if stored == 0 {
            x.locals.numbers.remove(&i);
        } else {
            x.locals.numbers.insert(i, stored);
        }
    }
    Ok(HostValue::Void)
}

pub(super) fn undeclared(s: &mut ScriptState, name: &str) {
    // The count is saved state, so a dialogue read trace that meets an
    // undeclared global cannot be called again (ADR-0046 amendment 2).
    if let Some(t) = s.read_trace.as_mut() {
        t.unchecked = true;
    }
    bump(&mut s.globals.undeclared, name);
}

fn get_global_number(w: &mut World, c: ActionCall<'_>) -> R {
    let name = lower(&string(&c, 0));
    let s = state(w)?;
    match s.globals.numbers.get(&name) {
        Some(v) => Ok(HostValue::Int(i32::from(*v))),
        None => {
            undeclared(s, &name);
            Ok(HostValue::Int(0))
        }
    }
}

fn set_global_number(w: &mut World, c: ActionCall<'_>) -> R {
    let (name, v) = (lower(&string(&c, 0)), int(&c, 1));
    let s = state(w)?;
    if !s.globals.numbers.contains_key(&name) {
        undeclared(s, &name);
        return Ok(HostValue::Void);
    }
    // A signed byte, as declared ("-128 to +127"); other values are stored
    // as their low byte (two's complement truncation) and counted.
    let stored = v.to_le_bytes()[0] as i8;
    if i32::from(stored) != v {
        s.stats.global_number_wrapped += 1;
    }
    s.globals.numbers.insert(name, stored);
    Ok(HostValue::Void)
}

fn get_global_boolean(w: &mut World, c: ActionCall<'_>) -> R {
    let name = lower(&string(&c, 0));
    let s = state(w)?;
    match s.globals.booleans.get(&name) {
        Some(v) => Ok(b(*v)),
        None => {
            undeclared(s, &name);
            Ok(b(false))
        }
    }
}

fn set_global_boolean(w: &mut World, c: ActionCall<'_>) -> R {
    let (name, v) = (lower(&string(&c, 0)), int(&c, 1));
    let s = state(w)?;
    match s.globals.booleans.get_mut(&name) {
        Some(slot) => *slot = v != 0,
        None => undeclared(s, &name),
    }
    Ok(HostValue::Void)
}

fn get_global_string(w: &mut World, c: ActionCall<'_>) -> R {
    let name = lower(&string(&c, 0));
    let s = state(w)?;
    match s.globals.strings.get(&name) {
        Some(v) => Ok(HostValue::String(v.clone())),
        None => {
            undeclared(s, &name);
            Ok(HostValue::String(ScriptString::default()))
        }
    }
}

fn set_global_string(w: &mut World, c: ActionCall<'_>) -> R {
    let (name, v) = (lower(&string(&c, 0)), string(&c, 1));
    let s = state(w)?;
    match s.globals.strings.get_mut(&name) {
        Some(slot) => *slot = v,
        None => undeclared(s, &name),
    }
    Ok(HostValue::Void)
}

/// `GetGlobalLocation(sID)`: the location a script stored under that name;
/// the empty location while none was stored (ADR-0012 amendment 9).
fn get_global_location(w: &mut World, c: ActionCall<'_>) -> R {
    let name = lower(&string(&c, 0));
    match state(w)?.globals.locations.get(&name).copied() {
        Some(v) => location_handle(w, v),
        None => Ok(HostValue::Engine(EngineType::Location, EngineHandle::EMPTY)),
    }
}

/// `SetGlobalLocation(sID, lLocation)`: keeps the location under the name,
/// replacing the one before. The empty location (an invalid object's) is
/// not a place and is ignored. Saved with the globals.
fn set_global_location(w: &mut World, c: ActionCall<'_>) -> R {
    let name = lower(&string(&c, 0));
    let at = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Location, h)) => location_value(w, *h),
        _ => None,
    };
    if let Some(at) = at {
        state(w)?.globals.locations.insert(name, at);
    }
    Ok(HostValue::Void)
}

// ---- positions ------------------------------------------------------------------

fn get_position(w: &mut World, c: ActionCall<'_>) -> R {
    let p = live(w, object(&c, 0))
        .and_then(|o| w.object_position(o))
        .or_else(|| aside_place(w, &c).map(|p| p.0));
    Ok(p.map_or(HostValue::Vector(Vector::default()), vec_of))
}

/// The place of the main character set aside by a switch, when argument 0 is
/// the handle they had (ADR-0027 amendment 36).
fn aside_place(w: &World, c: &ActionCall<'_>) -> Option<(Position, cotoroid_protocol::Facing)> {
    match objects::decode(object(c, 0))? {
        ScriptObject::Entity(id) => w.aside_place(id),
        _ => None,
    }
}

fn entity_location(w: &World, o: Option<ScriptObject>) -> Option<LocationValue> {
    let ScriptObject::Entity(id) = o? else {
        return None;
    };
    let e = w.entities.get(&id)?;
    Some(LocationValue {
        x_mm: e.position.x_mm,
        y_mm: e.position.y_mm,
        z_mm: e.position.z_mm,
        facing: e.facing.0,
    })
}

fn get_location(w: &mut World, c: ActionCall<'_>) -> R {
    let place = entity_location(w, live(w, object(&c, 0))).or_else(|| {
        aside_place(w, &c).map(|(p, f)| LocationValue {
            x_mm: p.x_mm,
            y_mm: p.y_mm,
            z_mm: p.z_mm,
            facing: f.0,
        })
    });
    match place {
        Some(v) => location_handle(w, v),
        None => Ok(HostValue::Engine(EngineType::Location, EngineHandle::EMPTY)),
    }
}

fn get_facing(w: &mut World, c: ActionCall<'_>) -> R {
    let f = match live(w, object(&c, 0)) {
        Some(ScriptObject::Entity(id)) => w.entities.get(&id).map(|e| e.facing),
        _ => aside_place(w, &c).map(|p| p.1),
    };
    Ok(HostValue::Float(f.map_or(-1.0, facing_to_script_degrees)))
}

fn set_facing(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(ScriptObject::Entity(id)), Some(f)) =
        (caller(w, &c), script_degrees_to_facing(float(&c, 0)))
        && let Some(e) = w.entities.get_mut(&id)
    {
        e.facing = f;
    }
    Ok(HostValue::Void)
}

fn set_facing_point(w: &mut World, c: ActionCall<'_>) -> R {
    let target = quantise(vector(&c, 0));
    if let Some(ScriptObject::Entity(id)) = caller(w, &c)
        && let Some(e) = w.entities.get_mut(&id)
        && let Some(f) = crate::angle::facing_from_direction(
            target.x_mm - e.position.x_mm,
            target.y_mm - e.position.y_mm,
        )
    {
        e.facing = f;
    }
    Ok(HostValue::Void)
}

fn pair(
    w: &World,
    a: Option<ScriptObject>,
    b: Option<ScriptObject>,
) -> Option<(Position, Position)> {
    Some((w.object_position(a?)?, w.object_position(b?)?))
}

fn get_distance_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    let p = pair(w, caller(w, &c), live(w, object(&c, 0)));
    Ok(HostValue::Float(
        p.map_or(-1.0, |(a, b)| distance(a, b, true)),
    ))
}

fn get_distance_to_object_2d(w: &mut World, c: ActionCall<'_>) -> R {
    let p = pair(w, caller(w, &c), live(w, object(&c, 0)));
    Ok(HostValue::Float(
        p.map_or(-1.0, |(a, b)| distance(a, b, false)),
    ))
}

fn get_distance_between(w: &mut World, c: ActionCall<'_>) -> R {
    let p = pair(w, live(w, object(&c, 0)), live(w, object(&c, 1)));
    Ok(HostValue::Float(
        p.map_or(0.0, |(a, b)| distance(a, b, true)),
    ))
}

fn get_distance_between_2d(w: &mut World, c: ActionCall<'_>) -> R {
    let p = pair(w, live(w, object(&c, 0)), live(w, object(&c, 1)));
    Ok(HostValue::Float(
        p.map_or(0.0, |(a, b)| distance(a, b, false)),
    ))
}

fn location(w: &mut World, c: ActionCall<'_>) -> R {
    let p = quantise(vector(&c, 0));
    let facing = script_degrees_to_facing(float(&c, 1)).unwrap_or_default();
    location_handle(
        w,
        LocationValue {
            x_mm: p.x_mm,
            y_mm: p.y_mm,
            z_mm: p.z_mm,
            facing: facing.0,
        },
    )
}

fn get_position_from_location(w: &mut World, c: ActionCall<'_>) -> R {
    let v = location_value(w, engine(&c, 0));
    Ok(v.map_or(HostValue::Vector(Vector::default()), |l| {
        vec_of(l.position())
    }))
}

fn get_facing_from_location(w: &mut World, c: ActionCall<'_>) -> R {
    let v = location_value(w, engine(&c, 0));
    Ok(HostValue::Float(v.map_or(0.0, |l| {
        facing_to_script_degrees(cotoroid_protocol::Facing(l.facing))
    })))
}

fn location_or_origin(w: &World, h: EngineHandle) -> Position {
    location_value(w, h).map_or(Position::new(0, 0, 0), |l| l.position())
}

fn get_distance_between_locations(w: &mut World, c: ActionCall<'_>) -> R {
    let (a, b) = (
        location_or_origin(w, engine(&c, 0)),
        location_or_origin(w, engine(&c, 1)),
    );
    Ok(HostValue::Float(distance(a, b, true)))
}

fn get_distance_between_locations_2d(w: &mut World, c: ActionCall<'_>) -> R {
    let (a, b) = (
        location_or_origin(w, engine(&c, 0)),
        location_or_origin(w, engine(&c, 1)),
    );
    Ok(HostValue::Float(distance(a, b, false)))
}

// ---- commands -------------------------------------------------------------------

fn scheduled(w: &mut World, kind: &str) {
    if let Some(s) = w.script.as_mut() {
        bump(&mut s.stats.continuations_scheduled, kind);
    }
}

/// The entering object a new continuation carries: the
/// running script's own, whatever object it runs as (the area, the module,
/// a trigger or an encounter, or a creature running work resumed from such a
/// script), while the object still exists. A creature's own hooks set no
/// entering object, so creature-initiated work carries none, as observed.
/// Trigger and encounter scripts carry it too (ADR-0012 amendment 25,
/// provisional: the evidence covers area and module entry only; a released mod's
/// trigger hands its entrant check to a script it runs 0.25 s later).
fn carried_entering(w: &World, _c: &ActionCall<'_>) -> Option<ScriptObject> {
    w.script
        .as_ref()
        .and_then(|s| s.current_data().entering)
        .filter(|o| w.object_exists(*o))
}

fn assign_command(w: &mut World, mut c: ActionCall<'_>) -> R {
    let assignee = live(w, object(&c, 0));
    let Some(cont) = take_action(&mut c, 1) else {
        return Ok(HostValue::Void);
    };
    scheduled(w, "assign");
    let Some(assignee) = assignee else {
        let tick = w.tick();
        if let Some(s) = w.script.as_mut() {
            bump(&mut s.stats.continuations_dropped, "invalid_assignee");
        }
        w.out
            .push(cotoroid_protocol::CoreEvent::ContinuationDropped {
                tick,
                script: cont.script.name.clone(),
                reason: DropReason::InvalidAssignee,
            });
        return Ok(HostValue::Void);
    };
    let entering = carried_entering(w, &c);
    let now = w.now();
    w.queue_job(
        now,
        Job::Continuation {
            caller: assignee,
            source: ScriptSource::Assign,
            continuation: cont,
            entering,
        },
    );
    Ok(HostValue::Void)
}

fn delay_command(w: &mut World, mut c: ActionCall<'_>) -> R {
    let ticks = delay_ticks(float(&c, 0));
    let Some(cont) = take_action(&mut c, 1) else {
        return Ok(HostValue::Void);
    };
    scheduled(w, "delay");
    // The caller of the delaying script; the continuation's own context
    // names the same object.
    let Some(owner) = objects::decode(c.context.caller) else {
        return Ok(HostValue::Void);
    };
    let entering = carried_entering(w, &c);
    let due = w.now().saturating_add(ticks);
    w.queue_job(
        due,
        Job::Continuation {
            caller: owner,
            source: ScriptSource::Delay,
            continuation: cont,
            entering,
        },
    );
    Ok(HostValue::Void)
}

fn action_do_command(w: &mut World, mut c: ActionCall<'_>) -> R {
    let Some(cont) = take_action(&mut c, 0) else {
        return Ok(HostValue::Void);
    };
    scheduled(w, "do_command");
    let owner = caller(w, &c);
    queue_action(w, owner, Action::DoCommand(cont));
    Ok(HostValue::Void)
}

fn clear_all_actions(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(owner) = caller(w, &c) else {
        return Ok(HostValue::Void);
    };
    let s = state(w)?;
    if !s.obj(owner).is_some_and(|o| o.commandable) {
        s.stats.refused_uncommandable += 1;
        return Ok(HostValue::Void);
    }
    w.clear_actions_by_script(owner);
    Ok(HostValue::Void)
}

fn action_wait(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let ticks_left = delay_ticks(float(&c, 0));
    queue_action(w, owner, Action::Wait { ticks_left });
    Ok(HostValue::Void)
}

/// The magnitude of the script's speed as thousandths: 1.0
/// for a non-finite speed, `0` for a speed of exactly zero, otherwise
/// `round_half_even(|speed| * 1000)` within `1..=1,000,000`. A negative speed
/// plays forward at its magnitude (reverse playback is not copied; the
/// protocol's speed is unsigned). Zero and negative speeds are counted.
fn speed_milli(w: &mut World, speed: f32) -> u32 {
    if !speed.is_finite() {
        return 1000;
    }
    if let Some(s) = w.script.as_deref_mut() {
        if speed == 0.0 {
            s.animation_counters.zero_speed += 1;
        } else if speed < 0.0 {
            s.animation_counters.negative_speed += 1;
        }
    }
    if speed == 0.0 {
        return 0;
    }
    let v = round_half_even_saturating(f64::from(speed.abs()) * 1000.0).clamp(1, 1_000_000);
    u32::try_from(v).unwrap_or(1000)
}

/// The script's duration argument as ticks: negative (content passes
/// `-1.0`: "until the next animation") is `-1`, zero or NaN is `0` ("not
/// given"), a positive duration is at least one tick.
pub(crate) fn duration_arg(seconds: f32) -> i64 {
    if seconds.is_nan() || seconds == 0.0 {
        0
    } else if seconds < 0.0 {
        -1
    } else if seconds.is_infinite() {
        1 << 42
    } else {
        i64::try_from(delay_ticks(seconds).max(1)).unwrap_or(1 << 42)
    }
}

/// The kind of the entity a script object is.
fn entity_kind(w: &World, owner: ScriptObject) -> Option<EntityKind> {
    match owner {
        ScriptObject::Entity(id) => w.entities.get(&id).map(|e| e.kind),
        _ => None,
    }
}

/// A creature animation constant of `0..=32` with a negative
/// duration is requested directly, from either entry point. KotOR II: `0..=46`
/// and every row of `animations.2da`.
fn is_direct_request(w: &World, owner: ScriptObject, animation: i32, duration_ticks: i64) -> bool {
    duration_ticks < 0
        && entity_kind(w, owner).is_some_and(|k| {
            let t = w.game.traits();
            animation::is_direct_candidate(k, animation, t.last_direct_animation)
                || animation::script_row(k, animation, t.script_animation_rows_above).is_some()
        })
}

/// `ActionPlayAnimation(nAnimation, fSpeed, fDurationSeconds)`: queues the
/// animation; it starts when it reaches the front and holds the queue for
/// its duration (`animation.rs`). With a negative duration and a creature
/// constant of `0..=32` the state is requested at once instead and nothing
/// is queued.
fn action_play_animation(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let animation = int(&c, 0);
    let speed = speed_milli(w, float(&c, 1));
    let duration = duration_arg(float(&c, 2));
    if let Some(owner) = owner
        && is_direct_request(w, owner, animation, duration)
    {
        w.begin_animation_direct(owner, animation);
        return Ok(HostValue::Void);
    }
    queue_action(
        w,
        owner,
        Action::Animate {
            animation,
            speed_milli: speed,
            duration_ticks: duration,
            ticks_left: None,
        },
    );
    Ok(HostValue::Void)
}

/// `PlayAnimation(nAnimation, fSpeed, fSeconds)` (
/// decision): clears the caller's actions that can be cancelled (a
/// committed combat round or cast stays) and puts an animation action at the
/// head of the queue, which holds the queue for the clip like a queued one.
/// A direct request is taken at once with nothing cleared. An
/// object that is not an entity is counted and does nothing.
fn play_animation(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(owner) = caller(w, &c) else {
        return Ok(HostValue::Void);
    };
    let animation = int(&c, 0);
    let speed = speed_milli(w, float(&c, 1));
    let duration = duration_arg(float(&c, 2));
    let Some(kind) = entity_kind(w, owner) else {
        w.begin_animation(owner, animation, speed, duration);
        return Ok(HostValue::Void);
    };
    if is_direct_request(w, owner, animation, duration) {
        w.begin_animation_direct(owner, animation);
        return Ok(HostValue::Void);
    }
    if w.script_clip(kind, animation).is_none() {
        // An unknown constant fails at once and clears nothing (counted).
        w.begin_animation(owner, animation, speed, duration);
        return Ok(HostValue::Void);
    }
    let s = state(w)?;
    if !s.obj(owner).is_some_and(|o| o.commandable) {
        s.stats.refused_uncommandable += 1;
        return Ok(HostValue::Void);
    }
    let (removed, kept) = w.clear_actions_keeping_committed(owner, true, "play_animation");
    if let Some(s) = w.script.as_deref_mut() {
        s.animation_counters.immediate_plays += 1;
        s.animation_counters.immediate_cleared += removed;
        s.animation_counters.immediate_kept_committed += u64::from(kept);
    }
    queue_action(
        w,
        Some(owner),
        Action::Animate {
            animation,
            speed_milli: speed,
            duration_ticks: duration,
            ticks_left: None,
        },
    );
    Ok(HostValue::Void)
}

fn action_move_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let Some(target) = live(w, object(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    let range_mm = i64::from(quantise_mm(float(&c, 2)).max(0));
    queue_action(
        w,
        owner,
        Action::MoveTo {
            goal: MoveGoal::Object(target),
            range_mm,
            started: false,
            force_ticks_left: None,
            walk: int(&c, 1) == 0,
        },
    );
    Ok(HostValue::Void)
}

fn action_move_to_location(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let Some(l) = location_value(w, engine(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    queue_action(
        w,
        owner,
        Action::MoveTo {
            goal: MoveGoal::Point(l.position()),
            range_mm: 0,
            started: false,
            force_ticks_left: None,
            walk: int(&c, 1) == 0,
        },
    );
    Ok(HostValue::Void)
}

fn action_jump_to_location(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let Some(l) = location_value(w, engine(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    queue_action(
        w,
        owner,
        Action::JumpTo {
            goal: MoveGoal::Point(l.position()),
            facing: Some(cotoroid_protocol::Facing(l.facing)),
        },
    );
    Ok(HostValue::Void)
}

fn object_facing(w: &World, o: ScriptObject) -> Option<cotoroid_protocol::Facing> {
    match o {
        ScriptObject::Entity(id) => w.entities.get(&id).map(|e| e.facing),
        _ => None,
    }
}

fn action_jump_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let Some(target) = live(w, object(&c, 0)) else {
        return Ok(HostValue::Void);
    };
    let facing = object_facing(w, target);
    queue_action(
        w,
        owner,
        Action::JumpTo {
            goal: MoveGoal::Object(target),
            facing,
        },
    );
    Ok(HostValue::Void)
}

fn jump_to_location(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(ScriptObject::Entity(id)), Some(l)) =
        (caller(w, &c), location_value(w, engine(&c, 0)))
        && jump_allowed(w, ScriptObject::Entity(id))
    {
        w.jump_safely(id, l.position(), Some(cotoroid_protocol::Facing(l.facing)));
    }
    Ok(HostValue::Void)
}

fn jump_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(ScriptObject::Entity(id)), Some(target)) = (caller(w, &c), live(w, object(&c, 0)))
        && let Some(p) = w.object_position(target)
        && jump_allowed(w, ScriptObject::Entity(id))
    {
        let facing = object_facing(w, target);
        w.jump_safely(id, p, facing);
    }
    Ok(HostValue::Void)
}

fn set_commandable(w: &mut World, c: ActionCall<'_>) -> R {
    let (v, o) = (int(&c, 0), live(w, object(&c, 1)));
    if let Some(x) = o.and_then(|o| state(w).ok()?.obj_mut(o)) {
        x.commandable = v != 0;
    }
    Ok(HostValue::Void)
}

fn get_commandable(w: &mut World, c: ActionCall<'_>) -> R {
    let o = live(w, object(&c, 0));
    let v = o
        .and_then(|o| w.script.as_ref()?.obj(o).map(|x| x.commandable))
        .unwrap_or(false);
    Ok(b(v))
}

// ---- control authority (ADR-0014) ------------------------------------------

/// `NoClicksFor(fDuration)`: a `NoClicks` lock until now plus the duration
/// in ticks (half-to-even, as delays). A later call extends the lock and
/// never shortens it; the scope is the `NoClicks` row of the lock table
/// (provisional).
fn no_clicks_for(w: &mut World, c: ActionCall<'_>) -> R {
    let ticks = delay_ticks(float(&c, 0));
    w.no_clicks_for(ticks);
    Ok(HostValue::Void)
}

/// `SetPlayerRestrictMode(bRestrict)`: stores the value; a `RestrictMode`
/// lock is held while it is non-zero and blocks nothing yet (ADR-0014).
fn set_player_restrict_mode(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_restrict_mode(int(&c, 0));
    Ok(HostValue::Void)
}

/// `GetPlayerRestrictMode(oObject)`: the stored value (one player; the
/// object argument is not read).
fn get_player_restrict_mode(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.control.restrict_mode()))
}

// ---- events ---------------------------------------------------------------------

fn signal_event(w: &mut World, c: ActionCall<'_>) -> R {
    let target = live(w, object(&c, 0));
    let event = w
        .script
        .as_ref()
        .and_then(|s| s.events.get(engine(&c, 1).0).copied());
    if let (Some(target), Some(EventValue::UserDefined(n))) = (target, event) {
        // Synchronous, nested in the signalling script (all three reference
        // engines; ADR-0012 section 4).
        w.fire_hook(
            target,
            ScriptHook::UserDefined,
            EventData {
                user_event: Some(n),
                ..EventData::default()
            },
        );
    } else if let Some(target) = target {
        // A world-free `EventSpellCastAt` (ADR-0028).
        super::power_routines::signal_spell_event(w, target, engine(&c, 1));
    }
    Ok(HostValue::Void)
}

fn event_user_defined(w: &mut World, c: ActionCall<'_>) -> R {
    let h = state(w)?.events.intern(EventValue::UserDefined(int(&c, 0)));
    Ok(HostValue::Engine(EngineType::Event, EngineHandle(h)))
}

fn get_user_defined_event_number(w: &mut World, _c: ActionCall<'_>) -> R {
    let n = w.script.as_ref().and_then(|s| s.current_data().user_event);
    Ok(HostValue::Int(n.unwrap_or(0)))
}

// ---- objects --------------------------------------------------------------------

/// `DestroyObject(oDestroy, fDelay, bNoFade, fDelayUntilFade)`; KotOR II
/// appends `nHideFeedback` (argument 4): when set, the player is not told
/// about an item that goes ([`CoreEvent::ItemNoticeHidden`]).
fn destroy_object(w: &mut World, c: ActionCall<'_>) -> R {
    if super::item_routines::destroy_if_item(w, object(&c, 0), float(&c, 1) > 0.0, int(&c, 4) != 0)
    {
        return Ok(HostValue::Void);
    }
    let target = live(w, object(&c, 0));
    let due = w.now().saturating_add(delay_ticks(float(&c, 1)));
    match target {
        Some(ScriptObject::Entity(entity)) if Some(entity) != w.player() => {
            w.queue_job(
                due,
                Job::Destroy {
                    entity,
                    fade: int(&c, 2) == 0,
                    hold_ticks: delay_ticks(float(&c, 3)),
                },
            );
        }
        _ => state(w)?.stats.destroy_refused += 1,
    }
    Ok(HostValue::Void)
}

fn flag_get(w: &mut World, c: &ActionCall<'_>, f: fn(&super::state::ObjState) -> bool) -> R {
    let o = live(w, object(c, 0));
    let v = o
        .and_then(|o| w.script.as_ref()?.obj(o).map(f))
        .unwrap_or(false);
    Ok(b(v))
}

fn flag_set(w: &mut World, c: &ActionCall<'_>, f: fn(&mut super::state::ObjState, bool)) -> R {
    let (o, v) = (live(w, object(c, 0)), int(c, 1) != 0);
    if let Some(x) = o.and_then(|o| state(w).ok()?.obj_mut(o)) {
        f(x, v);
    }
    Ok(HostValue::Void)
}

fn get_is_encounter_creature(w: &mut World, c: ActionCall<'_>) -> R {
    flag_get(w, &c, |o| o.encounter_creature)
}

fn set_locked(w: &mut World, c: ActionCall<'_>) -> R {
    // A door destroyed by damage cannot be locked again (ADR-0030 am. 28).
    if int(&c, 1) != 0
        && let Some(ScriptObject::Entity(e)) = live(w, object(&c, 0))
        && w.is_destroyed_door(e)
    {
        return Ok(HostValue::Void);
    }
    flag_set(w, &c, |o, v| o.locked = v)
}

fn get_locked(w: &mut World, c: ActionCall<'_>) -> R {
    flag_get(w, &c, |o| o.locked)
}

// ---- conversations and the journal (ADR-0018) -------------------------------

fn entity_of(o: Option<ScriptObject>) -> Option<cotoroid_protocol::EntityId> {
    match o {
        Some(ScriptObject::Entity(id)) => Some(id),
        _ => None,
    }
}

/// `ActionStartConversation(oObjectToConverseWith, sDialogResRef,
/// bPrivateConversation, nConversationType, bIgnoreStartRange, sNameObjectToIgnore1..6,
/// bUseLeader)`: queues the start on `OBJECT_SELF`. The private flag, the
/// type (the DLG's own `ConversationType` decides) and the ignore names are
/// not read. `bIgnoreStartRange` has no effect: the caller never walks to
/// the target.
///
/// KotOR II appends `nBarkX`, `nBarkY` (the bark box position of a bark
/// conversation) and `bDontClearAllActions` as arguments 12 to 14. Where the
/// game clears the queue a start joins (`GameTraits::start_clears_its_queue`)
/// the caller's queue is cleared as a script's `ClearAllActions` clears it
/// before the start joins it, unless `bDontClearAllActions` is set (ADR-0018
/// amendment 44). The start adds nothing when the game refuses a start from a
/// party with no health left, or one a delayed script makes while a
/// conversation runs (`World::start_adds_nothing`).
// not built (ADR-0012 amendment 33): the bark position moves the
// original's own box.
fn action_start_conversation(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let target = live(w, object(&c, 0));
    let dialogue = lower(&string(&c, 1));
    let use_leader = int(&c, 11) != 0;
    let scene = w
        .script
        .as_deref()
        .is_some_and(|s| s.current_data().entering.is_some());
    if w.start_adds_nothing() {
        return Ok(HostValue::Void);
    }
    if let Some(o) = owner
        && w.game.traits().start_clears_its_queue
        && int(&c, 14) == 0
    {
        w.clear_actions_by_script(o);
        w.count_start_gate("cleared_queue");
    }
    queue_action(
        w,
        owner,
        Action::StartConversation {
            target,
            dialogue: dialogue.trim().to_owned(),
            use_leader,
            scene,
        },
    );
    Ok(HostValue::Void)
}

fn action_pause_conversation(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    queue_action(w, owner, Action::PauseConversation(true));
    Ok(HostValue::Void)
}

fn action_resume_conversation(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    queue_action(w, owner, Action::PauseConversation(false));
    Ok(HostValue::Void)
}

/// `BeginConversation(sResRef, oObjectToDialog)`: requests a conversation
/// owned by `OBJECT_SELF`; `TRUE` when the request was accepted.
fn begin_conversation(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(me) = caller(w, &c) else {
        return Ok(b(false));
    };
    let dialogue = lower(&string(&c, 0));
    let target = live(w, object(&c, 1));
    Ok(b(w.begin_conversation(me, dialogue.trim(), target)))
}

/// `GetPCSpeaker()`: in KotOR I the main character, whoever leads the party
/// and whether or not a conversation runs; in
/// KotOR II the creature under the player's direct control, so a companion
/// that leads (`GameTraits::pc_speaker_is_the_leader`).
fn get_pc_speaker(w: &mut World, _c: ActionCall<'_>) -> R {
    let speaker = if w.game.traits().pc_speaker_is_the_leader {
        controlled_object(w)
    } else {
        player_object(w)
    };
    Ok(obj(speaker))
}

fn get_last_speaker(w: &mut World, c: ActionCall<'_>) -> R {
    let me = caller(w, &c);
    let o = w.last_speaker(me).filter(|o| w.object_exists(*o));
    Ok(obj(o))
}

fn get_is_in_conversation(w: &mut World, c: ActionCall<'_>) -> R {
    let o = live(w, object(&c, 0));
    Ok(b(o.is_some_and(|o| w.in_conversation(o))))
}

fn get_is_conversation_active(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(b(w.dialogue().is_some_and(|d| {
        d.active
            .as_ref()
            .is_some_and(|c| c.kind != cotoroid_protocol::DialogueKind::Bark)
    })))
}

fn get_last_conversation(w: &mut World, _c: ActionCall<'_>) -> R {
    let name = w
        .dialogue()
        .map(|d| d.last_dialogue.clone())
        .unwrap_or_default();
    Ok(HostValue::String(ScriptString::from(name.as_str())))
}

/// `SetCustomToken(nCustomTokenNumber, sTokenValue)`.
fn set_custom_token(w: &mut World, c: ActionCall<'_>) -> R {
    let (n, v) = (int(&c, 0), string(&c, 1));
    let s = state(w)?;
    s.dialogue
        .custom_tokens
        .insert(n, String::from_utf8_lossy(v.as_bytes()).into_owned());
    Ok(HostValue::Void)
}

fn set_lock(w: &mut World, c: &ActionCall<'_>, head: bool) -> R {
    let (o, v) = (entity_of(live(w, object(c, 0))), int(c, 1) != 0);
    let s = state(w)?;
    let set = if head {
        &mut s.dialogue.lock_head_follow
    } else {
        &mut s.dialogue.lock_orientation
    };
    if let Some(id) = o {
        if v {
            set.insert(id);
        } else {
            set.remove(&id);
        }
    }
    Ok(HostValue::Void)
}

fn set_lock_orientation_in_dialog(w: &mut World, c: ActionCall<'_>) -> R {
    set_lock(w, &c, false)
}

fn set_lock_head_follow_in_dialog(w: &mut World, c: ActionCall<'_>) -> R {
    set_lock(w, &c, true)
}

fn set_dialog_placeable_camera(w: &mut World, c: ActionCall<'_>) -> R {
    w.dialog_placeable_camera(int(&c, 0));
    Ok(HostValue::Void)
}

fn add_journal_quest_entry(w: &mut World, c: ActionCall<'_>) -> R {
    let tag = lower(&string(&c, 0));
    w.add_journal_entry(
        &tag,
        int(&c, 1),
        int(&c, 2) != 0,
        cotoroid_protocol::JournalSource::Script,
    );
    Ok(HostValue::Void)
}

fn remove_journal_quest_entry(w: &mut World, c: ActionCall<'_>) -> R {
    w.remove_journal_entry(&lower(&string(&c, 0)));
    Ok(HostValue::Void)
}

/// `GetJournalEntry(szPlotID)`: the quest's state, 0 when not in the
/// journal.
fn get_journal_entry(w: &mut World, c: ActionCall<'_>) -> R {
    let tag = lower(&string(&c, 0));
    let v = w
        .journal()
        .and_then(|j| j.get(tag.trim()).copied())
        .unwrap_or(0);
    Ok(HostValue::Int(v))
}

// ---- log sink -------------------------------------------------------------------

fn log(w: &mut World, text: &ScriptString) -> R {
    let tick = w.now();
    state(w)?;
    w.push_script_log(tick, String::from_utf8_lossy(text.as_bytes()).into_owned());
    Ok(HostValue::Void)
}

fn print_string(w: &mut World, c: ActionCall<'_>) -> R {
    log(w, &string(&c, 0))
}

fn aur_post_string(w: &mut World, c: ActionCall<'_>) -> R {
    log(w, &string(&c, 0))
}

/// `SendMessageToPC(oPlayer, szMessage)`: the text goes to the script log, as
/// `PrintString`'s does, and waits for the frontend's message log
/// ([`World::take_player_messages`]). It is no event: an event carries
/// talk-table references, never a string that depends on the language
/// (ADR-0025 amendment 2), which a script can put together. An empty text
/// adds no line there.
fn send_message_to_pc(w: &mut World, c: ActionCall<'_>) -> R {
    w.presentation.stats.bump("message_to_pc_logged");
    let text = string(&c, 1);
    w.tell_player(String::from_utf8_lossy(text.as_bytes()).into_owned());
    log(w, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_names_are_distinct_and_have_no_action_return() {
        let mut names = names();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate handler name");
        for (name, ret, params, _) in all_tables() {
            assert_ne!(*ret, A, "{name}");
            assert!(params.len() <= 12, "{name}");
        }
        assert_eq!(binder().len(), n);
    }

    #[test]
    fn distances_round_to_the_nearest_millimetre() {
        let o = Position::new(0, 0, 0);
        assert_eq!(distance(o, Position::new(3_000, 4_000, 0), false), 5.0);
        assert_eq!(distance(o, Position::new(0, 0, 2_000), false), 0.0);
        assert_eq!(distance(o, Position::new(0, 0, 2_000), true), 2.0);
        // sqrt(2) mm = 1.414 -> 1 mm; sqrt(3) mm = 1.73 -> 2 mm.
        assert_eq!(distance(o, Position::new(1, 1, 0), false), 0.001);
        assert_eq!(distance(o, Position::new(1, 1, 1), true), 0.002);
    }
}

#[cfg(test)]
mod one_game_tests {
    #[test]
    fn every_one_game_routine_has_a_handler_row() {
        let names = super::names();
        for name in super::ONE_GAME_ROUTINES {
            assert!(names.contains(name), "{name} has no row in the tables");
        }
    }
}
