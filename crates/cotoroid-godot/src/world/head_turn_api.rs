// SPDX-License-Identifier: GPL-3.0-or-later

//! The head-turning calls of `CotoroidWorld` (effects-gaps head turning,
//! provisional until confirmed against the original game): who an entity's head follows in
//! a conversation, whether a script locked it, and what `appearance.2da` says
//! about its head. A second `#[godot_api]` block; glue only. The pose is
//! `scripts/head_turn.gd`'s, presentation only.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::head_track;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// For every entity, whose head it follows in the conversation in
    /// progress: an entity index, `-1` for nobody (no conversation, or the
    /// entity takes no part) or `-2` when a script locked its head
    /// (`SetLockHeadFollowInDialog`). Empty when no conversation is in
    /// progress, which is the common case and costs nothing per frame.
    #[func]
    fn head_look_targets(&self) -> PackedInt32Array {
        let mut out = PackedInt32Array::new();
        let Some(stepper) = self.stepper.as_ref().filter(|s| s.dialogue_active()) else {
            return out;
        };
        for index in 0..stepper.entity_count() {
            let value = match stepper.head_look_target(index) {
                Some(_) if stepper.entity_head_follow_locked(index) => -2,
                Some(target) => i32::try_from(target).unwrap_or(-1),
                None => -1,
            };
            out.push(value);
        }
        out
    }

    /// The `appearance.2da` row of entity `i`'s sheet, -1 for an entity
    /// without one.
    #[func]
    fn entity_appearance(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_appearance_row(i))
            .map_or(-1, i64::from)
    }

    /// What `appearance.2da` says about the head of row `appearance`
    /// (`headtrack`): `known` (the table and the row exist), `track` (the
    /// creature may turn its head), `model_type` (`B`: a body with a separate
    /// head), `arc_h` and `arc_v` (degrees, informational) and `why` (`off`,
    /// `unset` or `no_table`: the reason it cannot, empty when it can). Reads
    /// the table; the caller caches the answer per row.
    #[func]
    fn head_track_row(&self, appearance: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let found = self
            .audio_resources
            .as_ref()
            .and_then(|r| head_track::resolve(&r.manager, appearance));
        d.set("known", found.is_some());
        let Some(h) = found else {
            d.set("track", false);
            d.set("model_type", "");
            d.set("arc_h", 0_i64);
            d.set("arc_v", 0_i64);
            d.set("why", "no_table");
            return d;
        };
        d.set("track", h.track);
        d.set("model_type", h.model_type.as_str());
        d.set("arc_h", i64::from(h.arc_h));
        d.set("arc_v", i64::from(h.arc_v));
        d.set("why", h.why);
        d
    }
}
