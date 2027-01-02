// SPDX-License-Identifier: GPL-3.0-or-later
//! What is round the screen of a computer, in place of the world: the console itself, drawn after the ones that stand in the
//! areas (section 6 of `specs/ui-design-language.md`). Nothing of it can be used.

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::ScriptObject;
use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::ui::Painter;

use crate::ui::kit::u;

/// The model of the computers that the Rakata have left.
const OF_STONE: &str = "plc_rakatcom";
/// What is there if the shader is not.
const PLAIN: Color = Color::rgb(0x12, 0x15, 0x1E);

/// Its shader. A resource of the tree, or absent if there is none.
#[derive(Debug)]
struct Surround(CanvasShader);

/// Make the shader, so that it is there when the first computer is used.
pub fn install(tree: &mut Tree) {
    let shader = tree.resource::<Gpu>().and_then(|gpu| {
        CanvasShader::new(gpu, "console", include_str!("console.wgsl"))
            .inspect_err(|error| log::warn!("there is nothing round computer screens: {error}"))
            .ok()
    });
    if let Some(shader) = shader {
        tree.insert_resource(Surround(shader));
    }
}

/// What a computer is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Make {
    #[default]
    Steel,
    Stone,
}

impl Make {
    /// By the model of whatever one speaks with.
    pub fn of(stepper: &Stepper, owner: ScriptObject) -> Self {
        let ScriptObject::Entity(id) = owner else {
            return Self::Steel;
        };
        let about = stepper
            .index_of(id)
            .and_then(|at| stepper.entity_descriptor(at));
        match about.and_then(|about| about.model.as_deref()) {
            Some(model) if model.eq_ignore_ascii_case(OF_STONE) => Self::Stone,
            _ => Self::Steel,
        }
    }
}

/// Where a camera of the area is seen, above a screen that begins at `top`. It is as wide as the window allows.
#[must_use]
pub fn opening(window: Vec2, top: f32) -> Rect {
    let (side, above) = (u(1.6), u(1.4));
    Rect::new(
        side,
        above,
        window.x - 2.0 * side,
        (top - u(2.4) - above).max(0.0),
    )
}

/// Draw it over all of a widget that covers the window, round a screen. The world is only seen through `view`, and its lamps have been
/// going for so many seconds.
pub fn paint(
    tree: &Tree,
    painter: &mut Painter<'_>,
    (make, seconds): (Make, f32),
    screen: Rect,
    view: Option<Rect>,
) {
    let everything = painter.rect();
    let Some(Surround(shader)) = tree.resource::<Surround>() else {
        if view.is_none() {
            painter.canvas.fill_rect(everything, PLAIN);
        }
        return;
    };
    let size = everything.size();
    let share = |place: Rect| {
        let (middle, half) = (place.center() / size.y, place.size() / 2.0 / size.y);
        [middle.x, middle.y, half.x, half.y]
    };
    let params = [
        [size.x, size.y, seconds, f32::from(make as u8)],
        share(screen),
        view.map_or([0.0; 4], share),
    ];
    let material = CanvasMaterial::new(shader).with_params(&params);
    painter.canvas.set_material(Some(&material));
    painter.canvas.fill_rect(everything, Color::WHITE);
    painter.canvas.set_material(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_is_seen_between_the_top_of_the_window_and_the_screen() {
        for (window, top) in [
            (Vec2::new(1440.0, 810.0), 500.0),
            (Vec2::new(960.0, 540.0), 230.0),
        ] {
            let view = opening(window, top);
            assert!(view.size().y > window.y * 0.3);
            assert!(view.center().y + view.size().y / 2.0 < top);
            assert!((view.center().x - window.x / 2.0).abs() < 0.01);
            assert!(view.size().x < window.x);
        }
        assert_eq!(opening(Vec2::new(960.0, 540.0), 10.0).size().y, 0.0);
    }
}
