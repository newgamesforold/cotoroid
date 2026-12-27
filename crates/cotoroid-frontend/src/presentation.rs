// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free helpers for drawing the core's presentation state (protocol
//! v10, ADR-0029): the fade as a colour with an opacity, the camera order as
//! a yaw, and a line of text for the HUD. Nothing here times anything: the
//! core computed the opacity for the snapshot's tick, and the frontend only
//! draws it.

use cotoroid_protocol::{CameraView, FadeView, PresentationView};

use crate::stepper::facing_to_yaw;

/// The fade as red, green, blue and alpha, each in `0.0..=1.0` (the core's
/// thousandths over 1000).
#[must_use]
pub fn fade_rgba(fade: &FadeView) -> [f32; 4] {
    let c = |v: u16| f32::from(v.min(1000)) / 1000.0;
    [
        c(fade.colour[0]),
        c(fade.colour[1]),
        c(fade.colour[2]),
        c(fade.alpha_permille),
    ]
}

/// The yaw (radians about the up axis, as an entity's) the camera was
/// ordered to, or `None` before any order. The orbit camera's yaw `y` looks
/// along `(-sin y, -cos y)`, the same convention as an entity's yaw, so the
/// ordered facing is the camera's yaw.
#[must_use]
pub fn camera_order_yaw(camera: &CameraView) -> Option<f64> {
    camera.facing.map(facing_to_yaw)
}

/// One HUD line: the fade, the area flag, the camera order.
#[must_use]
pub fn presentation_text(view: &PresentationView) -> String {
    let fade = &view.fade;
    format!(
        "fade {:?} {:?} alpha {} | unescapable {} | camera orders {} mode {}",
        fade.phase,
        fade.direction,
        fade.alpha_permille,
        view.unescapable,
        view.camera.facing_serial,
        view.camera
            .mode
            .map_or_else(|| "-".to_owned(), |m| m.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{Facing, FadeDirection, FadePhase, Tick};

    #[test]
    fn the_fade_is_thousandths_over_one_thousand() {
        let fade = FadeView {
            phase: FadePhase::Ramping,
            direction: FadeDirection::Out,
            colour: [1000, 500, 0],
            alpha_permille: 250,
            start: Tick(1),
            end: Tick(9),
        };
        assert_eq!(fade_rgba(&fade), [1.0, 0.5, 0.0, 0.25]);
        let clear = FadeView::default();
        assert_eq!(fade_rgba(&clear)[3], 0.0);
    }

    #[test]
    fn an_ordered_facing_is_the_cameras_yaw() {
        let mut camera = CameraView::default();
        assert_eq!(camera_order_yaw(&camera), None);
        camera.facing = Some(Facing(16_384));
        let yaw = camera_order_yaw(&camera).expect("ordered");
        assert!((yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn the_hud_line_has_numbers_only() {
        let view = PresentationView {
            unescapable: true,
            camera: CameraView {
                mode: Some(1),
                facing_serial: 2,
                ..CameraView::default()
            },
            ..PresentationView::default()
        };
        assert_eq!(
            presentation_text(&view),
            "fade Clear In alpha 0 | unescapable true | camera orders 2 mode 1"
        );
    }
}
