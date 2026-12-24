// SPDX-License-Identifier: GPL-3.0-or-later

//! Rapid transit (ADR-0048 amendment 1): the map screen's return
//! button. The original shows a button on the map screen that content labels
//! with `SetReturnStrref` ("Return to Hideout", "Return to Ebon Hawk",
//! "Transit Back"); pressing it closes the map and, unless the area is
//! unescapable, runs the content script [`TRANSIT_SCRIPT`]. The destination
//! and the "Transit Back" bookkeeping are that script's; the core only checks
//! that the button is on and runs it.
//!
//! * **State** is the presentation state `SetReturnStrref` already keeps
//!   ([`ReturnButtonView`]) plus the area's unescapable flag. This module adds
//!   no saved field.
//! * **Command.** [`CoreCommand::RapidTransit`] acts at once, in submission
//!   order with the screens' commands, and runs the script with the party
//!   leader as `OBJECT_SELF` (the galaxy map's choice, ADR-0040; the reference
//!   engines run the script with no caller). Refusals are
//!   [`TransitRefusal`], in check order.
//! * **Opening the map.** [`CoreCommand::MapOpened`] runs [`OPEN_SCRIPT`]
//!   (`k_sup_guiopen`, leader as owner), which in the content calls
//!   `SetReturnStrref` for this opening; the frontend sends it each time the
//!   map opens. A missing script does nothing.
//! * **Opening the map.** [`CoreCommand::MapOpened`] runs [`OPEN_SCRIPT`]
//!   (`k_sup_guiopen`, leader as owner), which in the content calls
//!   `SetReturnStrref` for this opening; the frontend sends it each time the
//!   map opens. A missing script does nothing.
//! * **Admission** ([`World::transit_admission`]):
//!   not unescapable, party within 30 m of the leader, no hostile spotter. The
//!   control starts every module shown with the default strrefs; a missing
//!   script is ignored. Combat as such does not refuse it.
//!
//! The one name the engine owns is the script, as the original's GUI does.

use cotoroid_protocol::{
    CommandClass, CoreCommand, PlayContext, RejectReason, ReturnButtonView, ScriptObject,
    ScriptSource, TransitRefusal,
};

use crate::script::EventData;
use crate::world::World;

/// The label string reference every module load starts with.
pub const DEFAULT_LABEL_STRREF: i32 = 32179;

/// The confirmation query string reference every module
/// load starts with.
pub const DEFAULT_QUERY_STRREF: i32 = 42120;

/// The party cohesion limit in millimetres (30 m, inclusive).
const SPREAD_LIMIT_MM: i64 = 30_000;

/// The refusal message string reference of a refusal, if it has one.
/// `NoReturnButton` shows the fallback of the recorded reason `0`.
#[must_use]
pub const fn transit_refusal_strref(r: TransitRefusal) -> Option<u32> {
    match r {
        TransitRefusal::Unescapable | TransitRefusal::NoReturnButton => Some(38451),
        TransitRefusal::PartySpread => Some(38452),
        TransitRefusal::HostileSpotter => Some(38462),
        _ => None,
    }
}

/// The script the map's return button runs (the original's GUI names it).
pub const TRANSIT_SCRIPT: &str = "k_sup_gohawk";

/// The script the map runs when it opens (the original's GUI names it); it
/// shows or hides the return button.
pub const OPEN_SCRIPT: &str = "k_sup_guiopen";

/// A stable snake-case name of a refusal (counters, CLI).
#[must_use]
pub const fn transit_refusal_name(r: TransitRefusal) -> &'static str {
    match r {
        TransitRefusal::NotInWorld => "not_in_world",
        TransitRefusal::InputLocked => "input_locked",
        TransitRefusal::NoReturnButton => "no_return_button",
        TransitRefusal::Unescapable => "unescapable",
        TransitRefusal::NoScript => "no_script",
        TransitRefusal::PartySpread => "party_spread",
        TransitRefusal::HostileSpotter => "hostile_spotter",
        // Non-exhaustive: a refusal this code does not know.
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

/// Whether `body` is the transit command.
pub(crate) fn is_transit_command(body: &CoreCommand) -> bool {
    matches!(body, CoreCommand::RapidTransit | CoreCommand::MapOpened)
}

impl World {
    /// The map's return control as the original keeps it: what the last
    /// `SetReturnStrref` set, or the defaults of every module load: shown, label [`DEFAULT_LABEL_STRREF`], query
    /// [`DEFAULT_QUERY_STRREF`].
    #[must_use]
    pub fn return_button_view(&self) -> ReturnButtonView {
        self.presentation.return_button.unwrap_or(ReturnButtonView {
            shown: true,
            strref: DEFAULT_LABEL_STRREF,
            message_strref: DEFAULT_QUERY_STRREF,
        })
    }

    /// Whether the map's return button is shown (`bShow`; true until a script
    /// says otherwise) and no script turned the area's
    /// transit off (`SetDisableTransit`, KotOR II).
    #[must_use]
    pub fn return_button_shown(&self) -> bool {
        self.return_button_view().shown && !self.transit_disabled()
    }

    /// The return admission gate, in strict priority order:
    /// the area is not unescapable, every active party member is within 30 m
    /// (3D, inclusive) of the leader, and no hostile creature has a party
    /// member marked seen. The first failure is the answer.
    pub fn transit_admission(&self) -> Result<(), TransitRefusal> {
        if self.area_unescapable() {
            return Err(TransitRefusal::Unescapable);
        }
        let party = self.control.party();
        if let Some(leader) = self
            .control
            .leader()
            .and_then(|l| self.entities.get(&l))
            .map(|e| e.position)
        {
            let limit = SPREAD_LIMIT_MM * SPREAD_LIMIT_MM;
            for m in party {
                let Some(p) = self.entities.get(m).map(|e| e.position) else {
                    continue;
                };
                let (dx, dy, dz) = (
                    i128::from(p.x_mm - leader.x_mm),
                    i128::from(p.y_mm - leader.y_mm),
                    i128::from(p.z_mm - leader.z_mm),
                );
                if dx * dx + dy * dy + dz * dz > i128::from(limit) {
                    return Err(TransitRefusal::PartySpread);
                }
            }
        }
        let spotted = self.perception.perceivers.iter().any(|(&hostile, p)| {
            !party.contains(&hostile)
                && party.iter().any(|m| {
                    p.seen.contains(m)
                        && crate::faction::hostility(self, *m, hostile)
                            == crate::faction::Hostility::Hostile
                })
        });
        if spotted {
            return Err(TransitRefusal::HostileSpotter);
        }
        Ok(())
    }

    /// Whether the return button works now: the admission gate passes and
    /// the button is shown. A world context or a lock can
    /// still refuse the command.
    #[must_use]
    pub fn return_button_enabled(&self) -> bool {
        self.return_button_shown() && self.transit_admission().is_ok()
    }

    /// Why activating the button is refused now: the first
    /// admission failure, else [`TransitRefusal::NoReturnButton`] when
    /// `bShow` is off; `None` when the press asks for confirmation.
    #[must_use]
    pub fn return_button_refusal(&self) -> Option<TransitRefusal> {
        self.transit_admission()
            .err()
            .or_else(|| (!self.return_button_shown()).then_some(TransitRefusal::NoReturnButton))
    }

    /// Runs `RapidTransit`: validated, then the script runs at once.
    pub(crate) fn run_transit_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        if !is_transit_command(body) {
            return Err(RejectReason::UnsupportedCommand);
        }
        match body {
            CoreCommand::MapOpened => self.try_map_opened(),
            _ => self.try_transit(),
        }
        .map_err(RejectReason::CannotTransit)
    }

    /// `MapOpened`: runs the map-open script, which may show the return
    /// button. A missing script does nothing.
    fn try_map_opened(&mut self) -> Result<(), TransitRefusal> {
        if self.control.context() != PlayContext::World {
            return Err(TransitRefusal::NotInWorld);
        }
        let Some(program) = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(OPEN_SCRIPT).cloned())
        else {
            return Ok(());
        };
        let owner = self
            .control
            .leader()
            .map_or(ScriptObject::Module, ScriptObject::Entity);
        let _ = self.run_program(
            &program,
            None,
            owner,
            ScriptSource::MapOpened,
            EventData::default(),
        );
        Ok(())
    }

    fn try_transit(&mut self) -> Result<(), TransitRefusal> {
        if self.control.context() != PlayContext::World {
            return Err(TransitRefusal::NotInWorld);
        }
        if self
            .control
            .check_class(Some(CommandClass::Interaction))
            .is_err()
        {
            return Err(TransitRefusal::InputLocked);
        }
        if let Some(refusal) = self.return_button_refusal() {
            return Err(refusal);
        }
        // The engine never tests for the script; a
        // missing one is ignored, the map stays closed, no error is shown.
        let Some(program) = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(TRANSIT_SCRIPT).cloned())
        else {
            return Ok(());
        };
        let owner = self
            .control
            .leader()
            .map_or(ScriptObject::Module, ScriptObject::Entity);
        let _ = self.run_program(
            &program,
            None,
            owner,
            ScriptSource::RapidTransit,
            EventData::default(),
        );
        Ok(())
    }
}
