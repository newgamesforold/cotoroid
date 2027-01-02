// SPDX-License-Identifier: GPL-3.0-or-later
//! What the emitters of converted models look like: from the numbers that the converter wrote down to the engine's
//! [`Emitter`].
//!
//! Nothing here needs a GPU or a scene. [`sprites`](super::sprites) puts the results into one.

use std::collections::BTreeMap;

use glam::Vec4;
use serde::Deserialize;
use siloxide::asset::{Curve, DrawOrder, Emitter, EmitterShape, Gradient, Param};
use siloxide::prelude::*;

use super::haze::Haze;

/// The first number of each controller that does not change, or its three for a colour.
pub type Controllers = BTreeMap<String, Vec<f32>>;

/// What the converter says about an emitter beside its controllers.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct EmitterNotes {
    pub update: Option<String>,
    pub render: Option<String>,
    pub blend: Option<String>,
    /// From the folder of the model.
    pub texture_uri: Option<String>,
    /// A model whose pieces fly about instead of pictures.
    pub chunk: Option<String>,
    pub x_grid: u32,
    pub y_grid: u32,
    pub render_order: i32,
    pub flags: u32,
    /// Files without it are from a converter that read the flags from the wrong place.
    pub depth_texture: Option<serde_json::Value>,
}

/// Particles fly to a point.
const P2P: u32 = 0x01;
/// They do so along a curve, and not straight.
const P2P_CURVED: u32 = 0x02;
/// Each one begins with any picture of its sheet.
const RANDOM: u32 = 0x20;
/// They ride along with the emitter.
const INHERIT: u32 = 0x40;

/// Transparent water is drawn before particles, whatever is nearer.
const OVER_WATER: i8 = 2;
const GRAVITY: f32 = 9.81;
const MOST: f32 = 1024.0;
const MOST_IN_RIBBON: f32 = 128.0;
/// What bursts at once.
const MOST_AT_ONCE: f32 = 64.0;
const MOST_CHUNKS: f32 = 48.0;
/// Less alpha than this is nothing.
pub const LEAST_ALPHA: f32 = 0.01;
/// The birds of a flock beat their wings this much slower than their file says.
const CARD_RATE: f32 = 0.1;
/// Smoke whose puffs are this large, in metres, live this long, in seconds, and hide this much fills a room.
const FILLS_SIZE: f32 = 2.0;
const FILLS_LIFE: f32 = 3.0;
const FILLS_ALPHA: f32 = 0.2;
/// The picture of a usual puff covers this share of its square.
const PUFF_COVERAGE: f32 = 0.2;
/// Makes up for the gaps and the soft sides of the haze.
const HAZE_GAIN: f32 = 1.8;
/// Something cut out covers less of its picture than this.
const CARD_COVERAGE: f32 = 0.7;

/// How a picture is turned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Facing {
    /// To the camera.
    #[default]
    Camera,
    /// As the emitter lies.
    Emitter,
    /// Flat on the ground.
    Ground,
    /// Upright, and round to the camera.
    Upright,
    /// Along the way that the emitter throws.
    Way,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Blend {
    #[default]
    Mix,
    /// It adds light.
    Add,
    /// It has holes, and hides what is behind it.
    Cut,
    /// It is not seen itself, but the picture behind it is bent there, as by hot air.
    Bend,
}

/// The surface of particles and of single pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub facing: Facing,
    pub blend: Blend,
    /// How many pictures there are on the sheet, across and down.
    pub grid: [u32; 2],
    /// A sheet begins again after its last picture.
    pub repeats: bool,
    /// How many pictures a single one goes through, and how many in a second.
    pub flip: [f32; 2],
    pub priority: i8,
}

/// One picture that stays where the emitter is.
#[derive(Debug, Clone, PartialEq)]
pub struct Still {
    pub look: Look,
    /// Which picture of the sheet it shows, or begins with.
    pub frame: u32,
    /// Its color as stored, and alpha.
    pub tint: Vec4,
    /// In metres.
    pub size: Vec2,
    /// It is there by itself, whatever clips do.
    pub is_on: bool,
}

/// A bolt from the emitter to the node that it refers to.
#[derive(Debug, Clone, PartialEq)]
pub struct Bolt {
    /// As stored, and alpha.
    pub color: Vec4,
    pub width: f32,
    /// How far it strays, in metres.
    pub radius: f32,
    /// How often it takes another way in a second.
    pub changes: f32,
    /// How long it is without a node to go to.
    pub length: f32,
}

/// The light of a fire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fire {
    /// As it is stored.
    pub color: Vec3,
    pub range: f32,
    /// How far above the emitter it is, in metres.
    pub up: f32,
}

/// What an emitter shows.
#[derive(Debug, Clone)]
pub enum Kind {
    Particles {
        look: Look,
        emitter: Box<Emitter>,
        is_on: bool,
        /// What it lights around it, if it is a fire.
        fire: Option<Fire>,
        /// The haze that its smoke makes.
        haze: Option<Haze>,
    },
    /// All its particles at once, when a clip or an effect says so.
    Burst {
        look: Look,
        emitter: Box<Emitter>,
    },
    /// Particles joined to a band.
    Ribbon {
        look: Look,
        emitter: Box<Emitter>,
        frame: u32,
    },
    /// Pieces of a model.
    Chunks {
        model: String,
        emitter: Box<Emitter>,
        is_on: bool,
        /// They fly when something says so, as those of a [`Burst`](Self::Burst).
        bursts: bool,
    },
    Still(Still),
    Bolt(Bolt),
}

/// What is worked out from the pixels of a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Traits {
    /// The colour of its bright parts, with the strongest part at 1.
    pub tint: Vec3,
    pub brightness: f32,
    /// How much of it is there.
    pub coverage: f32,
    pub has_alpha: bool,
}

impl Default for Traits {
    fn default() -> Self {
        Self {
            tint: Vec3::ONE,
            brightness: 1.0,
            coverage: 1.0,
            has_alpha: false,
        }
    }
}

const fn brightness(color: Vec3) -> f32 {
    color.x * 0.2126 + color.y * 0.7152 + color.z * 0.0722
}

impl Traits {
    /// From pixels of four bytes.
    #[must_use]
    pub fn of(width: usize, height: usize, rgba: &[u8]) -> Self {
        const STEPS: usize = 24;
        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return Self::default();
        }
        let has_alpha = rgba.iter().skip(3).step_by(4).any(|alpha| *alpha < 255);
        let (mut sum, mut weight, mut alpha) = (Vec3::ZERO, 0.0, 0.0);
        for place in 0..STEPS * STEPS {
            let (x, y) = (
                place % STEPS * width / STEPS,
                place / STEPS * height / STEPS,
            );
            let pixel = &rgba[(y * width + x) * 4..][..4];
            let color = Vec3::new(pixel[0].into(), pixel[1].into(), pixel[2].into()) / 255.0;
            let own = f32::from(pixel[3]) / 255.0;
            let light = brightness(color) * own;
            sum += color * light;
            weight += light;
            alpha += own;
        }
        let all = (STEPS * STEPS) as f32;
        let peak = sum.max_element();
        Self {
            tint: if peak > 0.0001 { sum / peak } else { Vec3::ONE },
            brightness: weight / all,
            coverage: alpha / all,
            has_alpha,
        }
    }
}

/// What kind of thing an emitter shows, as far as its numbers tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nature {
    Smoke {
        /// It hangs where it was born, as the smoke that fills a dead end.
        stands: bool,
    },
    Steam,
    Cloud,
    Fire,
    Sparks,
    Glow,
    Other,
}

/// The highest that clips bring the controllers of one emitter to.
pub type Peaks = BTreeMap<String, f32>;

/// An emitter as the converter wrote it down.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// The name of its node.
    pub name: &'a str,
    pub notes: &'a EmitterNotes,
    pub controllers: &'a Controllers,
    /// Empty if no clip changes anything about it.
    pub peaks: &'a Peaks,
    pub traits: Traits,
}

impl Source<'_> {
    fn value(&self, name: &str, otherwise: f32) -> f32 {
        let own = self.controllers.get(name);
        own.and_then(|values| values.first().copied())
            .unwrap_or(otherwise)
    }

    fn number(&self, name: &str) -> f32 {
        self.value(name, 0.0)
    }

    fn color(&self, name: &str) -> Option<Vec3> {
        match self.controllers.get(name)?.as_slice() {
            [r, g, b, ..] => Some(Vec3::new(*r, *g, *b)),
            _ => None,
        }
    }

    fn color_with(&self, color: &str, alpha: &str) -> Vec4 {
        self.color(color)
            .unwrap_or(Vec3::ONE)
            .extend(self.value(alpha, 1.0))
    }

    fn update(&self) -> &str {
        self.notes.update.as_deref().unwrap_or("")
    }

    fn render(&self) -> &str {
        self.notes.render.as_deref().unwrap_or("")
    }

    fn blend(&self) -> Blend {
        match self.notes.blend.as_deref() {
            Some("lighten") => Blend::Add,
            Some(name) if name.starts_with("punch") => Blend::Bend,
            _ => Blend::Mix,
        }
    }

    fn facing(&self) -> Facing {
        match self.render() {
            "billboard_to_local_z" => Facing::Emitter,
            "billboard_to_world_z" => Facing::Ground,
            "aligned_to_world_z" => Facing::Upright,
            "aligned_to_particle_dir" => Facing::Way,
            _ => Facing::Camera,
        }
    }

    fn flags(&self) -> u32 {
        // The older converter's number means something else.
        if self.notes.depth_texture.is_some() {
            self.notes.flags
        } else {
            0
        }
    }

    fn grid(&self) -> [u32; 2] {
        [self.notes.x_grid.max(1), self.notes.y_grid.max(1)]
    }

    fn sizes(&self) -> [f32; 3] {
        ["sizestart", "sizemid", "sizeend"].map(|name| self.number(name))
    }

    /// The highest birth rate that it ever has.
    fn rate(&self) -> f32 {
        let peak = self.peaks.get("birthrate").copied().unwrap_or(0.0);
        self.number("birthrate").max(peak)
    }

    fn is_on(&self) -> bool {
        let alpha = ["alphastart", "alphamid", "alphaend"].map(|name| self.value(name, 1.0));
        self.value("birthrate", 1.0) > 0.0 && alpha.into_iter().any(|alpha| alpha >= LEAST_ALPHA)
    }

    fn look(&self) -> Look {
        Look {
            facing: self.facing(),
            blend: self.blend(),
            grid: self.grid(),
            repeats: self.number("fps") > 0.0,
            flip: [1.0, 0.0],
            priority: OVER_WATER,
        }
    }

    /// Always the same particles for the same emitter.
    fn seed(&self) -> u32 {
        let start = 0x811c_9dc5_u32;
        self.name.bytes().fold(start, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        })
    }

    /// What it shows. `None` if it can show nothing: without a picture, a birth rate, a life or a size.
    #[must_use]
    pub fn kind(&self) -> Option<Kind> {
        let chunk = self.notes.chunk.as_deref().map(str::trim);
        let chunk = chunk.filter(|name| !name.is_empty());
        match (self.update(), chunk) {
            ("lightning", _) => self.bolt().map(Kind::Bolt),
            ("fountain", Some(model)) => self.chunks(model, false),
            ("explosion", Some(model)) => self.chunks(model, true),
            ("single", None) => self.still().map(Kind::Still),
            ("fountain", None) if self.render() == "linked" && self.peaks.is_empty() => {
                self.ribbon()
            }
            ("fountain", None) => Some(Kind::Particles {
                look: self.look(),
                emitter: Box::new(self.particles()?),
                is_on: self.is_on(),
                fire: self.fire(),
                haze: self.haze(),
            }),
            ("explosion", None) => {
                let emitter = Emitter {
                    amount: self.rate().ceil().clamp(1.0, MOST_AT_ONCE) as u32,
                    preprocess: 0.0,
                    one_shot: true,
                    explosiveness: 1.0,
                    ..self.particles()?
                };
                Some(Kind::Burst {
                    look: self.look(),
                    emitter: Box::new(emitter),
                })
            }
            _ => None,
        }
    }

    /// Particles are born on a flat rectangle, and fly along the emitter's upright axis.
    fn particles(&self) -> Option<Emitter> {
        let (rate, life) = (self.rate(), self.number("lifeexp"));
        let widths = self.sizes();
        let widest = widths.into_iter().fold(0.0, f32::max);
        if self.notes.texture_uri.is_none() || rate <= 0.0 || life <= 0.0 || widest <= 0.0 {
            return None;
        }
        let slowest = self.number("velocity");
        let mut velocity = slowest..=slowest + self.number("randvel").max(0.0);
        let mut damping = Param::default();
        let drag = self.number("drag");
        let is_drawn = self.flags() & (P2P | P2P_CURVED) == P2P;
        let speed = slowest + 0.5 * self.number("randvel").max(0.0);
        if is_drawn && drag > 0.0 && drag < 1.0 && speed > 0.0 {
            // It keeps this share of its speed each second. The engine takes away speed evenly, so that has to fall as
            // the speed itself does.
            let rate = -drag.ln();
            let falls = (0..=16).map(|step| {
                let at = step as f32 / 16.0;
                (at, (-rate * life * at).exp())
            });
            velocity = speed..=speed;
            damping = Param::new(rate * speed, rate * speed).over_life(Curve::linear(falls));
        }
        let facing = self.facing();
        let spin = match facing {
            Facing::Way => 0.0,
            _ => self.number("particlerot").to_degrees(),
        };
        let heights = ["sizestart_y", "sizemid_y", "sizeend_y"].map(|name| self.number(name));
        let is_flat = facing != Facing::Camera && heights.iter().any(|height| *height > 0.0);
        let heights = if is_flat {
            std::array::from_fn(|i| {
                if heights[i] > 0.0 {
                    heights[i]
                } else {
                    widths[i]
                }
            })
        } else {
            widths
        };
        let over_life =
            |sizes: [f32; 3]| Curve::linear([(0.0, sizes[0]), (0.5, sizes[1]), (1.0, sizes[2])]);
        let colors = [
            ("colorstart", "alphastart"),
            ("colormid", "alphamid"),
            ("colorend", "alphaend"),
        ];
        let colors = colors.map(|(color, alpha)| self.color_with(color, alpha));
        let mut color = Gradient::new([(0.0, colors[0]), (0.5, colors[1]), (1.0, colors[2])]);
        let (mut frame_offset, mut frame_speed) = self.frames(life);
        if self.nature() == (Nature::Smoke { stands: true }) {
            // Puffs that hang on top of each other must not all change at once, nor come and go in one step.
            let is_random = frame_offset.max > frame_offset.min;
            if is_random && self.number("fps") <= 0.0 {
                frame_speed = Param::default();
            }
            color = fade_evenly(&color);
            frame_offset.curve = None;
        }
        Some(Emitter {
            amount: (rate * life).ceil().clamp(1.0, MOST) as u32,
            lifetime: life,
            preprocess: life,
            seed: self.seed(),
            local: self.flags() & INHERIT != 0 && self.render() == "normal",
            draw_order: DrawOrder::ViewDepth,
            shape: self.birthplace(),
            direction: Vec3::Y,
            spread: self.spread(),
            velocity,
            gravity: Vec3::NEG_Y * self.number("mass").clamp(-50.0, 50.0) * GRAVITY,
            damping,
            angular_velocity: Param::new(spin, spin),
            scale: Param::new(1.0, 1.0),
            scale_axes: Some([over_life(widths), over_life(heights), over_life(widths)]),
            color_ramp: Some(color),
            frame_speed,
            frame_offset,
            ..Emitter::default()
        })
    }

    /// The model's sides are in centimetres.
    fn birthplace(&self) -> EmitterShape {
        EmitterShape::Box {
            extents: Vec3::new(
                0.005 * self.number("xsize"),
                0.0,
                0.005 * self.number("ysize"),
            ),
        }
    }

    fn spread(&self) -> f32 {
        (0.5 * self.number("spread")).to_degrees().clamp(0.0, 180.0)
    }

    /// Where on the sheet a particle begins, and how often it goes through all of it in its life.
    fn frames(&self, life: f32) -> (Param, Param) {
        let [across, down] = self.grid();
        let all = across * down;
        if all <= 1 {
            return (Param::default(), Param::default());
        }
        let place = |value: f32, least: u32| (value.max(0.0) as u32).clamp(least, all - 1);
        let first = place(self.number("framestart"), 0);
        let last = place(self.value("frameend", (all - 1) as f32), first);
        let all = all as f32;
        let fps = self.number("fps");
        let shown = if fps > 0.0 {
            fps * life
        } else {
            (last - first + 1) as f32
        };
        let begin = first as f32 / all;
        let end = if self.flags() & RANDOM != 0 && last > first {
            ((last + 1) as f32 / all).clamp(begin, 1.0)
        } else {
            begin
        };
        (Param::new(begin, end), Param::new(shown / all, shown / all))
    }

    fn ribbon(&self) -> Option<Kind> {
        let emitter = self.particles()?;
        let most = (self.rate() * emitter.lifetime).ceil();
        let [across, down] = self.grid();
        let frame = (self.number("framestart").max(0.0) as u32).min(across * down - 1);
        Some(Kind::Ribbon {
            look: Look {
                // The band itself turns to the camera.
                facing: Facing::Camera,
                ..self.look()
            },
            frame,
            emitter: Box::new(Emitter {
                amount: most.clamp(1.0, MOST_IN_RIBBON) as u32,
                angular_velocity: Param::default(),
                preprocess: 0.0,
                ..emitter
            }),
        })
    }

    fn chunks(&self, model: &str, bursts: bool) -> Option<Kind> {
        let (rate, life) = (self.rate(), self.number("lifeexp"));
        if rate <= 0.0 || life <= 0.0 {
            return None;
        }
        let life = life.clamp(0.3, 8.0);
        let slowest = self.number("velocity").max(0.0);
        let [start, middle, end] = self.sizes();
        let base = if middle > 0.0 {
            middle.clamp(0.02, 3.0)
        } else {
            1.0
        };
        let share = |size: f32| {
            if middle > 0.0 && size > 0.0 {
                (size / middle).clamp(0.0, 4.0)
            } else {
                1.0
            }
        };
        let sizes = if bursts {
            Curve::linear([(0.0, 1.0), (0.85, 1.0), (1.0, 0.0)])
        } else {
            Curve::linear([
                (0.0, share(start)),
                (0.425, 1.0),
                (0.85, share(end)),
                (1.0, 0.0),
            ])
        };
        // What has no mass falls a little all the same, and what has less than none rises.
        let mass = self.number("mass").max(-50.0);
        let pull = if mass == 0.0 { 2.0 } else { GRAVITY * mass };
        let spin = 360.0 * self.value("particlerot", 0.5).abs();
        let amount = if bursts { rate } else { rate * life };
        let emitter = Emitter {
            amount: amount.ceil().clamp(1.0, MOST_CHUNKS) as u32,
            lifetime: life,
            one_shot: bursts,
            explosiveness: if bursts { 1.0 } else { 0.0 },
            seed: self.seed(),
            shape: self.birthplace(),
            direction: Vec3::Y,
            spread: self.spread(),
            velocity: slowest..=slowest + self.number("randvel").max(0.0),
            gravity: Vec3::NEG_Y * pull,
            angle: Param::new(0.0, 360.0),
            angular_velocity: Param::new(-spin, spin),
            scale: Param::new(base, base).over_life(sizes),
            ..Emitter::default()
        };
        Some(Kind::Chunks {
            model: model.to_ascii_lowercase(),
            emitter: Box::new(emitter),
            is_on: self.is_on(),
            bursts,
        })
    }

    fn still(&self) -> Option<Still> {
        self.notes.texture_uri.as_ref()?;
        let (width, height) = (self.number("sizestart"), self.number("sizestart_y"));
        let size = Vec2::new(width, if height > 0.0 { height } else { width });
        let peak = |name: &str| self.peaks.get(name).copied().unwrap_or(0.0);
        let largest = size
            .max_element()
            .max(peak("sizestart"))
            .max(peak("sizestart_y"));
        let mut tint = self.color_with("colorstart", "alphastart");
        tint.w = tint.w.clamp(0.0, 1.0);
        let is_on = self.value("birthrate", 1.0) > 0.0 && tint.w >= LEAST_ALPHA && width > 0.0;
        if largest <= 0.0 || (self.peaks.is_empty() && !is_on) {
            return None;
        }
        let [across, down] = self.grid();
        let all = across * down;
        let frame = (self.number("framestart").max(0.0) as u32).min(all - 1);
        let last = self.value("frameend", frame as f32).max(0.0) as u32;
        let last = last.clamp(frame, all - 1);
        let is_card = self.is_card();
        let fps = self.number("fps");
        let flip = if fps > 0.0 && last > frame {
            [
                (last - frame + 1) as f32,
                fps * if is_card { CARD_RATE } else { 1.0 },
            ]
        } else {
            [1.0, 0.0]
        };
        let look = Look {
            flip,
            blend: match self.blend() {
                own @ (Blend::Add | Blend::Bend) => own,
                _ if is_card => Blend::Cut,
                _ => Blend::Mix,
            },
            repeats: true,
            priority: OVER_WATER + self.notes.render_order.clamp(0, 8) as i8,
            ..self.look()
        };
        Some(Still {
            look,
            frame,
            tint,
            size,
            is_on,
        })
    }

    /// Whether a single picture is of things with sharp edges, such as birds, leaves or a crowd.
    fn is_card(&self) -> bool {
        self.blend() != Blend::Add && self.traits.has_alpha && self.traits.coverage < CARD_COVERAGE
    }

    fn bolt(&self) -> Option<Bolt> {
        let [start, middle, end] = self.sizes();
        let scale = self.number("lightningscale");
        if start.max(middle).max(end).max(scale) <= 0.0 {
            return None;
        }
        let first = self.value("alphastart", 1.0);
        let alpha = self.value("alphamid", first);
        let alpha = alpha
            .max(self.number("alphastart"))
            .max(self.number("alphaend"));
        if alpha <= 0.0 {
            return None;
        }
        let color = self.color("colormid").or(self.color("colorstart"));
        let radius = self.number("lightningradius").max(0.0);
        // Twice as wide as its bright part, for the shine around it.
        let width = if scale > 0.0 {
            scale
        } else {
            2.0 * start.max(middle)
        };
        Some(Bolt {
            color: color
                .unwrap_or(Vec3::new(0.6, 0.75, 1.0))
                .extend(alpha.clamp(0.0, 1.0)),
            width: width.clamp(0.16, 0.6),
            radius,
            changes: 1.0 / self.number("lightningdelay").clamp(0.04, 0.12),
            length: if radius > 0.0 {
                (4.0 * radius).max(1.0)
            } else {
                3.0
            },
        })
    }

    /// A fire that burns steadily lights what is around it. A spark or two do not.
    fn fire(&self) -> Option<Fire> {
        let is_steady = self.rate() * self.number("lifeexp") >= 3.0;
        (is_steady && self.nature() == Nature::Fire).then(|| {
            let size = self.sizes().into_iter().fold(0.0, f32::max);
            Fire {
                color: self.color("colorstart").unwrap_or(Vec3::ONE) * self.traits.tint,
                range: (size * 4.0).clamp(2.0, 5.0),
                up: size * 0.5,
            }
        })
    }

    /// How far a particle gets, in metres.
    fn drift(&self) -> f32 {
        let life = self.number("lifeexp").max(0.0);
        let speed = self.number("velocity").abs() + 0.5 * self.number("randvel").max(0.0);
        speed * life + 0.5 * self.number("mass").abs() * GRAVITY * life * life
    }

    /// Large puffs that stay for long fill a room. Those that hang where they were born, and thin ones, do not.
    fn haze(&self) -> Option<Haze> {
        let is_it = matches!(
            self.nature(),
            Nature::Smoke { stands: false } | Nature::Cloud
        );
        let (life, [_, middle, _]) = (self.number("lifeexp"), self.sizes());
        let size = self.sizes().into_iter().fold(0.0, f32::max);
        let alphas = [("alphamid", 0.5), ("alphastart", 0.5), ("alphaend", 0.0)];
        let alphas = alphas.map(|(name, otherwise)| self.value(name, otherwise));
        let alpha = alphas.into_iter().fold(0.0, f32::max).min(1.0);
        if !is_it || size < FILLS_SIZE || life < FILLS_LIFE || alpha < FILLS_ALPHA {
            return None;
        }
        let travel = self.drift();
        let cone = (0.5 * self.number("spread")).clamp(0.0, std::f32::consts::FRAC_PI_2);
        let aside = 2.0 * travel * cone.sin() + 2.0 * size;
        let wanted = Vec3::new(
            0.01 * self.number("xsize") + aside,
            travel + 2.0 * size,
            0.01 * self.number("ysize") + aside,
        );
        // Its outer half is hardly there.
        let bounds = (wanted * 1.3).clamp(Vec3::new(3.0, 2.5, 3.0), Vec3::new(28.0, 12.0, 28.0));
        // As much as all puffs hide of what is behind them, spread over the box.
        let middle = middle.max(0.5 * size);
        let across = (bounds.x * bounds.z).sqrt();
        let hides = alpha * self.rate() * life * middle * middle / (across * bounds.y);
        let share = if self.traits.has_alpha {
            (self.traits.coverage / PUFF_COVERAGE).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let color = self.color("colormid").unwrap_or(Vec3::new(0.7, 0.7, 0.72));
        Some(Haze {
            size: bounds,
            density: HAZE_GAIN * hides.clamp(0.3, 2.2) * share / across,
            color: color.lerp(Vec3::ONE, 0.25),
            rise: (travel / life).clamp(0.1, 0.5),
        })
    }

    /// What it is a picture of. The rules go from the clearest to the vaguest.
    #[must_use]
    pub fn nature(&self) -> Nature {
        let is_glow = self.blend() == Blend::Add;
        let is_cut = self.blend() == Blend::Bend;
        if self.update() != "fountain" {
            return if is_glow { Nature::Glow } else { Nature::Other };
        }
        let life = self.number("lifeexp");
        let size = self.sizes().into_iter().fold(0.0, f32::max);
        let speed = self.number("velocity").abs() + 0.5 * self.number("randvel").max(0.0);
        let mass = self.number("mass");
        let base = self.color("colormid").or(self.color("colorstart"));
        let color = base.unwrap_or(Vec3::ONE) * self.traits.tint;
        let strongest = color.max_element();
        let saturation = if strongest > 0.15 {
            (strongest - color.min_element()) / strongest
        } else {
            0.0
        };
        let is_plain = self.render() == "normal";
        let is_sheet = !matches!(self.facing(), Facing::Camera);
        if is_sheet && is_glow {
            return Nature::Glow;
        }
        let [across, down] = self.grid();
        let is_animated = across * down > 1 && self.number("frameend") > self.number("framestart");
        let is_spurt = life > 0.0 && life < 0.5 && !(is_animated && mass < SPARK_MASS && is_plain);
        if !is_glow && !is_cut && (is_sheet || is_spurt) || self.facing() == Facing::Way {
            return Nature::Other;
        }
        const SPARK_MASS: f32 = 0.2;
        if size <= 0.15
            && life <= 2.5
            && (self.render() == "motion_blur" || mass >= SPARK_MASS || (is_glow && speed >= 2.0))
        {
            return Nature::Sparks;
        }
        let is_fire = is_plain
            && speed >= 0.1
            && color.x >= color.z * 1.3
            && saturation >= 0.3
            && life <= 3.5
            && (0.15..=5.0).contains(&size);
        if is_glow {
            return if is_fire { Nature::Fire } else { Nature::Glow };
        }
        if is_cut {
            return Nature::Other;
        }
        if size >= 3.5 && speed <= 1.5 && life >= 3.0 {
            return Nature::Cloud;
        }
        if brightness(color) >= 0.7 && speed >= 1.0 && life <= 3.0 && size >= 0.25 {
            return Nature::Steam;
        }
        if size >= 0.25 && saturation < 0.5 {
            return Nature::Smoke {
                stands: self.drift() <= 3.0 && life >= 1.5,
            };
        }
        Nature::Other
    }
}

/// Alpha that seems to come and go evenly where many layers lie on each other.
fn fade_evenly(color: &Gradient) -> Gradient {
    const STEPS: usize = 16;
    let points: Vec<(f32, Vec4)> = (0..=STEPS)
        .map(|step| step as f32 / STEPS as f32)
        .map(|at| (at, color.sample(at)))
        .collect();
    let peak = points.iter().map(|(_, color)| color.w).fold(0.0, f32::max);
    if peak <= 0.0 {
        return color.clone();
    }
    Gradient::new(points.into_iter().map(|(at, color)| {
        let alpha = peak * (color.w / peak).clamp(0.0, 1.0).powf(2.2);
        (at, color.truncate().extend(alpha))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(update: &str, render: &str, blend: &str) -> EmitterNotes {
        EmitterNotes {
            update: Some(update.to_owned()),
            render: Some(render.to_owned()),
            blend: Some(blend.to_owned()),
            texture_uri: Some("../textures/smoke.dds".to_owned()),
            depth_texture: Some(serde_json::Value::Null),
            ..EmitterNotes::default()
        }
    }

    fn controllers(values: &[(&str, &[f32])]) -> Controllers {
        let own = values
            .iter()
            .map(|(name, values)| ((*name).to_owned(), values.to_vec()));
        own.collect()
    }

    fn kind(notes: &EmitterNotes, own: &[(&str, &[f32])], peaks: &Peaks) -> Option<Kind> {
        Source {
            name: "smoke01",
            notes,
            controllers: &controllers(own),
            peaks,
            traits: Traits::default(),
        }
        .kind()
    }

    const FOUNTAIN: &[(&str, &[f32])] = &[
        ("birthrate", &[10.0]),
        ("lifeexp", &[2.0]),
        ("sizestart", &[0.5]),
        ("sizeend", &[2.0]),
        ("velocity", &[1.0]),
        ("randvel", &[0.5]),
        ("spread", &[std::f32::consts::PI]),
        ("mass", &[0.5]),
        ("xsize", &[200.0]),
        ("ysize", &[100.0]),
    ];

    #[test]
    fn only_large_smoke_that_stays_makes_haze() {
        let notes = notes("fountain", "normal", "normal");
        let haze = |size: f32, life: f32, alpha: f32, rate: f32| {
            let (size, life, alpha, rate) = ([size], [life], [alpha], [rate]);
            let own: &[(&str, &[f32])] = &[
                ("birthrate", &rate),
                ("lifeexp", &life),
                ("velocity", &[0.8]),
                ("sizestart", &size),
                ("sizemid", &size),
                ("sizeend", &size),
                ("alphastart", &alpha),
                ("alphamid", &alpha),
                ("colormid", &[0.5, 0.5, 0.5]),
            ];
            match kind(&notes, own, &Peaks::new()) {
                Some(Kind::Particles { haze, .. }) => haze,
                other => panic!("it is smoke: {other:?}"),
            }
        };
        let thin = haze(3.0, 6.0, 0.4, 1.0).expect("it fills the room");
        let thick = haze(3.0, 6.0, 0.4, 8.0).expect("it fills the room");
        assert_eq!(thin.size, thick.size);
        assert!(thin.density < thick.density, "{thin:?} {thick:?}");
        assert_eq!(haze(0.5, 6.0, 0.4, 8.0), None, "a small puff");
        assert_eq!(haze(3.0, 1.0, 0.4, 8.0), None, "soon gone");
        assert_eq!(haze(3.0, 6.0, 0.05, 8.0), None, "hardly seen");
    }

    #[test]
    fn a_fountain_throws_what_its_numbers_say() {
        let notes = notes("fountain", "normal", "lighten");
        let Some(Kind::Particles {
            look,
            emitter,
            is_on,
            ..
        }) = kind(&notes, FOUNTAIN, &Peaks::new())
        else {
            panic!("it throws particles");
        };
        assert!(is_on);
        assert_eq!((look.blend, look.facing), (Blend::Add, Facing::Camera));
        assert_eq!((emitter.amount, emitter.lifetime), (20, 2.0));
        assert_eq!(emitter.velocity, 1.0..=1.5);
        assert!((emitter.spread - 90.0).abs() < 1e-3);
        assert!((emitter.gravity.y + 4.905).abs() < 1e-3);
        let place = EmitterShape::Box {
            extents: Vec3::new(1.0, 0.0, 0.5),
        };
        assert_eq!(emitter.shape, place);
        let [width, ..] = emitter.scale_axes.expect("it grows");
        assert_eq!((width.sample(0.0), width.sample(1.0)), (0.5, 2.0));
    }

    #[test]
    fn nothing_comes_from_an_emitter_without_life_or_picture() {
        let whole = notes("fountain", "normal", "normal");
        let without = |name: &str| -> Vec<(&str, &[f32])> {
            let rest = FOUNTAIN.iter().filter(|(own, _)| *own != name);
            rest.copied().collect()
        };
        assert!(kind(&whole, &without("lifeexp"), &Peaks::new()).is_none());
        assert!(kind(&whole, &without("birthrate"), &Peaks::new()).is_none());
        let blank = EmitterNotes {
            texture_uri: None,
            ..whole.clone()
        };
        assert!(kind(&blank, FOUNTAIN, &Peaks::new()).is_none());
        // Something that glows red and yellow burns, and lights what is around it.
        let hot = [
            ("colorstart", &[1.0, 0.6, 0.1][..]),
            ("colormid", &[1.0, 0.3, 0.1]),
        ];
        let hot: Vec<_> = FOUNTAIN.iter().chain(&hot).copied().collect();
        let glow = notes("fountain", "normal", "lighten");
        let fire = |own: &[(&'static str, &'static [f32])]| match kind(&glow, own, &Peaks::new()) {
            Some(Kind::Particles { fire, .. }) => fire,
            other => panic!("not particles: {other:?}"),
        };
        assert_eq!(fire(FOUNTAIN), None);
        assert_eq!(fire(&hot).map(|fire| fire.range), Some(5.0));
        // A clip switches it on.
        let peaks = Peaks::from([("birthrate".to_owned(), 5.0)]);
        let found = kind(&whole, &without("birthrate"), &peaks);
        let Some(Kind::Particles { emitter, .. }) = found else {
            panic!("a clip lets it throw");
        };
        assert_eq!(emitter.amount, 10);
    }

    #[test]
    fn a_sheet_is_played_once_over_the_life_or_at_its_own_pace() {
        let sheet = EmitterNotes {
            x_grid: 4,
            y_grid: 4,
            flags: RANDOM,
            ..notes("fountain", "normal", "lighten")
        };
        let played = |more: &[(&'static str, &'static [f32])]| {
            let own: Vec<_> = FOUNTAIN.iter().chain(more).copied().collect();
            match kind(&sheet, &own, &Peaks::new()) {
                Some(Kind::Particles { look, emitter, .. }) => (
                    look.repeats,
                    emitter.frame_offset.clone(),
                    emitter.frame_speed.max,
                ),
                other => panic!("not particles: {other:?}"),
            }
        };
        let (repeats, offset, speed) = played(&[("framestart", &[4.0]), ("frameend", &[7.0])]);
        assert!(!repeats);
        assert_eq!((offset.min, offset.max, speed), (0.25, 0.5, 0.25));
        let (repeats, _, speed) = played(&[("fps", &[16.0])]);
        assert!(repeats);
        assert_eq!(speed, 2.0);
    }

    #[test]
    fn a_single_picture_stays_unless_it_is_off() {
        let lamp = EmitterNotes {
            render_order: 3,
            ..notes("single", "aligned_to_world_z", "lighten")
        };
        let own: &[(&str, &[f32])] = &[
            ("sizestart", &[0.5]),
            ("sizestart_y", &[1.5]),
            ("colorstart", &[1.0, 0.5, 0.0]),
        ];
        let Some(Kind::Still(still)) = kind(&lamp, own, &Peaks::new()) else {
            panic!("it is one picture");
        };
        assert_eq!(still.size, Vec2::new(0.5, 1.5));
        assert_eq!(still.tint, Vec4::new(1.0, 0.5, 0.0, 1.0));
        assert_eq!(still.look.facing, Facing::Upright);
        assert_eq!(still.look.priority, 5);
        let none: &[f32] = &[0.0];
        let off: Vec<(&str, &[f32])> = own.iter().copied().chain([("birthrate", none)]).collect();
        assert!(kind(&lamp, &off, &Peaks::new()).is_none());
        let peaks = Peaks::from([("birthrate".to_owned(), 1.0)]);
        let found = kind(&lamp, &off, &peaks);
        assert!(matches!(
            found,
            Some(Kind::Still(Still { is_on: false, .. }))
        ));
    }

    #[test]
    fn smoke_that_stands_is_told_from_fire_and_steam() {
        let nature = |blend: &str, own: &[(&str, &[f32])]| {
            Source {
                name: "e",
                notes: &notes("fountain", "normal", blend),
                controllers: &controllers(own),
                peaks: &Peaks::new(),
                traits: Traits::default(),
            }
            .nature()
        };
        let grey: &[f32] = &[0.2, 0.2, 0.2];
        let smoke: &[(&str, &[f32])] = &[
            ("lifeexp", &[4.0]),
            ("sizestart", &[2.0]),
            ("velocity", &[0.1]),
            ("colormid", grey),
        ];
        assert_eq!(nature("normal", smoke), Nature::Smoke { stands: true });
        let fire: &[(&str, &[f32])] = &[
            ("lifeexp", &[1.0]),
            ("sizestart", &[1.0]),
            ("velocity", &[1.0]),
            ("colormid", &[1.0, 0.5, 0.1]),
        ];
        assert_eq!(nature("lighten", fire), Nature::Fire);
        let steam: &[(&str, &[f32])] = &[
            ("lifeexp", &[1.0]),
            ("sizestart", &[1.0]),
            ("velocity", &[2.0]),
        ];
        assert_eq!(nature("normal", steam), Nature::Steam);
    }

    #[test]
    fn a_picture_tells_how_much_of_it_is_there() {
        let half: Vec<u8> = (0..32 * 32)
            .flat_map(|place| [255, 128, 0, if place % 32 < 16 { 255 } else { 0 }])
            .collect();
        let traits = Traits::of(32, 32, &half);
        assert!(traits.has_alpha);
        assert!((traits.coverage - 0.5).abs() < 0.05);
        assert!((traits.tint - Vec3::new(1.0, 0.5, 0.0)).length() < 0.01);
    }
}
