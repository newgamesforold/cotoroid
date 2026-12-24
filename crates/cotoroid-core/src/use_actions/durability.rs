// SPDX-License-Identifier: GPL-3.0-or-later

//! Hit points, hardness and destruction of doors and placeables
//! (ADR-0030 decision 3, the `Bash` of ADR-0022's attack on an object).
//!
//! # What content says ([`Durability`])
//!
//! `HP` (maximum), `CurrentHP` and `Hardness` of a UTD or UTP (instance
//! first, then template). An object with neither hit-point field has none
//! to take and cannot be bashed. The current hit points are the saved
//! state; a door whose `CurrentHP` is above its `HP` keeps the larger as its
//! maximum.
//!
//! # Damage ([`World::damage_object`])
//!
//! A hit on a door or placeable that has durability does `damage - hardness`
//! (at least 0; the NWN rule, : the references read `Hardness` and
//! never apply it). One hit with a weapon carrying the
//! door-cutting property (`ITEM_PROPERTY_DOORCUTTING`, declared by the
//! profile's `nwscript.nss`; KotOR II's plasma torch) takes every hit point of
//! a door or placeable, whatever its hardness. In
//! KotOR II a hit with any lightsaber (`GameTraits::lightsabers_cut_doors`)
//! ignores a door's hardness (**provisional**). A profile that does
//! not declare the constant has no weapon with the property. An object marked
//! `Min1HP` keeps one hit point and is never destroyed (`prevented: MinOneHp`). A plot object (the script state's `Plot` flag) takes
//! nothing (`prevented: Plot`, the creature rule of ADR-0022 decision 6).
//! [`CoreEvent::Damaged`] reports the hit with the hit points left; a hit
//! that leaves hit points queues the object's `OnDamaged`.
//!
//! # Destruction
//!
//! At 0 hit points the object is **destroyed**: [`CoreEvent::Died`] (cause
//! `Damage`) and its `OnDeath` queued.
//!
//! A **placeable** has its lock open ([`CoreEvent::LockChanged`]) and its
//! open state set, so a bashed container can be taken from. It stays in the
//! world (the frontend plays a placeable's `die` clip and rests it in
//! `dead`, except a container, which rests open: the footlocker and box
//! models' `dead` sinks them below the floor); a destroyed object cannot be
//! bashed again, and a destroyed placeable with no inventory offers no action
//! at all (`NotUseable`). The content's `OnDeath` script may do more (destroy
//! the object, spawn what it holds).
//!
//! A **door** keeps its lock (ADR-0030 amendment 28). One that carries a link
//! (to a module or to an object) is set open and stays so: it cannot be
//! closed or locked again ([`World::is_destroyed_door`]). One without a link
//! is removed, as `DestroyObject` removes it, after its `OnDeath` is queued.
//!
//! Nothing here names a tag, resref or module of the game.

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{
    CoreEvent, DamageCause, DamagePrevented, DeathCause, EntityId, EntityKind, LockRefusal,
    ScriptHook,
};
use serde::{Deserialize, Serialize};

use crate::script::Job;
use crate::world::World;

/// The hit points of a door or placeable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Durability {
    /// The maximum hit points.
    pub max_hp: i32,
    /// The hit points left.
    pub hp: i32,
    /// Damage taken off every hit.
    pub hardness: i32,
    /// `Min1HP`: damage leaves one hit point, so it is never destroyed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub min_one_hp: bool,
    /// Destroyed by damage (it cannot be bashed again).
    pub destroyed: bool,
}

/// What a weapon does to a door beyond its damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DoorCut {
    /// Takes every hit point with one hit.
    Through,
    /// Ignores the hardness.
    PastHardness,
}

fn int_of(instance: &Struct, template: Option<&Struct>, label: &str) -> Option<i32> {
    instance
        .get_integer(label)
        .or_else(|| template.and_then(|t| t.get_integer(label)))
        .and_then(|v| i32::try_from(v).ok())
}

impl Durability {
    /// The durability of a door or placeable, `None` when content gives it
    /// no hit points.
    #[must_use]
    pub fn read(kind: EntityKind, template: Option<&Struct>, instance: &Struct) -> Option<Self> {
        if !matches!(kind, EntityKind::Door | EntityKind::Placeable) {
            return None;
        }
        let max = int_of(instance, template, "HP");
        let current = int_of(instance, template, "CurrentHP");
        if max.is_none() && current.is_none() {
            return None;
        }
        let hp = current.or(max).unwrap_or(0).max(0);
        let max_hp = max.unwrap_or(hp).max(hp);
        if max_hp <= 0 {
            return None;
        }
        Some(Self {
            max_hp,
            hp,
            hardness: int_of(instance, template, "Hardness").unwrap_or(0).max(0),
            min_one_hp: int_of(instance, template, "Min1HP").is_some_and(|v| v != 0),
            destroyed: false,
        })
    }
}

impl World {
    /// The durability of a door or placeable.
    #[must_use]
    pub fn durability(&self, id: EntityId) -> Option<&Durability> {
        self.interactable(id).and_then(|i| i.durability.as_ref())
    }

    /// Whether `id` is a door or placeable destroyed by damage.
    #[must_use]
    pub fn object_destroyed(&self, id: EntityId) -> bool {
        self.durability(id).is_some_and(|d| d.destroyed)
    }

    /// Whether `id` is a placeable destroyed by damage that holds an
    /// inventory: a bashed container, which stays open to be emptied.
    #[must_use]
    pub fn destroyed_container(&self, id: EntityId) -> bool {
        self.interactable(id)
            .is_some_and(|i| i.has_inventory && i.durability.as_ref().is_some_and(|d| d.destroyed))
    }

    /// Whether `id` is a plot object (the script state's flag).
    fn is_plot(&self, id: EntityId) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.objects.get(&id))
            .is_some_and(|o| o.plot)
    }

    /// Why `Bash` is refused for this target now (the check order of
    /// ADR-0030 decision 3), if it is: not a breakable kind or static,
    /// destroyed, not locked, plot, no hit points.
    #[must_use]
    pub fn bash_refusal(&self, target: EntityId) -> Option<LockRefusal> {
        let kind = self.entities.get(&target).map(|e| e.kind)?;
        let data = self.interactable(target)?;
        if !matches!(kind, EntityKind::Door | EntityKind::Placeable) || data.is_static {
            return Some(LockRefusal::NotLockable);
        }
        if data.durability.as_ref().is_some_and(|d| d.destroyed) {
            return Some(LockRefusal::Destroyed);
        }
        if !self.is_locked(target) {
            return Some(LockRefusal::NotLocked);
        }
        if self.is_plot(target) {
            return Some(LockRefusal::Plot);
        }
        if data.durability.is_none() {
            return Some(LockRefusal::Unbreakable);
        }
        None
    }

    /// A hit of `amount` on `target` when it is a door or placeable with
    /// durability (see the module docs): `Some(destroyed)`; `None` for
    /// anything else, which the creature rules of ADR-0022 handle.
    pub(crate) fn damage_object(
        &mut self,
        target: EntityId,
        source: Option<EntityId>,
        amount: i32,
        damage_type: i32,
        cause: DamageCause,
    ) -> Option<bool> {
        let d = *self.durability(target)?;
        // Only the hits of an attack action (a bash) hurt an object; the
        // damage effects of scripts, a grenade's blast included,
        // do nothing to one.
        if !matches!(cause, DamageCause::Attack(_)) {
            self.use_stats.effect_damage_ignored += 1;
            return None;
        }
        if d.destroyed {
            self.use_stats.damage_to_destroyed += 1;
            return Some(false);
        }
        let tick = self.tick();
        let plot = self.is_plot(target);
        let cut = self.door_cut(source, target);
        if cut.is_some() {
            self.use_stats.door_cutting_hits += 1;
        }
        // One hit of a door cutter is the whole pool.
        let amount = match cut {
            Some(DoorCut::Through) => amount.max(d.hp),
            _ => amount.max(0),
        };
        let hardness = if cut.is_some() { 0 } else { d.hardness };
        let floor = i32::from(d.min_one_hp);
        let hurt = amount.saturating_sub(hardness).max(0);
        let applied = if plot {
            0
        } else {
            hurt.min((d.hp - floor).max(0))
        };
        let held = hurt > applied && d.min_one_hp && !plot;
        let after = d.hp - applied;
        if let Some(dur) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
            .and_then(|i| i.durability.as_mut())
        {
            dur.hp = after;
        }
        self.use_stats.object_hits += 1;
        self.use_stats.object_damage = self
            .use_stats
            .object_damage
            .saturating_add(i64::from(applied));
        if let Some(s) = source {
            let c = self.combatant_mut(target);
            c.last_damager = Some(s);
            c.last_attacker = Some(s);
            c.last_hostile_actor = Some(s);
            c.damage_by_type.clear();
            c.damage_by_type.insert(damage_type, amount);
            c.total_damage = amount;
        }
        self.out.push(CoreEvent::Damaged {
            tick,
            target,
            source,
            cause,
            amount,
            damage_type,
            applied,
            prevented: plot
                .then_some(DamagePrevented::Plot)
                .or(held.then_some(DamagePrevented::MinOneHp)),
            hit_points: after,
        });
        if after > 0 {
            if amount > 0 {
                self.queue_assault_hook(target, ScriptHook::Damaged, source);
            }
            return Some(false);
        }
        self.destroy_object(target, source);
        Some(true)
    }

    /// How the weapon `source` holds cuts `target`, if it does (see the module
    /// docs).
    fn door_cut(&self, source: Option<EntityId>, target: EntityId) -> Option<DoorCut> {
        let weapon = source
            .and_then(|s| crate::items::equipped_weapon(self, s))
            .and_then(|id| self.item(id))?;
        let cutting = self.script_constant("ITEM_PROPERTY_DOORCUTTING", -1);
        if cutting >= 0 && self.carried_props(weapon).any(|p| p.name == cutting) {
            return Some(DoorCut::Through);
        }
        let door = self.entities.get(&target).map(|e| e.kind) == Some(EntityKind::Door);
        (door
            && self.game.traits().lightsabers_cut_doors
            && self.is_lightsaber_base(weapon.base_item))
        .then_some(DoorCut::PastHardness)
    }

    /// Destroys a door or placeable by damage (see the module docs).
    fn destroy_object(&mut self, target: EntityId, killer: Option<EntityId>) {
        let tick = self.tick();
        if let Some(dur) = self
            .entities
            .get_mut(&target)
            .and_then(|e| e.interact.as_deref_mut())
            .and_then(|i| i.durability.as_mut())
        {
            dur.hp = 0;
            dur.destroyed = true;
        }
        self.use_stats.objects_destroyed += 1;
        if let Some(k) = killer {
            self.combatant_mut(target).killer = Some(k);
        }
        self.out.push(CoreEvent::Died {
            tick,
            entity: target,
            killer,
            cause: DeathCause::Damage,
        });
        let is_door = self.entities.get(&target).map(|e| e.kind) == Some(EntityKind::Door);
        if is_door {
            // ADR-0030 amendment 28: a destroyed door keeps its lock. One
            // that carries a link is passable and cannot be closed or
            // locked again; one without a link is removed.
            let linked = self
                .interactable(target)
                .is_some_and(|i| i.transition || i.linked_to || i.scripted_exit);
            self.queue_hook(target, ScriptHook::Death);
            if !linked && self.script.is_some() {
                let now = self.now();
                self.queue_job(
                    now,
                    Job::Destroy {
                        entity: target,
                        fade: false,
                        hold_ticks: 0,
                    },
                );
                return;
            }
            let open = self.interactable(target).is_some_and(|i| i.open);
            if !open {
                self.set_open(target, killer.unwrap_or(target), true);
            }
            return;
        }
        if self.is_locked(target) {
            self.unlock(target, killer);
        }
        let open = self.interactable(target).is_some_and(|i| i.open);
        if !open {
            self.set_open(target, killer.unwrap_or(target), true);
        }
        self.queue_hook(target, ScriptHook::Death);
    }

    /// Whether `id` is a door destroyed by damage and still in the world (a
    /// linked one): it stays open, and cannot be closed or locked again
    /// (ADR-0030 amendment 28).
    #[must_use]
    pub(crate) fn is_destroyed_door(&self, id: EntityId) -> bool {
        self.entities.get(&id).map(|e| e.kind) == Some(EntityKind::Door)
            && self.object_destroyed(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn door(fields: Vec<(&str, Value)>) -> Struct {
        let mut s = Struct::new(0);
        for (l, v) in fields {
            s.push(l, v);
        }
        s
    }

    #[test]
    fn durability_reads_instance_then_template_and_keeps_the_larger_maximum() {
        let template = door(vec![
            ("HP", Value::Short(20)),
            ("CurrentHP", Value::Short(60)),
            ("Hardness", Value::Byte(5)),
        ]);
        let d = Durability::read(EntityKind::Door, Some(&template), &Struct::new(0)).unwrap();
        assert_eq!(
            (d.max_hp, d.hp, d.hardness, d.destroyed),
            (60, 60, 5, false)
        );
        let instance = door(vec![("CurrentHP", Value::Short(7))]);
        let d = Durability::read(EntityKind::Door, Some(&template), &instance).unwrap();
        assert_eq!((d.max_hp, d.hp), (20, 7));
    }

    #[test]
    fn no_hit_point_fields_or_a_wrong_kind_is_not_durable() {
        assert!(Durability::read(EntityKind::Door, None, &Struct::new(0)).is_none());
        let s = door(vec![("HP", Value::Short(9))]);
        assert!(Durability::read(EntityKind::Creature, None, &s).is_none());
        let zero = door(vec![("HP", Value::Short(0))]);
        assert!(Durability::read(EntityKind::Door, None, &zero).is_none());
    }
}
