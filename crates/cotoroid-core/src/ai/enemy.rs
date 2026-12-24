// SPDX-License-Identifier: GPL-3.0-or-later

//! The tactician for hostile creatures (ADR-0056 decision 13): an opt-in
//! setting, [`EnemyTactics::Smart`], off by default.
//!
//! When it is on, a creature hostile to the party gets the tactician's
//! phase-1 and phase-2 choices, exactly as a companion does, with friend and
//! foe taken relative to **it** ([`super::tactics::is_friend`]):
//!
//! * the mode of a script's attack by expected value
//!   ([`super::tactics::choose_attack_mode`]), so it stops using Flurry
//!   against a defence it cannot hit;
//! * the best hostile talent ([`super::tactics::talent_instead`]) over the
//!   script's target and the nearest hostiles it sees, valued by what the
//!   talent's impact script does ([`super::tactics::talent_value`]); a blast
//!   that may catch one of **its** allies (a creature not hostile to it) is
//!   refused, as the party's is;
//! * its talent searches answered the same way (`script::ai_routines`).
//!
//! Not given to enemies: triage, buffs, retargeting and joining (phase 3) and
//! the safety moves (phase 4: found mines, retreat); the party's grenade rule
//! (decision 12): an enemy keeps its content's grenades. Stances are the
//! party's; the enemy tactician uses the Balanced numbers.
//!
//! Cost: profiles are made once per (caster, power, use, stamp, target class,
//! ...) key and kept in the world's store as the party's are, and the probe
//! budget ([`super::tactics::MAX_PROBE_RUNS_PER_TICK`]) is shared: however
//! many enemies there are, at most that many copies of the world are made in
//! a tick; a profile not made yet counts as unknown and the enemy fights as
//! its script said.

use cotoroid_protocol::{EnemyTactics, EntityId, PlayContext, ScriptObject};

use super::tactics::{TalentUse, choose_attack_mode, talent_instead};
use crate::combat::rounds::ModeUse;
use crate::combat::{Hostility, fights, hostility};
use crate::world::World;

/// Whether the enemy tactician makes `actor`'s choices: the setting is Smart;
/// the actor is a living creature outside the party that is hostile to the
/// party (to its leader); the game is in free play and the actor takes no
/// part in a conversation. Never inside the copy of a world a talent is
/// probed in.
#[must_use]
pub fn smart_enemy(world: &World, actor: EntityId) -> bool {
    world.settings.enemy_tactics == EnemyTactics::Smart
        && world.powers.probe.is_none()
        && !world.control.in_party(actor)
        && world.entities.get(&actor).is_some_and(|e| fights(e.kind))
        && !world.is_dead(actor)
        && world.control.context() == PlayContext::World
        && world
            .control
            .leader()
            .is_some_and(|l| hostility(world, actor, l) == Hostility::Hostile)
        && !world.in_conversation(ScriptObject::Entity(actor))
}

/// Whether the enemy tactician makes `actor`'s combat choice against
/// `target`: [`smart_enemy`], and the target is a living creature hostile to
/// the actor.
#[must_use]
pub fn enemy_decides_for(world: &World, actor: EntityId, target: EntityId) -> bool {
    smart_enemy(world, actor)
        && world.entities.get(&target).is_some_and(|e| fights(e.kind))
        && !world.is_dead(target)
        && hostility(world, actor, target) == Hostility::Hostile
}

impl World {
    /// The enemy tactician's take on a hostile creature's script attack on
    /// `target` with `mode` (decision 13): `None` when it used a hostile
    /// talent instead (through the talent path, as a script's use would be);
    /// else the target (the script's) and the mode to attack with.
    pub(crate) fn smart_enemy_attack(
        &mut self,
        owner: Option<ScriptObject>,
        actor: EntityId,
        target: EntityId,
        script_mode: Option<ModeUse>,
    ) -> Option<(EntityId, Option<ModeUse>)> {
        let chosen = choose_attack_mode(self, actor, target);
        if let Some((talent, at)) = talent_instead(self, actor, target, chosen)
            && cast(self, owner, talent, at)
        {
            self.ai.stats.enemy_tactics_attacks_replaced += 1;
            return None;
        }
        if chosen == script_mode {
            self.ai.stats.enemy_tactics_kept += 1;
        } else {
            self.ai.stats.enemy_tactics_changed += 1;
        }
        Some((target, chosen))
    }
}

fn cast(world: &mut World, owner: Option<ScriptObject>, talent: TalentUse, at: EntityId) -> bool {
    crate::script::ai_routines::cast_talent(
        world,
        owner,
        talent.spell,
        talent.item,
        talent.special,
        crate::powers::CastTarget::Object(at),
        "spell:cast",
    )
}
