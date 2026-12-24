// SPDX-License-Identifier: GPL-3.0-or-later

//! `ActionUseSkill(nSkill, oTarget, nSubSkill, oItemUsed)` (ADR-0042,
//! `specs/skills.md`): queues a skill attempt on the caller, as the
//! `UseSkill` command does for the player. Security routes to the lock act
//! (`ActionUnlockObject`'s path). `nSubSkill` is read and ignored. Nothing
//! here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};
use cotoroid_protocol::ScriptObject;

use super::objects;
use crate::interact::Act;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of this file.
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] =
    &[("ActionUseSkill", Void, &[I, O, I, O], action_use_skill)];

/// `ActionUseSkill`.
fn action_use_skill(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = match c.args.first() {
        Some(HostValue::Int(v)) => *v,
        _ => return Ok(HostValue::Void),
    };
    let target = match c.args.get(1) {
        Some(HostValue::Object(o)) => match objects::decode(*o) {
            Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
            _ => None,
        },
        _ => None,
    };
    let item = match c.args.get(3) {
        Some(HostValue::Object(o)) => objects::decode_item(*o),
        _ => None,
    };
    let owner = objects::decode(c.context.caller).filter(|o| w.object_exists(*o));
    if let (Some(owner), Some(target)) = (owner, target) {
        if w.skill_is_security(skill) {
            w.queue_script_interaction(owner, target, Act::Security);
        } else {
            let sub = match c.args.get(2) {
                Some(HostValue::Int(v)) => *v,
                _ => 0,
            };
            w.queue_script_skill(owner, skill, target, item, sub);
        }
    }
    Ok(HostValue::Void)
}
