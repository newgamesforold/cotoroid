// SPDX-License-Identifier: GPL-3.0-or-later

//! The area map calls of `CotoroidWorld` (ADR-0048). A second `#[godot_api]`
//! block. Glue only: `scripts/map_panel.gd` and `scripts/mini_map.gd` draw it.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::area_map::AreaMap;
use cotoroid_resources::ResourceType;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Which marker of the map the pointer is on: the index in `points`
    /// (view pixels) of the one nearest `at` within `radius`, or -1.
    #[func]
    fn map_marker_at(&self, points: PackedVector2Array, at: Vector2, radius: f64) -> i64 {
        let list: Vec<(f32, f32)> = points.as_slice().iter().map(|p| (p.x, p.y)).collect();
        #[allow(clippy::cast_possible_truncation)]
        crate::area_map::marker_at(&list, (at.x, at.y), radius as f32)
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// The current area's map: `ok` false when it has none. `ok` true: `name`,
    /// `picture` (a PNG path, empty when the profile has none), `columns`,
    /// `rows`, `explored` (one byte per grid cell, row by row, 1 explored),
    /// `notes` (the enabled notes on explored ground: `text`, `x`, `y`) and
    /// `domain` (the marker domain's width and height in map units, a `Vector2`:
    /// `GameTraits::map_domain`) and `party` (`entity`, `leader`, `x`, `y`, `facing` in world radians, and
    /// `east` and `north`, what a metre along each world axis is on the map).
    /// Positions run 0..1 across the map's domain. Reads the area's files once
    /// per module.
    #[func]
    fn area_map(&mut self) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("ok", false);
        let button = self.return_button();
        for key in [
            "shown",
            "enabled",
            "label",
            "query",
            "reason",
            "refusal_text",
        ] {
            if let Some(value) = button.get(key) {
                out.set(format!("return_{key}"), &value);
            }
        }
        let Some((module, area)) = self.view().map(|v| (v.module.clone(), v.area.clone())) else {
            return out;
        };
        if self
            .area_map_cache
            .as_ref()
            .is_none_or(|(m, _)| *m != module)
        {
            let read = self.audio_resources.as_ref().and_then(|resources| {
                let are = resources.read(&area, ResourceType::Are).ok()??;
                let git = resources.read(&area, ResourceType::Git).ok().flatten();
                let domain = resources.manager.game().traits().map_domain;
                AreaMap::read(&are, git.as_deref(), domain)
            });
            self.area_map_cache = Some((module, read));
        }
        let Some(map) = self.area_map_cache.as_ref().and_then(|(_, m)| m.clone()) else {
            return out;
        };
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let explored = map.explored(stepper.explored_ground(), &stepper.revealed_map());
        let columns = map.columns();
        let on_explored = |x: f32, y: f32| {
            map.cell(x, y).is_some_and(|(c, r)| {
                usize::try_from(r * columns + c)
                    .ok()
                    .and_then(|i| explored.get(i))
                    .is_some_and(|cell| *cell != 0)
            })
        };
        let pins = stepper.map_pin_overrides();
        let mut notes = Array::<VarDictionary>::new();
        for note in &map.notes {
            let enabled = pins.get(&note.tag).copied().unwrap_or(note.enabled);
            let (x, y) = note.position;
            if !enabled || !on_explored(x, y) {
                continue;
            }
            let text = note
                .strref
                .and_then(|s| stepper.talk_text(s))
                .or_else(|| note.text.as_deref().map(|t| stepper.own_text(t)))
                .unwrap_or_default();
            let (u, v) = map.to_map(x, y);
            let mut d = VarDictionary::new();
            d.set("text", &GString::from(text.as_str()).to_variant());
            d.set("x", f64::from(u));
            d.set("y", f64::from(v));
            notes.push(&d);
        }
        let mut party = Array::<VarDictionary>::new();
        for (index, leader, x, y, facing) in stepper.map_party() {
            let (u, v) = map.to_map(x, y);
            let east = map.to_map(x + 1.0, y);
            let north = map.to_map(x, y + 1.0);
            let mut d = VarDictionary::new();
            d.set("entity", saturating_i64(index as u64));
            d.set("leader", leader);
            d.set("x", f64::from(u));
            d.set("y", f64::from(v));
            d.set("facing", f64::from(facing));
            d.set("east", &Vector2::new(east.0 - u, east.1 - v).to_variant());
            d.set(
                "north",
                &Vector2::new(north.0 - u, north.1 - v).to_variant(),
            );
            party.push(&d);
        }
        let name = map
            .name
            .strref
            .and_then(|s| stepper.talk_text(s))
            .or_else(|| {
                map.name
                    .substrings
                    .first()
                    .map(|s| stepper.own_text(&s.text))
            })
            .unwrap_or_default();
        out.set("ok", true);
        out.set("name", &GString::from(name.as_str()).to_variant());
        out.set("columns", i64::from(columns));
        out.set("rows", i64::from(map.rows()));
        out.set(
            "explored",
            &PackedByteArray::from(explored.as_slice()).to_variant(),
        );
        out.set("notes", &notes.to_variant());
        out.set("party", &party.to_variant());
        out.set("arrow_turn_degrees", i64::from(map.arrow_turn_degrees()));
        #[allow(clippy::cast_precision_loss)]
        out.set(
            "domain",
            &Vector2::new(map.domain.0 as f32, map.domain.1 as f32).to_variant(),
        );
        let picture = self.icon_file_path(Some(&format!("lbl_map{area}")));
        out.set("picture", &picture.to_variant());
        out
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The map's return button (rapid transit): `shown`
    /// (always true: the button is dimmed, never hidden), `enabled` (the
    /// admission gate passes and `bShow` is on), `label` and `query` (talk-table
    /// text; the confirmation always appears), `reason` (why a press is
    /// refused: `unescapable`, `party_spread`, `hostile_spotter` or
    /// `no_return_button`; empty otherwise) and `refusal_text` (the refusal
    /// modal's body from the talk table). `area_map` carries the same as
    /// `return_shown`, `return_enabled`, `return_label`, `return_query`,
    /// `return_reason` and `return_refusal_text`.
    #[func]
    fn return_button(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let button = self
            .stepper
            .as_ref()
            .map(crate::stepper::Stepper::return_button)
            .unwrap_or_default();
        out.set("shown", button.shown);
        out.set("enabled", button.enabled);
        out.set("label", &GString::from(button.label.as_str()).to_variant());
        out.set("query", &GString::from(button.query.as_str()).to_variant());
        out.set(
            "reason",
            &GString::from(button.reason.as_str()).to_variant(),
        );
        out.set(
            "refusal_text",
            &GString::from(button.refusal_text.as_str()).to_variant(),
        );
        out
    }

    /// Queues `RapidTransit` (the button's press). Returns the command's id
    /// (read the answer with `rapid_transit_result`), or -1 when no module is
    /// loaded. The core validates it and runs the content's script.
    #[func]
    fn rapid_transit(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.rapid_transit().0))
    }

    /// Whether a script turned the map off (`DisableMap`, KotOR II): the map
    /// screen does not open.
    #[func]
    fn map_disabled(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(crate::stepper::Stepper::map_disabled)
    }

    /// Queues `MapOpened` (the map screen opened): the core runs the content's
    /// open script, which may show or hide the return button. Returns the
    /// command's id, or -1. Read `rapid_transit_result` with it; once it is
    /// no longer `pending`, `return_button` and `area_map` are current.
    #[func]
    fn map_opened(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.map_opened().0))
    }

    /// The answer to transit command `id`: `state` (`pending`, `accepted`,
    /// `refused` or `superseded`), `reason` (the core's name of the refusal,
    /// for example `cannot_transit:unescapable`; empty unless refused) and
    /// `text` (a sentence, empty unless refused).
    #[func]
    fn rapid_transit_result(&self, id: i64) -> VarDictionary {
        let outcome = match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(stepper), Ok(raw)) => stepper.transit_outcome(cotoroid_protocol::CommandId(raw)),
            _ => crate::stepper::TransitOutcome::Pending,
        };
        let mut d = VarDictionary::new();
        d.set("state", &GString::from(outcome.state()).to_variant());
        d.set(
            "reason",
            &GString::from(outcome.reason().as_str()).to_variant(),
        );
        d.set(
            "text",
            &GString::from(outcome.sentence().as_str()).to_variant(),
        );
        d
    }
}
