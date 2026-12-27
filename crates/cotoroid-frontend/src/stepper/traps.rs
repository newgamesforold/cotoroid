// SPDX-License-Identifier: GPL-3.0-or-later

//! Detected mines and traps for the frontend (protocol v29, ADR-0030
//! amendment 3). Presentation only: the core searches for traps, lists the
//! ones the party can see in `WorldSnapshot::traps` and validates the
//! `DisarmTrap` and `RecoverTrap` commands; this module turns the list into
//! rows with a ground area the frontend can draw and builds the two commands
//! for the leader. Engine-free, like the rest of the stepper;
//! `world/traps_api.rs` forwards these calls to GDScript.

use cotoroid_protocol::{CommandId, CoreCommand, EntityId, Position, QueueMode, TrapView};

use super::{ActionUiError, Stepper, core_to_frontend_m};

/// The half width of the square drawn for a trap that has no polygon (a
/// door or placeable that is trapped): its position, 2 m across.
const FALLBACK_HALF_MM: i64 = 1_000;

/// The name shown for a trap. `traps.2da` names its types, but the table is
/// not carried to the adapter yet, so every trap reads as this.
pub const FALLBACK_NAME: &str = "Mine";

/// What the player may ask of a detected trap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapAction {
    /// Disarm it (`DisarmTrap`).
    Disarm,
    /// Disarm it and take its kit (`RecoverTrap`).
    Recover,
}

impl TrapAction {
    /// The action a frontend word names (`disarm`, `recover`).
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "disarm" => Some(Self::Disarm),
            "recover" => Some(Self::Recover),
            _ => None,
        }
    }

    /// The command of this action for `actor` on `target`: replaces the
    /// actor's queue, as a click does.
    #[must_use]
    pub fn command(self, actor: EntityId, target: EntityId) -> CoreCommand {
        let queue = QueueMode::Replace;
        match self {
            Self::Disarm => CoreCommand::DisarmTrap {
                actor,
                target,
                queue,
            },
            Self::Recover => CoreCommand::RecoverTrap {
                actor,
                target,
                queue,
            },
        }
    }
}

/// One trap the party can see, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct TrapMarker {
    /// The frontend entity index (what `trap_action` takes), or `None` for a
    /// trap with no index (it cannot be commanded from the frontend).
    pub slot: Option<usize>,
    /// The trap object's handle.
    pub entity: EntityId,
    /// The middle of the area (Godot metres).
    pub center: [f64; 3],
    /// The corners of the area (Godot metres), at the object's height.
    pub polygon: Vec<[f64; 3]>,
    /// The trap type (a row of `traps.2da`).
    pub base_type: i32,
    /// The party can disarm it.
    pub disarmable: bool,
    /// A mine the party laid.
    pub laid: bool,
    /// Disarming it can give its kit back (`RecoverTrap` is not refused for
    /// the type).
    pub recoverable: bool,
    /// The name shown for it.
    pub name: String,
}

/// The row of one trap view. `center` and `area` come from the core; a trap
/// with no area gets a small square around its centre.
#[must_use]
pub(super) fn marker_of(
    view: &TrapView,
    slot: Option<usize>,
    center: Option<Position>,
    area: &[Position],
    recoverable: bool,
) -> Option<TrapMarker> {
    let center = center?;
    let corners: Vec<Position> = if area.len() >= 3 {
        area.to_vec()
    } else {
        let (x, y, z) = (center.x_mm, center.y_mm, center.z_mm);
        let h = FALLBACK_HALF_MM;
        vec![
            Position::new(x - h, y - h, z),
            Position::new(x + h, y - h, z),
            Position::new(x + h, y + h, z),
            Position::new(x - h, y + h, z),
        ]
    };
    Some(TrapMarker {
        slot,
        entity: view.entity,
        center: core_to_frontend_m(center),
        polygon: corners.into_iter().map(core_to_frontend_m).collect(),
        base_type: view.base_type,
        disarmable: view.disarmable,
        laid: view.laid,
        recoverable,
        name: FALLBACK_NAME.to_owned(),
    })
}

impl Stepper {
    /// The traps the party can see now (found by the passive search, or laid
    /// by the party), in the snapshot's order, each with its area. Empty
    /// when none.
    #[must_use]
    pub fn detected_traps(&self) -> Vec<TrapMarker> {
        self.current
            .traps
            .iter()
            .filter_map(|view| {
                marker_of(
                    view,
                    self.index_of(view.entity),
                    self.world.trap_center(view.entity),
                    &self.world.trap_area(view.entity),
                    self.world.trap_recoverable(view.entity),
                )
            })
            .collect()
    }

    /// Queues `DisarmTrap` or `RecoverTrap` of the leader on the trap at
    /// entity index `index`. The core decides (detected, skill, reach).
    ///
    /// # Errors
    ///
    /// No leader, or no entity at `index`.
    pub fn trap_action(
        &mut self,
        action: TrapAction,
        index: usize,
    ) -> Result<CommandId, ActionUiError> {
        let actor = self.leader_or()?;
        let target = self.entity_at(index)?;
        Ok(self.queue(action.command(actor, target)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
    use cotoroid_formats::gff::{Gff, Value};
    use cotoroid_protocol::CommandOutcome;
    use cotoroid_resources::{
        MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
    };

    use super::super::StepperConfig;
    use super::*;

    const A: EntityId = EntityId::new(3, 0);

    fn view(disarmable: bool, laid: bool) -> TrapView {
        TrapView {
            entity: A,
            base_type: 2,
            disarmable,
            laid,
        }
    }

    #[test]
    fn a_marker_carries_the_view_and_the_area_in_godot_metres() {
        let area = [
            Position::new(1_000, 2_000, 500),
            Position::new(3_000, 2_000, 500),
            Position::new(3_000, 4_000, 500),
        ];
        let center = Position::new(2_000, 3_000, 500);
        let m = marker_of(&view(true, false), Some(7), Some(center), &area, true).unwrap();
        assert_eq!(m.slot, Some(7));
        assert_eq!(m.entity, A);
        assert!(m.disarmable && !m.laid && m.recoverable);
        assert_eq!(m.base_type, 2);
        assert_eq!(m.name, FALLBACK_NAME);
        // Core (x, y, z) is Godot (x, z, -y).
        assert_eq!(m.center, [2.0, 0.5, -3.0]);
        assert_eq!(m.polygon.len(), 3);
        assert_eq!(m.polygon[0], [1.0, 0.5, -2.0]);
    }

    #[test]
    fn a_trap_without_an_area_gets_a_square_and_without_a_place_none() {
        let center = Position::new(0, 0, 0);
        let m = marker_of(&view(false, true), None, Some(center), &[], false).unwrap();
        assert_eq!(m.polygon.len(), 4);
        assert!(m.laid && !m.disarmable);
        assert_eq!(m.slot, None);
        assert!(marker_of(&view(true, false), Some(1), None, &[], false).is_none());
    }

    #[test]
    fn the_words_map_to_the_two_commands_for_the_leader() {
        let actor = EntityId::new(0, 0);
        assert_eq!(TrapAction::from_word("security"), None);
        let d = TrapAction::from_word("disarm").unwrap().command(actor, A);
        assert!(matches!(
            d,
            CoreCommand::DisarmTrap {
                target: A,
                queue: QueueMode::Replace,
                ..
            }
        ));
        let r = TrapAction::from_word("recover").unwrap().command(actor, A);
        assert!(matches!(
            r,
            CoreCommand::RecoverTrap {
                target: A,
                queue: QueueMode::Replace,
                ..
            }
        ));
    }

    /// The synthetic module with its trigger made a detectable trap.
    fn trapped_stepper() -> Stepper {
        let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
        // The synthetic declaration file turns the script engine on, which
        // the trap search needs.
        p.push(
            ResourceKey::parse("nwscript.nss").unwrap(),
            include_bytes!("../../../cotoroid-core/tests/fixtures/synthetic_world.nss").to_vec(),
        );
        for (name, bytes) in synthetic::module_files() {
            let bytes = if name == "syn_t.utt" {
                let mut g = Gff::parse(&bytes).unwrap();
                let fields: [(&str, Value); 6] = [
                    ("TrapFlag", Value::Byte(1)),
                    ("TrapType", Value::Byte(0)),
                    ("TrapDetectable", Value::Byte(1)),
                    ("TrapDetectDC", Value::Byte(0)),
                    ("TrapDisarmable", Value::Byte(1)),
                    ("TrapOneShot", Value::Byte(1)),
                ];
                for (label, value) in fields {
                    g.root.push(label, value);
                }
                g.to_bytes().unwrap()
            } else {
                bytes
            };
            p.push(ResourceKey::parse(&name).unwrap(), bytes);
        }
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
        let manager = ResourceManager::from_layers(layers).unwrap();
        let loaded = load_module(&manager, SYNTHETIC_MODULE, 0).unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn a_found_trap_is_listed_and_the_leader_can_be_told_to_disarm_it() {
        let mut s = trapped_stepper();
        assert!(
            s.detected_traps().is_empty(),
            "nothing is found before a tick"
        );
        for _ in 0..6 {
            s.advance(1.0 / 60.0);
        }
        let rows = s.detected_traps();
        assert_eq!(rows.len(), 1, "the trigger is found by the passive search");
        let row = &rows[0];
        assert!(row.disarmable && !row.laid);
        let slot = row.slot.expect("the trigger has an entity index");
        assert_eq!(s.entity_id(slot), Some(row.entity));
        assert!(row.polygon.len() >= 3);

        let id = s.trap_action(TrapAction::Disarm, slot).unwrap();
        for _ in 0..6 {
            s.advance(1.0 / 60.0);
        }
        // The core answered (accepted, or refused for a reason); the adapter
        // decides nothing.
        assert!(matches!(
            s.result(id),
            Some((
                _,
                CommandOutcome::Accepted { .. } | CommandOutcome::Rejected(_)
            ))
        ));
        assert_eq!(
            s.trap_action(TrapAction::Recover, s.entity_count()),
            Err(ActionUiError::UnknownEntity)
        );
    }
}
