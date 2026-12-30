// SPDX-License-Identifier: GPL-3.0-or-later
//! What the models of the content say about bolts and flashes: the notes that the converter leaves on their emitters. Only
//! numbers are read here; the models themselves are the area's.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use siloxide::asset::ImageData;
use siloxide::prelude::*;

use super::bolts::{Profile, square_length};
use super::palette::shown;
use crate::files;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Document {
    nodes: Vec<Node>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Node {
    extras: Extras,
    mesh: Option<u32>,
    children: Vec<usize>,
    translation: Option<[f32; 3]>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Extras {
    pub(super) kotor: Notes,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Notes {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) emitter: Emitter,
    static_controllers: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct Emitter {
    pub(super) update: String,
    pub(super) render: String,
    pub(super) blend: String,
    pub(super) chunk: String,
    texture_uri: String,
}

impl Notes {
    pub(super) fn numbers(&self, name: &str) -> Vec<f32> {
        let Some(serde_json::Value::Array(values)) = self.static_controllers.get(name) else {
            return Vec::new();
        };
        let numbers = values.iter().filter_map(serde_json::Value::as_f64);
        numbers.map(|value| value as f32).collect()
    }

    pub(super) fn first(&self, name: &str) -> f32 {
        self.numbers(name).first().copied().unwrap_or(0.0)
    }
}

/// How the emitters of a bolt or a flash draw it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EmitterLook {
    /// `None` if they are white.
    pub color: Option<Vec3>,
    /// Of the square that they draw, in metres. 0 if there are none.
    pub width: f32,
    pub length: f32,
    pub profile: Option<Profile>,
}

fn read(file: &Path) -> Option<Document> {
    let bytes = files::read(file).ok()?;
    serde_json::from_slice(text(&bytes)?).ok()
}

/// Read the look of a model of the asset cache.
#[must_use]
pub fn look(file: &Path) -> Option<EmitterLook> {
    let folder = file.parent()?;
    let document = read(file)?;
    let notes: Vec<Notes> = document
        .nodes
        .into_iter()
        .map(|node| node.extras.kotor)
        .collect();
    Some(measure(&notes, |picture| profile(&folder.join(picture))))
}

/// What the model of an effect is, as far as it can be drawn from its numbers alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Class {
    Explosion {
        radius: f32,
        life: f32,
        /// As stored.
        smoke: Option<Vec3>,
        has_light: bool,
    },
    /// Only the black that an explosion leaves.
    Scorch {
        radius: f32,
    },
    Small(Small),
}

/// A small flash, a glow round someone, or bands that wind up someone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Small {
    pub kind: SmallKind,
    pub radius: f32,
    pub color: Vec3,
    pub count: u32,
    pub has_light: bool,
    /// In seconds, if nothing else says how long.
    pub life: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmallKind {
    Burst,
    Aura,
    Spiral,
}

/// An emitter of an effect's model.
struct Part<'a> {
    notes: &'a Notes,
    /// How large it draws, and how far from the middle it is.
    size: f32,
    out: f32,
    /// As stored.
    color: Vec3,
}

impl Part<'_> {
    fn is(&self, update: &str) -> bool {
        self.notes.emitter.update == update
    }

    fn adds(&self) -> bool {
        self.notes.emitter.blend == "lighten"
    }

    fn has_chunks(&self) -> bool {
        !self.notes.emitter.chunk.trim().is_empty()
    }

    fn is_colored(&self) -> bool {
        self.color.min_element() < 0.9 && self.color.max_element() > 0.05
    }
}

/// Something this large is an explosion.
const EXPLOSION: f32 = 3.0;

/// Read what the model of an effect is. `None` for one that is drawn as it is. `once` says that it has no duration.
#[must_use]
pub fn class(file: &Path, once: bool) -> Option<Class> {
    classify(&read(file)?, once)
}

fn classify(document: &Document, once: bool) -> Option<Class> {
    if document.nodes.iter().any(|node| node.mesh.is_some()) {
        return None;
    }
    // Nodes come after their parents, but not surely.
    let mut places = vec![Vec3::ZERO; document.nodes.len()];
    for _ in 0..4 {
        for (index, node) in document.nodes.iter().enumerate() {
            for child in &node.children {
                if let Some(own) = document.nodes.get(*child) {
                    places[*child] =
                        places[index] + Vec3::from(own.translation.unwrap_or_default());
                }
            }
        }
    }
    let notes = document.nodes.iter().map(|node| &node.extras.kotor);
    let has_light = notes.clone().any(|notes| notes.kind == "light");
    let emitters = notes
        .zip(places)
        .filter(|(notes, _)| notes.kind == "emitter");
    let parts: Vec<Part<'_>> = emitters
        .map(|(notes, place)| {
            let sizes = ["sizestart", "sizemid", "sizeend"].map(|name| notes.first(name));
            let color = notes.numbers("colormid");
            Part {
                notes,
                size: sizes.into_iter().fold(0.0, f32::max),
                out: place.with_y(0.0).length(),
                color: match color[..] {
                    [r, g, b, ..] => Vec3::new(r, g, b),
                    _ => Vec3::ONE,
                },
            }
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    explosion(&parts, has_light).or_else(|| small(&parts, has_light, once).map(Class::Small))
}

fn explosion(parts: &[Part<'_>], has_light: bool) -> Option<Class> {
    let bursts = || parts.iter().filter(|part| part.is("explosion"));
    let peak = bursts().map(|part| part.size).fold(0.0, f32::max);
    let is_one = bursts().any(|part| part.adds() && part.size >= EXPLOSION);
    // Many small ones that throw pieces are one as well.
    let cluster = bursts()
        .filter(|part| part.adds() && part.size >= 1.0 && !part.has_chunks())
        .map(|part| [part.size, part.out])
        .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])
        .filter(|_| !is_one && parts.iter().any(Part::has_chunks));
    if is_one || cluster.is_some() {
        let mut radius = (0.5 + 0.1 * peak).clamp(0.7, 3.2);
        if let Some([size, out]) = cluster {
            radius = radius.max(out + 0.25 * size).min(3.2);
        }
        let lives = parts.iter().filter(|part| !part.has_chunks());
        let life = lives.map(|part| part.notes.first("lifeexp"));
        let smokes = parts
            .iter()
            .filter(|part| !part.adds() && !part.has_chunks() && part.color.max_element() > 0.05);
        let smokes: Vec<Vec3> = smokes.map(|part| part.color).collect();
        let smoke = smokes.iter().sum::<Vec3>() / smokes.len().max(1) as f32;
        return Some(Class::Explosion {
            radius,
            life: life.fold(0.0, f32::max).clamp(2.2, 3.0),
            smoke: (!smokes.is_empty()).then_some(smoke),
            has_light,
        });
    }
    let is_black = |part: &Part<'_>| {
        let start = part.notes.numbers("colorstart");
        let start = start.iter().take(3).copied().fold(0.0, f32::max);
        part.is("explosion") && !part.adds() && start <= 0.1
    };
    (peak >= EXPLOSION && parts.iter().all(is_black)).then(|| Class::Scorch {
        radius: (0.4 + 0.15 * peak).clamp(0.5, 3.0),
    })
}

fn small(parts: &[Part<'_>], has_light: bool, once: bool) -> Option<Small> {
    let drawn = parts.iter().filter(|part| {
        let update = part.notes.emitter.update.as_str();
        matches!(update, "fountain" | "explosion" | "single") && !part.has_chunks()
    });
    let drawn: Vec<&Part<'_>> = drawn.collect();
    let peak = drawn.iter().map(|part| part.size).fold(0.0, f32::max);
    if !drawn.iter().any(|part| part.adds()) || peak > 6.0 {
        return None;
    }
    let fountains = || drawn.iter().filter(|part| part.is("fountain"));
    let speed = |part: &Part<'_>| part.notes.first("velocity").abs();
    let fastest = fountains().map(|part| speed(part)).fold(0.0, f32::max);
    let wide = fountains().filter(|part| speed(part) >= 0.4);
    let wide = wide.map(|part| part.notes.first("spread").abs().to_degrees());
    let kind = if once || fountains().next().is_none() {
        SmallKind::Burst
    } else if fastest < 0.4 {
        SmallKind::Aura
    } else if wide.fold(0.0, f32::max) < 45.0 {
        SmallKind::Spiral
    } else {
        SmallKind::Burst
    };
    let (mut sum, mut weight) = (Vec3::ZERO, 0.0);
    for part in drawn.iter().filter(|part| part.adds() && part.is_colored()) {
        sum += part.color / part.color.max_element() * part.size.max(0.3);
        weight += part.size.max(0.3);
    }
    let color = if weight > 0.0 {
        sum / weight
    } else {
        Vec3::new(0.7, 0.85, 1.0)
    };
    let count = |part: &&Part<'_>| part.notes.first("birthrate").ceil().clamp(1.0, 12.0) as u32;
    let life = drawn
        .iter()
        .map(|part| part.notes.first("lifeexp"))
        .fold(0.0, f32::max);
    Some(Small {
        kind,
        radius: (0.35 + 0.09 * peak).clamp(0.3, 1.1),
        color: shown(color.x, color.y, color.z),
        count: drawn.iter().map(count).sum(),
        has_light,
        life: if kind == SmallKind::Burst {
            life.clamp(0.5, 1.4)
        } else {
            2.0
        },
    })
}

/// The JSON of a binary glTF file.
fn text(bytes: &[u8]) -> Option<&[u8]> {
    let length = bytes.get(12..16)?.try_into().ok()?;
    let is_text = bytes.starts_with(b"glTF") && bytes.get(16..20)? == b"JSON";
    let end = 20_usize.checked_add(u32::from_le_bytes(length) as usize)?;
    is_text.then(|| bytes.get(20..end))?
}

fn profile(picture: &Path) -> Option<Profile> {
    let image = ImageData::decode(&files::read(picture).ok()?).ok()?;
    let (width, height, pixels) = pixels(image)?;
    Profile::measure(width, height, |x, y| {
        let [r, g, b] = pixels[y * width + x];
        r.max(g).max(b)
    })
}

/// The pixels of a picture as they are stored, from 0 to 1.
#[must_use]
pub fn pixels(image: ImageData) -> Option<(usize, usize, Vec<[f32; 3]>)> {
    let image = image.decompressed();
    let (width, height) = (image.width() as usize, image.height() as usize);
    let bytes = image.bytes();
    let step = bytes.len().min(width * height * 4) / (width * height).max(1);
    if step != 4 {
        return None;
    }
    let pixels = bytes.as_chunks::<4>().0.iter().take(width * height);
    let part = |byte: u8| f32::from(byte) / 255.0;
    let pixels = pixels
        .map(|pixel| [part(pixel[0]), part(pixel[1]), part(pixel[2])])
        .collect();
    Some((width, height, pixels))
}

fn measure(notes: &[Notes], profile: impl Fn(&str) -> Option<Profile>) -> EmitterLook {
    let mut look = EmitterLook::default();
    let (mut sum, mut weight, mut widest) = (Vec3::ZERO, 0.0, 0.0);
    for own in notes.iter().filter(|own| own.kind == "emitter") {
        if !matches!(own.emitter.update.as_str(), "single" | "explosion") {
            continue;
        }
        let sizes = ["sizestart", "sizemid", "sizeend"].map(|name| own.first(name));
        let size = sizes.into_iter().fold(0.0, f32::max);
        let blurred = own.emitter.render == "motion_blur";
        look.width = look.width.max(size);
        look.length = look
            .length
            .max(square_length(size, own.first("blurlength"), blurred));
        if size > widest
            && !own.emitter.texture_uri.is_empty()
            && let Some(profile) = profile(&own.emitter.texture_uri)
        {
            look.profile = Some(profile);
            widest = size;
        }
        let mut color = own.numbers("colormid");
        if color.is_empty() {
            color = own.numbers("colorstart");
        }
        if let [r, g, b, ..] = color[..] {
            let most = r.max(g).max(b);
            if r.min(g).min(b) < 0.9 && most > 0.05 {
                sum += Vec3::new(r, g, b) / most * size.max(0.1);
                weight += size.max(0.1);
            }
        }
    }
    if weight > 0.0 {
        let [r, g, b] = (sum / weight).to_array();
        look.color = Some(shown(r, g, b));
    }
    look
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bolt_s_look_is_read_from_its_emitters() {
        let notes = r#"[
            { "type": "emitter", "emitter": { "update": "single", "render": "motion_blur", "texture_uri": "bolt.dds" },
              "static_controllers": { "sizestart": [0.1], "blurlength": [0.01], "colormid": [0.5, 0.0, 0.0] } },
            { "type": "emitter", "emitter": { "update": "fountain" },
              "static_controllers": { "sizestart": [3.0] } },
            { "type": "mesh" }
        ]"#;
        let notes: Vec<Notes> = serde_json::from_str(notes).unwrap();
        let look = measure(&notes, |picture| {
            assert_eq!(picture, "bolt.dds");
            Some(Profile::default())
        });
        assert_eq!(look.width, 0.1);
        assert!((look.length - 0.52).abs() < 1e-5);
        assert_eq!(look.color, Some(Vec3::X));
        assert_eq!(look.profile, Some(Profile::default()));
    }

    fn of(nodes: &str, once: bool) -> Option<Class> {
        let document = format!(r#"{{ "nodes": {nodes} }}"#);
        classify(&serde_json::from_str(&document).unwrap(), once)
    }

    #[test]
    fn a_model_is_an_explosion_by_its_numbers() {
        let nodes = r#"[
            { "children": [1, 2] },
            { "extras": { "kotor": { "type": "emitter", "emitter": { "update": "explosion", "blend": "lighten" },
              "static_controllers": { "sizemid": [15.0], "lifeexp": [1.0], "colormid": [1.0, 0.5, 0.1] } } } },
            { "extras": { "kotor": { "type": "light" } } }
        ]"#;
        let Some(Class::Explosion {
            radius,
            life,
            smoke,
            has_light,
        }) = of(nodes, true)
        else {
            panic!("it is none");
        };
        assert_eq!((radius, life, smoke, has_light), (2.0, 2.2, None, true));
        // One with a mesh is shown as it is.
        assert_eq!(
            of(
                &nodes.replace(r#""children""#, r#""mesh": 0, "children""#),
                true
            ),
            None
        );
        let black = nodes
            .replace("lighten", "normal")
            .replace("[1.0, 0.5, 0.1]", "[0.0, 0.0, 0.0]");
        assert_eq!(of(&black, true), Some(Class::Scorch { radius: 2.65 }));
    }

    #[test]
    fn a_small_effect_is_a_flash_a_glow_or_bands() {
        let nodes = |speed: f32, spread: f32| {
            format!(
                r#"[{{ "extras": {{ "kotor": {{ "type": "emitter", "emitter": {{ "update": "fountain", "blend": "lighten" }},
                "static_controllers": {{ "sizemid": [1.0], "velocity": [{speed}], "spread": [{spread}] }} }} }} }}]"#
            )
        };
        let kind = |speed, spread, once| match of(&nodes(speed, spread), once) {
            Some(Class::Small(small)) => small.kind,
            other => panic!("{other:?}"),
        };
        assert_eq!(kind(0.1, 6.0, false), SmallKind::Aura);
        assert_eq!(kind(2.0, 0.2, false), SmallKind::Spiral);
        assert_eq!(kind(2.0, 6.0, false), SmallKind::Burst);
        assert_eq!(kind(0.1, 6.0, true), SmallKind::Burst);
    }

    #[test]
    fn something_else_than_a_model_has_no_look() {
        assert_eq!(text(b"glTF"), None);
        assert_eq!(look(Path::new("/nowhere/at/all.glb")), None);
    }
}
