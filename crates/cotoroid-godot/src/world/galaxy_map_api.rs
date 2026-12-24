// SPDX-License-Identifier: GPL-3.0-or-later

//! The galaxy map's part of the `CotoroidWorld` node (protocol v25, ADR-0040):
//! the panel reads the planets the core reports and sends `ChoosePlanet` or
//! `CancelGalaxyMap`; the verification script schedules either. Glue only: the
//! stepper holds the logic (`stepper/galaxy_map.rs`) and the core validates
//! every command. The clock hold is the party screen's
//! (`set_hold_clock_for_screens`, in `party_screen_api.rs`).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::stepper::{Stepper, planet_display_name};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while the core's play context is the galaxy map.
    #[func]
    fn galaxy_map_open(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::galaxy_map_open)
    }

    /// Counts galaxy maps opened (0 before the first): a panel rebuilds its
    /// rows when it changes.
    #[func]
    fn galaxy_map_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.galaxy_map_serial()))
    }

    /// The open map as a dictionary, empty without a map: `here` (the planet
    /// row the party is at), `selected` (the selected row) and `planets`, one
    /// dictionary per row of the planet table, in row order: `row`, `label`,
    /// `name` (the talk-table text, else the label), `name_ref` (-1 when
    /// none), `description` (empty when none), `gui_tag`, `available` and
    /// `selectable`.
    #[func]
    fn galaxy_map_view(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(view) = self.stepper.as_ref().and_then(Stepper::galaxy_map_view) else {
            return out;
        };
        let mut planets: Array<VarDictionary> = Array::new();
        for p in &view.planets {
            let mut d = VarDictionary::new();
            d.set("row", i64::from(p.planet.row));
            d.set(
                "label",
                &GString::from(p.planet.label.as_str()).to_variant(),
            );
            d.set(
                "name",
                &GString::from(planet_display_name(p).as_str()).to_variant(),
            );
            d.set("name_ref", p.planet.name_ref.map_or(-1, i64::from));
            d.set(
                "description",
                &GString::from(p.description.as_deref().unwrap_or("")).to_variant(),
            );
            d.set("gui_tag", &GString::from(p.gui_tag.as_str()).to_variant());
            d.set("available", p.available);
            d.set("selectable", p.selectable);
            planets.push(&d);
        }
        out.set("here", i64::from(view.here));
        out.set("selected", i64::from(view.selected));
        out.set("planets", &planets.to_variant());
        out
    }

    /// The map's display data from content (ADR-0040 amendment 2), readable
    /// whenever a content profile is open, map or not: `aspect` (width over
    /// height of the box the original layout's planets span) and `planets`, a
    /// dictionary of planet row to `model` and `icon` (lowercase resrefs,
    /// empty when none), `placed` and `x`, `y` (the row's centre in the
    /// original layout `galaxymap.gui`, 0 to 1 over that box; 0.5 when not
    /// placed). Empty without a planet table. Presentation only: the core
    /// never reads it.
    #[func]
    fn galaxy_map_layout(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(resources) = self.audio_resources.as_ref() else {
            return out;
        };
        let Some(table) = resources
            .read("planetary", cotoroid_resources::ResourceType::TwoDa)
            .ok()
            .flatten()
            .and_then(|b| cotoroid_formats::twoda::TwoDa::parse(&b).ok())
        else {
            return out;
        };
        let gui = resources
            .read("galaxymap", cotoroid_resources::ResourceType::Gui)
            .ok()
            .flatten()
            .and_then(|b| cotoroid_formats::gff::Gff::parse(&b).ok());
        let layout = crate::galaxy_layout::galaxy_layout(&table, gui.as_ref());
        let mut planets = VarDictionary::new();
        for p in &layout.planets {
            let mut d = VarDictionary::new();
            d.set("model", &GString::from(p.model.as_str()).to_variant());
            d.set("icon", &GString::from(p.icon.as_str()).to_variant());
            d.set("placed", p.at.is_some());
            let [x, y] = p.at.unwrap_or([0.5, 0.5]);
            d.set("x", f64::from(x));
            d.set("y", f64::from(y));
            planets.set(i64::try_from(p.row).unwrap_or(i64::MAX), &d.to_variant());
        }
        out.set("aspect", f64::from(layout.aspect));
        out.set("planets", &planets.to_variant());
        out
    }

    /// Queues `ChoosePlanet` with the planet row `planet`. Returns the
    /// command's id (read the answer with `galaxy_map_result`), or -1 when no
    /// module is loaded. The core validates it.
    #[func]
    fn choose_planet(&mut self, planet: i64) -> i64 {
        let (Some(stepper), Ok(planet)) = (self.stepper.as_mut(), i32::try_from(planet)) else {
            return -1;
        };
        saturating_i64(stepper.choose_planet(planet).0)
    }

    /// Queues `CancelGalaxyMap`. Returns the command's id, or -1.
    #[func]
    fn cancel_galaxy_map(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.cancel_galaxy_map().0))
    }

    /// Schedules `ChoosePlanet` for planet row `planet` at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --galaxy-pick TICK:PLANET`). Ids continue in call order. Returns the
    /// command's id, or -1.
    #[func]
    fn schedule_galaxy_pick(&mut self, tick: i64, planet: i64) -> i64 {
        let (Some(stepper), Ok(tick), Ok(planet)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            i32::try_from(planet),
        ) else {
            return -1;
        };
        saturating_i64(stepper.schedule_choose_planet(tick, planet).0)
    }

    /// Schedules `CancelGalaxyMap` at core tick `tick` (same meaning as
    /// `--galaxy-pick TICK:cancel`). Returns the command's id, or -1.
    #[func]
    fn schedule_galaxy_cancel(&mut self, tick: i64) -> i64 {
        let (Some(stepper), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return -1;
        };
        saturating_i64(stepper.schedule_cancel_galaxy_map(tick).0)
    }

    /// The answer to galaxy-map command `id`: `state` (`pending` until a batch
    /// has run, then `accepted`, `refused` or `superseded`), `reason` (the
    /// core's name of the refusal, for example
    /// `cannot_choose_planet:not_selectable`; empty unless refused) and
    /// `text` (a sentence, empty unless refused).
    #[func]
    fn galaxy_map_result(&self, id: i64) -> VarDictionary {
        let outcome = match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(stepper), Ok(raw)) => {
                stepper.galaxy_map_outcome(cotoroid_protocol::CommandId(raw))
            }
            _ => crate::stepper::GalaxyMapOutcome::Pending,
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
