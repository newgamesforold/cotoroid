// SPDX-License-Identifier: GPL-3.0-or-later

//! What a footstep needs to know about an entity: its
//! `appearance.2da` row and the surface material of the walkmesh face under
//! it. Read only; presentation only. The sound tables are in
//! [`crate::footsteps`]; the frontend (`scripts/footsteps.gd`) decides when a
//! step is heard.

use cotoroid_protocol::Position;

use super::Stepper;

/// A millimetre coordinate as the walkmesh takes it (saturating).
fn mm(v: i64) -> i32 {
    i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
}

fn mm3(p: Position) -> [i32; 3] {
    [mm(p.x_mm), mm(p.y_mm), mm(p.z_mm)]
}

impl Stepper {
    /// The `appearance.2da` row of entity `index` (its creature sheet's), if
    /// it has a sheet.
    #[must_use]
    pub fn footstep_appearance(&self, index: usize) -> Option<i32> {
        let id = self.entity_id(index)?;
        self.world.sheet(id).map(|sheet| sheet.appearance)
    }

    /// The `surfacemat.2da` row of the walkable face under entity `index`.
    /// `None` when the entity is gone, the world has no walkmesh or the entity
    /// is not over a walkable face.
    #[must_use]
    pub fn footstep_surface(&self, index: usize) -> Option<u32> {
        let position = self.entity_view(index)?.position;
        self.world.walkmesh()?.surface_material_at(mm3(position))
    }

    /// The layout room (index into the area's rooms) of the walkable face
    /// under entity `index`. `None` when the entity is gone, the world has no
    /// walkmesh or the entity is not over a walkable face. The room reverb
    /// (audit B3) follows it.
    #[must_use]
    pub fn footstep_room(&self, index: usize) -> Option<u32> {
        let position = self.entity_view(index)?.position;
        self.world.walkmesh()?.room_at(mm3(position))
    }

    /// For each of the area's first `rooms` layout rooms, whether anyone can
    /// stand in it (`room_vis`). None can without a walkmesh.
    #[must_use]
    pub fn rooms_with_floor(&self, rooms: usize) -> Vec<bool> {
        self.world
            .walkmesh()
            .map_or_else(|| vec![false; rooms], |mesh| mesh.rooms_with_floor(rooms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stepper::StepperConfig;

    fn stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn coordinates_saturate_into_the_walkmesh_range() {
        assert_eq!(mm(5), 5);
        assert_eq!(mm(i64::MAX), i32::MAX);
        assert_eq!(mm(i64::MIN), i32::MIN);
        assert_eq!(mm3(Position::new(1, -2, 3)), [1, -2, 3]);
    }

    #[test]
    fn an_unknown_entity_has_no_appearance_and_no_surface() {
        let s = stepper();
        assert_eq!(s.footstep_appearance(usize::MAX), None);
        assert_eq!(s.footstep_surface(usize::MAX), None);
    }

    #[test]
    fn the_player_has_an_appearance_and_a_surface_lookup_never_panics() {
        let s = stepper();
        let player = s.player_index().expect("the synthetic world has a player");
        // The synthetic player has a creature sheet; the synthetic world may
        // have no walkmesh, in which case there is no surface.
        assert!(s.footstep_appearance(player).is_some());
        let _ = s.footstep_surface(player);
        // A room lookup on the same footing: a layout room index or nothing.
        assert_eq!(s.footstep_room(usize::MAX), None);
        let _ = s.footstep_room(player);
    }
}
