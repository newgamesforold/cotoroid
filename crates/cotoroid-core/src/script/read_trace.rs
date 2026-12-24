// SPDX-License-Identifier: GPL-3.0-or-later

//! What a dialogue pick depended on (ADR-0046 amendment 2).
//!
//! When the player takes a reply whose links have conditions, the core
//! records every engine action those conditions call: the getters with
//! their arguments and answers. Scripts are deterministic and see the world
//! only through engine actions, so if every recorded getter still gives the
//! same answer, the conditions would still choose the same entry. When a
//! reply list is offered, the core calls the recorded getters again
//! ([`World::reads_still_hold`]); a reply whose answers moved is shown as
//! new. A condition that called anything other than a getter or a pure
//! routine cannot be checked this way, and its reply is always shown as new.
//!
//! Nothing here decides anything in the game: the answers only change how a
//! reply is drawn.

use std::collections::BTreeSet;
use std::sync::Arc;

use cotoroid_ncs::vm::{ActionCall, HostValue, ObjectId, ScriptContext, ScriptString, Vector};
use cotoroid_protocol::ScriptObject;
use serde::{Deserialize, Serialize};

use super::objects;
use super::state::{EventData, Frame, Iterators};
use crate::world::World;

/// The core routines that only read the world: calling one changes no
/// state, so it may be called again to see whether its answer moved. Every
/// name must have a core handler (a unit test checks), and a conformance
/// test calls each on a synthetic world and checks the state hash is
/// unchanged. Sorted.
pub const GETTERS: &[&str] = &[
    "GetAbilityModifier",
    "GetAbilityScore",
    "GetAppearanceType",
    "GetArea",
    "GetAttackTarget",
    "GetAttemptedAttackTarget",
    "GetBaseItemType",
    "GetCheatCode",
    "GetClassByPosition",
    "GetCommandable",
    "GetCurrentForcePoints",
    "GetCurrentHitPoints",
    "GetDistanceBetween",
    "GetDistanceBetween2D",
    "GetDistanceToObject",
    "GetDistanceToObject2D",
    "GetEnteringObject",
    "GetExitingObject",
    "GetFactionEqual",
    "GetFirstObjectInArea",
    "GetFirstPC",
    "GetGender",
    "GetGlobalBoolean",
    "GetGlobalNumber",
    "GetGlobalString",
    "GetGold",
    "GetGoodEvilValue",
    "GetHasFeat",
    "GetHasSpell",
    "GetHasSpellEffect",
    "GetHitDice",
    "GetIdentified",
    "GetIsConversationActive",
    "GetIsDead",
    "GetIsDebilitated",
    "GetIsEncounterCreature",
    "GetIsEnemy",
    "GetIsFriend",
    "GetIsInCombat",
    "GetIsNeutral",
    "GetIsObjectValid",
    "GetIsOpen",
    "GetIsPC",
    "GetItemInSlot",
    "GetItemPossessedBy",
    "GetItemStackSize",
    "GetJournalEntry",
    "GetLastAttackAction",
    "GetLastAttackResult",
    "GetLastCombatFeatUsed",
    "GetLastConversation",
    "GetLastForcePowerUsed",
    "GetLastHostileActor",
    "GetLastHostileTarget",
    "GetLastOpenedBy",
    "GetLastPazaakResult",
    "GetLastSpeaker",
    "GetLastUsedBy",
    "GetLevelByClass",
    "GetLevelByPosition",
    "GetLocalBoolean",
    "GetLocalNumber",
    "GetLocked",
    "GetMaxForcePoints",
    "GetMaxHitPoints",
    "GetMinOneHP",
    "GetModule",
    "GetModuleFileName",
    "GetNPCAIStyle",
    "GetName",
    "GetNearestCreature",
    "GetNearestObjectByTag",
    "GetNextObjectInArea",
    "GetNumStackedItems",
    "GetObjectByTag",
    "GetObjectSeen",
    "GetPCSpeaker",
    "GetPartyAIStyle",
    "GetPartyMemberByIndex",
    "GetPartyMemberCount",
    "GetPlayerRestrictMode",
    "GetPlotFlag",
    "GetRacialType",
    "GetReputation",
    "GetSkillRank",
    "GetSoloMode",
    "GetStandardFaction",
    "GetStringByStrRef",
    "GetSubRace",
    "GetTag",
    "GetTimeHour",
    "GetUserActionsPending",
    "GetWasForcePowerSuccessful",
    "GetWaypointByTag",
    "IsAvailableCreature",
    "IsNPCPartyMember",
    "IsObjectPartyMember",
];

/// How a routine counts for a read trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadKind {
    /// Its answer depends only on its arguments (maths, strings): not
    /// recorded.
    Pure,
    /// It reads the world and changes nothing: recorded, and called again
    /// to check.
    Getter,
    /// Anything else: a trace that meets one cannot be checked.
    Other,
}

/// A recorded argument or answer. Only plain values are kept; an engine
/// structure or a continuation makes the call uncheckable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadValue {
    /// No value.
    Void,
    /// `int`.
    Int(i32),
    /// `float`, as its bits.
    Float(u32),
    /// `string`, its bytes.
    Str(Vec<u8>),
    /// `object`, as the script sees it.
    Object(u32),
    /// `vector`, as the bits of x, y and z.
    Vector([u32; 3]),
}

impl ReadValue {
    /// The recorded form of `v`, or `None` for a value that is not kept.
    #[must_use]
    pub fn of(v: &HostValue) -> Option<Self> {
        Some(match v {
            HostValue::Void => Self::Void,
            HostValue::Int(i) => Self::Int(*i),
            HostValue::Float(f) => Self::Float(f.to_bits()),
            HostValue::String(s) => Self::Str(s.as_bytes().to_vec()),
            HostValue::Object(o) => Self::Object(o.0),
            HostValue::Vector(v) => Self::Vector([v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]),
            HostValue::Engine(..) | HostValue::Action(_) => return None,
        })
    }

    fn to_host(&self) -> HostValue {
        match self {
            Self::Void => HostValue::Void,
            Self::Int(i) => HostValue::Int(*i),
            Self::Float(b) => HostValue::Float(f32::from_bits(*b)),
            Self::Str(s) => HostValue::String(ScriptString::new(s)),
            Self::Object(o) => HostValue::Object(ObjectId(*o)),
            Self::Vector([x, y, z]) => HostValue::Vector(Vector {
                x: f32::from_bits(*x),
                y: f32::from_bits(*y),
                z: f32::from_bits(*z),
            }),
        }
    }
}

/// One getter call: the routine, its arguments and its answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadCall {
    /// The routine id.
    pub routine: u16,
    /// The argument count the instruction gave.
    pub supplied: u8,
    /// The arguments, in declaration order.
    pub args: Vec<ReadValue>,
    /// The answer.
    pub answer: ReadValue,
}

/// The trace of the conditions being run (transient: it lives within one
/// reply pick, never across a tick).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadTrace {
    /// The getter calls, in order.
    pub calls: Vec<ReadCall>,
    /// Something was called that cannot be called again or recorded.
    pub unchecked: bool,
}

impl ReadTrace {
    /// Notes one call of a routine of `kind` and how it went. `answer` is
    /// `None` when the handler failed.
    pub(crate) fn note(
        &mut self,
        kind: ReadKind,
        call: &ActionCall<'_>,
        answer: Option<&HostValue>,
    ) {
        if self.unchecked {
            return;
        }
        match kind {
            ReadKind::Pure => {}
            ReadKind::Other => self.unchecked = true,
            ReadKind::Getter => {
                let args: Option<Vec<ReadValue>> = call.args.iter().map(ReadValue::of).collect();
                let answer = answer.and_then(ReadValue::of);
                match (args, answer) {
                    (Some(args), Some(answer)) if call.extra.is_empty() => {
                        self.calls.push(ReadCall {
                            routine: call.routine.id,
                            supplied: call.supplied,
                            args,
                            answer,
                        });
                    }
                    _ => self.unchecked = true,
                }
            }
        }
    }

    /// The finished trace: its calls, or `None` when it cannot be checked.
    #[must_use]
    pub fn finish(self) -> Option<Vec<ReadCall>> {
        (!self.unchecked).then_some(self.calls)
    }
}

/// The kind of each routine name: getters from [`GETTERS`], pure routines
/// from `pure`, the rest [`ReadKind::Other`].
#[must_use]
pub fn kind_of(name: &str, core_handler: bool, pure: &BTreeSet<String>) -> ReadKind {
    if core_handler {
        if GETTERS.binary_search(&name).is_ok() {
            ReadKind::Getter
        } else {
            ReadKind::Other
        }
    } else if pure.contains(name) {
        ReadKind::Pure
    } else {
        ReadKind::Other
    }
}

impl World {
    /// Calls the recorded getters again, in order, with `owner` as
    /// `OBJECT_SELF`, and says whether every answer is the same. A routine
    /// that is no longer a getter, or a call that fails, does not hold.
    /// Calls nothing but getters, so the world is unchanged.
    pub fn reads_still_hold(&mut self, owner: ScriptObject, calls: &[ReadCall]) -> bool {
        let Some(state) = self.script.as_mut() else {
            return false;
        };
        let engine = state.engine.clone();
        let context = ScriptContext {
            caller: objects::encode(owner),
            script_var: -1,
        };
        state.frames.push(Frame {
            script: Arc::from(""),
            caller: owner,
            data: EventData::default(),
            // Getters only: the source is read by no getter.
            source: cotoroid_protocol::ScriptSource::Delay,
            iterators: Iterators::default(),
        });
        let mut holds = true;
        for c in calls {
            let routine = engine.registry().routine(c.routine);
            let handler = engine.dispatch_handler(c.routine);
            let (Some(routine), Some((handler, false))) = (routine, handler) else {
                holds = false;
                break;
            };
            if engine.read_kind(c.routine) != ReadKind::Getter {
                holds = false;
                break;
            }
            let call = ActionCall {
                routine,
                supplied: c.supplied,
                args: c.args.iter().map(ReadValue::to_host).collect(),
                extra: Vec::new(),
                context: &context,
            };
            let answer = handler(self, call);
            if answer.ok().as_ref().and_then(ReadValue::of).as_ref() != Some(&c.answer) {
                holds = false;
                break;
            }
        }
        if let Some(state) = self.script.as_mut() {
            state.frames.pop();
        }
        holds
    }
}

#[cfg(test)]
mod tests {
    use super::GETTERS;

    #[test]
    fn the_getter_list_is_sorted_and_has_a_handler_each() {
        assert!(
            GETTERS.windows(2).all(|w| w[0] < w[1]),
            "sorted, no repeats"
        );
        let names = crate::script::ScriptEngine::implemented_names();
        for g in GETTERS {
            assert!(names.contains(g), "{g} has no core handler");
        }
    }
}
