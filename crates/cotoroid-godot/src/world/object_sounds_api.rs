// SPDX-License-Identifier: GPL-3.0-or-later

//! The door and placeable sound call of `CotoroidWorld`: what entity `i`
//! sounds like when it opens, closes, is used, is destroyed or is locked.
//! A second `#[godot_api]` block; glue only. `scripts/audio_frontend.gd`
//! decides when a sound is heard and caches the answers.

use godot::prelude::*;

use super::CotoroidWorld;
use crate::object_sounds::{self, ObjectSounds};
use cotoroid_protocol::EntityKind;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The sounds of door or placeable `i`. Every key is always present
    /// (`opened`, `closed`, `destroyed`, `used`, `locked`: a lowercase WAV
    /// resref, empty for silence). Reads a template and three 2DAs from the
    /// audio resource stack: the caller caches the answer.
    #[func]
    fn object_sounds(&self, i: i64) -> VarDictionary {
        let found = self.descriptor(i).and_then(|d| {
            let door = match d.kind {
                EntityKind::Door => true,
                EntityKind::Placeable => false,
                _ => return None,
            };
            let manager = &self.audio_resources.as_ref()?.manager;
            Some(object_sounds::resolve(
                manager,
                door,
                d.template.as_deref()?,
            ))
        });
        let s: ObjectSounds = found.unwrap_or_default();
        let mut d = VarDictionary::new();
        d.set("opened", &GString::from(s.opened.as_str()));
        d.set("closed", &GString::from(s.closed.as_str()));
        d.set("destroyed", &GString::from(s.destroyed.as_str()));
        d.set("used", &GString::from(s.used.as_str()));
        d.set("locked", &GString::from(s.locked.as_str()));
        d
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The sounds of `VFX_*` number `effect` (a `visualeffects.2da` row):
    /// `impact` (heard when the effect starts), `duration` (while a timed
    /// effect lasts) and `cessation` (when it ends). Every key is always
    /// present; an empty string is silence.
    #[func]
    fn visual_effect_sounds(&self, effect: i64) -> VarDictionary {
        let s = self
            .stepper
            .as_ref()
            .map(|s| s.visual_effect_sounds(effect))
            .unwrap_or_default();
        let mut d = VarDictionary::new();
        d.set("impact", &GString::from(s.impact.as_str()));
        d.set("duration", &GString::from(s.duration.as_str()));
        d.set("cessation", &GString::from(s.cessation.as_str()));
        d
    }
}
