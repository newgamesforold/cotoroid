// SPDX-License-Identifier: GPL-3.0-or-later

//! Creatures made from a template at run time: the spawn kits (ADR-0027
//! amendment 1).
//!
//! The party table names an available NPC by **creature template**
//! (`AddAvailableNPCByTemplate`), and the party selection screen makes the
//! creature when the NPC is picked. The world holds no resource stack, so the
//! creature is built **at module load**, while the stack is open, for every
//! template the loaded scripts name by a string constant at an
//! `AddAvailableNPCByTemplate` call site (the same scan `CreateItemOnObject`
//! templates get, `items/load.rs`). The result is a [`Kit`]: the creature as
//! the loader would have built it from a GIT instance with no instance
//! fields (entity, sheet, interaction data, perception ranges, known
//! talents, name, items, script hooks and locals, animation table, view
//! descriptor) plus the programs its hooks run. The builder is
//! `module/party_kits.rs`.
//!
//! Spawning a kit is then pure world work: [`World::spawn_from_kit`] puts the
//! creature into the module with a new handle (the member code of a module
//! transition does the same for a carried member, `carry.rs`) and queues its
//! `OnSpawn` hook and its first heartbeat. A template no script names by a
//! constant has no kit and cannot be spawned (counted, never faked).
//!
//! Nothing here names a template, tag or module of the game.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Facing, Position, ScriptHook, ScriptObject,
};

use super::carry::MemberCarry;
use crate::dialogue::library::DialogueLibrary;
use crate::script::{EventData, Job};
use crate::world::World;

/// A creature ready to be put into the world (module docs).
#[derive(Debug, Clone)]
pub(crate) struct Kit {
    /// The creature, as a member carried from another module would be.
    pub(crate) carry: MemberCarry,
    /// The programs the creature's hooks and conversations run, by
    /// (lowercase) resref.
    pub(crate) programs: BTreeMap<String, Arc<Program>>,
    /// The creature's own conversation and those its scripts name.
    pub(crate) dialogues: DialogueLibrary,
}

/// Why a spawn did not happen (counted by name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnRefusal {
    /// No kit was built for the template (no script names it by a
    /// constant, or its template did not load).
    NoKit,
    /// The world has no script state to put the creature's scripts in.
    NoScripts,
}

/// A stable snake-case name of a refusal (counters, CLI).
#[must_use]
pub const fn spawn_refusal_name(r: SpawnRefusal) -> &'static str {
    match r {
        SpawnRefusal::NoKit => "no_kit",
        SpawnRefusal::NoScripts => "no_scripts",
    }
}

impl World {
    /// Whether a spawn kit exists for `template` (lowercase).
    #[must_use]
    pub fn has_spawn_kit(&self, template: &str) -> bool {
        self.party.kits.contains_key(template)
    }

    /// The templates a spawn kit exists for, sorted.
    pub fn spawn_kit_templates(&self) -> impl Iterator<Item = &str> {
        self.party.kits.keys().map(String::as_str)
    }

    /// Makes a creature from `template`'s kit at `at`, facing `facing`, and
    /// returns its handle. The creature is in no party and has no table
    /// slot; the caller joins it. Its programs are merged into the engine,
    /// its `OnSpawn` hook runs on the next tick and its heartbeat starts one
    /// period later.
    ///
    /// # Errors
    ///
    /// [`SpawnRefusal`]; nothing changed.
    pub fn spawn_from_kit(
        &mut self,
        template: &str,
        at: Position,
        facing: Facing,
    ) -> Result<EntityId, SpawnRefusal> {
        let refuse = |w: &mut Self, r: SpawnRefusal| {
            *w.party
                .stats
                .spawn_refused
                .entry(spawn_refusal_name(r).to_owned())
                .or_insert(0) += 1;
            Err(r)
        };
        let Some(kit) = self.party.kits.get(template).cloned() else {
            return refuse(self, SpawnRefusal::NoKit);
        };
        let Some(state) = self.script.as_deref_mut() else {
            return refuse(self, SpawnRefusal::NoScripts);
        };
        let engine = Arc::make_mut(&mut state.engine);
        for (name, program) in &kit.programs {
            if engine.add_program(name, program.clone()) {
                self.party.stats.programs_carried += 1;
            }
        }
        Arc::make_mut(&mut state.dialogues).adopt_all(&kit.dialogues);
        let id = self.place_carry(kit.carry.clone(), at, facing);
        self.set_stream_identity(
            id,
            crate::combat::dice::stream_key(
                crate::combat::dice::StreamDomain::KitIdentity,
                &[crate::combat::dice::text_id(template)],
            ),
        );
        let now = self.now();
        if let Some(state) = self.script.as_deref_mut()
            && state
                .objects
                .get(&id)
                .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Spawn))
        {
            state.push(
                now.saturating_add(1),
                Job::Hook {
                    owner: ScriptObject::Entity(id),
                    hook: ScriptHook::Spawn,
                    data: EventData::default(),
                },
            );
        }
        self.party.stats.spawned += 1;
        Ok(id)
    }
}

impl World {
    /// Makes the creature of table slot `npc` from its template's kit at
    /// `at`, points the slot at it and reports it ([`CoreEvent::NpcSpawned`]).
    /// `None` (counted) when the slot has no template or no kit exists. The
    /// creature does not join the party.
    pub(crate) fn spawn_slot_creature(
        &mut self,
        npc: i32,
        at: Position,
        facing: Facing,
    ) -> Option<EntityId> {
        let template = self.party.slots.get(&npc).and_then(|s| s.template.clone());
        let id = if let Some(mut carry) = self.party.benched.remove(&npc) {
            // One who left the party comes back as they left, and one who was played
            // is no longer the player creature (amendment 39).
            carry.entity.kind = EntityKind::Creature;
            if let Some(d) = carry.descriptor.as_mut() {
                d.kind = EntityKind::Creature;
            }
            self.adopt_kit_content(template.as_deref());
            self.party.stats.benched_returned += 1;
            self.place_carry(carry, at, facing)
        } else {
            let Some(template) = template else {
                *self
                    .party
                    .stats
                    .spawn_refused
                    .entry("no_template".to_owned())
                    .or_insert(0) += 1;
                return None;
            };
            self.spawn_from_kit(&template, at, facing).ok()?
        };
        self.party_point_slot(npc, id);
        let descriptor = self
            .module_view()
            .and_then(|v| v.entities.iter().find(|d| d.id == id))
            .cloned()?;
        let tick = self.tick;
        self.out.push(CoreEvent::NpcSpawned {
            tick,
            entity: id,
            npc,
            position: at,
            facing,
            descriptor,
        });
        Some(id)
    }
}

impl World {
    /// The programs and conversations of `template`'s kit, if it has one
    /// (a creature coming back from the bench into a module that has not
    /// loaded them).
    pub(super) fn adopt_kit_content(&mut self, template: Option<&str>) {
        let Some(kit) = template.and_then(|t| self.party.kits.get(t)).cloned() else {
            return;
        };
        let Some(state) = self.script.as_deref_mut() else {
            return;
        };
        let engine = Arc::make_mut(&mut state.engine);
        for (name, program) in &kit.programs {
            if engine.add_program(name, program.clone()) {
                self.party.stats.programs_carried += 1;
            }
        }
        Arc::make_mut(&mut state.dialogues).adopt_all(&kit.dialogues);
    }
}

/// A carry for a creature that is in no module (the kit builder in
/// `module/party_kits.rs`).
pub(crate) fn new_carry(entity: crate::world::Entity) -> MemberCarry {
    MemberCarry::new_template(entity)
}
