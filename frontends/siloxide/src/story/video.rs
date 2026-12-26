// SPDX-License-Identifier: GPL-3.0-or-later
//! What a script does to the whole picture, such as making it look like that of an old camera. What it looks like is that of
//! `frontends/godot/scripts/video_look.gd`: the figures for the colours are the game's (`videoeffects.2da`), the lines and the
//! noise are Cotoroid's own.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::ResourceType;
use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;

use crate::area::View;
use crate::play::Play;

const SHADER: &str = "
struct Look { tint: vec3f, saturation: f32, time: f32, scans: f32, size: vec2f }
@group(1) @binding(0) var<uniform> look: Look;

fn hash(p: vec2f) -> f32 { return fract(sin(dot(p, vec2f(12.9898, 78.233))) * 43758.5453); }

@fragment fn fs(in: CanvasIn) -> @location(0) vec4f {
    var color = textureLoad(textures[canvas.backdrop], vec2i(in.position.xy), 0).rgb;
    let uv = in.position.xy * canvas.scale * 0.5;
    let grey = dot(color, vec3f(0.299, 0.587, 0.114));
    color = mix(vec3f(grey), color, look.saturation) * look.tint;
    if look.scans > 0.0 {
        let line = 0.5 + 0.5 * sin(uv.y * 270.0 * 6.2831853);
        color *= 0.82 + 0.18 * line;
        let band = smoothstep(0.0, 0.5, 1.0 - abs(fract(uv.y - look.time * 0.08) - 0.5) * 2.0);
        color *= 1.0 + 0.10 * band;
        color += (hash(uv * 713.0 + floor(look.time * 24.0)) - 0.5) * 0.07;
    }
    return vec4f(saturate(color), 1.0);
}";

/// What a row of the table asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    tint: [f32; 3],
    saturation: f32,
    scans: bool,
}

impl Look {
    fn of(table: &TwoDa, row: usize) -> Option<Self> {
        if row >= table.row_count() {
            return None;
        }
        let number = |column: &str, usual: f32| {
            let cell = table.cell_by_name(row, column);
            cell.and_then(|cell| cell.trim().parse().ok())
                .unwrap_or(usual)
        };
        let is_colored = number("enablesaturation", 0.0) as i32 != 0;
        let color = |column: &str| {
            if is_colored { number(column, 1.0) } else { 1.0 }
        };
        Some(Self {
            tint: ["modulationred", "modulationgreen", "modulationblue"].map(color),
            saturation: color("saturation"),
            scans: number("enablescannoise", 0.0) as i32 != 0,
        })
    }
}

#[derive(Debug)]
struct Video {
    shader: CanvasShader,
    /// The row that is shown.
    effect: Option<i32>,
    look: Option<Look>,
    time: f32,
}

/// Add it over the area and below the interface.
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<(), BoxError> {
    let gpu = tree.resource::<Gpu>().ok_or("there is no graphics card")?;
    let shader = CanvasShader::with_backdrop(gpu, "video effect", SHADER)?;
    let node = tree.add(
        parent,
        plain()
            .name("video effect")
            .fill()
            .untouchable()
            .draw(|tree, node, painter| {
                painter.redraw_in(0.0);
                let Some(material) = tree.behavior::<Video>(node).and_then(Video::material) else {
                    return;
                };
                let everything = painter.rect();
                painter.canvas.set_material(Some(&material));
                painter.canvas.fill_rect(everything, Color::WHITE);
                painter.canvas.set_material(None);
            }),
    );
    tree.attach(
        node,
        Video {
            shader,
            effect: None,
            look: None,
            time: 0.0,
        },
    );
    Ok(())
}

impl Video {
    fn material(&self) -> Option<CanvasMaterial> {
        let look = self.look?;
        let [red, green, blue] = look.tint;
        let scans = if look.scans { 1.0 } else { 0.0 };
        let params = [
            red,
            green,
            blue,
            look.saturation,
            self.time,
            scans,
            0.0,
            0.0,
        ];
        let mut material = CanvasMaterial::new(&self.shader);
        material.params = params
            .iter()
            .flat_map(|value: &f32| value.to_le_bytes())
            .collect();
        Some(material)
    }
}

impl Behavior for Video {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        self.time = (self.time + delta) % 3600.0;
        let is_ready = tree.resource::<View>().is_some_and(|view| view.ready);
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        // That of the line that is spoken goes before that of a script.
        let wanted = play
            .stepper
            .camera_shot()
            .and_then(|shot| shot.shot.video_effect)
            .or(play.stepper.snapshot().presentation.video_effect)
            .filter(|_| is_ready);
        if wanted == self.effect {
            return;
        }
        self.effect = wanted;
        self.look = wanted.and_then(|row| {
            let bytes = play
                .audio
                .read("videoeffects", ResourceType::TwoDa)
                .ok()
                .flatten()?;
            let look = Look::of(&TwoDa::parse(&bytes).ok()?, usize::try_from(row).ok()?);
            if look.is_none() {
                log::warn!("there is no video effect {row}");
            }
            look
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_says_what_the_picture_looks_like() {
        let mut table = TwoDa::new(
            [
                "enablesaturation",
                "saturation",
                "modulationred",
                "modulationgreen",
                "modulationblue",
                "enablescannoise",
            ]
            .map(str::to_owned)
            .to_vec(),
        );
        for row in [
            ["1", "0.15", "1", "1.4", "2", "1"],
            ["0", "0.15", "2", "2", "2", "0"],
        ] {
            table.push_row(row.map(|cell| Some(cell.to_owned())).to_vec());
        }
        let camera = Look {
            tint: [1.0, 1.4, 2.0],
            saturation: 0.15,
            scans: true,
        };
        assert_eq!(Look::of(&table, 0), Some(camera));
        let nothing = Look {
            tint: [1.0; 3],
            saturation: 1.0,
            scans: false,
        };
        assert_eq!(Look::of(&table, 1), Some(nothing));
        assert_eq!(Look::of(&table, 2), None);
    }
}
