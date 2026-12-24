// SPDX-License-Identifier: GPL-3.0-or-later

//! Rapid transit in the stepper (ADR-0048 amendment 1). Engine-free,
//! like the rest of the stepper; `world/area_map_api.rs` forwards these calls
//! to GDScript.
//!
//! * The button's state is the core's: what `SetReturnStrref` set (in the
//!   snapshot's presentation view) and the area's unescapable flag. Its label
//!   and query are talk-table text, resolved here.
//! * The press is [`CoreCommand::RapidTransit`]. The core validates it and
//!   runs the content script; nothing here decides an outcome.

use cotoroid_protocol::{CommandId, CommandOutcome, CoreCommand, RejectReason, TransitRefusal};

use super::Stepper;

/// The map's return button as a frontend draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReturnButton {
    /// Always true now: the button is drawn, dimmed when not `enabled`.
    pub shown: bool,
    /// The admission gate passes and `bShow` is on.
    pub enabled: bool,
    /// The label (talk-table text of the label reference; empty when none).
    pub label: String,
    /// The confirmation text. The dialog always appears; the text is
    /// empty when the string reference resolves to nothing.
    pub query: String,
    /// Why a press is refused now (`unescapable`, `party_spread`,
    /// `hostile_spotter`, `no_return_button`); empty when it asks to confirm.
    pub reason: String,
    /// The refusal modal's body: talk-table text of the refusal's string
    /// reference, resolved here at display time; empty when none.
    pub refusal_text: String,
}

/// What became of a `RapidTransit` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitOutcome {
    /// No tick has decided it yet.
    Pending,
    /// The core accepted it and ran the script.
    Accepted,
    /// The core refused it.
    Refused(RejectReason),
    /// A later command replaced it.
    Superseded,
}

impl TransitOutcome {
    /// `pending`, `accepted`, `refused` or `superseded`.
    #[must_use]
    pub fn state(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Refused(_) => "refused",
            Self::Superseded => "superseded",
        }
    }

    /// The core's name of the refusal (`cannot_transit:unescapable`), empty
    /// unless refused.
    #[must_use]
    pub fn reason(self) -> String {
        match self {
            Self::Refused(r) => cotoroid_core::control::reject_name(r),
            _ => String::new(),
        }
    }

    /// A sentence for a refusal (empty otherwise). Presentation text only.
    #[must_use]
    pub fn sentence(self) -> String {
        match self {
            Self::Refused(RejectReason::CannotTransit(r)) => match r {
                TransitRefusal::NotInWorld => "You cannot do that now.".to_owned(),
                TransitRefusal::InputLocked => "You cannot do that right now.".to_owned(),
                TransitRefusal::NoReturnButton => "There is nowhere to return to.".to_owned(),
                TransitRefusal::Unescapable => "You cannot leave this area that way.".to_owned(),
                TransitRefusal::NoScript => "The way back is not available.".to_owned(),
                TransitRefusal::PartySpread | TransitRefusal::HostileSpotter => String::new(),
                _ => format!("Refused ({}).", self.reason()),
            },
            Self::Refused(_) => format!("Refused ({}).", self.reason()),
            _ => String::new(),
        }
    }
}

impl Stepper {
    /// The map's return button from the world: the control (shipped defaults
    /// until a script sets it), the admission gate
    /// and the refusal text, all resolved from the talk table now.
    #[must_use]
    pub fn return_button(&self) -> ReturnButton {
        let view = self.world.return_button_view();
        let text = |strref: i32| {
            u32::try_from(strref)
                .ok()
                .and_then(|s| self.talk_text(s))
                .unwrap_or_default()
        };
        let refusal = self.world.return_button_refusal();
        ReturnButton {
            shown: true,
            enabled: refusal.is_none(),
            label: text(view.strref),
            query: text(view.message_strref),
            reason: refusal
                .map_or("", cotoroid_core::transit::transit_refusal_name)
                .to_owned(),
            refusal_text: refusal
                .and_then(cotoroid_core::transit::transit_refusal_strref)
                .and_then(|s| self.talk_text(s))
                .unwrap_or_default(),
        }
    }

    /// Whether a script turned the map off (`DisableMap`, KotOR II).
    #[must_use]
    pub fn map_disabled(&self) -> bool {
        self.world.map_disabled()
    }

    /// Queues `RapidTransit`. The core validates it and runs the script.
    pub fn rapid_transit(&mut self) -> CommandId {
        self.queue(CoreCommand::RapidTransit)
    }

    /// Queues `MapOpened`: the map screen opened, so the content's open
    /// script may show or hide the return button. Read the button after the
    /// answer (`transit_outcome`) is no longer pending.
    pub fn map_opened(&mut self) -> CommandId {
        self.queue(CoreCommand::MapOpened)
    }

    /// The result of the transit command `id`.
    #[must_use]
    pub fn transit_outcome(&self, id: CommandId) -> TransitOutcome {
        match self.result(id) {
            None => TransitOutcome::Pending,
            Some((_, CommandOutcome::Accepted { .. })) => TransitOutcome::Accepted,
            Some((_, CommandOutcome::Rejected(r))) => TransitOutcome::Refused(r),
            Some((_, _)) => TransitOutcome::Superseded,
        }
    }
}
