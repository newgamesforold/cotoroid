// SPDX-License-Identifier: GPL-3.0-or-later

//! The footstep calls of `CotoroidWorld`: what a creature's step
//! sounds like on the surface under it. A second `#[godot_api]` block. Glue
//! only; `scripts/footsteps.gd` decides when a step is heard and caches the
//! answers (a lookup reads three 2DAs from the audio resource stack).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::footsteps::Footsteps;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The `appearance.2da` row of entity `i`, -1 for an entity without a
    /// creature sheet or an unknown index.
    #[func]
    fn entity_footstep_appearance(&self, i: i64) -> i64 {
        let (Some(stepper), Ok(i)) = (self.stepper.as_ref(), usize::try_from(i)) else {
            return -1;
        };
        stepper.footstep_appearance(i).map_or(-1, i64::from)
    }

    /// The `surfacemat.2da` row of the walkable face under entity `i`, -1 off
    /// the walkable mesh or for an unknown index.
    #[func]
    fn entity_footstep_surface(&self, i: i64) -> i64 {
        let (Some(stepper), Ok(i)) = (self.stepper.as_ref(), usize::try_from(i)) else {
            return -1;
        };
        stepper
            .footstep_surface(i)
            .map_or(-1, |m| saturating_i64(u64::from(m)))
    }

    /// What a step of a creature with `appearance.2da` row `appearance` sounds
    /// like on `surfacemat.2da` row `surface`. Every key is always present:
    /// `sounds` (PackedStringArray of lowercase WAV resrefs, the variants in
    /// column order, empty for silence), `pitch_offset` (float, added to the
    /// pitch scale 1.0), `rolling` (the row's rolling loop resref, "" for none) and `footstep_type` (the `footstepsounds.2da` row, -1
    /// for none). Reads three 2DAs: the caller caches the answer.
    #[func]
    fn footstep_sounds(&self, appearance: i64, surface: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let table = self
            .audio_resources
            .as_ref()
            .map_or_else(Footsteps::none, |r| Footsteps::from_manager(&r.manager));
        let found = match (i32::try_from(appearance), u32::try_from(surface)) {
            (Ok(a), Ok(s)) => table.resolve(a, s),
            _ => crate::footsteps::FootstepSounds::default(),
        };
        let sounds: PackedStringArray = found
            .sounds
            .iter()
            .map(|s| GString::from(s.as_str()))
            .collect();
        d.set("sounds", &sounds);
        d.set("pitch_offset", found.pitch_offset);
        d.set(
            "rolling",
            &GString::from(found.rolling.as_deref().unwrap_or_default()),
        );
        d.set(
            "footstep_type",
            found
                .footstep_type
                .map_or(-1_i64, |t| saturating_i64(t as u64)),
        );
        d
    }
}
