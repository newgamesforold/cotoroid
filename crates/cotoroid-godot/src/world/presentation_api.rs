// SPDX-License-Identifier: GPL-3.0-or-later

//! The presentation calls of `CotoroidWorld` (protocol v10, ADR-0029): the
//! fade overlay, the camera order and the HUD line read these from the
//! snapshot. Glue only: the core timed everything.

use cotoroid_protocol::PresentationView;
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::presentation::{camera_order_yaw, fade_rgba, presentation_text};

impl CotoroidWorld {
    fn presentation(&self) -> Option<&PresentationView> {
        self.stepper.as_ref().map(|s| &s.snapshot().presentation)
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The screen fade as a colour whose alpha is the core's opacity for the
    /// current tick (alpha 0: nothing to draw).
    #[func]
    fn fade_color(&self) -> Color {
        let [r, g, b, a] = self.presentation().map_or([0.0; 4], |p| fade_rgba(&p.fade));
        Color::from_rgba(r, g, b, a)
    }

    /// Counts the camera facing orders the scripts gave (0 before the
    /// first): the scene applies `camera_order_yaw` when it changes.
    #[func]
    fn camera_order_serial(&self) -> i64 {
        self.presentation()
            .map_or(0, |p| saturating_i64(u64::from(p.camera.facing_serial)))
    }

    /// The yaw the camera was last ordered to look along, in radians about
    /// Godot +Y (the orbit camera's yaw convention). 0 before any order.
    #[func]
    fn camera_order_yaw(&self) -> f32 {
        self.presentation()
            .and_then(|p| camera_order_yaw(&p.camera))
            .unwrap_or(0.0) as f32
    }

    /// The camera mode a script last set (`CAMERA_MODE_*`), -1 when none.
    #[func]
    fn camera_mode(&self) -> i64 {
        self.presentation()
            .and_then(|p| p.camera.mode)
            .map_or(-1, i64::from)
    }

    /// Whether the area is unescapable (the party and map screens read it).
    #[func]
    fn area_unescapable(&self) -> bool {
        self.presentation().is_some_and(|p| p.unescapable)
    }

    /// The lasting visual effects on creatures in the latest snapshot
    /// (ADR-0026 amendment 15): one dictionary each with `index` (the
    /// entity's slot, -1 when it has none), `effect` (the `VFX_*` number),
    /// `kept` (the effect id), `permanent` and `ticks_left` (0 when
    /// permanent). A kept beam (ADR-0026 amendment 19) also has `source` (the
    /// effector's slot, -1 when gone), `body_part` and `miss`; its `index` is the
    /// target. The look of a force shield has `shield`: the damage types it
    /// soaks (`mask`) and `permanent`, as its `EffectApplied` said; a script's
    /// own visual has none, whatever row it shows. A frontend draws those it
    /// is not showing after a restore or a module change.
    #[func]
    fn kept_visuals(&self) -> VarArray {
        let mut out = VarArray::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let now = stepper.snapshot().tick.0;
        for v in &stepper.snapshot().presentation.kept_visuals {
            let mut d = VarDictionary::new();
            d.set(
                "index",
                stepper
                    .index_of(v.entity)
                    .and_then(|i| i64::try_from(i).ok())
                    .unwrap_or(-1),
            );
            d.set("effect", i64::from(v.effect));
            d.set("kept", saturating_i64(v.kept));
            d.set("permanent", v.permanent);
            d.set(
                "ticks_left",
                saturating_i64(v.expires.map_or(0, |t| t.0.saturating_sub(now))),
            );
            if let Some(b) = v.beam {
                // A kept beam (ADR-0026 amendment 19): `effect` is its `VFX_*` number,
                // `index` its target.
                d.set(
                    "source",
                    stepper
                        .index_of(b.source)
                        .and_then(|i| i64::try_from(i).ok())
                        .unwrap_or(-1),
                );
                d.set("body_part", i64::from(b.body_part));
                d.set("miss", b.miss);
            }
            if let Some(mask) = stepper.force_shield_mask(v.entity, v.kept) {
                let mut s = VarDictionary::new();
                s.set("mask", i64::from(mask));
                s.set("permanent", v.permanent);
                d.set("shield", &s);
            }
            out.push(&d.to_variant());
        }
        out
    }

    /// The effects with a `SetEffectIcon` icon in the latest snapshot (C8, ADR-0026
    /// amendment 20), one dictionary each: `index` (the holder's slot, -1 when it has none),
    /// `icon` (the `effecticon.2da` label), `effect` (the effect id), `permanent`,
    /// `ticks_left` (0 when permanent), and from the table `known` (the table has the row),
    /// `label` (the row's name), `resref` (lowercase, "" for none), `path` (the converted picture, "" when none),
    /// `good` and `priority`. Kept for the snapshot and its tests: the character sheet and the
    /// frames read `active_effects` (every effect group, not only the icon ones).
    #[func]
    fn effect_icons(&self) -> VarArray {
        let mut out = VarArray::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let now = stepper.snapshot().tick.0;
        for v in &stepper.snapshot().presentation.effect_icons {
            let mut d = VarDictionary::new();
            d.set(
                "index",
                stepper
                    .index_of(v.entity)
                    .and_then(|i| i64::try_from(i).ok())
                    .unwrap_or(-1),
            );
            d.set("icon", i64::from(v.icon));
            d.set("effect", saturating_i64(v.effect));
            d.set("permanent", v.permanent);
            d.set(
                "ticks_left",
                saturating_i64(v.expires.map_or(0, |t| t.0.saturating_sub(now))),
            );
            let row = stepper.effect_icon(i64::from(v.icon));
            d.set("known", row.is_some());
            let row = row.unwrap_or_default();
            d.set("label", &GString::from(row.label.as_str()));
            d.set("resref", &GString::from(row.icon.as_str()));
            let path = if row.icon.is_empty() {
                GString::new()
            } else {
                self.icon_file_path(Some(row.icon.as_str()))
            };
            d.set("path", &path);
            d.set("good", row.good);
            d.set("priority", row.priority);
            out.push(&d.to_variant());
        }
        out
    }

    /// How many rooms a script set looping (`PlayRoomAnimation`), in room
    /// order (ADR-0029 amendment 4).
    #[func]
    fn room_animation_count(&self) -> i64 {
        self.presentation()
            .map_or(0, |p| saturating_i64(p.room_animations.len() as u64))
    }

    /// The room model name (lowercase) of script loop `i`.
    #[func]
    fn room_animation_room(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.presentation()?.room_animations.get(i))
            .map_or_else(GString::new, |r| GString::from(r.room.as_str()))
    }

    /// The `ANIMATION_ROOM_SCRIPTLOOP*` number (1 to 20) of script loop `i`,
    /// 0 when there is none.
    #[func]
    fn room_animation_number(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| self.presentation()?.room_animations.get(i))
            .map_or(0, |r| i64::from(r.animation))
    }

    /// One HUD line about the presentation state (numbers only).
    #[func]
    fn presentation_text(&self) -> GString {
        self.presentation().map_or_else(GString::new, |p| {
            GString::from(presentation_text(p).as_str())
        })
    }
}
