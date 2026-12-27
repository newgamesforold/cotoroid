// SPDX-License-Identifier: GPL-3.0-or-later

//! The puppets of KotOR II (`specs/party.md` section 18).
//!
//! * **Slots**. Three availability slots `0..=2` (no 2DA table) and a
//!   separate roster of active puppets capped at two. An active puppet takes
//!   no party seat: it is no member (not counted, not selectable), and
//!   fights as an autonomous ally.
//! * **Making one**. `AddAvailablePUPByTemplate` / `ByObject`
//!   make an entry (the slot is *available*) holding a snapshot or a template
//!   (no creature stays in the world). `AddPartyPuppet` puts a creature in
//!   a slot and makes it active (the puppet flag, [`World::is_puppet`], is
//!   true only then).
//! * **Owner**. `AssignPUP` binds a slot to a companion slot
//!   `0..=11`: the binding is `AssignedPup` on the companion, held here as
//!   the entry's `owner`, one per companion. `GetPUPOwner` finds the
//!   active-party companion (or main character) with a matching binding.
//! * **Lifecycle**. An owner who joins the party brings its puppet:
//!   spawned beside it and made active. An owner who leaves (or is
//!   destroyed) takes it away: the entry keeps a snapshot, the flag clears
//!   and the creature is despawned. A module change keeps the active entries
//!   and puts their creatures back beside the owner (else where the snapshot
//!   stood). Stealth mode of the owner mirrors onto an active puppet.
//! * **Following** is the queued action `ActionFollowOwner`
//!   (`script/follow_owner.rs`): nothing makes a puppet follow by itself.
//!
//! Nothing here names a template, tag or module of the game.

use cotoroid_protocol::{CoreEvent, EntityId, Facing, Position, StealthCause};
use serde::{Deserialize, Serialize};

use super::carry::MemberCarry;
use super::{MAX_NPC_ID, NPC_PLAYER, bump};
use crate::world::{World, from_mm3, to_mm3};

/// The highest puppet slot: `PUP_SENSORBALL` 0, `PUP_OTHER1` 1,
/// `PUP_OTHER2` 2.
pub const MAX_PUP_ID: i32 = 2;

/// How many puppets may be active at once.
const MAX_ACTIVE_PUPPETS: usize = 2;

/// The range of `ActionFollowOwner`'s parameter when a script gives none,
/// in millimetres (2.5 m).
pub const DEFAULT_PUPPET_RANGE_MM: i64 = 2_500;

fn is_true(v: &bool) -> bool {
    *v
}

const fn yes() -> bool {
    true
}

/// One entry of the puppet table (module docs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Puppet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) template: Option<String>,
    /// The slot is marked available (`AddAvailablePUPBy*`). An entry that
    /// only holds a snapshot (`SavePUPByObject` on an unmade slot) is not.
    /// Left out while true (an older save's entries are all available).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub(crate) available: bool,
    /// The puppet is on the active roster; its creature then carries
    /// the puppet flag. Left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) active: bool,
    /// `AssignedPup` of the companion slot this puppet is bound to:
    /// the NPC id. `NPC_PLAYER` is only ever read from a save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) owner: Option<i32>,
    /// The creature standing in the slot in the loaded module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) entity: Option<EntityId>,
    /// The slot's snapshot (`AVAILPUPn`): what the creature was when a
    /// script saved it, its owner left or its module was left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) carry: Option<Box<MemberCarry>>,
}

impl Puppet {
    fn new(template: Option<String>) -> Self {
        Self {
            template,
            available: true,
            active: false,
            owner: None,
            entity: None,
            carry: None,
        }
    }

    /// The creature template, when known.
    #[must_use]
    pub fn template(&self) -> Option<&str> {
        self.template.as_deref()
    }

    /// The NPC id of the companion this slot is assigned to.
    #[must_use]
    pub fn owner(&self) -> Option<i32> {
        self.owner
    }

    /// The creature in the slot in the loaded module.
    #[must_use]
    pub fn entity(&self) -> Option<EntityId> {
        self.entity
    }

    /// The slot is marked available.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.available
    }

    /// The puppet is on the active roster.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// A snapshot is held.
    #[must_use]
    pub fn has_snapshot(&self) -> bool {
        self.carry.is_some()
    }
}

fn valid_pup(pup: i32) -> bool {
    (0..=MAX_PUP_ID).contains(&pup)
}

impl World {
    /// The puppet table entry of `pup`.
    #[must_use]
    pub fn puppet(&self, pup: i32) -> Option<&Puppet> {
        self.party.puppets.get(&pup)
    }

    /// How many puppets are active.
    #[must_use]
    pub fn active_puppet_count(&self) -> usize {
        self.party.puppets.values().filter(|p| p.active).count()
    }

    /// The creatures of the active puppets, in slot order.
    pub(crate) fn active_puppets(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.party
            .puppets
            .values()
            .filter(|p| p.active)
            .filter_map(|p| p.entity)
            .filter(|e| self.entities.contains_key(e))
    }

    /// The slot whose creature is `entity`, active or not (the slot
    /// `GetPUPOwner` resolves).
    #[must_use]
    pub fn puppet_id_of(&self, entity: EntityId) -> Option<i32> {
        self.party
            .puppets
            .iter()
            .find(|(_, p)| p.entity == Some(entity))
            .map(|(id, _)| *id)
    }

    /// `GetIsPuppet`: `entity` is the creature of an active puppet;
    /// false for a creature that was spawned and not added.
    #[must_use]
    pub fn is_puppet(&self, entity: EntityId) -> bool {
        self.party
            .puppets
            .values()
            .any(|p| p.active && p.entity == Some(entity))
    }

    /// `GetPUPOwner`: the living creature of the active-party
    /// companion (or the main character) whose `AssignedPup` is the slot
    /// `entity` stands in. `None` when `entity` is in no slot or the owner is
    /// not in the active party.
    #[must_use]
    pub fn puppet_owner(&self, entity: EntityId) -> Option<EntityId> {
        let owner = self.party.puppets.get(&self.puppet_id_of(entity)?)?.owner?;
        self.owner_entity(owner)
    }

    /// The creature of an owner that is in the active party.
    fn owner_entity(&self, owner: i32) -> Option<EntityId> {
        let e = if owner == NPC_PLAYER {
            self.player()
        } else {
            self.party.slots.get(&owner).and_then(|s| s.entity)
        };
        e.filter(|e| self.entities.contains_key(e) && self.control.in_party(*e))
    }

    /// A creature a puppet can be: neither the player nor a party member.
    fn puppet_candidate(&self, entity: EntityId) -> bool {
        self.is_creature(entity) && self.player() != Some(entity) && !self.control.in_party(entity)
    }

    /// `AddAvailablePUPByTemplate` / `ByObject`: marks slot `pup`
    /// available. `false` for a slot out of `0..=2`, one already available, a
    /// template that is empty or a creature that cannot be a puppet (the
    /// player, a party member, not a creature). By object, the entry keeps a
    /// snapshot of the creature, which stays where it is and is not bound to
    /// the slot.
    pub fn puppet_add_available(
        &mut self,
        pup: i32,
        template: Option<String>,
        entity: Option<EntityId>,
    ) -> bool {
        if !valid_pup(pup) || self.party.puppets.get(&pup).is_some_and(|p| p.available) {
            return false;
        }
        if entity.is_some_and(|e| !self.puppet_candidate(e)) {
            return false;
        }
        let template = template.or_else(|| entity.and_then(|e| self.template_of(e)));
        let carry = entity.and_then(|e| self.player_snapshot(e)).map(Box::new);
        let entry = self
            .party
            .puppets
            .entry(pup)
            .or_insert_with(|| Puppet::new(None));
        entry.available = true;
        entry.template = template;
        entry.carry = carry;
        self.party.stats.puppets_added += 1;
        true
    }

    /// `AssignPUP`: binds slot `pup` to companion slot `npc`
    /// (`0..=11`). Both must be available and the companion's creature must
    /// stand in the module. One puppet per companion: an earlier binding of
    /// `npc` lets go.
    pub fn puppet_assign(&mut self, pup: i32, npc: i32) -> bool {
        if !valid_pup(pup) || !(0..=MAX_NPC_ID).contains(&npc) {
            return false;
        }
        if !self.party.puppets.get(&pup).is_some_and(|p| p.available) {
            return false;
        }
        let standing = self
            .party
            .slots
            .get(&npc)
            .and_then(|s| s.entity)
            .is_some_and(|e| self.entities.contains_key(&e));
        if !standing {
            return false;
        }
        for (id, p) in &mut self.party.puppets {
            if *id != pup && p.owner == Some(npc) {
                p.owner = None;
            }
        }
        if let Some(p) = self.party.puppets.get_mut(&pup) {
            p.owner = Some(npc);
        }
        self.party.stats.puppets_assigned += 1;
        true
    }

    /// `AddPartyPuppet`: makes `entity` the active puppet of slot
    /// `pup`. `false` (nothing changed) with two puppets active, a slot out of
    /// range, not available or already active, a creature that cannot be a
    /// puppet, or one already bound to another slot.
    pub fn puppet_add_party(&mut self, pup: i32, entity: EntityId) -> bool {
        if !valid_pup(pup)
            || self.active_puppet_count() >= MAX_ACTIVE_PUPPETS
            || !self
                .party
                .puppets
                .get(&pup)
                .is_some_and(|p| p.available && !p.active)
            || !self.puppet_candidate(entity)
            || self
                .party
                .puppets
                .iter()
                .any(|(id, p)| *id != pup && p.entity == Some(entity))
        {
            return false;
        }
        self.puppet_activate(pup, entity);
        true
    }

    fn puppet_activate(&mut self, pup: i32, entity: EntityId) {
        if let Some(p) = self.party.puppets.get_mut(&pup) {
            p.entity = Some(entity);
            p.active = true;
        }
        self.join_player_faction(entity);
    }

    /// `SavePUPByObject`: refreshes the snapshot of slot `pup` from a
    /// creature. Only the slot range and the creature are checked; the slot
    /// is not made available by it.
    pub fn puppet_save(&mut self, pup: i32, entity: EntityId) -> bool {
        if !valid_pup(pup) || !self.is_creature(entity) {
            return false;
        }
        let template = self.template_of(entity);
        let snapshot = self.player_snapshot(entity).map(Box::new);
        let entry = self.party.puppets.entry(pup).or_insert_with(|| {
            let mut p = Puppet::new(None);
            p.available = false;
            p
        });
        if entry.template.is_none() {
            entry.template = template;
        }
        entry.carry = snapshot;
        true
    }

    /// `SpawnAvailablePUP`: the creature of available slot `pup`,
    /// made near `at` (snapped to walkable ground) from the slot's snapshot,
    /// else from its template's spawn kit. It stands in the slot and is not
    /// made active. The creature already standing in the slot is answered as
    /// it is (the core's choice). `None` (counted by the caller) without an
    /// available slot, a snapshot or a kit.
    pub fn puppet_spawn(&mut self, pup: i32, at: Position, facing: Facing) -> Option<EntityId> {
        let entry = self.party.puppets.get(&pup).filter(|p| p.available)?;
        let standing = entry.entity.filter(|e| self.entities.contains_key(e));
        if let Some(e) = standing
            && !self.destroy_if_due(e)
        {
            return Some(e);
        }
        self.puppet_place(pup, at, facing)
    }

    /// Makes the creature of slot `pup` at `at` and binds it (not active).
    fn puppet_place(&mut self, pup: i32, at: Position, facing: Facing) -> Option<EntityId> {
        let (template, carry) = {
            let p = self.party.puppets.get_mut(&pup)?;
            (p.template.clone(), p.carry.take())
        };
        let at = self
            .walkmesh()
            .and_then(|m| m.snap(to_mm3(at)))
            .map_or(at, from_mm3);
        let id = if let Some(mut carry) = carry {
            carry.stand_up();
            self.adopt_kit_content(template.as_deref());
            self.place_carry(*carry, at, facing)
        } else {
            let Some(template) = template else {
                bump(&mut self.party.stats.spawn_refused, "no_template");
                return None;
            };
            self.spawn_from_kit(&template, at, facing).ok()?
        };
        if let Some(p) = self.party.puppets.get_mut(&pup) {
            p.entity = Some(id);
        }
        self.join_player_faction(id);
        let descriptor = self
            .module_view()
            .and_then(|v| v.entities.iter().find(|d| d.id == id))
            .cloned()?;
        let creator = self
            .party
            .puppets
            .get(&pup)
            .and_then(|p| p.owner)
            .and_then(|o| self.owner_entity(o));
        let tick = self.tick;
        self.out.push(CoreEvent::ObjectCreated {
            tick,
            descriptor,
            creator,
        });
        Some(id)
    }

    /// The spot beside `owner` for the creature of slot `pup`.
    fn puppet_spot_beside(&self, owner: EntityId, pup: i32) -> Option<(Position, Facing)> {
        let (anchor, facing) = self.placement(owner)?;
        let k = usize::try_from(pup).unwrap_or(0).saturating_add(1);
        Some((self.formation_spot(anchor, facing, k, &[], false), facing))
    }

    /// A destroyed creature is no puppet's body any more; an active puppet
    /// whose body is gone leaves the roster.
    pub(crate) fn puppet_forget(&mut self, entity: EntityId) {
        for p in self.party.puppets.values_mut() {
            if p.entity == Some(entity) {
                p.entity = None;
                p.active = false;
            }
        }
    }

    /// `npc` joined the active party: the puppet assigned to it is
    /// spawned beside it and made active, when the slot is available and not
    /// active and the roster has room.
    pub(crate) fn puppet_owner_joined(&mut self, npc: i32) {
        let Some((pup, _)) = self
            .party
            .puppets
            .iter()
            .find(|(_, p)| p.owner == Some(npc) && p.available && !p.active)
        else {
            return;
        };
        let pup = *pup;
        if self.active_puppet_count() >= MAX_ACTIVE_PUPPETS {
            return;
        }
        let Some(owner) = self.owner_entity(npc) else {
            return;
        };
        let standing = self
            .party
            .puppets
            .get(&pup)
            .and_then(|p| p.entity)
            .filter(|e| self.entities.contains_key(e));
        let body = match standing {
            Some(e) => Some(e),
            None => self
                .puppet_spot_beside(owner, pup)
                .and_then(|(at, facing)| self.puppet_place(pup, at, facing)),
        };
        if let Some(e) = body {
            self.puppet_activate(pup, e);
        }
    }

    /// `npc` left the active party (or was destroyed): its active
    /// puppet leaves the roster, is saved to its snapshot, loses the flag and
    /// is despawned.
    pub(crate) fn puppet_owner_left(&mut self, npc: i32) {
        let Some(pup) = self
            .party
            .puppets
            .iter()
            .find(|(_, p)| p.owner == Some(npc) && p.active)
            .map(|(id, _)| *id)
        else {
            return;
        };
        let body = self
            .party
            .puppets
            .get(&pup)
            .and_then(|p| p.entity)
            .filter(|e| self.entities.contains_key(e));
        let snapshot = body.and_then(|e| self.player_snapshot(e)).map(Box::new);
        if let Some(p) = self.party.puppets.get_mut(&pup) {
            p.active = false;
            if snapshot.is_some() {
                p.carry = snapshot;
            }
        }
        if let Some(e) = body {
            self.destroy_entity(e);
        }
    }

    /// The module is being left: what each puppet's creature is stays in its
    /// entry. Quiet, like the bench.
    pub(crate) fn park_puppets(&mut self) {
        let live: Vec<(i32, EntityId)> = self
            .party
            .puppets
            .iter()
            .filter_map(|(id, p)| p.entity.map(|e| (*id, e)))
            .filter(|(_, e)| self.entities.contains_key(e))
            .collect();
        for (pup, e) in live {
            let carry = self.player_snapshot(e).map(Box::new);
            if let Some(p) = self.party.puppets.get_mut(&pup) {
                p.carry = carry;
                self.party.stats.puppets_parked += 1;
            }
        }
    }

    /// A module was entered: each active puppet whose creature is not
    /// here is made again from its snapshot, beside its owner when the owner
    /// is in the active party, else where the snapshot stood.
    pub(crate) fn puppets_arrive(&mut self) {
        let due: Vec<i32> = self
            .party
            .puppets
            .iter()
            .filter(|(_, p)| p.active && !p.entity.is_some_and(|e| self.entities.contains_key(&e)))
            .map(|(id, _)| *id)
            .collect();
        for pup in due {
            let Some(p) = self.party.puppets.get(&pup) else {
                continue;
            };
            let owner = p.owner.and_then(|o| self.owner_entity(o));
            let spot = owner
                .and_then(|o| self.puppet_spot_beside(o, pup))
                .or_else(|| {
                    p.carry
                        .as_deref()
                        .map(|c| (c.entity.position, c.entity.facing))
                });
            let Some((at, facing)) = spot else {
                if let Some(p) = self.party.puppets.get_mut(&pup) {
                    p.active = false;
                }
                continue;
            };
            if self.puppet_place(pup, at, facing).is_none()
                && let Some(p) = self.party.puppets.get_mut(&pup)
            {
                p.active = false;
            }
        }
    }

    /// The active puppets of a save whose party enters the module stand
    /// beside their owners, as after a module change.
    pub(crate) fn saved_puppets_enter(&mut self) {
        let active: Vec<(i32, EntityId, i32)> = self
            .party
            .puppets
            .iter()
            .filter(|(_, p)| p.active)
            .filter_map(|(id, p)| Some((*id, p.entity?, p.owner?)))
            .collect();
        for (pup, entity, owner) in active {
            if let Some(owner) = self.owner_entity(owner)
                && let Some((at, facing)) = self.puppet_spot_beside(owner, pup)
            {
                self.stand_idle(entity, at, facing);
            }
        }
    }

    /// `owner` entered or left stealth mode: its active puppet does
    /// the same.
    pub(crate) fn puppet_mirror_stealth(
        &mut self,
        owner: EntityId,
        active: bool,
        cause: StealthCause,
    ) {
        let Some(npc) = self.party.npc_of(owner) else {
            return;
        };
        let body = self
            .party
            .puppets
            .values()
            .find(|p| p.active && p.owner == Some(npc))
            .and_then(|p| p.entity)
            .filter(|e| self.entities.contains_key(e));
        if let Some(e) = body
            && self.is_stealthed(e) != active
        {
            self.set_stealth(e, active, cause);
        }
    }
}

/// What a save start sets for one puppet slot ([`World::puppet_restore_saved`]).
pub(crate) struct SavedPuppet {
    /// The slot was marked available.
    pub(crate) available: bool,
    /// The companion slot bound by `AssignedPup` (`NPC_PLAYER` for the main
    /// character).
    pub(crate) owner: Option<i32>,
    /// The `AVAILPUPn` snapshot, when the creature could be read.
    pub(crate) carry: Option<Box<MemberCarry>>,
    /// The creature standing in the slot, when the puppet is on the active
    /// roster.
    pub(crate) active: Option<EntityId>,
}

impl World {
    /// A save start: sets slot `pup` as the original saved it, without the
    /// checks, events and counters of the script routines (nothing here is a
    /// script's doing). `false` for a slot out of `0..=2`, or for an active
    /// puppet that would be a third.
    pub(crate) fn puppet_restore_saved(&mut self, pup: i32, saved: SavedPuppet) -> bool {
        if !valid_pup(pup) {
            return false;
        }
        let activate = saved.active.is_some();
        if activate && self.active_puppet_count() >= MAX_ACTIVE_PUPPETS {
            return false;
        }
        let mut entry = Puppet::new(None);
        entry.available = saved.available;
        entry.owner = saved.owner;
        entry.carry = saved.carry;
        self.party.puppets.insert(pup, entry);
        if let Some(e) = saved.active {
            self.puppet_activate(pup, e);
        }
        true
    }
}
