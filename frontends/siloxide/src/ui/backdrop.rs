// SPDX-License-Identifier: GPL-3.0-or-later
//! What is behind a page that covers the world: the grid that drifts, as in the Godot frontend (`ui_kit.gd`).

use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::ui::Painter;

/// How often it is drawn again, in seconds. It moves by a few pixels in a second.
const DRIFT: f64 = 1.0 / 30.0;

/// Its shader. A resource of the tree, or absent if there is none.
#[derive(Debug)]
struct Grid(CanvasShader);

/// Make the shader, so that it is there when the first page opens.
pub fn install(tree: &mut Tree) {
    let shader = tree.resource::<Gpu>().and_then(|gpu| {
        CanvasShader::new(gpu, "backdrop", include_str!("backdrop.wgsl"))
            .inspect_err(|error| log::warn!("there is no grid behind the pages: {error}"))
            .ok()
    });
    if let Some(shader) = shader {
        tree.insert_resource(Grid(shader));
    }
}

/// Draw it over all of a widget that covers the window.
pub fn draw(tree: &Tree, _: NodeId, painter: &mut Painter<'_>) {
    let everything = painter.rect();
    let Some(Grid(shader)) = tree.resource::<Grid>() else {
        painter
            .canvas
            .fill_rect(everything, super::theme::DEEP.with_alpha(250));
        return;
    };
    // The clock starts again after an hour, before its steps are too large.
    let time = (painter.time() % 3600.0) as f32;
    let params = [[time, 0.0, 0.0, 0.0]];
    let material = CanvasMaterial::new(shader).with_params(&params);
    painter.canvas.set_material(Some(&material));
    painter.canvas.fill_rect(everything, Color::WHITE);
    painter.canvas.set_material(None);
    painter.redraw_in(DRIFT);
}
