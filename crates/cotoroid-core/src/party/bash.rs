// SPDX-License-Identifier: GPL-3.0-or-later

//! (ADR-0030 amendment 15) The party joins the
//! leader's bash. While the leader's current action is a `Bash` of a locked
//! door or container, every other member with nothing queued (alive,
//! commandable, not holding in a retreat) queues a bash of the same object.
//! A joined bash is an ordinary bash attack (it ends `NoLongerBashable` when
//! the object opens, `TargetDead` when it breaks) marked
//! [`AttackAction::joined`]; when the leader stops bashing that object (a
//! steer, another order, a leader switch) the joined bash is ended at the
//! end of its round, and the member goes back to following.
//!
//! Nothing joins in solo mode or outside the world context. A member's own
//! bash, given while it led, is not marked and is never ended here.
//!
//! Nothing here reads a clock or draws a random number.

use cotoroid_protocol::{CommandClass, CommandId, EntityId, PlayContext};

use crate::combat::{AttackAction, AttackSource, Deferred};
use crate::script::Action;
use crate::world::{World, movable};

impl World {
    /// The object the leader is bashing now, with the bash command's id.
    fn leader_bash(&self) -> Option<(EntityId, CommandId)> {
        let leader = self.control.leader()?;
        let front = self
            .script
            .as_deref()?
            .objects
            .get(&leader)?
            .actions
            .front()?;
        match &front.action {
            Action::Attack(a) => match a.source {
                AttackSource::Bash(command) => Some((a.target, command)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether member `m` may join a bash of `target` now.
    fn may_join_bash(&self, m: EntityId, target: EntityId) -> bool {
        self.check_actor(m, false, Some(CommandClass::Interaction), true)
            .is_ok()
            && self.entities.get(&m).is_some_and(|e| movable(e.kind))
            && !self.safety_holds(m)
            && self
                .script
                .as_deref()
                .and_then(|s| s.objects.get(&m))
                .is_some_and(|o| o.actions.is_empty())
            && self.bash_refusal(target).is_none()
    }

    /// The bash-join step of the party phase (module docs).
    pub(crate) fn bash_join_phase(&mut self) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        let leading = self.leader_bash();
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader)
            .collect();
        // A joined bash whose object the leader no longer bashes ends.
        for &m in &members {
            let Some(front) = self
                .script
                .as_deref_mut()
                .and_then(|s| s.objects.get_mut(&m))
                .and_then(|o| o.actions.front_mut())
            else {
                continue;
            };
            if let Action::Attack(a) = &mut front.action
                && a.joined
                && a.deferred.is_none()
                && leading.map(|(t, _)| t) != Some(a.target)
            {
                a.deferred = Some(Deferred::Replaced);
                self.party.stats.bash_join_ends += 1;
            }
        }
        let Some((target, command)) = leading else {
            return;
        };
        if self.control.solo() || self.control.context() != PlayContext::World {
            return;
        }
        for m in members {
            if !self.may_join_bash(m, target) {
                continue;
            }
            let id = self.next_action_id();
            let mut attack = AttackAction::new(target, AttackSource::Bash(command));
            attack.joined = true;
            self.push_attack(m, id, attack);
            self.party.stats.bash_joins += 1;
        }
    }
}
