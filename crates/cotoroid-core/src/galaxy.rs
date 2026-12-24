// SPDX-License-Identifier: GPL-3.0-or-later

//! The galaxy map (ADR-0040, `specs/travel.md`): which planets the map
//! draws, which of them can be picked, the planet last selected, and the
//! modal screen `ShowGalaxyMap` opens.
//!
//! * **State** ([`GalaxyState`]). Two bit masks over the rows of the planet
//!   table (`planetary.2da`): *available* (`SetPlanetAvailable`, the planets
//!   the map draws) and *selectable* (`SetPlanetSelectable`, the planets that
//!   can be picked), the selected row (`GetSelectedPlanet`), the point count
//!   an original save keeps (`GlxyMapNumPnts`) and the screen, when one is
//!   asked for. An original save keeps the available mask and the selected
//!   row (`GlxyMap` of `PARTYTABLE.res`); selectability is not saved by the
//!   original, the content sets it again on every opening. The available mask
//!   is kept as the raw 32-bit value, bits no row owns included. The state is
//!   saved by Cotoroid saves (ADR-0031 amendment 12) and travels across module
//!   changes.
//! * **The table** ([`PlanetTable`]) is content: `planetary.2da` is read when
//!   a module is loaded or a save is restored, is never saved and never
//!   hashed. Its row count bounds the planet numbers the routines accept;
//!   without a table the bound is the width of the masks.
//! * **The screen.** `ShowGalaxyMap(nPlanet)` selects `nPlanet` and asks for
//!   the screen. A request waits while a conversation or another screen holds
//!   the play context, and **opens** in the first galaxy phase in which the
//!   context is the world: [`PlayContext::GalaxyMap`], the leader's steer
//!   ends and [`CoreEvent::GalaxyMapOpened`] is emitted. The world is not
//!   frozen by the core: a frontend holds the clock with `World::apply`
//!   (ADR-0013 decision 6).
//! * **Choosing.** [`CoreCommand::ChoosePlanet`] is the original's Accept
//!   button: the planet must be a row of the table, available, selectable and
//!   not the planet the map opened on. The planet becomes the selected one,
//!   the screen closes and, in the same tick's galaxy phase, the **selection
//!   script** runs with the party leader as `OBJECT_SELF` ([`SELECTION_SCRIPT`]).
//!   Everything that follows (the cutscene modules, the Ebon Hawk, the planet)
//!   is that script and the scripts it starts: the core only starts the first
//!   one. [`CoreCommand::CancelGalaxyMap`] closes the screen and runs nothing.
//!
//! Nothing here names a planet, global, module or tag of the game. The one
//! name the engine owns is the selection script, as the original's GUI does
//! (the GUI file does not name it).

use std::sync::Arc;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, GalaxyMapEnd, GalaxyMapView, PlanetRefusal, PlanetView, PlayContext,
    RejectReason, RowText, ScriptObject, ScriptSource, SteerStopReason,
};
use serde::{Deserialize, Serialize};

use crate::script::EventData;
use crate::world::World;

/// The script the engine runs when a planet is picked (lowercase resref).
/// The original's galaxy-map screen runs this global script with the party
/// leader as the owner; no resource names it, so the engine does (and the
/// module load reads it into the engine when a loaded script calls
/// `ShowGalaxyMap`).
pub const SELECTION_SCRIPT: &str = "k_sup_galaxymap";

/// The width of the masks: the highest planet number is one less.
pub const MAX_PLANETS: u32 = 32;

/// The point count of a world that has not read one from an original save
/// (`GlxyMapNumPnts` is 16 in every original save examined).
pub const DEFAULT_POINTS: u32 = 16;

/// One row of the planet table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanetRow {
    /// `label`.
    pub label: String,
    /// `name`: a talk-table reference.
    pub name_ref: Option<i32>,
    /// `description`: a talk-table reference.
    pub description_ref: Option<i32>,
    /// `guitag` (lowercase; empty when the row has none).
    pub gui_tag: String,
}

/// The planet table (`planetary.2da`), content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanetTable {
    rows: Vec<PlanetRow>,
}

impl PlanetTable {
    /// The table from a parsed 2DA. A cell that is blank or not a number
    /// gives no reference; the columns are `label`, `name`, `description`
    /// and `guitag`.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let text = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|c| !c.is_empty() && *c != "****")
        };
        let reference = |row: usize, column: &str| {
            text(row, column)
                .and_then(|c| c.parse::<i32>().ok())
                .filter(|r| *r >= 0)
        };
        let rows = (0..table.row_count())
            .map(|row| PlanetRow {
                label: text(row, "label").unwrap_or_default().to_owned(),
                name_ref: reference(row, "name"),
                description_ref: reference(row, "description"),
                gui_tag: text(row, "guitag").unwrap_or_default().to_ascii_lowercase(),
            })
            .collect();
        Self { rows }
    }

    /// The rows in table order.
    #[must_use]
    pub fn rows(&self) -> &[PlanetRow] {
        &self.rows
    }

    /// The row count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The screen a script asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapScreen {
    /// The planet the call named: where the party is, per the content.
    pub(crate) here: i32,
    /// Open now (otherwise the request waits for the world context).
    pub(crate) open: bool,
}

impl MapScreen {
    /// The planet the call named.
    #[must_use]
    pub fn here(&self) -> i32 {
        self.here
    }

    /// Whether the screen is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// Galaxy-map counters (tooling; not saved, not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GalaxyStats {
    /// `ShowGalaxyMap` calls accepted.
    pub requested: u64,
    /// Calls refused because a screen was open.
    pub busy: u64,
    /// Screens opened.
    pub opened: u64,
    /// Screens closed by a pick.
    pub chosen: u64,
    /// Screens closed by `CancelGalaxyMap`.
    pub cancelled: u64,
    /// `ChoosePlanet` and `CancelGalaxyMap` commands, by outcome.
    pub commands: std::collections::BTreeMap<String, u64>,
    /// Routine calls whose planet number is not a row (ignored or answered
    /// false), by routine name.
    pub bad_planet: std::collections::BTreeMap<String, u64>,
    /// `GetIsLiveContentAvailable` calls (counted; the answer is whether the package module is installed).
    pub live_content_asked: u64,
    /// Selection scripts run.
    pub scripts_run: u64,
    /// Picks whose selection script was not loaded.
    pub scripts_missing: u64,
}

/// The saved state of the galaxy map (module docs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GalaxyState {
    /// Bit `i` is planet `i` available (the raw mask, unowned bits kept).
    pub(crate) available: u32,
    /// Bit `i` is planet `i` selectable.
    pub(crate) selectable: u32,
    /// `GetSelectedPlanet`; -1 before the first call.
    pub(crate) selected: i32,
    /// `GlxyMapNumPnts`.
    pub(crate) points: u32,
    /// The screen a script asked for, waiting or open.
    pub(crate) screen: Option<MapScreen>,
    /// A pick whose selection script has not run yet (between a command
    /// and the galaxy phase of the tick).
    pub(crate) script_pending: bool,
    #[serde(skip)]
    pub(crate) stats: GalaxyStats,
}

/// Equality of the state; the counters are not state.
impl PartialEq for GalaxyState {
    fn eq(&self, other: &Self) -> bool {
        self.available == other.available
            && self.selectable == other.selectable
            && self.selected == other.selected
            && self.points == other.points
            && self.screen == other.screen
            && self.script_pending == other.script_pending
    }
}

impl Eq for GalaxyState {}

impl Default for GalaxyState {
    fn default() -> Self {
        Self {
            available: 0,
            selectable: 0,
            selected: -1,
            points: DEFAULT_POINTS,
            screen: None,
            script_pending: false,
            stats: GalaxyStats::default(),
        }
    }
}

impl GalaxyState {
    /// Whether nothing was ever stored here: a world whose content never met
    /// the map saves no galaxy state at all, so its checkpoint bytes are
    /// those of the schema before the map (ADR-0031 amendment 12). The
    /// counters are not state.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The available mask.
    #[must_use]
    pub fn available_mask(&self) -> u32 {
        self.available
    }

    /// The selectable mask.
    #[must_use]
    pub fn selectable_mask(&self) -> u32 {
        self.selectable
    }

    /// `GetSelectedPlanet`.
    #[must_use]
    pub fn selected(&self) -> i32 {
        self.selected
    }

    /// The point count (`GlxyMapNumPnts`).
    #[must_use]
    pub fn points(&self) -> u32 {
        self.points
    }

    /// The screen, waiting or open.
    #[must_use]
    pub fn screen(&self) -> Option<&MapScreen> {
        self.screen.as_ref()
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> &GalaxyStats {
        &self.stats
    }

    /// Carried into the world of the next module (the counters are the run's).
    pub(crate) fn carry_from(&mut self, old: &Self) {
        // The counters are the run's: the old world has them all.
        *self = old.clone();
    }
}

/// A stable snake-case name of a refusal (counters, CLI).
#[must_use]
pub const fn planet_refusal_name(r: PlanetRefusal) -> &'static str {
    match r {
        PlanetRefusal::UnknownPlanet => "unknown_planet",
        PlanetRefusal::NotAvailable => "not_available",
        PlanetRefusal::NotSelectable => "not_selectable",
        PlanetRefusal::AlreadyThere => "already_there",
        // Non-exhaustive: a refusal this code does not know.
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

/// Whether `body` is a command of the screen.
pub(crate) fn is_galaxy_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::ChoosePlanet { .. } | CoreCommand::CancelGalaxyMap
    )
}

impl World {
    /// Attaches the planet table (the module load and a restore do this from
    /// the profile; tests and tools call it directly). Replaces what was
    /// attached.
    pub fn attach_planets(&mut self, table: &TwoDa) {
        self.planets = Some(Arc::new(PlanetTable::from_twoda(table)));
    }

    /// The attached planet table.
    #[must_use]
    pub fn planet_table(&self) -> Option<&PlanetTable> {
        self.planets.as_deref()
    }

    /// The galaxy map state.
    #[must_use]
    pub fn galaxy(&self) -> &GalaxyState {
        &self.galaxy
    }

    /// Whether the galaxy map is open now.
    #[must_use]
    pub fn galaxy_map_open(&self) -> bool {
        self.galaxy.screen.as_ref().is_some_and(|s| s.open)
    }

    /// The planet number as a mask bit, when it is a row of the table (or
    /// within the masks when there is no table).
    fn planet_bit(&self, planet: i32) -> Option<u32> {
        let n = u32::try_from(planet).ok().filter(|n| *n < MAX_PLANETS)?;
        if let Some(t) = self.planets.as_deref()
            && usize::try_from(n).is_ok_and(|n| n >= t.len())
        {
            return None;
        }
        Some(1 << n)
    }

    fn galaxy_bad(&mut self, routine: &str) {
        *self
            .galaxy
            .stats
            .bad_planet
            .entry(routine.to_owned())
            .or_insert(0) += 1;
    }

    /// `SetPlanetAvailable(nPlanet, bAvailable)`: a number that is not a row
    /// changes nothing (counted).
    pub(crate) fn galaxy_set_available(&mut self, planet: i32, on: bool) {
        match self.planet_bit(planet) {
            Some(bit) if on => self.galaxy.available |= bit,
            Some(bit) => self.galaxy.available &= !bit,
            None => self.galaxy_bad("SetPlanetAvailable"),
        }
    }

    /// `SetPlanetSelectable(nPlanet, bSelectable)`.
    pub(crate) fn galaxy_set_selectable(&mut self, planet: i32, on: bool) {
        match self.planet_bit(planet) {
            Some(bit) if on => self.galaxy.selectable |= bit,
            Some(bit) => self.galaxy.selectable &= !bit,
            None => self.galaxy_bad("SetPlanetSelectable"),
        }
    }

    /// `GetPlanetAvailable(nPlanet)`: false for a number that is not a row.
    pub(crate) fn galaxy_is_available(&mut self, planet: i32) -> bool {
        match self.planet_bit(planet) {
            Some(bit) => self.galaxy.available & bit != 0,
            None => {
                self.galaxy_bad("GetPlanetAvailable");
                false
            }
        }
    }

    /// `GetPlanetSelectable(nPlanet)`: false for a number that is not a row.
    pub(crate) fn galaxy_is_selectable(&mut self, planet: i32) -> bool {
        match self.planet_bit(planet) {
            Some(bit) => self.galaxy.selectable & bit != 0,
            None => {
                self.galaxy_bad("GetPlanetSelectable");
                false
            }
        }
    }

    /// `ShowGalaxyMap(nPlanet)`: selects `nPlanet` and asks for the screen.
    /// A call while a screen is open is refused (`false`, counted); one
    /// while a request waits replaces it.
    pub(crate) fn galaxy_request_screen(&mut self, planet: i32) -> bool {
        if self.galaxy_map_open() {
            self.galaxy.stats.busy += 1;
            return false;
        }
        self.galaxy.selected = planet;
        self.galaxy.screen = Some(MapScreen {
            here: planet,
            open: false,
        });
        self.galaxy.stats.requested += 1;
        true
    }

    /// The galaxy part of the tick: the selection script of a pick runs, then
    /// a waiting request opens when the context is the world.
    pub(crate) fn galaxy_phase(&mut self) {
        if self.galaxy.script_pending {
            self.galaxy.script_pending = false;
            self.run_selection_script();
        }
        let Some(screen) = self.galaxy.screen.as_ref() else {
            return;
        };
        if screen.open || !matches!(self.control.context(), PlayContext::World) {
            return;
        }
        let here = screen.here;
        if let Some(s) = self.galaxy.screen.as_mut() {
            s.open = true;
        }
        self.control.open_screen(PlayContext::GalaxyMap);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::GalaxyMap);
        }
        self.galaxy.stats.opened += 1;
        let tick = self.tick;
        self.out.push(CoreEvent::GalaxyMapOpened {
            tick,
            selected: here,
        });
    }

    fn run_selection_script(&mut self) {
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(SELECTION_SCRIPT).cloned());
        let Some(program) = program else {
            self.galaxy.stats.scripts_missing += 1;
            return;
        };
        self.galaxy.stats.scripts_run += 1;
        let owner = self
            .control
            .leader()
            .map_or(ScriptObject::Module, ScriptObject::Entity);
        let _ = self.run_program(
            &program,
            None,
            owner,
            ScriptSource::GalaxyMap,
            EventData::default(),
        );
    }

    /// The open screen as a frontend shows it (`Query::GalaxyMap`).
    #[must_use]
    pub fn galaxy_map_view(&self) -> Option<GalaxyMapView> {
        let screen = self.galaxy.screen.as_ref().filter(|s| s.open)?;
        let table = self.planets.as_deref();
        let count = table.map_or(self.galaxy.points as usize, PlanetTable::len);
        let planets = (0..count.min(MAX_PLANETS as usize))
            .map(|i| {
                let row = table.and_then(|t| t.rows().get(i));
                let (name_ref, name) = self.talk_text(row.and_then(|r| r.name_ref));
                let (description_ref, description) =
                    self.talk_text(row.and_then(|r| r.description_ref));
                let bit = 1u32 << i;
                PlanetView {
                    planet: RowText {
                        row: i32::try_from(i).unwrap_or(i32::MAX),
                        label: row.map(|r| r.label.clone()).unwrap_or_default(),
                        name_ref,
                        name,
                    },
                    description_ref,
                    description,
                    gui_tag: row.map(|r| r.gui_tag.clone()).unwrap_or_default(),
                    available: self.galaxy.available & bit != 0,
                    selectable: self.galaxy.selectable & bit != 0,
                }
            })
            .collect();
        Some(GalaxyMapView {
            here: screen.here,
            selected: self.galaxy.selected,
            planets,
        })
    }

    /// Runs `ChoosePlanet` or `CancelGalaxyMap` (validated and applied at
    /// once, like the party screen's commands).
    pub(crate) fn run_galaxy_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let result = self.galaxy_command(body);
        let key = match result {
            Ok(()) => "accepted".to_owned(),
            Err(r) => format!("rejected:{}", crate::control::reject_name(r)),
        };
        *self.galaxy.stats.commands.entry(key).or_insert(0) += 1;
        result
    }

    fn galaxy_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let Some(here) = self
            .galaxy
            .screen
            .as_ref()
            .filter(|s| s.open)
            .map(|s| s.here)
        else {
            return Err(RejectReason::NoGalaxyMap);
        };
        match body {
            CoreCommand::ChoosePlanet { planet } => {
                let refusal = self.check_pick(*planet, here);
                if let Some(r) = refusal {
                    return Err(RejectReason::CannotChoosePlanet(r));
                }
                self.galaxy.selected = *planet;
                self.galaxy.script_pending = true;
                self.galaxy.stats.chosen += 1;
                self.close_galaxy_map(GalaxyMapEnd::Chosen { planet: *planet });
                Ok(())
            }
            CoreCommand::CancelGalaxyMap => {
                self.galaxy.stats.cancelled += 1;
                self.close_galaxy_map(GalaxyMapEnd::Cancelled);
                Ok(())
            }
            _ => Err(RejectReason::UnsupportedCommand),
        }
    }

    /// Why a pick is refused, in the check order of the protocol.
    fn check_pick(&self, planet: i32, here: i32) -> Option<PlanetRefusal> {
        let Some(bit) = self.planet_bit(planet) else {
            return Some(PlanetRefusal::UnknownPlanet);
        };
        if self.galaxy.available & bit == 0 {
            return Some(PlanetRefusal::NotAvailable);
        }
        if self.galaxy.selectable & bit == 0 {
            return Some(PlanetRefusal::NotSelectable);
        }
        (planet == here).then_some(PlanetRefusal::AlreadyThere)
    }

    fn close_galaxy_map(&mut self, reason: GalaxyMapEnd) {
        self.galaxy.screen = None;
        self.control.close_screen();
        self.renotice_after_scene();
        let tick = self.tick;
        self.out.push(CoreEvent::GalaxyMapClosed { tick, reason });
    }

    /// Applies the `GlxyMap` of an original save's `PARTYTABLE.res`: the
    /// available mask (raw), the selected row and the point count. The
    /// selectable flags are not saved by the original, so they start clear.
    /// Returns the number of set mask bits at or above the point count (bits
    /// no planet row owns, kept as read).
    pub(crate) fn galaxy_apply_saved(&mut self, points: u32, mask: u32, selected: i32) -> u32 {
        self.galaxy.points = points;
        self.galaxy.available = mask;
        self.galaxy.selectable = 0;
        self.galaxy.selected = selected;
        let owned = if points >= MAX_PLANETS {
            u32::MAX
        } else {
            (1u32 << points) - 1
        };
        (mask & !owned).count_ones()
    }
}
