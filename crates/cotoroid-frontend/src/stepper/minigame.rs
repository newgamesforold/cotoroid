// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigames in the stepper (protocol v36, ADR-0049 decision 9).
//! Engine-free, like the rest of the stepper; `world/minigame_api.rs`
//! forwards these calls to GDScript.
//!
//! * The session is the core's: [`PlayContext::Minigame`] in the control view
//!   while it is open, the moving state in [`WorldSnapshot::minigame`], the
//!   static scene from [`Query::MinigameScene`]. Nothing here decides an
//!   outcome.
//! * **The clock is never held.** The context is not among the ones
//!   [`holds_clock`](super::party_screen::holds_clock) stands still for.
//! * **Input is sent on change only.** [`Stepper::set_minigame_input`] queues
//!   [`CoreCommand::MinigameInput`] when the held steer or fire differs from
//!   the last one sent; a new session forgets the last one.
//! * **Aim deltas are quantised once**, here, to thousandths of a degree,
//!   rounding half to even, with the remainder carried to the next call so a
//!   slow mouse does not lose motion. The core sums a tick's deltas.

use cotoroid_protocol::{
    CommandId, CoreCommand, CoreEvent, MinigameKind, MinigameSceneView, MinigameView, PlayContext,
    Query, QueryResult,
};

use super::Stepper;

/// Largest steer, thousandths of full deflection.
pub const STEER_MAX: i16 = 1000;

/// The screen's bookkeeping. Presentation only.
#[derive(Debug, Default)]
pub(super) struct MinigameUi {
    /// Sessions opened so far.
    serial: u64,
    /// The last held input sent.
    last_input: Option<(i16, bool, bool)>,
    /// Aim carried over from the last quantisation, in thousandths of a
    /// degree, per axis.
    residual: (f64, f64),
    /// Presentation events not yet taken by the scene, oldest first.
    events: Vec<CoreEvent>,
}

/// Most events kept for the scene; older ones drop.
const EVENT_CAP: usize = 512;

/// The core mode for the setting "Minigames: stand in (win)" (ADR-0049
/// decision 9): on is `Win`, off is `Play`.
#[must_use]
pub fn minigame_mode_for(stand_in: bool) -> cotoroid_core::minigame::MinigameMode {
    if stand_in {
        cotoroid_core::minigame::MinigameMode::Win
    } else {
        cotoroid_core::minigame::MinigameMode::Play
    }
}

fn is_minigame_event(event: &CoreEvent) -> bool {
    matches!(
        event,
        CoreEvent::MinigameOpened { .. }
            | CoreEvent::MinigameClosed { .. }
            | CoreEvent::MinigameShot { .. }
            | CoreEvent::MinigameBulletEnded { .. }
            | CoreEvent::MinigameContact { .. }
            | CoreEvent::MinigameDamaged { .. }
            | CoreEvent::MinigameFollowerDied { .. }
            | CoreEvent::MinigameAnimation { .. }
            | CoreEvent::MinigameAnimationRemoved { .. }
    )
}

/// Rounds half to even, as the aim deltas are quantised.
#[must_use]
pub fn quantise_mdeg(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    // Saturating float-to-int cast.
    value.round_ties_even() as i32
}

impl Stepper {
    /// Whether the latest snapshot says a real minigame is open.
    #[must_use]
    pub fn minigame_open(&self) -> bool {
        matches!(self.current.control.context, PlayContext::Minigame { .. })
    }

    /// The kind of the open minigame.
    #[must_use]
    pub fn minigame_kind(&self) -> Option<MinigameKind> {
        match self.current.control.context {
            PlayContext::Minigame { kind } => Some(kind),
            _ => None,
        }
    }

    /// Counts sessions opened; a scene that sees it change rebuilds.
    #[must_use]
    pub fn minigame_serial(&self) -> u64 {
        self.minigame_ui.serial
    }

    /// The moving state of the open session, from the latest snapshot.
    #[must_use]
    pub fn minigame_view(&self) -> Option<&MinigameView> {
        self.current.minigame.as_ref()
    }

    /// The static scene of the open session, from the core's pure
    /// [`Query::MinigameScene`].
    #[must_use]
    pub fn minigame_scene(&self) -> Option<MinigameSceneView> {
        self.world
            .query(&[Query::MinigameScene])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::MinigameScene(view) => view,
                _ => None,
            })
    }

    /// Sets the held input. Queues `MinigameInput` only when it differs from
    /// the last one sent; returns the command's id then.
    pub fn set_minigame_input(&mut self, steer: i16, fire: bool, jump: bool) -> Option<CommandId> {
        let now = (steer.clamp(-STEER_MAX, STEER_MAX), fire, jump);
        if self.minigame_ui.last_input == Some(now) {
            return None;
        }
        self.minigame_ui.last_input = Some(now);
        Some(self.queue(CoreCommand::MinigameInput {
            steer: now.0,
            fire: now.1,
            jump: now.2,
        }))
    }

    /// Turns the aim by `x_deg` and `z_deg` degrees (the two aim axes).
    /// Quantised half-even to thousandths of a degree with the remainder
    /// carried; nothing is queued when both come to zero.
    pub fn add_minigame_aim(&mut self, x_deg: f64, z_deg: f64) -> Option<CommandId> {
        let (rx, rz) = self.minigame_ui.residual;
        let wx = if x_deg.is_finite() {
            x_deg * 1000.0
        } else {
            0.0
        } + rx;
        let wz = if z_deg.is_finite() {
            z_deg * 1000.0
        } else {
            0.0
        } + rz;
        let (qx, qz) = (quantise_mdeg(wx), quantise_mdeg(wz));
        self.minigame_ui.residual = (wx - f64::from(qx), wz - f64::from(qz));
        if qx == 0 && qz == 0 {
            return None;
        }
        Some(self.queue(CoreCommand::MinigameAim {
            x_mdeg: qx,
            z_mdeg: qz,
        }))
    }

    /// Takes the minigame events seen since the last call (opened, closed,
    /// shots, bullets ended, contacts, damage, deaths, animations).
    pub fn take_minigame_events(&mut self) -> Vec<CoreEvent> {
        std::mem::take(&mut self.minigame_ui.events)
    }

    /// Reads the minigame events of a tick.
    pub(super) fn note_minigame_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            if is_minigame_event(event) {
                self.minigame_ui.events.push(event.clone());
                let over = self.minigame_ui.events.len().saturating_sub(EVENT_CAP);
                self.minigame_ui.events.drain(..over);
            }
            match event {
                CoreEvent::MinigameOpened { .. } => {
                    self.minigame_ui.serial += 1;
                    self.minigame_ui.last_input = None;
                    self.minigame_ui.residual = (0.0, 0.0);
                }
                CoreEvent::MinigameClosed { .. } => {
                    self.minigame_ui.last_input = None;
                    self.minigame_ui.residual = (0.0, 0.0);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_maps_to_win_or_play() {
        use cotoroid_core::minigame::MinigameMode;
        assert_eq!(minigame_mode_for(true), MinigameMode::Win);
        assert_eq!(minigame_mode_for(false), MinigameMode::Play);
    }

    #[test]
    fn aim_deltas_quantise_half_even() {
        assert_eq!(quantise_mdeg(0.5), 0);
        assert_eq!(quantise_mdeg(1.5), 2);
        assert_eq!(quantise_mdeg(2.5), 2);
        assert_eq!(quantise_mdeg(-0.5), 0);
        assert_eq!(quantise_mdeg(-1.5), -2);
        assert_eq!(quantise_mdeg(f64::NAN), 0);
        assert_eq!(quantise_mdeg(f64::INFINITY), 0);
    }
}
