// SPDX-License-Identifier: GPL-3.0-or-later

//! How the game ended, for the screens (ADR-0050): the kind the core sent
//! with `GameEnded` and the credits text to roll for the campaign's end.

use cotoroid_protocol::GameEndKind;

use super::Stepper;
use crate::credits::CreditRows;

impl Stepper {
    /// Gives the stepper the credits rows, read once when a session opens
    /// (see [`crate::credits`]).
    pub fn set_credits(&mut self, rows: CreditRows) {
        self.credits = rows;
    }

    /// How the game ended: `""` while it goes on, `"over"` for a loss,
    /// `"credits"` for the campaign's end (ADR-0050).
    #[must_use]
    pub fn game_end_kind(&self) -> &'static str {
        match self.world.game_end_kind() {
            None => "",
            Some(GameEndKind::Credits) => "credits",
            Some(_) => "over",
        }
    }

    /// The text of the credits rows from the attached talk table, in row
    /// order, each trimmed; a row the table has no text for is left out.
    #[must_use]
    pub fn credit_lines(&self) -> Vec<String> {
        self.credits
            .strrefs()
            .iter()
            .filter_map(|&strref| self.talk_text(strref))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stepper::StepperConfig;

    fn stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(loaded.world, StepperConfig::new(0))
    }

    #[test]
    fn a_game_that_goes_on_has_no_end_kind_and_no_credit_lines() {
        let s = stepper();
        assert_eq!(s.game_end_kind(), "");
        assert!(s.credit_lines().is_empty());
    }
}
