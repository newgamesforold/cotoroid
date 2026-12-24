// SPDX-License-Identifier: GPL-3.0-or-later

//! The party routines (ADR-0027, `specs/party.md` section 5), bound by name
//! and signature with the core's other world routines (registered from
//! `routines.rs`). They were picked by K1CP call-site count
//! (`GetPartyMemberByIndex` 5,414, `IsObjectPartyMember` 4,503,
//! `IsNPCPartyMember` 341, `SetPartyLeader` 329,
//! `GetSoloMode` 238, `ActionFollowLeader` 226, `AddAvailableNPCByTemplate`
//! 147, `GetPartyMemberCount` 101, `RemovePartyMember` 89, ...).
//!
//! An NPC id is a slot of the party table; the player is `NPC_PLAYER` (-1).
//! Nothing here names a companion, tag or resref of the game.
//!
//! `SpawnAvailableNPC` makes the NPC from its template's spawn kit and
//! `ShowPartySelectionGUI` opens the party selection screen (ADR-0027
//! amendment 1, `party/selection.rs`).
//! `AddToParty` and `RemoveFromParty` (NWN's multi-player parties; 12 and 3
//! call sites) act on the one party.
//! The party and NPC AI-style routines belong to the AI routines (`ai_routines.rs`).

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, EngineType, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, LeaderCause, ScriptObject};

use super::objects;
use crate::party::NPC_PLAYER;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Location as L, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every party routine
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("SetPartyLeader", I, &[I], set_party_leader),
    ("GetPartyMemberCount", I, &[], get_party_member_count),
    ("AddPartyMember", I, &[I, O], add_party_member),
    ("RemovePartyMember", I, &[I], remove_party_member),
    ("IsObjectPartyMember", I, &[O], is_object_party_member),
    ("GetPartyMemberByIndex", O, &[I], get_party_member_by_index),
    (
        "AddAvailableNPCByObject",
        I,
        &[I, O],
        add_available_npc_by_object,
    ),
    ("RemoveAvailableNPC", I, &[I], remove_available_npc),
    ("IsAvailableCreature", I, &[I], is_available_creature),
    (
        "AddAvailableNPCByTemplate",
        I,
        &[I, S],
        add_available_npc_by_template,
    ),
    ("SpawnAvailableNPC", O, &[I, L], spawn_available_npc),
    ("IsNPCPartyMember", I, &[I], is_npc_party_member),
    ("SetAvailableNPCId", Void, &[I, O], set_available_npc_id),
    ("SetNPCSelectability", Void, &[I, I], set_npc_selectability),
    // KotOR II only (ONE_GAME_ROUTINES;, ADR-0027 amendment 25).
    (
        "RemoveNPCFromPartyToBase",
        I,
        &[I],
        remove_npc_from_party_to_base,
    ),
    ("GetInfluence", I, &[I], get_influence),
    ("SetInfluence", Void, &[I, I], set_influence),
    ("ModifyInfluence", Void, &[I, I], modify_influence),
    // Both games (nwscript id 763).
    (
        "SuppressStatusSummaryEntry",
        Void,
        &[I],
        suppress_status_summary_entry,
    ),
    ("GetNPCSelectability", I, &[I], get_npc_selectability),
    (
        "ShowPartySelectionGUI",
        Void,
        &[S, I, I],
        show_party_selection_gui,
    ),
    ("ActionFollowLeader", Void, &[], action_follow_leader),
    ("GetSoloMode", I, &[], get_solo_mode),
    ("SetSoloMode", Void, &[I], set_solo_mode),
    // (`specs/party.md` section 14).
    ("SaveNPCState", Void, &[I], save_npc_state),
    ("AddToParty", Void, &[O, O], add_to_party),
    ("RemoveFromParty", Void, &[O], remove_from_party),
    ("SwitchPlayerCharacter", I, &[I], switch_player_character),
    ("GetNextPC", O, &[], get_next_pc),
    (
        "CancelPostDialogCharacterSwitch",
        Void,
        &[],
        cancel_post_dialog_character_switch,
    ),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn arg_text(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes())
            .trim()
            .to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn live_entity(w: &World, raw: ObjectId) -> Option<EntityId> {
    match objects::decode(raw) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn b(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

fn entity_value(e: Option<EntityId>) -> HostValue {
    HostValue::Object(e.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// Counts a call the core answered with a default.
fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

/// The creature of an NPC id: the player for `NPC_PLAYER`, else the
/// creature the slot points at.
fn creature_of_npc(w: &World, npc: i32) -> Option<EntityId> {
    if npc == NPC_PLAYER {
        return w.player();
    }
    w.party().slot(npc).and_then(|s| s.entity)
}

/// `SetPartyLeader(nNPC)`: the NPC (or the player for -1) becomes the
/// controlled character. `TRUE` when it did or already was; `FALSE` when
/// the NPC is not an active, living member.
fn set_party_leader(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature_of_npc(w, arg_int(&c, 0))
        .is_some_and(|e| w.party_set_leader(e, LeaderCause::Script).is_ok());
    Ok(b(ok))
}

/// `GetPartyMemberCount()`: the active members, the player included.
fn get_party_member_count(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(
        i32::try_from(w.control().party().len()).unwrap_or(i32::MAX),
    ))
}

/// `AddPartyMember(nNPC, oCreature)`.
fn add_party_member(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = live_entity(w, arg_object(&c, 1))
        .is_some_and(|e| w.party_add_member(arg_int(&c, 0), e).is_ok());
    Ok(b(ok))
}

/// `RemovePartyMember(nNPC)`.
fn remove_party_member(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.party_remove_member(arg_int(&c, 0)).is_ok()))
}

/// `RemoveNPCFromPartyToBase(nNPC)`: the NPC leaves the party and the
/// area at once, and stays available in the table as they are; 1 when there
/// was a creature to go ([`World::party_send_to_base`]).
fn remove_npc_from_party_to_base(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.party_send_to_base(arg_int(&c, 0))))
}

/// `IsObjectPartyMember(oCreature)`: an active member, the player
/// included.
fn is_object_party_member(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(
        live_entity(w, arg_object(&c, 0)).is_some_and(|e| w.control().in_party(e))
    ))
}

/// `GetPartyMemberByIndex(nIndex)`: index 0 is the leader, then the other
/// members in join order; `OBJECT_INVALID` past the end.
fn get_party_member_by_index(w: &mut World, c: ActionCall<'_>) -> R {
    let member = usize::try_from(arg_int(&c, 0))
        .ok()
        .and_then(|i| w.party_member_by_index(i));
    Ok(entity_value(member))
}

/// `AddAvailableNPCByObject(nNPC, oCreature)`.
fn add_available_npc_by_object(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(e) = live_entity(w, arg_object(&c, 1)) else {
        return Ok(b(false));
    };
    let template = w.descriptor_of(e).and_then(|d| d.template.clone());
    Ok(b(w.party_add_available(arg_int(&c, 0), template, Some(e))))
}

/// `RemoveAvailableNPC(nNPC)`.
fn remove_available_npc(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.party_remove_available(arg_int(&c, 0))))
}

/// `IsAvailableCreature(nNPC)`: the table has the slot.
fn is_available_creature(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(b(w.party().slot(arg_int(&c, 0)).is_some()))
}

/// `AddAvailableNPCByTemplate(nNPC, sTemplate)`: the slot is made with the
/// template name (any non-empty name is taken; no creature exists yet).
fn add_available_npc_by_template(w: &mut World, c: ActionCall<'_>) -> R {
    let template = arg_text(&c, 1);
    if template.is_empty() {
        return Ok(b(false));
    }
    Ok(b(w.party_add_available(
        arg_int(&c, 0),
        Some(template),
        None,
    )))
}

/// `SpawnAvailableNPC(nNPC, lPosition)`: the creature of the NPC, made from
/// its template's spawn kit at `lPosition` when the module has none
/// (ADR-0027 amendment 1); it does not join the party. An NPC whose
/// creature already stands in the module answers that creature. A slot with
/// no template, no kit, or a call with no location answers `OBJECT_INVALID`
/// (counted).
fn spawn_available_npc(w: &mut World, c: ActionCall<'_>) -> R {
    let npc = arg_int(&c, 0);
    // A body the same script has just destroyed is not standing: it goes
    // first (the one in the slot is benched with what it wears), then the
    // creature is made again (ADR-0027 amendment 28).
    let standing = w
        .party()
        .slot(npc)
        .and_then(|s| s.entity)
        .filter(|e| w.contains(*e))
        .filter(|e| !w.destroy_if_due(*e));
    if standing.is_some() {
        return Ok(entity_value(standing));
    }
    let at = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Location, h)) => w
            .script
            .as_deref()
            .and_then(|s| s.locations.get(h.0).copied()),
        _ => None,
    };
    let spawned = at.and_then(|l| {
        w.spawn_slot_creature(npc, l.position(), cotoroid_protocol::Facing(l.facing))
    });
    match spawned {
        // (ADR-0027 amendment 35) KotOR II raises it to the party's share.
        Some(e) => w.sync_made_experience(e),
        None => w.party.stats.spawn_unavailable += 1,
    }
    Ok(entity_value(spawned))
}

/// `IsNPCPartyMember(nNPC)`: the slot's creature is an active member.
fn is_npc_party_member(w: &mut World, c: ActionCall<'_>) -> R {
    let member = w
        .party()
        .slot(arg_int(&c, 0))
        .and_then(|s| s.entity)
        .is_some_and(|e| w.control().in_party(e));
    Ok(b(member))
}

/// `SetAvailableNPCId(nNPC, oidNPC)`: points an existing slot at a
/// creature.
fn set_available_npc_id(w: &mut World, c: ActionCall<'_>) -> R {
    let npc = arg_int(&c, 0);
    match live_entity(w, arg_object(&c, 1)) {
        Some(e) if w.party().slot(npc).is_some() => w.party_point_slot(npc, e),
        _ => defaulted(w, "SetAvailableNPCId"),
    }
    Ok(HostValue::Void)
}

/// `SetNPCSelectability(nNPC, nSelectability)`.
fn set_npc_selectability(w: &mut World, c: ActionCall<'_>) -> R {
    if !w.party_set_selectable(arg_int(&c, 0), arg_int(&c, 1) != 0) {
        defaulted(w, "SetNPCSelectability");
    }
    Ok(HostValue::Void)
}

/// `GetNPCSelectability(nNPC)`. KotOR I: the slot's flag; 0 for an NPC the
/// table does not have. KotOR II (ADR-0027 amendment 41): 1 for a member of
/// the party, 0 for an NPC in the table, -1 for one who is not.
fn get_npc_selectability(w: &mut World, c: ActionCall<'_>) -> R {
    let slot = w.party().slot(arg_int(&c, 0));
    if !w.game.traits().selectability_tells_membership {
        return Ok(b(slot.is_some_and(|s| s.selectable)));
    }
    Ok(HostValue::Int(match slot {
        None => -1,
        Some(s) => i32::from(s.entity.is_some_and(|e| w.control().in_party(e))),
    }))
}

/// `ShowPartySelectionGUI(sExitScript, nForceNPC1, nForceNPC2)`: asks for the
/// party selection screen (ADR-0027 amendment 1). A call while a
/// screen is open is counted and changes nothing.
// PROVISIONAL: KotOR II appends `nAllowCancel` (argument 3;
// `TRUE` lets the player cancel out of the screen). It is accepted and
// ignored: cancelling is allowed unless an NPC is forced, and a
// per-call flag would be new saved state in `PartyScreen` (save schema, ADR).
fn show_party_selection_gui(w: &mut World, c: ActionCall<'_>) -> R {
    let exit = arg_text(&c, 0);
    if !w.party_request_screen(&exit, arg_int(&c, 1), arg_int(&c, 2)) {
        defaulted(w, "ShowPartySelectionGUI");
    }
    Ok(HostValue::Void)
}

/// `ActionFollowLeader()`: completes at once. Following is the core's
/// default for a member with an empty queue (ADR-0027 decision 3), so the
/// action has nothing left to start.
fn action_follow_leader(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "ActionFollowLeader");
    Ok(HostValue::Void)
}

/// `GetSoloMode()`.
fn get_solo_mode(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(b(w.control().solo()))
}

/// `SetSoloMode(bActivate)`.
fn set_solo_mode(w: &mut World, c: ActionCall<'_>) -> R {
    w.party_set_solo(arg_int(&c, 0) != 0);
    Ok(HostValue::Void)
}

fn save_npc_state(w: &mut World, c: ActionCall<'_>) -> R {
    if !w.party_save_npc_state(arg_int(&c, 0)) {
        defaulted(w, "SaveNPCState");
    }
    Ok(HostValue::Void)
}

/// `AddToParty(oPC, oPartyLeader)` (NWN's "add a player to another's
/// party"): the creature joins the party under the NPC id its slot has, else
/// the lowest free id, provided `oPartyLeader` is an active member. Anything
/// else is counted and changes nothing.
fn add_to_party(w: &mut World, c: ActionCall<'_>) -> R {
    let joined = match (
        live_entity(w, arg_object(&c, 0)),
        live_entity(w, arg_object(&c, 1)),
    ) {
        (Some(e), Some(leader)) if w.control().in_party(leader) => {
            let npc = w
                .party()
                .npc_of(e)
                .or_else(|| (0..=crate::party::MAX_NPC_ID).find(|n| w.party().slot(*n).is_none()));
            npc.is_some_and(|n| w.party_add_member(n, e).is_ok())
        }
        _ => false,
    };
    if !joined {
        defaulted(w, "AddToParty");
    }
    Ok(HostValue::Void)
}

/// `RemoveFromParty(oPC)`: an active member other than the player leaves;
/// anything else is counted.
fn remove_from_party(w: &mut World, c: ActionCall<'_>) -> R {
    let left = live_entity(w, arg_object(&c, 0))
        .filter(|e| w.player() != Some(*e))
        .and_then(|e| w.party().npc_of(e))
        .is_some_and(|n| w.party_remove_member(n).is_ok());
    if !left {
        defaulted(w, "RemoveFromParty");
    }
    Ok(HostValue::Void)
}

/// `SwitchPlayerCharacter(nNPC)`: -1 is the original PC. During a scene the
/// switch waits for its end. `TRUE` when it happened or waits.
fn switch_player_character(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = w.party_switch_character(arg_int(&c, 0));
    if !ok {
        defaulted(w, "SwitchPlayerCharacter");
    }
    Ok(b(ok))
}

/// `GetNextPC()`: the party is one player's, so the player list has no
/// second entry: `OBJECT_INVALID`.
fn get_next_pc(_w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(None))
}

/// `CancelPostDialogCharacterSwitch()`: drops a switch that waits for the
/// end of a scene.
fn cancel_post_dialog_character_switch(w: &mut World, _c: ActionCall<'_>) -> R {
    if !w.party_cancel_pending_switch() {
        defaulted(w, "CancelPostDialogCharacterSwitch");
    }
    Ok(HostValue::Void)
}

// KotOR II: twelve slots, -1 until set, the
// routines notice changes and drive companion alignment drift
// (`party/influence.rs`). KotOR II only.

/// `GetInfluence(nNPC)`: the stored influence (-1 while never set); 0
/// for an id outside 0 to 11 (counted as defaulted).
fn get_influence(w: &mut World, c: ActionCall<'_>) -> R {
    match w.influence(arg_int(&c, 0)) {
        Some(v) => Ok(HostValue::Int(v)),
        None => {
            defaulted(w, "GetInfluence");
            Ok(HostValue::Int(0))
        }
    }
}

/// `SetInfluence(nNPC, nInfluence)`: clamped to 0 to 100; nothing for
/// an id outside 0 to 11 (counted as defaulted).
fn set_influence(w: &mut World, c: ActionCall<'_>) -> R {
    if !w.set_influence(arg_int(&c, 0), arg_int(&c, 1)) {
        defaulted(w, "SetInfluence");
    }
    Ok(HostValue::Void)
}

/// `ModifyInfluence(nNPC, nModifier)`: an unset slot becomes 50, then the
/// modifier is added, clamped to 0 to 100; nothing for an id outside
/// 0 to 11 (counted as defaulted).
fn modify_influence(w: &mut World, c: ActionCall<'_>) -> R {
    if !w.modify_influence(arg_int(&c, 0), arg_int(&c, 1)) {
        defaulted(w, "ModifyInfluence");
    }
    Ok(HostValue::Void)
}

/// `SuppressStatusSummaryEntry(nNumEntries = 1)` (v46, ADR-0066):
/// the next `nNumEntries` influence notices are not sent. A count of
/// 0 or less changes nothing (counted as defaulted).
fn suppress_status_summary_entry(w: &mut World, c: ActionCall<'_>) -> R {
    let count = arg_int(&c, 0);
    if count <= 0 {
        defaulted(w, "SuppressStatusSummaryEntry");
    }
    w.suppress_status_summary(count);
    Ok(HostValue::Void)
}
