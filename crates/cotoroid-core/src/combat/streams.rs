// SPDX-License-Identifier: GPL-3.0-or-later

//! Which dice stream a draw belongs to (ADR-0051): the stable identities of
//! objects and the scopes built from them. `dice.rs` holds the streams.

use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::dice::{StreamDomain, stream_key, text_id};
use crate::world::World;

/// The identity of the GIT placement `index` of `module`: the same whatever
/// was spawned before it, and on every load of the module.
#[must_use]
pub(crate) fn placed_identity(module: &str, kind: EntityKind, template: &str, index: usize) -> u64 {
    stream_key(
        StreamDomain::PlacedIdentity,
        &[
            text_id(module),
            kind_id(kind),
            text_id(template),
            index as u64,
        ],
    )
}

/// The identity of the `ordinal`-th object a module made from `template`: only
/// an earlier object of the same template moves it.
#[must_use]
pub(crate) fn created_identity(module: u64, kind: EntityKind, template: &str, ordinal: u64) -> u64 {
    stream_key(
        StreamDomain::CreatedIdentity,
        &[module, kind_id(kind), text_id(template), ordinal],
    )
}

impl World {
    /// Gives `id` its identity. Nothing else about it changes.
    pub(crate) fn set_stream_identity(&mut self, id: EntityId, identity: u64) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.stream_id = identity;
        }
    }

    /// A party table slot's creature is that slot, wherever it came from.
    pub(crate) fn set_slot_stream_identity(&mut self, npc: i32, id: EntityId) {
        let slot = u64::from(npc.unsigned_abs());
        self.set_stream_identity(id, stream_key(StreamDomain::SlotIdentity, &[slot]));
    }

    /// The identity of `id`: the one it was given, or its handle where it has
    /// none (synthetic worlds, body bags, an entity already gone).
    #[must_use]
    pub(crate) fn stream_identity(&self, id: EntityId) -> u64 {
        self.entities
            .get(&id)
            .map(|e| e.stream_id)
            .filter(|v| *v != 0)
            .unwrap_or_else(|| {
                stream_key(
                    StreamDomain::HandleIdentity,
                    &[u64::from(id.index), u64::from(id.generation)],
                )
            })
    }

    /// The number of the loaded module (of no module: of the empty name).
    #[must_use]
    pub(crate) fn transit_module_id(&self) -> u64 {
        text_id(self.module_name().unwrap_or(""))
    }

    /// The scope of `domain` for an ordered pair.
    #[must_use]
    pub(crate) fn pair_scope(&self, domain: StreamDomain, a: EntityId, b: EntityId) -> u64 {
        stream_key(domain, &[self.stream_identity(a), self.stream_identity(b)])
    }

    /// Rounds `attacker` has started against `target`, ever.
    #[must_use]
    pub(crate) fn pair_rounds(&self, attacker: EntityId, target: EntityId) -> u64 {
        let scope = self.pair_scope(StreamDomain::AttackRounds, attacker, target);
        self.combat.dice.ordinal(scope)
    }

    /// Opens the next one-die event of a pair.
    pub(crate) fn open_pair_die(&mut self, domain: StreamDomain, a: EntityId, b: EntityId) {
        let scope = self.pair_scope(domain, a, b);
        self.combat.dice.open_next(scope);
    }

    /// The identity of a script object.
    fn script_object_identity(&self, object: ScriptObject) -> u64 {
        match object {
            ScriptObject::Module => stream_key(StreamDomain::ModuleObject, &[]),
            ScriptObject::Area => stream_key(StreamDomain::AreaObject, &[]),
            ScriptObject::Entity(e) => self.stream_identity(e),
        }
    }

    /// The object of the running script, if one runs.
    fn running_caller(&self) -> Option<ScriptObject> {
        self.script.as_deref()?.frames.last().map(|f| f.caller)
    }

    /// Opens the die of a saving throw of `creature`: against `versus`, else
    /// the running script's object if that is someone else, else the module.
    /// So a member's save in one fight does not move their save in another.
    pub(crate) fn open_save_die(&mut self, creature: EntityId, versus: Option<EntityId>) {
        let against = match (versus, self.running_caller()) {
            (Some(v), _) => self.stream_identity(v),
            (None, Some(ScriptObject::Entity(e))) if e == creature => self.transit_module_id(),
            (None, Some(object)) => self.script_object_identity(object),
            (None, None) => self.transit_module_id(),
        };
        let scope = stream_key(
            StreamDomain::Save,
            &[self.stream_identity(creature), against],
        );
        self.combat.dice.open_next(scope);
    }

    /// Opens the die of a Force resistance of `target` against `source`.
    pub(crate) fn open_force_resist_die(&mut self, source: Option<EntityId>, target: EntityId) {
        let against = source.map_or_else(|| self.transit_module_id(), |s| self.stream_identity(s));
        let scope = stream_key(
            StreamDomain::ForceResist,
            &[self.stream_identity(target), against],
        );
        self.combat.dice.open_next(scope);
    }

    /// Who `creature` is fighting, for the scope of its scripts: its attack's
    /// target, else whoever last acted against it; 0 out of combat. So a party
    /// member's scripts draw apart in each fight.
    fn script_opponent(&self, creature: EntityId) -> u64 {
        if !self.in_combat(creature) {
            return 0;
        }
        self.front_attack(creature)
            .map(|(_, a)| a.target)
            .or_else(|| {
                self.combat
                    .combatants
                    .get(&creature)
                    .and_then(|c| c.last_hostile_actor.or(c.last_attacker))
            })
            .map_or(0, |o| self.stream_identity(o))
    }

    /// The stream of the running script's `Random`, `dN` and talent draws: the
    /// module, the object, the script and, in a fight, the opponent. With no
    /// script running (no content path does this), the module alone.
    #[must_use]
    pub(crate) fn script_stream_scope(&self) -> u64 {
        let module = self.transit_module_id();
        let Some(state) = self.script.as_deref() else {
            return stream_key(StreamDomain::Script, &[module]);
        };
        let Some(frame) = state.frames.last() else {
            return stream_key(StreamDomain::Script, &[module]);
        };
        let opponent = match frame.caller {
            ScriptObject::Entity(e) => self.script_opponent(e),
            _ => 0,
        };
        stream_key(
            StreamDomain::Script,
            &[
                module,
                self.script_object_identity(frame.caller),
                text_id(&frame.script),
                opponent,
            ],
        )
    }

    /// The stream of `id`'s random walk.
    #[must_use]
    pub(crate) fn walk_scope(&self, id: EntityId) -> u64 {
        stream_key(StreamDomain::Walk, &[self.stream_identity(id)])
    }

    /// Scopes in use, for tools and tests: the dice's, the scripts', the
    /// variants'. What a save carries beyond the old single positions.
    #[must_use]
    pub fn dice_stream_scopes(&self) -> usize {
        self.combat.dice.scopes()
    }
}

/// A stable number for an object kind (its name).
fn kind_id(kind: EntityKind) -> u64 {
    text_id(&format!("{kind:?}"))
}
