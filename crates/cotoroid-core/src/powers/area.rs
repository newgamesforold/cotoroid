// SPDX-License-Identifier: GPL-3.0-or-later

//! `Query::PowerArea` (ADR-0047 section 5): how far a power reaches, for the
//! preview before it is used.
//!
//! The size of a blast is nowhere in the tables: it is an argument the
//! content's impact script gives `GetFirstObjectInShape`, and one script may
//! serve several powers. So the script is asked. The query runs it on a copy
//! of the world, aimed first at a place and then at another creature for a
//! script that needs one, and reads the shapes it searched
//! ([`super::throw::BlastRecord`]). The copy is thrown away: rolls, effects
//! and events in it change nothing, and no RNG of the real world moves.
//!
//! Nothing here names an item, tag, power or script of the game.

use cotoroid_protocol::{
    EntityId, EntityKind, Position, PowerAreaCentre, PowerAreaView, ScriptObject, ScriptSource,
};

use super::SpellEvent;
use crate::script::{EventData, LocationValue, Shape};
use crate::world::World;

/// How far ahead of the caster the place is aimed, so that a shape around
/// the place can be told from a shape around the caster.
const PROBE_MM: i64 = 5_000;

impl World {
    /// The largest sphere the impact script of a harmful `power` searches when
    /// `actor` uses it, or `None`: the actor or the script is missing, the
    /// power is not harmful (a party buff searches far and wide for its
    /// friends, which is no blast), or the script searches no sphere (a power
    /// on one target, a cone or a cube, which the preview does not draw).
    /// Changes nothing.
    #[must_use]
    pub fn power_area(&self, actor: EntityId, power: i32) -> Option<PowerAreaView> {
        let here = self.entities.get(&actor)?.position;
        if !self.power(power)?.hostile {
            return None;
        }
        let aim = Position::new(here.x_mm + PROBE_MM, here.y_mm, here.z_mm);
        let other = self
            .entities
            .iter()
            .find(|(id, e)| **id != actor && e.kind == EntityKind::Creature)
            .map(|(id, _)| *id);
        self.probe_area(actor, power, Err(aim))
            .or_else(|| self.probe_area(actor, power, Ok(other?)))
    }

    // One run on a copy, aimed at an object or a place.
    fn probe_area(
        &self,
        actor: EntityId,
        power: i32,
        aim: Result<EntityId, Position>,
    ) -> Option<PowerAreaView> {
        let here = self.entities.get(&actor)?.position;
        let name = self.power(power)?.impact_script?;
        let program = self.script.as_deref()?.engine.program(&name).cloned()?;
        let mut copy = self.clone();
        copy.begin_blast_record();
        let data = EventData {
            spell: Some(SpellEvent {
                spell: power,
                caster: Some(actor),
                target: aim.ok(),
                location: aim.err().map(|p| LocationValue {
                    x_mm: p.x_mm,
                    y_mm: p.y_mm,
                    z_mm: p.z_mm,
                    facing: 0,
                }),
                harmful: true,
                impact: true,
            }),
            ..EventData::default()
        };
        let _ = copy.run_program(
            &program,
            None,
            ScriptObject::Entity(actor),
            ScriptSource::Spell(power),
            data,
        );
        copy.powers
            .blast
            .shapes
            .iter()
            .filter(|s| s.0 == Shape::Sphere && s.1 > 0)
            .max_by_key(|s| s.1)
            .map(|s| PowerAreaView {
                radius_mm: s.1,
                centre: if s.2 == here {
                    PowerAreaCentre::Caster
                } else {
                    PowerAreaCentre::Target
                },
            })
    }
}
