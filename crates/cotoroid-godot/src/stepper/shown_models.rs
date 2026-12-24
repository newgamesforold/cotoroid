// SPDX-License-Identifier: GPL-3.0-or-later

//! The models a world shows, for reading them ahead of the scene that asks for them.

use std::collections::BTreeMap;

use cotoroid_core::World;

use super::Stepper;

/// The models `world` shows now, with how many placed copies each gets: each
/// room model once; per entity the body (the armour's body, else the
/// descriptor's model), head and weapon models once each. A descriptor model
/// replaced by an armour body is listed with 0 copies (the build still loads
/// it as a fallback). The same list `module.gd` (`_prefetch_models`) builds
/// for the module it is about to show.
#[must_use]
pub fn world_models(world: &World) -> BTreeMap<String, u32> {
    let mut uses: BTreeMap<String, u32> = BTreeMap::new();
    let mut add = |model: Option<&str>, n: u32| {
        if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
            *uses.entry(m.to_ascii_lowercase()).or_insert(0) += n;
        }
    };
    let Some(view) = world.module_view() else {
        return BTreeMap::new();
    };
    for room in &view.rooms {
        add(Some(room.model.as_str()), 1);
    }
    let snapshot = world.snapshot();
    for d in &view.entities {
        // One that is gone has a descriptor still, and gets no model.
        let Some(e) = snapshot.entities.iter().find(|e| e.id == d.id) else {
            continue;
        };
        let body = world.body_appearance(d.id).map(|b| b.model);
        match body.as_deref() {
            Some(b) => {
                add(Some(b), 1);
                add(d.model.as_deref(), 0);
            }
            None => add(d.model.as_deref(), 1),
        }
        add(d.head.as_deref(), 1);
        add(e.right_weapon_model.as_deref(), 1);
        add(e.left_weapon_model.as_deref(), 1);
    }
    uses
}

impl Stepper {
    /// [`world_models`] of the world this stepper runs.
    #[must_use]
    pub fn models_shown(&self) -> BTreeMap<String, u32> {
        world_models(&self.world)
    }
}
