// SPDX-License-Identifier: GPL-3.0-or-later

//! Party members through a module transition (ADR-0027 decision 4, ADR-0023
//! decision 3).
//!
//! A member is a creature of the module it stands in. When the party leaves,
//! each non-player member is **taken out** of the module being left (its
//! entity, script data, perception ranges, animation table, view descriptor
//! and items; combat memory and perception sets are dropped because they
//! name creatures of the old module) and **put into** the module entered,
//! next to the player, with a new handle. The party table travels with the
//! leader, solo mode and the join order. The old module is kept without the
//! members, so going back never finds a second copy of them.
//!
//! The members' scripts come along: the module entered loads only the
//! scripts its own objects name, so the programs of the module left are
//! merged into the new engine (the ones it lacks), and a member's hook whose
//! script is still missing is dropped and counted.
//!
//! Where they arrive: the leader stands at the arrival point (ADR-0023
//! decision 5, ADR-0027 amendment 31); the others take the formation points
//! behind it ([`super::follow::formation_point`]), snapped to the walkmesh,
//! facing the same way. If the leader was a member, it stays the leader, and
//! the main character takes the place that member was given.

use std::sync::Arc;

use cotoroid_protocol::{
    CoreEvent, EntityDescriptor, EntityId, EntityKind, Facing, Position, ScriptObject,
};

use serde::{Deserialize, Serialize};

use super::follow::{FORMATION_BACK_MM, FORMATION_SIDE_MM, formation_point, offset_point};

use super::{NpcSlot, PartyState};
use crate::ai::{CreatureName, KnownTalents, Listener};
use crate::dialogue::library::DialogueLibrary;
use crate::items::{Item, ItemId, ItemLocation};
use crate::script::{Job, ObjState, ScriptEngine, animation::ModelAnimations};
use crate::world::{Entity, World, from_mm3, to_mm3};

/// The Intelligence a following member needs to open a door it walks into
/// (below 5 it does not try the door at all, neither to open nor to bash
/// it; this build has no contact bash, so both cases only fail to open).
pub(crate) const FOLLOWER_OPEN_INT: i32 = 7;

/// A party member in flight between two modules, or one who left the party
/// and is held until they join again (`benched`, ADR-0027 amendment 10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MemberCarry {
    npc: i32,
    leader: bool,
    pub(crate) entity: Entity,
    pub(crate) obj: Option<ObjState>,
    pub(crate) perceiver: Option<(i64, i64)>,
    pub(crate) animations: Option<Arc<ModelAnimations>>,
    pub(crate) descriptor: Option<EntityDescriptor>,
    /// Its items with the handles they had (`None`: a kit's items, new to the
    /// run, which get fresh handles).
    pub(crate) items: Vec<(Option<ItemId>, Item)>,
    /// The talents the creature knows (the AI's `known` table).
    pub(crate) known: Option<KnownTalents>,
    /// The name parts the creature scripts ask for.
    pub(crate) name: Option<CreatureName>,
    /// Its `OnSpawn` was queued and has not run (a member made from a kit in
    /// the tick the module changed in): the module entered runs it.
    pub(crate) spawn_pending: bool,
    /// What it listens for (`SetListening`, `SetListenPattern`).
    pub(crate) listener: Option<Listener>,
    /// Its `NPC_AISTYLE_*` and the feat of its last feat attack.
    pub(crate) npc_style: Option<i32>,
    pub(crate) last_feat: Option<i32>,
}

/// Why members are gathered around the player ([`World::gather_members`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gather {
    /// A transition into the same module.
    Arrival,
    /// A save start: members the save gives no position.
    Saved,
    /// A save start with no state for its module: the party enters it.
    SavedEntry,
}

impl MemberCarry {
    /// (ADR-0027 amendments 46 and 47) One who lies fallen is put aside, or
    /// comes back, as they get up after a fight.
    pub(super) fn stand_up(&mut self) {
        if let Some(sheet) = self.entity.sheet.as_mut().filter(|s| s.is_dead()) {
            sheet.hit_points = crate::survival::REVIVE_HIT_POINTS;
        }
    }

    /// A creature that is not in any module yet (a spawn kit, `spawn.rs`):
    /// no NPC id, not the leader.
    pub(crate) fn new_template(entity: Entity) -> Self {
        Self {
            npc: -1,
            leader: false,
            entity,
            obj: None,
            perceiver: None,
            animations: None,
            descriptor: None,
            items: Vec::new(),
            known: None,
            name: None,
            spawn_pending: false,
            listener: None,
            npc_style: None,
            last_feat: None,
        }
    }
}

/// The members a transition is carrying, with the engine of the module they
/// left (their scripts' programs) and its conversations.
#[derive(Debug, Clone)]
pub(crate) struct Arriving {
    members: Vec<MemberCarry>,
    engine: Option<Arc<ScriptEngine>>,
    dialogues: Option<Arc<DialogueLibrary>>,
}

impl World {
    /// Takes every non-player member out of this world and returns them in
    /// join order (module docs). The control state is not touched: the
    /// world is about to be kept.
    fn take_members(&mut self) -> Vec<MemberCarry> {
        let player = self.player();
        let leader = self.control.leader();
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| Some(*m) != player)
            .collect();
        let mut out = Vec::new();
        for m in members {
            let Some(carry) = self.member_carry(m, leader) else {
                continue;
            };
            out.push(carry);
            self.remove_quietly(m);
        }
        out
    }

    /// The record of `m` as it stands, leaving it in the world.
    fn member_carry(&self, m: EntityId, leader: Option<EntityId>) -> Option<MemberCarry> {
        let entity = self.entities.get(&m).cloned()?;
        {
            let npc = self.party.npc_of(m).unwrap_or(-1);
            let obj = self
                .script
                .as_ref()
                .and_then(|s| s.objects.get(&m))
                .cloned()
                .map(|mut o| {
                    // The queue stays behind, and with it any queued
                    // `SetCommandable(TRUE)` that would have ended a
                    // scene's hold: the member arrives commandable, as the
                    // player does (`transition.rs`), or it never follows
                    // again (ADR-0027 am. 19).
                    o.actions.clear();
                    o.commandable = true;
                    o
                });
            let perceiver = self
                .perception
                .perceivers
                .get(&m)
                .map(|p| (p.sight_mm, p.hearing_mm));
            let animations = self
                .script
                .as_ref()
                .and_then(|s| s.animations.get(&m))
                .cloned();
            // A creature a script made is described with the created objects,
            // not in the module view (ADR-0027 amendment 26).
            let descriptor = self.descriptor_of(m).cloned();
            let items = self
                .items_of(m)
                .into_iter()
                .map(|(i, it)| (Some(i), it))
                .collect();
            let spawn_pending = self.script.as_ref().is_some_and(|s| {
                s.queue.values().any(|j| {
                    matches!(
                        j,
                        Job::Hook { owner: ScriptObject::Entity(o), hook: cotoroid_protocol::ScriptHook::Spawn, .. } if *o == m
                    )
                })
            });
            Some(MemberCarry {
                npc,
                leader: leader == Some(m),
                entity,
                obj,
                perceiver,
                animations,
                descriptor,
                items,
                known: self.ai.known.get(&m).cloned(),
                name: self.ai.names.get(&m).cloned(),
                spawn_pending,
                listener: self.ai.listeners.get(&m).cloned(),
                npc_style: self.ai.npc_style.get(&m).copied(),
                last_feat: self.ai.last_feat.get(&m).copied(),
            })
        }
    }

    /// The record of the main character `pc` as it stands, to be put back on
    /// `SwitchPlayerCharacter(-1)` (ADR-0027 amendments 22 and 23): no NPC
    /// id, not the leader, its spawn run. The creature stays in the world.
    pub(crate) fn player_snapshot(&self, pc: EntityId) -> Option<MemberCarry> {
        let mut carry = self.member_carry(pc, None)?;
        carry.npc = super::NPC_PLAYER;
        carry.leader = false;
        carry.spawn_pending = false;
        Some(carry)
    }

    /// A member the party screen leaves out keeps what they are until they
    /// join again (ADR-0027 amendment 10): their sheet, levels, worn
    /// items and locals. Their pack is the party's, so it
    /// stays with the player. Call before the creature is destroyed.
    pub(crate) fn bench_member(&mut self, npc: i32, m: EntityId) {
        if let Some(player) = self.player() {
            let pack: Vec<ItemId> = self.items.store.inventory(m).to_vec();
            for item in pack {
                let _ = self.transfer_item(item, player);
            }
        }
        // By the factions themselves: a member still in the party is nobody's
        // enemy there (amendment 51).
        let foe = self.player().filter(|p| {
            let (Some(a), Some(b)) = (self.faction_of(m), self.faction_of(*p)) else {
                return false;
            };
            self.faction.reputation(a, b) <= crate::faction::HOSTILE_MAX
        });
        let ours = foe.and_then(|p| self.faction_of(p));
        if let Some(mut carry) = self.member_carry(m, None) {
            carry.npc = npc;
            carry.leader = false;
            carry.spawn_pending = false;
            // A scene hides the one it destroys (`EnableRendering`); the
            // creature made from this record later is drawn (ADR-0029
            // amendment 28).
            carry.entity.hidden = false;
            carry.stand_up();
            // (ADR-0027 amendment 50) No companion waits as an enemy: a scene
            // turns the one it made hostile and then destroys them.
            if let (Some(f), Some(sheet)) = (ours, carry.entity.sheet.as_mut()) {
                sheet.faction = f;
            }
            if let Some(obj) = carry.obj.as_mut() {
                obj.actions.clear();
            }
            self.party.benched.insert(npc, carry);
            self.party.stats.benched += 1;
        }
    }

    /// A companion of an original save who waits at the table (ADR-0027
    /// amendment 42): what the save holds of them, pack included, as the
    /// record the next spawn makes them from. The creature stays.
    pub(crate) fn bench_saved_companion(&mut self, npc: i32, m: EntityId) {
        if let Some(mut carry) = self.member_carry(m, None) {
            carry.npc = npc;
            carry.leader = false;
            carry.spawn_pending = false;
            self.party.benched.insert(npc, carry);
        }
    }

    /// The alignment (`GoodEvil`) of the companion in party-table slot `npc`:
    /// the creature that stands for it, else what the bench keeps. `None` for
    /// one who has never been with the party. Pure.
    #[must_use]
    pub fn companion_alignment(&self, npc: i32) -> Option<i32> {
        let standing = self.party.slots.get(&npc).and_then(|s| s.entity);
        standing
            .and_then(|e| self.sheet(e))
            .or_else(|| self.party.benched.get(&npc)?.entity.sheet.as_ref())
            .map(|s| s.good_evil)
    }

    /// What the world knows of the companion in party-table slot `npc`
    /// without its template's file, which may live in another module's
    /// archive: the creature that stands for it, else the bench, else the
    /// spawn kit of its template. The first `get` that answers wins.
    fn companion_record<T>(
        &self,
        npc: i32,
        standing: impl FnOnce(EntityId) -> Option<T>,
        kept: impl Fn(&MemberCarry) -> Option<T>,
    ) -> Option<T> {
        let slot = self.party.slots.get(&npc)?;
        // A companion switched to (`SwitchPlayerCharacter`) may stand without
        // its slot pointing at it.
        let switched = self.party.switched.as_ref().filter(|s| s.npc == npc);
        slot.entity
            .or_else(|| switched.map(|s| s.entity))
            .filter(|e| self.entities.contains_key(e))
            .and_then(standing)
            .or_else(|| kept(self.party.benched.get(&npc)?))
            .or_else(|| kept(&self.party.kits.get(slot.template.as_ref()?)?.carry))
    }

    /// The first name of the companion in party-table slot `npc`, whatever
    /// module is loaded (ADR-0027 amendment 48). `None` for an empty slot or
    /// one the world knows only by template name. Pure.
    #[must_use]
    pub fn companion_first_name(&self, npc: i32) -> Option<String> {
        let first = |name: &CreatureName| {
            self.name_parts_text(&CreatureName {
                first: name.first.clone(),
                ..CreatureName::default()
            })
        };
        self.companion_record(
            npc,
            |e| self.ai.names.get(&e).and_then(first),
            |c| c.name.as_ref().and_then(first),
        )
    }

    /// The `appearance.2da` row of the companion in party-table slot `npc`
    /// and, from what it wears on its body, the base item and texture
    /// variation; whatever module is loaded (ADR-0027 amendment 48). Pure.
    #[must_use]
    pub fn companion_body(&self, npc: i32) -> Option<(i32, Option<(i32, u8)>)> {
        let look = |i: &Item| (i.base_item, i.texture_variation.max(1));
        self.companion_record(
            npc,
            |e| {
                let worn = self
                    .item_in_slot(e, crate::items::slots::BODY)
                    .and_then(|id| self.items.store.get(id));
                Some((self.sheet(e)?.appearance, worn.map(look)))
            },
            |c| {
                let worn = c.items.iter().map(|(_, i)| i).find(|i| {
                    matches!(i.location, ItemLocation::Equipped { slot, .. }
                        if slot == crate::items::slots::BODY)
                });
                Some((c.entity.sheet.as_ref()?.appearance, worn.map(look)))
            },
        )
    }

    /// The creatures of the party table that stand in the module being left
    /// and are not members (a script's `RemovePartyMember`, one a scene spawned
    /// and never took along): the module goes, what they are stays on the bench
    /// (ADR-0027 amendment 11). Nothing is reported: the world is quiet
    /// while it hands the party on.
    fn bench_those_left_behind(&mut self) {
        let left: Vec<(i32, EntityId)> = self
            .party
            .slots
            .iter()
            .filter_map(|(npc, slot)| slot.entity.map(|e| (*npc, e)))
            .filter(|(_, e)| self.entities.contains_key(e) && !self.control.in_party(*e))
            .collect();
        let heard = self.out.len();
        for (npc, e) in left {
            self.bench_member(npc, e);
            if let Some(slot) = self.party.slots.get_mut(&npc) {
                slot.entity = None;
            }
        }
        self.out.truncate(heard);
    }

    /// What `id` holds, with the handles: the pack, then the equipped items.
    pub(crate) fn items_of(&self, id: EntityId) -> Vec<(ItemId, Item)> {
        let store = &self.items.store;
        let mut items: Vec<(ItemId, Item)> = store
            .inventory(id)
            .iter()
            .filter_map(|i| store.get(*i).map(|it| (*i, it.clone())))
            .collect();
        items.extend(
            store
                .equipment(id)
                .iter()
                .filter_map(|(_, i)| store.get(*i).map(|it| (*i, it.clone()))),
        );
        items
    }

    /// Gives `id` the tag `tag`: its script record, the tag index and its
    /// descriptor (ADR-0027 amendment 22: the player creature a switched
    /// character arrives as answers to that character's tag).
    pub(crate) fn retag(&mut self, id: EntityId, tag: &str) {
        if let Some(state) = self.script.as_deref_mut()
            && let Some(obj) = state.objects.get_mut(&id)
        {
            obj.tag = tag.to_owned();
            // Off every other tag's list, not only the one its record names: the record may be
            // another character's by now (amendment 38).
            state.tags.retain(|_, list| {
                list.retain(|e| *e != id);
                !list.is_empty()
            });
            // The main character has no tag, and is found by none.
            if !tag.is_empty() {
                let list = state.tags.entry(tag.to_ascii_lowercase()).or_default();
                if !list.contains(&id) {
                    list.push(id);
                    list.sort();
                }
            }
        }
        if let Some(module) = self.module.as_mut()
            && let Some(d) = std::sync::Arc::make_mut(module)
                .view
                .entities
                .iter_mut()
                .find(|d| d.id == id)
        {
            d.tag = (!tag.is_empty()).then(|| tag.to_owned());
        }
    }

    /// Removes an entity and everything keyed by it, without an event (it
    /// is moving to another module, not dying).
    pub(crate) fn remove_quietly(&mut self, id: EntityId) {
        self.control.forget(id);
        self.ai.known.remove(&id);
        self.ai.names.remove(&id);
        self.ai.listeners.remove(&id);
        self.ai.npc_style.remove(&id);
        self.ai.last_feat.remove(&id);
        self.entities.remove(&id);
        if let Some(state) = self.script.as_deref_mut() {
            if let Some(obj) = state.objects.remove(&id) {
                let key = obj.tag.to_ascii_lowercase();
                if let Some(list) = state.tags.get_mut(&key) {
                    list.retain(|e| *e != id);
                    if list.is_empty() {
                        state.tags.remove(&key);
                    }
                }
            }
            state.polygons.remove(&id);
            state.occupants.remove(&id);
            for inside in state.occupants.values_mut() {
                inside.remove(&id);
            }
            state.animations.remove(&id);
        }
        self.perception.perceivers.remove(&id);
        self.perception.discovered.remove(&id);
        self.combat.combatants.remove(&id);
        // Dropping the gear takes back what it gave (effect events). The
        // entity is moving to another module, so the world is quiet: nothing
        // may stay in this world's buffer, or a world kept with it could
        // not be saved (a save is made between ticks, `world_save::mid_step`).
        let heard = self.out.len();
        self.drop_items_of(id);
        self.out.truncate(heard);
    }

    /// The party side of `carry_from` (called with the world just built or
    /// restored as `self` and the world being left as `old`): the table
    /// and solo mode travel, the members are taken out of `old` and wait
    /// for [`World::arrive_party`].
    pub(crate) fn receive_party(&mut self, old: &mut World) {
        // `DisableHealthRegen` holds until a script ends it, wherever the
        // party goes (its comment in `nwscript.nss`; `PT_DISABLEREGEN`).
        self.survival.health_regen_disabled = old.survival.health_regen_disabled;
        // The duel conditions and the last violation are the party table's;
        // the transit switch stays with its area.
        if let (Some(new), Some(old)) = (self.script.as_deref_mut(), old.script.as_deref()) {
            new.rules.forfeit_flags = old.rules.forfeit_flags;
            new.rules.last_violation = old.rules.last_violation;
        }
        let resident = std::mem::take(&mut self.party);
        old.bench_those_left_behind();
        old.park_puppets();
        let members = old.take_members();
        // Their items are made from templates the module entered may not
        // have read (items/carry.rs). The bench and the spawn kits travel
        // with the table, so their items' templates go too: a companion who
        // waited on the bench through a module change came back with items
        // named by their base item (Mission's armour
        // was shown as its base item's name at the upgrade bench).
        let benched = old.party.benched.values().flat_map(|c| c.items.iter());
        let kits = old.party.kits.values().flat_map(|k| k.carry.items.iter());
        let parked = old
            .party
            .puppets
            .values()
            .filter_map(|p| p.carry.as_deref())
            .flat_map(|c| c.items.iter());
        self.adopt_templates_of(
            old,
            members
                .iter()
                .flat_map(|m| m.items.iter())
                .chain(benched)
                .chain(kits)
                .chain(parked)
                .map(|(_, i)| i),
        );
        let mut table = old.party.clone();
        // (ADR-0027 amendment 22) A character a script switched to arrives as
        // the module's player creature. The player character it stood in for
        // stays behind, so what they are is kept for the switch back; the
        // party set aside at the switch stays behind too.
        if let Some(s) = table.switched.as_mut() {
            if table.left_player.is_none()
                && let Some(pc) = old
                    .module_view()
                    .map(|v| v.player)
                    .filter(|pc| *pc != s.entity && old.entities.contains_key(pc))
                && let Some(carry) = old.player_snapshot(pc)
            {
                table.left_player = Some(Box::new(carry));
            }
            if let Some(arrived) = self.module_view().map(|v| v.player) {
                s.entity = arrived;
            }
            s.members.clear();
            s.leader = None;
            s.aside = None;
        }
        // The bench travels with the table; the module left forgets it.
        old.party.benched.clear();
        table.arriving = None;
        // An open party selection screen does not travel (ADR-0027
        // amendment 1); the spawn kits do, the module entered winning where
        // both have a template.
        table.screen = None;
        table.exit_pending = None;
        table.kits.extend(
            resident
                .kits
                .iter()
                .map(|(name, kit)| (name.clone(), kit.clone())),
        );
        for slot in table.slots.values_mut() {
            slot.entity = None;
        }
        for p in table.puppets.values_mut() {
            p.entity = None;
        }
        // Creatures of the module entered that stand for a table slot keep
        // the pointer (a restored module's resident companions).
        for (npc, s) in &resident.slots {
            if let Some(e) = s.entity
                && self.entities.contains_key(&e)
                && let Some(t) = table.slots.get_mut(npc)
            {
                t.entity = Some(e);
            }
        }
        for (pup, p) in &resident.puppets {
            if let Some(e) = p.entity
                && self.entities.contains_key(&e)
                && let Some(t) = table.puppets.get_mut(pup)
            {
                t.entity = Some(e);
            }
        }
        self.control.set_solo(old.control.solo());
        // Someone on the bench with no spawn kit (they joined as a creature
        // that stood in the world) brings their scripts and conversation too
        // (amendment 27): nothing else would when they are put into the world
        // here.
        let bench_travels = table.benched.keys().any(|npc| {
            let template = table.slots.get(npc).and_then(|s| s.template.as_ref());
            !template.is_some_and(|t| table.kits.contains_key(t))
        });
        table.arriving = (!members.is_empty() || bench_travels).then(|| Arriving {
            members,
            engine: old.script.as_deref().map(|s| s.engine.clone()),
            dialogues: old.script.as_deref().map(|s| s.dialogues.clone()),
        });
        self.party = table;
    }

    /// Adds a view descriptor to the loaded module (a member that arrived).
    fn push_descriptor(&mut self, descriptor: EntityDescriptor) {
        if let Some(module) = self.module.as_mut() {
            Arc::make_mut(module).view.entities.push(descriptor);
        }
    }

    /// The party arrives with the player (called by the transition phase
    /// once the player is placed): carried members are put into the world
    /// around the player; members already in this world (the same module
    /// again) gather around the player.
    pub(crate) fn arrive_party(&mut self) {
        let Some(player) = self.player() else {
            return;
        };
        let Some((anchor, facing)) = self.placement(player) else {
            return;
        };
        match self.party.arriving.take() {
            Some(arriving) => self.admit_members(arriving, anchor, facing),
            None => {
                let members: Vec<EntityId> = self
                    .control
                    .party()
                    .iter()
                    .copied()
                    .filter(|m| *m != player)
                    .collect();
                self.gather_members(&members, Gather::Arrival);
                self.pool_party_packs();
            }
        }
        self.leader_takes_the_arrival_point(player, anchor, facing);
        // active puppets come back beside their owners.
        self.puppets_arrive();
    }

    /// (Amendment 31) The party member under direct
    /// control arrives at the arrival point. With a companion leading, the
    /// two change places. The leader enters the polygons at the arrival
    /// point at placement, and the main character with it where the escort
    /// of amendment 32 applies. What the main character's own place in the
    /// formation lies in it enters as any follower does: in a game whose
    /// followers enter at arrival (ADR-0012 amendment 40), else not at all.
    fn leader_takes_the_arrival_point(
        &mut self,
        player: EntityId,
        anchor: Position,
        facing: Facing,
    ) {
        let Some(leader) = self.control.leader().filter(|l| *l != player) else {
            return;
        };
        let Some((place, _)) = self.placement(leader) else {
            return;
        };
        let arrival = self.place_arriving(leader, anchor, facing);
        let place = self.place_arriving(player, place, facing);
        if let (Some(arrival), Some(place)) = (arrival, place)
            && !self.game.traits().followers_enter_at_arrival
        {
            self.settle_member_in_polygons(player, place);
            self.unsettle_where(player, arrival);
        }
    }

    /// `member` stops counting as inside the polygons that contain `at`,
    /// apart from those that lead to another module, so that it can enter
    /// them with the leader (amendment 32).
    fn unsettle_where(&mut self, member: EntityId, at: Position) {
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let c = |v: i64| i32::try_from(v).unwrap_or(0);
        let point = crate::geometry::Point2::new(c(at.x_mm), c(at.y_mm));
        for (trigger, polygon) in &state.polygons {
            let link = self.transit.links.get(trigger);
            if crate::geometry::polygon_contains(polygon, point)
                && !link.is_some_and(crate::transition::Link::leaves)
                && let Some(inside) = state.occupants.get_mut(trigger)
            {
                inside.remove(&member);
            }
        }
    }

    /// A follower an arrival stands at `at`: in a game whose followers enter
    /// at arrival it enters the polygons there on the first trigger phase,
    /// after the leader (ADR-0012 amendment 40); otherwise it counts as
    /// inside them and enters only by walking in (amendment 13).
    fn follower_arrives_in_polygons(&mut self, member: EntityId, at: Position) {
        if self.game.traits().followers_enter_at_arrival {
            self.arrive_in_polygons(member, at);
        } else {
            self.settle_member_in_polygons(member, at);
        }
    }

    /// Stands `members` at the formation points behind the player, facing
    /// its way, idle (a transition into the same module, a save start).
    /// After an arrival each is placed as a follower
    /// (`follower_arrives_in_polygons`); members of a save stand where they
    /// are inside.
    pub(crate) fn gather_members(&mut self, members: &[EntityId], how: Gather) {
        let Some(player) = self.player() else {
            return;
        };
        let Some((anchor, facing)) = self.placement(player) else {
            return;
        };
        let mut used: Vec<Position> = Vec::new();
        for (k, m) in members.iter().copied().enumerate() {
            let reachable = how == Gather::SavedEntry;
            let at = self.formation_spot(anchor, facing, k, &used, reachable);
            used.push(at);
            self.stop_follow(m);
            self.stand_idle(m, at, facing);
            if how == Gather::Arrival {
                self.follower_arrives_in_polygons(m, at);
            } else {
                self.settle_member_in_polygons(m, at);
            }
        }
        // Whoever leads stands at the entry point, as after a module change
        // (amendment 31).
        if how == Gather::SavedEntry
            && let Some(leader) = self.control.leader().filter(|l| members.contains(l))
            && let Some((place, _)) = self.placement(leader)
        {
            for (who, at) in [(leader, anchor), (player, place)] {
                self.stand_idle(who, at, facing);
                self.settle_member_in_polygons(who, at);
            }
        }
    }

    /// `id` stands idle at `at`, with no walk and no event.
    pub(super) fn stand_idle(&mut self, id: EntityId, at: Position, facing: Facing) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.position = at;
            e.facing = facing;
            e.locomotion = crate::locomotion::Locomotion::Idle;
            e.arrived = None;
        }
    }

    /// A member stood at `at` counts as inside the polygons there and of no
    /// other: restoring is not arriving (ADR-0012 amendment 8), and in KotOR
    /// II neither is a follower's arrival (amendment 40).
    fn settle_member_in_polygons(&mut self, member: EntityId, at: Position) {
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let c = |v: i64| i32::try_from(v).unwrap_or(0);
        let point = crate::geometry::Point2::new(c(at.x_mm), c(at.y_mm));
        for (trigger, polygon) in &state.polygons {
            let occupants = state.occupants.entry(*trigger).or_default();
            if crate::geometry::polygon_contains(polygon, point) {
                occupants.insert(member);
            } else {
                occupants.remove(&member);
            }
        }
    }

    /// A follower whose walk to the leader gave up against a door no follower
    /// can open (it was placed or left on the far side, such as the party
    /// that arrives in front of the garage elevator of Taris) joins the
    /// leader at a formation spot it can reach (ADR-0015 amendment 8).
    #[doc(hidden)]
    pub fn rejoin_leader(&mut self, member: EntityId) {
        let Some(leader) = self.control.leader() else {
            return;
        };
        if leader == member || !self.control.party().contains(&member) || self.is_dead(member) {
            return;
        }
        let Some((anchor, facing)) = self.placement(leader) else {
            return;
        };
        let others: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != leader)
            .collect();
        let k = others.iter().position(|m| *m == member).unwrap_or(0);
        let used: Vec<Position> = others
            .iter()
            .filter(|m| **m != member)
            .filter_map(|m| self.entities.get(m).map(|e| e.position))
            .collect();
        let at = self.formation_spot(anchor, facing, k, &used, true);
        let tick = self.tick;
        let Some(e) = self.entities.get_mut(&member) else {
            return;
        };
        let from = e.position;
        e.position = at;
        e.locomotion = crate::locomotion::Locomotion::Idle;
        self.blocking.stats.party_rejoins += 1;
        self.out.push(CoreEvent::EntityMoved {
            tick,
            entity: member,
            from,
            to: at,
        });
    }

    /// Puts `id` at `at` with no walk, no event and no other change (tests
    /// that need a member where arrival placement never puts one).
    #[doc(hidden)]
    pub fn test_set_position(&mut self, id: EntityId, at: Position) -> bool {
        let Some(e) = self.entities.get_mut(&id) else {
            return false;
        };
        e.position = at;
        e.locomotion = crate::locomotion::Locomotion::Idle;
        true
    }

    /// Whether a following party member's Intelligence keeps it from opening
    /// a door it walks into (ADR-0015 amendment 36): a follower below
    /// [`FOLLOWER_OPEN_INT`] does not open one. Only a member other than the
    /// controlled leader is held to it; the effective score counts.
    pub(crate) fn follower_cannot_open_doors(&self, mover: EntityId) -> bool {
        self.control.in_party(mover)
            && self.control.leader() != Some(mover)
            && self
                .derived(mover)
                .is_some_and(|d| d.values.abilities.int < FOLLOWER_OPEN_INT)
    }

    /// Whether the blocker `by` of kind `kind` stops a following member for
    /// good: a door that is a transition or a link, static or locked (a plain
    /// unlocked closed door is opened by whoever walks into it,
    /// `auto_open_door`).
    pub(crate) fn holds_followers(&self, by: EntityId, kind: crate::blocking::BlockerKind) -> bool {
        if kind != crate::blocking::BlockerKind::Door {
            return false;
        }
        let plain = self.entities.get(&by).is_some_and(|e| {
            e.interact
                .as_deref()
                .is_some_and(|i| !i.is_static && !i.transition && !i.linked_to)
        });
        !plain || self.is_locked(by)
    }

    /// Where member `k` stands around `anchor`: its formation point
    /// ([`formation_point`]) when that is on the walkable mesh and clear of
    /// the anchor and of the `used` spots; otherwise the first clear
    /// walkable point on the rings in front of, beside and behind the
    /// anchor; the anchor itself when there is none. Without a
    /// walkmesh the formation point is used as it is.
    pub(crate) fn formation_spot(
        &self,
        anchor: Position,
        facing: Facing,
        k: usize,
        used: &[Position],
        reachable: bool,
    ) -> Position {
        /// Spots closer than this to another are not clear.
        const CLEAR_MM: i64 = 700;
        let clear = |p: Position| {
            std::iter::once(anchor)
                .chain(used.iter().copied())
                .all(|q| {
                    let dx = i128::from(p.x_mm - q.x_mm);
                    let dy = i128::from(p.y_mm - q.y_mm);
                    dx * dx + dy * dy >= i128::from(CLEAR_MM) * i128::from(CLEAR_MM)
                })
        };
        let first = formation_point(anchor, facing, k);
        let Some(mesh) = self.walkmesh() else {
            return first;
        };
        // With `reachable` (a follower that rejoins, or a member arriving
        // from another module), a spot on the far side of a door that no
        // follower can open (a transition door such as the elevator of the
        // garage, a static or a locked door) from the anchor is not a spot
        // (ADR-0015 amendments 8 and 17), nor one through the doorway of an
        // exit that stands open (ADR-0023 amendment 15). A plain closed door is no
        // obstacle (a follower opens it), nor is a placeable (a follower
        // walks round it). Bodies are not tested: the probe mover has no
        // radius.
        let probe = cotoroid_protocol::EntityId::new(u32::MAX, 0);
        let snap = |p: Position| {
            mesh.snap(to_mm3(p)).map(from_mm3).filter(|s| {
                clear(*s)
                    && (!reachable
                        || self
                            .step_blocked_by(probe, anchor, *s)
                            .is_none_or(|(by, kind)| !self.holds_followers(by, kind))
                            && !self.exit_door_between(anchor, *s))
            })
        };
        if let Some(p) = snap(first) {
            return p;
        }
        let side: i64 = if k.is_multiple_of(2) { -1 } else { 1 };
        for back in [
            FORMATION_BACK_MM,
            FORMATION_BACK_MM / 2,
            0,
            -FORMATION_BACK_MM / 2,
            -FORMATION_BACK_MM,
        ] {
            for right in [1, -1, 2, -2].map(|f| f * side * FORMATION_SIDE_MM) {
                if let Some(p) = snap(offset_point(anchor, facing, back, right)) {
                    return p;
                }
            }
        }
        // Still none: the nearest usable point within the game's follower
        // search of the formation point (ADR-0012 amendment 42), else the
        // anchor.
        Self::nearest_usable(first, self.game.traits().arrival_search_mm.1, snap).unwrap_or(anchor)
    }

    fn admit_members(&mut self, arriving: Arriving, anchor: Position, facing: Facing) {
        let Arriving {
            members,
            engine,
            dialogues,
        } = arriving;
        // The members' programs.
        if let (Some(old), Some(state)) = (engine.as_deref(), self.script.as_deref_mut()) {
            let added = Arc::make_mut(&mut state.engine).merge_programs(old);
            self.party.stats.programs_carried += added as u64;
        }
        // Their own conversations: the module entered may name none.
        if let (Some(from), Some(state)) = (dialogues.as_deref(), self.script.as_deref_mut()) {
            let engine = state.engine.clone();
            let library = Arc::make_mut(&mut state.dialogues);
            for name in members
                .iter()
                .chain(self.party.benched.values())
                .filter_map(|m| m.obj.as_ref()?.conversation.as_deref())
            {
                library.adopt_closure(from, name, &|s| engine.program(s).cloned());
            }
        }
        let mut used: Vec<Position> = Vec::new();
        for (k, carry) in members.into_iter().enumerate() {
            let at = self.formation_spot(anchor, facing, k, &used, true);
            used.push(at);
            let leader_flag = carry.leader;
            let npc = carry.npc;
            let id = self.place_carry(carry, at, facing);
            self.follower_arrives_in_polygons(id, at);
            self.control.push_member(id);
            // A faction a script gave a member ends with the area
            // (amendment 51).
            self.join_player_faction(id);
            if leader_flag {
                self.control.set_leader(id);
            }
            let slot = self.party.slots.entry(npc).or_insert(NpcSlot {
                template: None,
                selectable: true,
                entity: None,
                state_saved: false,
            });
            slot.entity = Some(id);
            self.party.stats.carried += 1;
            self.party.stats.arrived += 1;
        }
        // A pack a member carried in (a run made before ADR-0058, a bench)
        // joins the party pack.
        self.pool_party_packs();
    }

    /// Puts a creature that is in no module into this one at `at`, with a
    /// new handle: its entity, script data (hooks whose program is not
    /// loaded are dropped and counted), perception, animation table, items
    /// and view descriptor (added to the module view). Nothing about the
    /// party changes; the caller joins it if it should.
    pub(crate) fn place_carry(
        &mut self,
        carry: MemberCarry,
        at: Position,
        facing: Facing,
    ) -> EntityId {
        let id = self.spawn(
            EntityKind::Creature,
            at,
            facing,
            carry.entity.speed_mm_per_tick,
            None,
        );
        let mut entity = carry.entity;
        if let Some(sheet) = entity.sheet.as_mut() {
            // A party member is not balanced.
            sheet.pending_balance = None;
            sheet.settle_template_vitality(self.rules.as_deref());
        }
        entity.position = at;
        entity.facing = facing;
        entity.locomotion = crate::locomotion::Locomotion::Idle;
        entity.arrived = None;
        self.entities.insert(id, entity);
        self.settle_template_current(id);

        let now = self.now();
        let mut dropped = 0_u64;
        let beat_period = self.heartbeat_period(ScriptObject::Entity(id), now);
        if let Some(state) = self.script.as_deref_mut() {
            let mut obj = carry.obj.unwrap_or_default();
            let missing: Vec<_> = obj
                .hooks
                .iter()
                .filter(|(_, script)| state.engine.program(script).is_none())
                .map(|(hook, _)| *hook)
                .collect();
            for hook in missing {
                obj.hooks.remove(&hook);
                dropped += 1;
            }
            let beats = obj
                .hooks
                .contains_key(&cotoroid_protocol::ScriptHook::Heartbeat);
            let spawns = carry.spawn_pending
                && obj
                    .hooks
                    .contains_key(&cotoroid_protocol::ScriptHook::Spawn);
            state
                .tags
                .entry(obj.tag.to_ascii_lowercase())
                .or_default()
                .push(id);
            state.objects.insert(id, obj);
            if let Some(a) = carry.animations {
                state.animations.insert(id, a);
            }
            if spawns {
                state.push(
                    now.saturating_add(1),
                    Job::Hook {
                        owner: ScriptObject::Entity(id),
                        hook: cotoroid_protocol::ScriptHook::Spawn,
                        data: crate::script::EventData::default(),
                    },
                );
            }
            if beats {
                state.push(
                    now.saturating_add(beat_period),
                    Job::Heartbeat {
                        owner: ScriptObject::Entity(id),
                    },
                );
            }
        }
        self.party.stats.hooks_dropped += dropped;
        if let Some((sight, hearing)) = carry.perceiver {
            self.set_perceiver(id, sight, hearing);
        }
        if let Some(known) = carry.known {
            self.set_known_talents(id, known);
        }
        if let Some(name) = carry.name {
            self.set_creature_name(id, name);
        }
        if let Some(listener) = carry.listener {
            self.ai.listeners.insert(id, listener);
        }
        if let Some(style) = carry.npc_style {
            self.ai.npc_style.insert(id, style);
        }
        if let Some(feat) = carry.last_feat {
            self.ai.last_feat.insert(id, feat);
        }
        for (kept, mut item) in carry.items {
            item.location = match item.location {
                ItemLocation::Equipped { slot, .. } => ItemLocation::Equipped { owner: id, slot },
                ItemLocation::Inventory(_) => ItemLocation::Inventory(id),
            };
            match kept {
                // A member of the party keeps the handles of its items
                // (ADR-0025 amendment 3).
                Some(handle) => {
                    self.insert_carried_item(handle, item);
                }
                None => {
                    self.items.store.insert(item);
                }
            }
        }
        // The equipment gives its properties again in this world (a member's
        // effects do not travel).
        self.apply_equipped_properties(id);
        let descriptor = carry.descriptor.map_or(
            EntityDescriptor {
                id,
                kind: EntityKind::Creature,
                tag: None,
                template: None,
                model: None,
                head: None,
                git_index: None,
                sound_audio: None,
            },
            |mut d| {
                d.id = id;
                d.git_index = None;
                d
            },
        );
        self.push_descriptor(descriptor);
        id
    }
}

impl PartyState {
    /// Whether members are waiting to be placed (tests).
    #[must_use]
    pub fn members_in_flight(&self) -> usize {
        self.arriving.as_ref().map_or(0, |a| a.members.len())
    }
}
