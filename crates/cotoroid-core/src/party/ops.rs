// SPDX-License-Identifier: GPL-3.0-or-later

//! Membership, the leader, solo mode and the party view (ADR-0027
//! decisions 1 to 3). Every operation validates first and changes nothing
//! when it refuses.

use cotoroid_protocol::{
    AvailableNpcView, CommandClass, CoreEvent, EntityId, EntityKind, LeaderCause, PartyLeaveReason,
    PartyView, RejectReason, SteerStopReason,
};

use super::{MAX_NPC_ID, MAX_PARTY, NPC_PLAYER, NpcSlot, PartyState, bump};
use crate::locomotion::{Locomotion, MoveCause};
use crate::world::World;

/// Why a party operation was refused (ADR-0027 decision 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyRefusal {
    /// The NPC id is outside `0..=MAX_NPC_ID` (the player is not an NPC).
    BadNpcId,
    /// The object is not a creature of the loaded module.
    NotACreature,
    /// The creature is already a member.
    AlreadyMember,
    /// The NPC id already stands for another member.
    NpcTaken,
    /// The party holds [`MAX_PARTY`] members.
    Full,
    /// The creature is dead.
    Dead,
    /// No active member there.
    NotAMember,
}

impl World {
    /// The party table (ADR-0027).
    #[must_use]
    pub fn party(&self) -> &PartyState {
        &self.party
    }

    /// The template (lowercase) of a loaded entity, from the module view.
    pub(super) fn template_of(&self, entity: EntityId) -> Option<String> {
        self.module_view()?
            .entities
            .iter()
            .find(|d| d.id == entity)
            .and_then(|d| d.template.clone())
    }

    pub(super) fn is_creature(&self, entity: EntityId) -> bool {
        self.entities
            .get(&entity)
            .is_some_and(|e| e.kind == EntityKind::Creature)
    }

    /// Ends a follow path of `entity` (it stands where it is).
    pub(crate) fn stop_follow(&mut self, entity: EntityId) {
        if self
            .entities
            .get(&entity)
            .is_some_and(|e| e.locomotion.cause() == Some(MoveCause::Follow))
        {
            self.replace_locomotion(entity, Locomotion::Idle, None);
        }
    }

    /// `AddPartyMember(nNPC, oCreature)`: `entity` joins as NPC `npc`. The
    /// slot is made when the table has none (its template is the
    /// creature's). Refusals: [`PartyRefusal`].
    ///
    /// # Errors
    ///
    /// A [`PartyRefusal`]; the party is unchanged.
    pub fn party_add_member(&mut self, npc: i32, entity: EntityId) -> Result<(), PartyRefusal> {
        self.party_add_member_with(npc, entity, true)
    }

    /// [`Self::party_add_member`] without the experience a joining member is
    /// brought up to (ADR-0027 amendment 4): the members of a party read
    /// from an original save keep the experience and levels the save holds.
    pub(crate) fn party_add_saved_member(
        &mut self,
        npc: i32,
        entity: EntityId,
    ) -> Result<(), PartyRefusal> {
        self.party_add_member_with(npc, entity, false)
    }

    fn party_add_member_with(
        &mut self,
        npc: i32,
        entity: EntityId,
        sync_experience: bool,
    ) -> Result<(), PartyRefusal> {
        let refuse = |w: &mut Self, r: PartyRefusal| {
            bump(&mut w.party.stats.refused, super::refusal_name(r));
            Err(r)
        };
        if !(0..=MAX_NPC_ID).contains(&npc) {
            return refuse(self, PartyRefusal::BadNpcId);
        }
        if !self.is_creature(entity) {
            return refuse(self, PartyRefusal::NotACreature);
        }
        if self.control.in_party(entity) {
            return refuse(self, PartyRefusal::AlreadyMember);
        }
        if self
            .party
            .slots
            .get(&npc)
            .and_then(|s| s.entity)
            .is_some_and(|e| e != entity && self.control.in_party(e))
        {
            return refuse(self, PartyRefusal::NpcTaken);
        }
        if self.control.party().len() >= MAX_PARTY {
            return refuse(self, PartyRefusal::Full);
        }
        // A member a scene took away and that fell meanwhile comes back and gets up as any
        // fallen member does (ADR-0027 amendment 13); a stranger's body does not join.
        let returning = self.party.slots.get(&npc).and_then(|s| s.entity) == Some(entity);
        if self.is_dead(entity) && !returning {
            return refuse(self, PartyRefusal::Dead);
        }
        let template = self.template_of(entity);
        // A creature stands for one slot: an earlier slot it was removed
        // from lets go of it.
        for (n, s) in &mut self.party.slots {
            if *n != npc && s.entity == Some(entity) {
                s.entity = None;
            }
        }
        let slot = self.party.slots.entry(npc).or_insert(NpcSlot {
            template: None,
            selectable: true,
            entity: None,
            state_saved: false,
        });
        if slot.template.is_none() {
            slot.template = template;
        }
        slot.entity = Some(entity);
        // Being a member changes whose enemy it is (amendment 51), so the
        // pairs are taken before.
        let before = self.hostile_seen_pairs();
        self.control.push_member(entity);
        self.suspend_balance_of(entity, true);
        self.join_player_faction(entity);
        self.renotice_new_hostiles(&before);
        // What it carries joins the party pack (ADR-0058).
        self.pool_party_packs();
        self.party.stats.joined += 1;
        if self.party.pending_switch.is_some() {
            self.party.joined_for_switch.insert(npc);
        }
        let tick = self.tick;
        self.out.push(CoreEvent::PartyMemberJoined {
            tick,
            member: entity,
            npc,
        });
        if sync_experience {
            self.sync_joining_experience(entity);
        }
        // the puppet assigned to the member comes with it.
        self.puppet_owner_joined(npc);
        // A companion added to the party drifts.
        self.influence_drift(npc);
        Ok(())
    }

    /// A member joins the **player's faction** (ADR-0027 amendment 2). The templates of companions are neutral
    /// (faction 5 for the first two companions seen), which no hostile
    /// faction treats as an enemy and which feels 50 towards every hostile
    /// one, so a member would never be offered an enemy by the content's
    /// AI. In the community saves every member's `AVAILNPCn` creature has
    /// the player's faction id; one that has left the party keeps it, and
    /// an available NPC that never joined keeps its template's. Nothing is
    /// reset when a member leaves.
    ///
    /// Observers that already see a creature this makes hostile (or are now
    /// held hostile by one) are told again, as for a scripted faction change.
    ///
    /// (ADR-0027 amendment 44) While a companion plays in the main
    /// character's place, the faction is the main character's: the companion
    /// who plays may still have their template's.
    pub(super) fn join_player_faction(&mut self, entity: EntityId) {
        let aside = self.party.left_player.as_ref();
        let Some(player_faction) = aside
            .and_then(|c| c.entity.sheet.as_ref())
            .or_else(|| self.player().and_then(|p| self.sheet(p)))
            .map(|s| s.faction)
        else {
            return;
        };
        if self.player() == Some(entity)
            || self
                .sheet(entity)
                .is_none_or(|s| s.faction == player_faction)
        {
            return;
        }
        let before = self.hostile_seen_pairs();
        if let Some(s) = self.sheet_mut(entity) {
            s.faction = player_faction;
        }
        self.renotice_new_hostiles(&before);
    }

    /// `RemovePartyMember(nNPC)`: the member leaves the party and stays in
    /// the world, still an available NPC (ADR-0027 decision 1). If it
    /// led, the first remaining member (the player in a normal party) leads.
    ///
    /// # Errors
    ///
    /// [`PartyRefusal::NotAMember`] when the NPC id is no active member.
    pub fn party_remove_member(&mut self, npc: i32) -> Result<EntityId, PartyRefusal> {
        let Some(entity) = self
            .party
            .slots
            .get(&npc)
            .and_then(|s| s.entity)
            .filter(|e| self.control.in_party(*e))
        else {
            return Err(PartyRefusal::NotAMember);
        };
        // Out of the party a faction a script gave it counts again
        // (amendment 51).
        // The removal strips the ordinary effects the member holds (ADR-0012
        // amendment 41); what its worn items give stays.
        self.clear_ordinary_effects(entity, None);
        let before = self.hostile_seen_pairs();
        self.leave(entity, npc, PartyLeaveReason::Removed);
        self.renotice_new_hostiles(&before);
        Ok(entity)
    }

    /// `RemoveNPCFromPartyToBase(nNPC)` (KotOR II; ADR-0027 amendment 25): the NPC leaves the area and waits on the bench as
    /// they are; a member leaves the party first. Done at once: content
    /// places the same NPC aboard its ship later in the same script
    /// (`SpawnAvailableNPC`), which must make a creature and not answer with
    /// the one that goes. Whether a creature was there to go.
    pub fn party_send_to_base(&mut self, npc: i32) -> bool {
        let standing = self.party.slots.get(&npc).and_then(|s| s.entity);
        let Some(entity) = standing.filter(|e| self.entities.contains_key(e)) else {
            return false;
        };
        // One who is no member has nothing to leave.
        let _ = self.party_remove_member(npc);
        self.destroy_entity(entity);
        true
    }

    /// `RebuildPartyTable` (KotOR II): a slot with no
    /// creature in the area takes the one that has the companion's tag, and
    /// so does a puppet's. The tag is the one of the slot's template. Nobody
    /// joins, leaves, appears or goes.
    pub fn party_rebuild_table(&mut self) {
        let standing = |template: Option<&String>, entity: Option<EntityId>| {
            if entity.is_some_and(|e| self.entities.contains_key(&e)) {
                return None;
            }
            let kit = self.party.kits.get(template?)?;
            let tag = kit.carry.obj.as_ref()?.tag.to_ascii_lowercase();
            let named = self.script.as_deref()?.tags.get(&tag)?;
            named.iter().copied().find(|e| {
                self.entities
                    .get(e)
                    .is_some_and(|x| x.kind == cotoroid_protocol::EntityKind::Creature)
            })
        };
        let slots: Vec<(i32, EntityId)> = self
            .party
            .slots
            .iter()
            .filter_map(|(n, s)| Some((*n, standing(s.template.as_ref(), s.entity)?)))
            .collect();
        let puppets: Vec<(i32, EntityId)> = self
            .party
            .puppets
            .iter()
            .filter_map(|(n, p)| Some((*n, standing(p.template.as_ref(), p.entity)?)))
            .collect();
        for (npc, e) in slots {
            if let Some(s) = self.party.slots.get_mut(&npc) {
                s.entity = Some(e);
            }
        }
        for (pup, e) in puppets {
            if let Some(p) = self.party.puppets.get_mut(&pup) {
                p.entity = Some(e);
            }
        }
    }

    /// Whether the map is turned off (`DisableMap`).
    #[must_use]
    pub fn map_disabled(&self) -> bool {
        self.party.map_disabled
    }

    /// Whether `id` is the character the player made: the module's player,
    /// unless a script put a companion in their place and set them aside.
    #[must_use]
    pub fn is_player_made(&self, id: EntityId) -> bool {
        self.party.left_player.is_none() && self.module_view().is_some_and(|v| v.player == id)
    }

    /// Takes `entity` out of the party and reports it, with the change of
    /// leader it causes.
    fn leave(&mut self, entity: EntityId, npc: i32, reason: PartyLeaveReason) {
        let old_leader = self.control.leader();
        self.control.drop_member(entity);
        self.suspend_balance_of(entity, false);
        self.stop_follow(entity);
        bump(
            &mut self.party.stats.left,
            match reason {
                PartyLeaveReason::Removed => "removed",
                _ => "destroyed",
            },
        );
        let tick = self.tick;
        self.out.push(CoreEvent::PartyMemberLeft {
            tick,
            member: entity,
            npc,
            reason,
        });
        if old_leader == Some(entity) {
            self.stop_steer(entity, SteerStopReason::LeaderChanged);
            if let Some(to) = self.control.leader() {
                self.stop_follow(to);
                bump(&mut self.party.stats.leader_changes, "succession");
                self.out.push(CoreEvent::LeaderChanged {
                    tick,
                    from: Some(entity),
                    to,
                    cause: LeaderCause::Succession,
                });
            }
        }
        // the member's puppet goes with it.
        self.puppet_owner_left(npc);
    }

    /// A destroyed entity leaves the party and its table slot (called from
    /// `destroy_entity` before the control state forgets it).
    pub(crate) fn party_forget(&mut self, entity: EntityId) {
        self.puppet_forget(entity);
        // One who holds a slot stays what they are, whoever destroys the body:
        // a scene's `RemovePartyMember` and `DestroyObject` too (ADR-0027
        // amendment 11), one who lies fallen included (amendment 46). The
        // party screen has benched its own already.
        if let Some(npc) = self.party.npc_of(entity)
            && !self.party.benched.contains_key(&npc)
        {
            self.bench_member(npc, entity);
        }
        if self.control.in_party(entity) {
            let npc = self.party.npc_of(entity).unwrap_or(NPC_PLAYER);
            self.leave(entity, npc, PartyLeaveReason::Destroyed);
        }
        for slot in self.party.slots.values_mut() {
            if slot.entity == Some(entity) {
                slot.entity = None;
            }
        }
    }

    /// Why `SetLeader` for `actor` is refused, in ADR-0014 order: the actor
    /// exists, is in the party, is alive, and the context and locks allow
    /// the party class.
    pub(crate) fn validate_set_leader(&self, actor: EntityId) -> Result<(), RejectReason> {
        if !self.entities.contains_key(&actor) {
            return Err(RejectReason::UnknownEntity);
        }
        if !self.control.in_party(actor) {
            return Err(RejectReason::NotInParty);
        }
        if self.is_dead(actor) {
            return Err(RejectReason::ActorDead);
        }
        self.control.check_class(Some(CommandClass::Party))
    }

    /// Makes `entity` the leader. The old leader's steer ends
    /// (`LeaderChanged`, ADR-0015 decision 3) and the new leader stops
    /// following. `Ok(false)` when it already led.
    ///
    /// # Errors
    ///
    /// [`PartyRefusal::NotAMember`] or [`PartyRefusal::Dead`].
    pub fn party_set_leader(
        &mut self,
        entity: EntityId,
        cause: LeaderCause,
    ) -> Result<bool, PartyRefusal> {
        let name = match cause {
            LeaderCause::Command => "command",
            LeaderCause::Script => "script",
            _ => "succession",
        };
        if self.control.leader() == Some(entity) && self.control.in_party(entity) {
            return Ok(false);
        }
        if !self.control.in_party(entity) {
            bump(&mut self.party.stats.leader_refused, "not_a_member");
            return Err(PartyRefusal::NotAMember);
        }
        if self.is_dead(entity) {
            bump(&mut self.party.stats.leader_refused, "dead");
            return Err(PartyRefusal::Dead);
        }
        let from = self.control.leader();
        if let Some(old) = from {
            self.stop_steer(old, SteerStopReason::LeaderChanged);
        }
        self.control.set_leader(entity);
        self.stop_follow(entity);
        bump(&mut self.party.stats.leader_changes, name);
        let tick = self.tick;
        self.out.push(CoreEvent::LeaderChanged {
            tick,
            from,
            to: entity,
            cause,
        });
        Ok(true)
    }

    /// `SetSoloMode`: switches solo mode; reports a change.
    pub fn party_set_solo(&mut self, solo: bool) -> bool {
        if self.control.solo() == solo {
            return false;
        }
        self.control.set_solo(solo);
        self.party.stats.solo_changes += 1;
        let tick = self.tick;
        self.out.push(CoreEvent::SoloModeChanged { tick, solo });
        true
    }

    /// `AddAvailableNPCByTemplate` / `ByObject`: makes NPC `npc` available.
    /// `false` when the id is invalid or the table already has the slot.
    pub fn party_add_available(
        &mut self,
        npc: i32,
        template: Option<String>,
        entity: Option<EntityId>,
    ) -> bool {
        if !(0..=MAX_NPC_ID).contains(&npc) || self.party.slots.contains_key(&npc) {
            return false;
        }
        self.party.slots.insert(
            npc,
            NpcSlot {
                template,
                selectable: true,
                entity,
                state_saved: false,
            },
        );
        self.party.stats.npcs_added += 1;
        true
    }

    /// `RemoveAvailableNPC`: the slot goes; an active member in it leaves
    /// the party first. `false` when the table has no such slot.
    pub fn party_remove_available(&mut self, npc: i32) -> bool {
        if !self.party.slots.contains_key(&npc) {
            return false;
        }
        let _ = self.party_remove_member(npc);
        self.party.slots.remove(&npc);
        self.party.benched.remove(&npc);
        self.party.stats.npcs_removed += 1;
        true
    }

    /// Names the creature template of an existing slot that has none (a
    /// save start: a loaded script adds the NPC id by template, so the
    /// party screen can make the creature later). A slot that
    /// already has a template keeps it.
    pub(crate) fn party_name_slot_template(&mut self, npc: i32, template: &str) {
        if let Some(s) = self.party.slots.get_mut(&npc)
            && s.template.is_none()
        {
            s.template = Some(template.to_owned());
        }
    }

    /// Points a slot with no creature at the one that stands for it in the
    /// module of a save start. Nobody joins or appears.
    pub(crate) fn party_stand_for_slot(&mut self, npc: i32, entity: EntityId) {
        if let Some(s) = self.party.slots.get_mut(&npc) {
            s.entity.get_or_insert(entity);
        }
    }

    /// `SetAvailableNPCId`: points an existing slot at a creature.
    pub(crate) fn party_point_slot(&mut self, npc: i32, entity: EntityId) {
        if let Some(s) = self.party.slots.get_mut(&npc) {
            s.entity = Some(entity);
        }
        self.set_slot_stream_identity(npc, entity);
        // A companion spawned into the world drifts.
        self.influence_drift(npc);
    }

    /// `SetNPCSelectability`. `false` when the table has no such slot.
    pub fn party_set_selectable(&mut self, npc: i32, selectable: bool) -> bool {
        match self.party.slots.get_mut(&npc) {
            Some(s) => {
                s.selectable = selectable;
                true
            }
            None => false,
        }
    }

    /// Sets a creature's current hit points (tests of death and
    /// succession; content changes hit points through damage). `false`
    /// when the entity has no sheet.
    #[doc(hidden)]
    pub fn set_test_hit_points(&mut self, entity: EntityId, hit_points: i32) -> bool {
        match self.sheet_mut(entity) {
            Some(s) => {
                s.hit_points = hit_points;
                true
            }
            None => false,
        }
    }

    /// The party table as a frontend reads it (`Query::Party`).
    #[must_use]
    pub fn party_view(&self) -> PartyView {
        PartyView {
            leader: self.control.leader(),
            members: self.control.party().to_vec(),
            max_members: u32::try_from(MAX_PARTY).unwrap_or(3),
            solo: self.control.solo(),
            available: self
                .party
                .slots
                .iter()
                .map(|(npc, s)| {
                    let entity = s.entity.filter(|e| self.entities.contains_key(e));
                    AvailableNpcView {
                        npc: *npc,
                        selectable: s.selectable,
                        entity,
                        in_party: entity.is_some_and(|e| self.control.in_party(e)),
                    }
                })
                .collect(),
        }
    }

    /// `GetPartyMemberByIndex`: index 0 is the leader, then the other
    /// members in join order (ADR-0027 decision 2).
    #[must_use]
    pub fn party_member_by_index(&self, index: usize) -> Option<EntityId> {
        let leader = self.control.leader()?;
        if index == 0 {
            return Some(leader);
        }
        self.control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader)
            .nth(index - 1)
    }
}

impl World {
    /// `SaveNPCState(nNPC)`: marks the slot's state as saved. `false` when
    /// the table has no such slot. The creature's state is the world's and
    /// travels in every save; the mark is what a script asked for.
    pub fn party_save_npc_state(&mut self, npc: i32) -> bool {
        match self.party.slots.get_mut(&npc) {
            Some(s) => {
                s.state_saved = true;
                true
            }
            None => false,
        }
    }

    /// `SwitchPlayerCharacter(nNPC)`: the NPC (the player for -1) takes
    /// control now, or, while the play context is not the world (a
    /// conversation, a screen), when it is again. `false` when the
    /// NPC is not a living active member.
    pub fn party_switch_character(&mut self, npc: i32) -> bool {
        let Some(entity) = self.switch_creature(npc) else {
            return false;
        };
        // An NPC that is no member takes over as the player character, alone
        // (the Leviathan escape, ADR-0027 amendment 15); -1 gives control back.
        let member = self.control.in_party(entity);
        let back = npc == NPC_PLAYER && self.party.switched.is_some();
        if self.is_dead(entity) || (!member && !back && npc == NPC_PLAYER) {
            return false;
        }
        if matches!(
            self.control.context(),
            cotoroid_protocol::PlayContext::World
        ) {
            self.party.pending_switch = None;
            self.party.joined_for_switch.clear();
            self.switch_now(npc, entity);
        } else {
            self.party.pending_switch = Some(npc);
            self.party.joined_for_switch.clear();
        }
        true
    }

    /// [`Self::switch_target`], with what a switch does to a body that only
    /// stands in for the NPC, or the creature made from the table.
    fn switch_creature(&mut self, npc: i32) -> Option<EntityId> {
        let mut target = self.switch_target(npc);
        // (ADR-0027 amendment 35) A body the same script has just destroyed
        // is not the one to play: it goes first, as in amendment 28.
        while npc != NPC_PLAYER && target.is_some_and(|e| self.destroy_if_due(e)) {
            target = self.switch_target(npc);
        }
        let Some(e) = target else {
            let p = self.player().filter(|_| npc != NPC_PLAYER)?;
            let (at, facing) = self.entities.get(&p).map(|e| (e.position, e.facing))?;
            return self.switch_spawn(npc, at, facing);
        };
        // (amendment 35, KotOR II) A scene's stand-in, a copy of the NPC's
        // template that is not the slot's creature: the NPC of the table, as
        // they were left, takes its place.
        let stand_in = npc != NPC_PLAYER
            && self.game.traits().made_npc_gets_share
            && self.player() != Some(e)
            && self.party.npc_of(e) != Some(npc);
        let can_make = self.party.benched.contains_key(&npc)
            || self
                .party
                .slots
                .get(&npc)
                .and_then(|s| s.template.as_ref())
                .is_some_and(|t| self.party.kits.contains_key(t));
        if stand_in
            && can_make
            && let Some((at, facing)) = self.entities.get(&e).map(|x| (x.position, x.facing))
        {
            self.destroy_entity(e);
            return self.switch_spawn(npc, at, facing);
        }
        Some(e)
    }

    /// The creature `SwitchPlayerCharacter(npc)` gives control to: the original
    /// player for -1; else the NPC's slot creature when it is loaded, else a
    /// living creature of the loaded module made from the slot's template
    /// (the copy a script spawned, as the Leviathan's cells do).
    fn switch_target(&self, npc: i32) -> Option<EntityId> {
        if npc == NPC_PLAYER {
            return self
                .party
                .switched
                .as_ref()
                .map(|_| self.module_view().map(|v| v.player))
                .unwrap_or_else(|| self.player());
        }
        let slot = self.party.slots.get(&npc)?;
        if let Some(e) = slot.entity.filter(|e| self.entities.contains_key(e)) {
            return Some(e);
        }
        let template = slot
            .template
            .clone()
            .or_else(|| self.party.slot_hints.get(&npc).cloned())?;
        self.module_view()?
            .entities
            .iter()
            .chain(self.objects.descriptors.iter())
            .filter(|d| d.template.as_deref() == Some(template.as_str()))
            .map(|d| d.id)
            .find(|e| self.entities.contains_key(e) && self.is_creature(*e) && !self.is_dead(*e))
    }

    /// An NPC of the table is made at `at` to be switched to: one who stands
    /// nowhere in the module where the player character is (the Leviathan's
    /// escapee, ADR-0027 amendment 15), one with a stand-in in its place. One
    /// newly made available is raised to the party's share; one who was met
    /// before comes as they were left (amendment 35).
    fn switch_spawn(
        &mut self,
        npc: i32,
        at: cotoroid_protocol::Position,
        facing: cotoroid_protocol::Facing,
    ) -> Option<EntityId> {
        let new = !self.party.benched.contains_key(&npc);
        let made = self.spawn_slot_creature(npc, at, facing)?;
        if new {
            self.sync_made_experience(made);
        }
        Some(made)
    }

    /// Carries out a switch: a member takes the lead; an NPC that is no
    /// member becomes the player character on its own, the party kept aside;
    /// -1 after such a switch gives the party back.
    fn switch_now(&mut self, npc: i32, entity: EntityId) {
        if npc == NPC_PLAYER && self.party.switched.is_some() && self.party.left_player.is_some() {
            self.switch_back_across_modules();
            return;
        }
        if npc == NPC_PLAYER
            && let Some(s) = self.party.switched.take()
        {
            for m in &s.members {
                if self.entities.contains_key(m) && !self.control.in_party(*m) {
                    self.control.push_member(*m);
                }
            }
            if !self.control.in_party(entity) {
                self.control.push_member(entity);
            }
            self.pool_party_packs();
            let lead = s
                .leader
                .filter(|l| self.control.in_party(*l) && !self.is_dead(*l))
                .unwrap_or(entity);
            let _ = self.party_set_leader(lead, LeaderCause::Script);
            if self.control.in_party(s.entity) && !s.members.contains(&s.entity) {
                self.leave(s.entity, s.npc, PartyLeaveReason::Removed);
            }
            return;
        }
        // (ADR-0027 amendment 23, KotOR II) The main character is set aside
        // at once and the companion, member or not, becomes the player
        // creature.
        if self.game.traits().switch_sets_protagonist_aside && npc != NPC_PLAYER {
            if self.party.switched.is_none() && self.party.left_player.is_none() {
                self.switch_setting_protagonist_aside(npc, entity);
                return;
            }
            if self.party.left_player.is_some() && self.player() != Some(entity) {
                self.switch_between_companions(npc, entity);
                return;
            }
        }
        if self.control.in_party(entity) {
            let _ = self.party_set_leader(entity, LeaderCause::Script);
            return;
        }
        let members = self.control.party().to_vec();
        let leader = self.control.leader();
        if self.party.switched.is_none() {
            self.party.switched = Some(super::Switched {
                npc,
                entity,
                members: members.clone(),
                leader,
                aside: None,
            });
        } else if let Some(s) = self.party.switched.as_mut() {
            s.npc = npc;
            s.entity = entity;
        }
        // Join and lead first, so the change of leader is reported from the
        // old one; then the others step out of the roster.
        // Being a member changes whose enemy it is (amendment 51), so the
        // pairs are taken before.
        let before = self.hostile_seen_pairs();
        self.control.push_member(entity);
        self.suspend_balance_of(entity, true);
        self.join_player_faction(entity);
        self.renotice_new_hostiles(&before);
        let _ = self.party_set_leader(entity, LeaderCause::Script);
        for m in members {
            self.control.drop_member(m);
            self.stop_follow(m);
        }
    }

    /// (ADR-0027 amendment 23) A switch
    /// from the main character to a companion where the game sets the main
    /// character aside (KotOR II): the companion leads alone, the party it
    /// had is set aside as in amendment 15, the companion becomes the
    /// module's player creature and holds the party pack, and the main
    /// character is kept as a snapshot (`left_player`, with its worn items)
    /// and leaves the module.
    fn switch_setting_protagonist_aside(&mut self, npc: i32, entity: EntityId) {
        let Some(pc) = self.module_view().map(|v| v.player) else {
            return;
        };
        if pc == entity || !self.entities.contains_key(&pc) {
            return;
        }
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != pc)
            .collect();
        let leader = self.control.leader().filter(|l| *l != pc);
        if !self.control.in_party(entity) {
            self.control.push_member(entity);
        }
        let _ = self.party_set_leader(entity, LeaderCause::Script);
        for m in members.iter().copied().filter(|m| *m != entity) {
            self.control.drop_member(m);
            self.stop_follow(m);
        }
        self.control.drop_member(pc);
        self.stop_follow(pc);
        self.party.switched = Some(super::Switched {
            npc,
            entity,
            members,
            leader,
            aside: Some(pc),
        });
        // The companion is the player creature now: its slot no longer
        // points at it (as a switched character that crossed a module, am. 22),
        // and the pack is its.
        self.install_player_creature(entity);
        for slot in self.party.slots.values_mut() {
            if slot.entity == Some(entity) {
                slot.entity = None;
            }
        }
        // The main character as they stand, worn items included; their pack
        // went to the companion first.
        let Some(snapshot) = self.player_snapshot(pc) else {
            return;
        };
        self.party.left_player = Some(Box::new(snapshot));
        self.combat.cancel_reactions_for(pc);
        self.remove_quietly(pc);
        let tick = self.tick;
        self.out
            .push(CoreEvent::EntityDestroyed { tick, entity: pc });
        self.party.stats.switched_aside += 1;
    }

    /// (ADR-0027 amendment 23) A switch from one companion to another while
    /// the main character is set aside: the new one becomes the player
    /// creature and takes the pack; the old one is its NPC again.
    fn switch_between_companions(&mut self, npc: i32, entity: EntityId) {
        let Some(old) = self.player() else {
            return;
        };
        let old_npc = self.party.switched.as_ref().map(|s| s.npc);
        if let Some(s) = self.party.switched.as_mut() {
            s.npc = npc;
            s.entity = entity;
        }
        if !self.control.in_party(entity) {
            self.control.push_member(entity);
        }
        let _ = self.party_set_leader(entity, LeaderCause::Script);
        self.control.drop_member(old);
        self.stop_follow(old);
        self.install_player_creature(entity);
        self.step_down_as_player(old);
        for slot in self.party.slots.values_mut() {
            if slot.entity == Some(entity) {
                slot.entity = None;
            }
        }
        if let Some(slot) = old_npc.and_then(|n| self.party.slots.get_mut(&n))
            && slot.entity.is_none()
        {
            slot.entity = Some(old);
        }
    }

    /// (ADR-0027 amendment 39) A companion who is no longer the module's player creature is an
    /// ordinary creature again, also where they crossed a module as the player.
    fn step_down_as_player(&mut self, id: EntityId) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.kind = EntityKind::Creature;
        }
        if let Some(module) = self.module.as_mut()
            && let Some(d) = std::sync::Arc::make_mut(module)
                .view
                .entities
                .iter_mut()
                .find(|d| d.id == id)
        {
            d.kind = EntityKind::Creature;
        }
    }

    /// Where the main character set aside stood, for a script that still
    /// holds their handle (ADR-0027 amendment 36).
    pub(crate) fn aside_place(
        &self,
        id: EntityId,
    ) -> Option<(cotoroid_protocol::Position, cotoroid_protocol::Facing)> {
        let held = self.party.switched.as_ref()?.aside == Some(id);
        self.party
            .left_player
            .as_ref()
            .filter(|_| held)
            .map(|c| (c.entity.position, c.entity.facing))
    }

    /// Makes `to` the module's player creature (the view's player, which
    /// holds the party pack) and moves the pack of the one before to it.
    fn install_player_creature(&mut self, to: EntityId) {
        let Some(from) = self.module_view().map(|v| v.player) else {
            return;
        };
        if from == to {
            return;
        }
        if let Some(module) = self.module.as_mut() {
            std::sync::Arc::make_mut(module).view.player = to;
        }
        self.move_pack(from, to);
    }

    /// (ADR-0027 amendment 23) The main character
    /// put back keeps a worn item in its slot only while it can still be
    /// equipped there; one that cannot goes to the pack. **Provisional**:
    /// the research leaves open what happens to gear that no longer fits.
    fn refit_returned_gear(&mut self, pc: EntityId) {
        let worn = self.items.store.equipment(pc);
        for (slot, item) in worn {
            if self.check_equip(pc, item, slot).is_err() {
                let _ = self.unequip_item(pc, item);
                self.party.stats.gear_unfitted += 1;
            }
        }
    }

    /// (ADR-0027 amendment 22) `SwitchPlayerCharacter(-1)` after the switched
    /// character went on to another module as the player creature: the
    /// player character comes back as they were left, where that creature
    /// stands, and becomes the module's player; the switched character
    /// stands beside them again as its NPC (made from its slot, with the
    /// sheet and worn items it had), and what it carried in its pack goes to
    /// the player character.
    fn switch_back_across_modules(&mut self) {
        let (Some(s), Some(pc)) = (self.party.switched.take(), self.party.left_player.take())
        else {
            return;
        };
        let here = s.entity;
        let (at, facing) = self
            .entities
            .get(&here)
            .map(|e| (e.position, e.facing))
            .unwrap_or_default();
        let held = self.items_of(here);
        let player = self.place_carry(*pc, at, facing);
        if let Some(module) = self.module.as_mut() {
            std::sync::Arc::make_mut(module).view.player = player;
        }
        if let Some(descriptor) = self
            .module_view()
            .and_then(|v| v.entities.iter().find(|d| d.id == player))
            .cloned()
        {
            let tick = self.tick;
            self.out.push(CoreEvent::NpcSpawned {
                tick,
                entity: player,
                npc: NPC_PLAYER,
                position: at,
                facing,
                descriptor,
            });
        }
        self.control.push_member(player);
        let _ = self.party_set_leader(player, LeaderCause::Script);
        self.control.drop_member(here);
        // The pack is the party's: it goes to the player character first.
        for (id, item) in &held {
            if matches!(item.location, crate::items::ItemLocation::Inventory(_)) {
                let _ = self.transfer_item(*id, player);
            }
        }
        // (amendment 40, KotOR II) Whoever followed the companion goes back to the table with
        // them; those of the main character's own party here stay, and those a script added
        // after it asked for this switch (amendment 43).
        let to_table = self.game.traits().switch_sets_protagonist_aside;
        if to_table {
            let followers: Vec<i32> = self
                .control
                .party()
                .iter()
                .filter(|m| **m != player && !s.members.contains(m))
                .filter_map(|m| self.party.npc_of(*m))
                .filter(|npc| !self.party.joined_for_switch.contains(npc))
                .collect();
            for npc in followers {
                self.party_send_to_base(npc);
            }
        }
        // The companion goes by way of the bench with all they are and wear
        // (amendment 37): a module may have no kit of their template to make
        // them from. One no longer available just goes.
        if self.party.slots.contains_key(&s.npc) {
            self.bench_member(s.npc, here);
        }
        self.destroy_entity(here);
        let beside = crate::party::follow::offset_point(at, facing, 1_200, 0);
        // (amendment 40, KotOR II) One who was no member before waits at the table: the content
        // makes them again where it wants them.
        if (!to_table || s.members.contains(&s.entity))
            && let Some(npc) = self.spawn_slot_creature(s.npc, beside, facing)
        {
            // (ADR-0027 amendment 23) A member switched to in the module it
            // was switched in is a member again.
            if s.members.contains(&s.entity) && !self.control.in_party(npc) {
                self.control.push_member(npc);
            }
        }
        // (amendment 23) The party set aside in this module comes back (a
        // module change drops it, amendment 22).
        for m in &s.members {
            if *m != here && self.entities.contains_key(m) && !self.control.in_party(*m) {
                self.control.push_member(*m);
            }
        }
        if self.game.traits().switch_sets_protagonist_aside {
            self.refit_returned_gear(player);
        }
        self.party.stats.switched_back_across += 1;
    }

    /// `CancelPostDialogCharacterSwitch()`: drops a switch waiting for the
    /// scene to end. `false` when none waited.
    pub fn party_cancel_pending_switch(&mut self) -> bool {
        self.party.joined_for_switch.clear();
        self.party.pending_switch.take().is_some()
    }

    /// Applies a waiting switch once the play context is the world.
    pub(crate) fn apply_pending_switch(&mut self) {
        let Some(npc) = self.party.pending_switch else {
            return;
        };
        if !matches!(
            self.control.context(),
            cotoroid_protocol::PlayContext::World
        ) {
            return;
        }
        self.party.pending_switch = None;
        if let Some(e) = self.switch_target(npc).filter(|e| !self.is_dead(*e)) {
            self.switch_now(npc, e);
        }
        self.party.joined_for_switch.clear();
    }
}
