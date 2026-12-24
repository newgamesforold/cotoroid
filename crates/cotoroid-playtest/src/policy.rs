// SPDX-License-Identifier: GPL-3.0-or-later

use crate::decision::Decision;
use crate::observation::Observation;

/// Abstract policy driving playtest decisions.
pub trait Policy: Send {
    /// Policy identifier (e.g. "endar-spire-v8").
    fn name(&self) -> &'static str;

    /// Formulate a decision given the current observation.
    fn decide(&mut self, obs: &Observation<'_>) -> Decision;
}
