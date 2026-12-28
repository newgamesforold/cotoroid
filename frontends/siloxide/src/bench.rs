// SPDX-License-Identifier: GPL-3.0-or-later
//! Measuring how long frames take in the real window, for `tooling/frontend-bench.py`. The Godot frontend's counterpart is
//! `frontends/godot/scripts/frame_probe.gd`: the options, the times and the names in the result are the same, so that the two can
//! be compared.
//!
//! Once the area is there and `--bench-warm` seconds have passed, frames are measured for `--bench-span` seconds without waiting
//! for the display. The result is written as JSON to `--bench-out`, with a picture beside it, and the program ends. If nothing
//! could be measured, the file says why under `failed`: a number for the wrong thing is worse than none.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use siloxide::app::{PendingPicture, WindowMode, write_png};
use siloxide::gpu::{Gpu, PresentMode};
use siloxide::prelude::*;
use siloxide::profile::{self, Frame};
use siloxide::settings::SettingsTree;
use siloxide::world::LampLimits;

use crate::area::View;
use crate::area::materials::PlainMaterials;
use crate::menu::title::Title;
use crate::options::Options;
use crate::play::Play;
use crate::settings::graphics;

/// Spans in which the processor only waits.
const WAITS: [&str; 3] = [
    "wait for the GPU",
    "wait for the display",
    "wait for the frame limit",
];
/// What a measurement can leave out.
pub const PARTS: [&str; 10] = [
    "ssao",
    "glow",
    "msaa",
    "depth-first",
    "shadows",
    "lamps",
    "surfaces",
    "grass",
    "sprites",
    "own-materials",
];
/// The first frames of a measurement still have what came before it.
const LEFT_OUT: usize = 2;

/// Measure this game, if the options ask for it.
pub fn spawn(tree: &mut Tree, options: &Options) -> Result<(), BoxError> {
    let Some(out) = options.bench_out.clone() else {
        return Ok(());
    };
    if let Some(preset) = &options.bench_preset
        && !tree.use_preset("graphics", preset)
    {
        return Err(format!("there is no preset “{preset}”").into());
    }
    if options
        .bench_without
        .iter()
        .any(|part| part == "own-materials")
    {
        tree.insert_resource(PlainMaterials);
    }
    let root = tree.root();
    let node = tree.spawn(root, "bench");
    tree.attach(
        node,
        Bench {
            out,
            size: options.bench_size,
            preset: options.bench_preset.clone(),
            without: options.bench_without.clone(),
            warm: options.bench_warm,
            span: options.bench_span,
            patience: options.bench_load_timeout,
            began: Instant::now(),
            stage: Stage::Start,
        },
    );
    Ok(())
}

/// Read `1280x720`.
pub fn size(text: &str) -> Result<[u32; 2], String> {
    let parts = text.split_once('x');
    let sides = parts.and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]));
    sides
        .filter(|sides: &[u32; 2]| sides.iter().all(|side| *side > 0))
        .ok_or_else(|| "a size is written like 1280x720".to_owned())
}

struct Bench {
    out: PathBuf,
    /// The window's contents, or `None` for the whole screen.
    size: Option<[u32; 2]>,
    preset: Option<String>,
    without: Vec<String>,
    warm: f32,
    span: f32,
    patience: f32,
    began: Instant,
    stage: Stage,
}

enum Stage {
    Start,
    Loading,
    Warming {
        since: Instant,
        load: f32,
        picture: Option<PendingPicture>,
    },
    Sampling {
        since: Instant,
        info: Value,
        picture: Option<PendingPicture>,
        frames: Vec<Arc<Frame>>,
    },
    Done,
}

impl Behavior for Bench {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        self.stage = match std::mem::replace(&mut self.stage, Stage::Done) {
            Stage::Start => {
                self.set_window(tree);
                Stage::Loading
            }
            Stage::Loading => self.load(tree),
            Stage::Warming {
                since,
                load,
                mut picture,
            } => {
                let passed = since.elapsed().as_secs_f32();
                // Copying it takes time, which must not count.
                if picture.is_none() && passed >= self.warm / 2.0 {
                    picture = tree.resource_mut::<Window>().map(Window::take_picture);
                }
                if passed >= self.warm {
                    self.sample(tree, load, picture)
                } else {
                    Stage::Warming {
                        since,
                        load,
                        picture,
                    }
                }
            }
            Stage::Sampling {
                since,
                info,
                picture,
                mut frames,
            } => {
                if let Some(frame) = profile::last_frame()
                    && frames.last().is_none_or(|last| last.number != frame.number)
                {
                    frames.push(frame);
                }
                if since.elapsed().as_secs_f32() >= self.span {
                    self.finish(tree, info, picture, &frames)
                } else {
                    Stage::Sampling {
                        since,
                        info,
                        picture,
                        frames,
                    }
                }
            }
            Stage::Done => Stage::Done,
        };
    }
}

impl Bench {
    fn set_window(&self, tree: &mut Tree) {
        let Some(window) = tree.resource_mut::<Window>() else {
            return;
        };
        window.set_vsync(PresentMode::Immediate);
        window.set_frame_limit(None);
        window.set_background_frame_limit(None);
        match self.size {
            Some([width, height]) => {
                window.set_mode(WindowMode::Windowed);
                window.set_min_size(None);
                window.set_size(Vec2::new(width as f32, height as f32) / window.display_scale());
            }
            None => window.set_mode(WindowMode::Borderless),
        }
    }

    fn load(&self, tree: &mut Tree) -> Stage {
        let load = self.began.elapsed().as_secs_f32();
        if tree.resource::<View>().is_some_and(|view| view.ready) {
            if let Err(error) = leave_out(tree, &self.without) {
                return self.fail(tree, &format!("a part cannot be left out: {error}"));
            }
            return Stage::Warming {
                since: Instant::now(),
                load,
                picture: None,
            };
        }
        // What cannot be read leads to the title, which says why.
        if let Some(title) = tree.resource::<Title>() {
            let why = format!("the game went to its title: {}", title.notice());
            return self.fail(tree, &why);
        }
        if load > self.patience {
            return self.fail(tree, "the area did not finish loading");
        }
        Stage::Loading
    }

    fn sample(&self, tree: &mut Tree, load: f32, picture: Option<PendingPicture>) -> Stage {
        let Some(window) = tree.resource::<Window>() else {
            return self.fail(tree, "there is no window");
        };
        let (pixels, vsync, mode) = (window.pixels(), window.vsync(), window.mode());
        if let Some(size) = self.size.filter(|size| *size != pixels) {
            let why = format!("the window is {pixels:?} and not {size:?}");
            return self.fail(tree, &why);
        }
        if vsync != PresentMode::Immediate {
            return self.fail(tree, "the window waits for the display");
        }
        let quality = graphics::quality(tree);
        let adapter = tree.resource::<Gpu>().map(|gpu| gpu.adapter().name.clone());
        let info = json!({
            "size": pixels,
            "mode": format!("{mode:?}"),
            "vsync": 0,
            "scale": quality.scale,
            "samples": quality.samples,
            "preset": self.preset,
            "without": self.without,
            "tick": tree.resource::<Play>().map(|play| play.stepper.tick().0),
            "adapter": adapter,
            "load_s": load,
        });
        profile::start();
        Stage::Sampling {
            since: Instant::now(),
            info,
            picture,
            frames: Vec::new(),
        }
    }

    fn finish(
        &self,
        tree: &mut Tree,
        info: Value,
        picture: Option<PendingPicture>,
        frames: &[Arc<Frame>],
    ) -> Stage {
        profile::stop();
        // Whoever left the area meanwhile measured something else.
        if !tree.resource::<View>().is_some_and(|view| view.ready) {
            return self.fail(tree, "the area was left while it was measured");
        }
        let frames = frames.get(LEFT_OUT..).unwrap_or_default();
        if frames.is_empty() {
            return self.fail(tree, "no frame was finished in time");
        }
        if let Some(Ok(image)) = picture.and_then(|picture| picture.poll())
            && let Err(error) = write_png(self.out.with_extension("png"), &image)
        {
            log::warn!("the picture could not be written: {error}");
        }
        self.write(tree, &result(frames, info))
    }

    fn fail(&self, tree: &mut Tree, why: &str) -> Stage {
        println!("FRAME_BENCH_FAILED {why}");
        self.write(tree, &json!({ "failed": why }))
    }

    fn write(&self, tree: &mut Tree, result: &Value) -> Stage {
        if let Err(error) = std::fs::write(&self.out, format!("{result:#}")) {
            log::error!("the result could not be written: {error}");
        }
        tree.exit();
        Stage::Done
    }
}

fn leave_out(tree: &mut Tree, parts: &[String]) -> Result<(), BoxError> {
    let has = |part: &str| parts.iter().any(|own| own == part);
    if has("surfaces") {
        tree.renderer()?.set_global("surface_level", 0.0_f32)?;
    }
    if has("lamps") {
        tree.insert_resource(LampLimits {
            lit: 0,
            ..LampLimits::default()
        });
    }
    let root = tree.root();
    for node in tree.descendants(root) {
        let name = tree.name(node).to_owned();
        if matches!(&*name, "grass" | "sprites") && has(&name) {
            tree.set_visible(node, false);
        }
        let Some(screen) = tree.get_mut::<Screen3d>(node) else {
            continue;
        };
        if has("ssao") {
            screen.environment.ssao = None;
        }
        if has("glow") {
            screen.environment.glow = None;
        }
        if has("msaa") {
            screen.quality.samples = 1;
        }
        if has("depth-first") {
            screen.quality.depth_first = false;
        }
        if has("shadows") {
            // The smallest that is of any use: the passes stay, their pixels do not.
            screen.quality.lamp_shadows = 256;
            screen.quality.sun_shadows = 256;
        }
    }
    Ok(())
}

/// What the measured frames say, in milliseconds.
fn result(frames: &[Arc<Frame>], info: Value) -> Value {
    let all =
        |read: &dyn Fn(&Frame) -> f64| stats(frames.iter().map(|frame| read(frame)).collect());
    let busy = |frame: &Frame| {
        let waits: f64 = WAITS.iter().map(|name| frame.seconds_in(name)).sum();
        (frame.seconds - waits) * 1000.0
    };
    let draws = |frame: &Frame| {
        let draws = frame.counts.iter().find(|(name, _)| *name == "draw calls");
        draws.map_or(0.0, |(_, count)| *count)
    };
    let (mut passes, mut work) = (BTreeMap::new(), BTreeMap::new());
    let share = 1000.0 / frames.len() as f64;
    for frame in frames {
        for (name, seconds) in &frame.gpu {
            *passes.entry((*name).to_owned()).or_insert(0.0) += f64::from(*seconds) * share;
        }
        let mut names: Vec<&str> = frame.spans.iter().map(|span| &*span.name).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            *work.entry(name.to_owned()).or_insert(0.0) += frame.seconds_in(name) * share;
        }
    }
    json!({
        "count": frames.len(),
        "frame_ms": all(&|frame| frame.seconds * 1000.0),
        "gpu_ms": all(&|frame| f64::from(frame.gpu_seconds) * 1000.0),
        "cpu_ms": all(&busy),
        "draws": all(&draws),
        "gpu_parts_ms": passes,
        "work_ms": work,
        "info": info,
    })
}

/// The same numbers as `stats` of `frame_probe.gd`.
fn stats(mut all: Vec<f64>) -> Value {
    all.sort_by(f64::total_cmp);
    let count = all.len();
    let at = |share: f64| all.get((count as f64 * share) as usize).copied();
    json!({
        "mean": all.iter().sum::<f64>() / count.max(1) as f64,
        "p50": at(0.5),
        "p95": at(0.95),
        "p99": at(0.99),
        "max": all.last(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_two_numbers_above_nothing() {
        assert_eq!(size("1280x720"), Ok([1280, 720]));
        for wrong in ["", "1280", "1280x", "0x720", "wide x high"] {
            assert!(size(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_times_are_those_of_the_other_frontend() {
        let all = stats((1..=200).map(f64::from).rev().collect());
        assert_eq!(all["mean"], 100.5);
        assert_eq!((&all["p50"], &all["p95"]), (&json!(101.0), &json!(191.0)));
        assert_eq!((&all["p99"], &all["max"]), (&json!(199.0), &json!(200.0)));
    }

    #[test]
    fn a_result_has_the_parts_of_a_frame() {
        let mut frame = Frame::default();
        frame.seconds = 0.01;
        frame.gpu_seconds = 0.004;
        frame.gpu = vec![("solid", 0.003)];
        frame.counts = vec![("draw calls", 7.0)];
        let all = result(&[Arc::new(frame)], json!({}));
        assert_eq!(all["frame_ms"]["p50"], 10.0);
        assert_eq!(all["cpu_ms"]["p50"], 10.0);
        assert_eq!(all["draws"]["mean"], 7.0);
        assert!((all["gpu_parts_ms"]["solid"].as_f64().unwrap_or(0.0) - 3.0).abs() < 1e-3);
    }
}
