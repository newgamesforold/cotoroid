// SPDX-License-Identifier: GPL-3.0-or-later
//! What the files say about a surface beyond its picture: what it reflects, its relief, how it moves, and whether it is water, a
//! force field or a sky. Plain rules that need neither the engine nor a GPU.
//!
//! The converter writes it into the extras of materials and meshes (ADR-0004).

use std::collections::BTreeMap;

use glam::Vec4;
use serde::Deserialize;
use serde_json::Value;
use siloxide::asset::{AlphaMode, Model, ModelMaterial, Primitive};
use siloxide::prelude::*;

use super::dangly::is_loose;
use super::materials::notes;
use super::tracks::Changed;

/// From here on a mesh can be a part of a sky, in metres: its size from corner to corner, and its two longest sides.
const HUGE: f32 = 300.0;
const SKY_SIDE: f32 = 500.0;
/// A sky is not all of one colour.
const SKY_SPREAD: f32 = 0.04;
/// A flat sheet: its thinnest side is at most this share of the middle one, which is at least so long, in metres.
const FLATNESS: f32 = 0.12;
const SHEET_SIDE: f32 = 1.0;

/// What a material's `extras.kotor` says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Notes {
    bitmap: Option<String>,
    blending: Option<String>,
    lightmap: Option<String>,
    surface: SurfaceNotes,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct SurfaceNotes {
    envmap: Option<String>,
    envmap_uris: Vec<String>,
    envmap_kind: Option<String>,
    bumpmap_uri: Option<String>,
    bump_scale: Option<f32>,
    bump_is_height: bool,
    procedure: Option<String>,
    cycle: Option<CycleNotes>,
    water_alpha: Option<f32>,
    txi: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct CycleNotes {
    numx: Option<f32>,
    numy: Option<f32>,
    fps: Option<f32>,
}

/// What a mesh's `extras.kotor` says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct NodeNotes {
    mesh: MeshNotes,
    /// The values of the node's controllers that stay as they are.
    static_controllers: BTreeMap<String, Vec<f32>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct MeshNotes {
    self_illum: Option<[f32; 3]>,
    uv_animation: Option<Scroll>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct Scroll {
    direction: [f32; 2],
    jitter: f32,
}

/// What a surface shows of what is around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Around {
    /// Six pictures, in a file.
    Cube(String),
    /// The picture of a shiny ball.
    Ball(String),
    /// The sky of its area: the file names a picture that is not there.
    Sky,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Relief {
    pub file: String,
    pub scale: f32,
    /// It says how high each place is, and not which way it faces.
    pub is_height: bool,
}

/// How a surface is mixed with what is behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Solid,
    /// It adds light and hides nothing.
    Glow,
    ForceField,
    Water,
    /// A mark on another surface.
    Decal,
    Sky,
}

/// What a surface needs beyond its picture and its light.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Features {
    pub kind: Kind,
    pub around: Option<Around>,
    pub relief: Option<Relief>,
    /// Columns, rows, and pictures per second.
    pub cycle: Option<Vec3>,
    pub water_alpha: f32,
    /// Its picture moves, on at least one of the meshes that it is on.
    pub scrolls: bool,
    /// It glows, or a clip can make it glow.
    pub glows: bool,
    /// A clip changes how well it is seen, as that of a hologram.
    pub is_keyed: bool,
    /// The alpha of its picture says how much it reflects.
    pub alpha_is_mask: bool,
    /// Its picture is on it once.
    pub is_once: bool,
    /// It is a flat sheet that adds light, which fades where it meets something solid instead of ending in a hard line.
    pub is_soft: bool,
    /// It hangs loose, and flutters while it swings.
    pub flutters: bool,
    /// It is on a body that a clip makes appear and go, such as someone made of light. Only the front of it is seen.
    pub is_figure: bool,
}

impl Features {
    /// Whether the usual material would not do.
    #[must_use]
    pub fn any(&self) -> bool {
        self.kind != Kind::Solid && self.kind != Kind::Glow
            || self.around.is_some()
            || self.relief.is_some()
            || self.cycle.is_some()
            || self.scrolls
            || self.glows
            || self.is_keyed
            || self.flutters
            || self.is_soft
    }
}

/// What a mesh does with its materials.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Own {
    pub illum: Vec3,
    /// How far its picture moves, and how it wobbles.
    pub scroll: Vec4,
    /// It is not seen until a clip fades it in, such as the lamps that count down to a race.
    pub is_unseen: bool,
}

impl Own {
    #[must_use]
    pub fn of(extras: Option<&str>) -> Self {
        let all = notes::<NodeNotes>(extras);
        let alpha = all.static_controllers.get("alpha");
        let mesh = all.mesh;
        let scroll = mesh.uv_animation.unwrap_or_default();
        // The converter turns the pictures of the files upside down, as glTF has them.
        let [across, down] = scroll.direction;
        Self {
            illum: Vec3::from(mesh.self_illum.unwrap_or_default()).max(Vec3::ZERO),
            scroll: Vec4::new(across, -down, scroll.jitter, scroll.jitter),
            is_unseen: alpha.is_some_and(|alpha| alpha.first().is_some_and(|alpha| *alpha <= 0.0)),
        }
    }
}

/// The meshes that a material is on.
#[derive(Debug, Clone, Default)]
struct Meshes<'a> {
    parts: Vec<&'a Primitive>,
    scrolls: bool,
    glows: bool,
    is_keyed: bool,
    flutters: bool,
}

/// A picture, for what depends on what is on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// How much its brightness differs. `None` if something is cut out of it.
    pub spread: Option<f32>,
    /// It is a bright spot on black.
    pub is_spot: bool,
}

impl Seen {
    /// `pixels` are red, green, blue and alpha.
    #[must_use]
    pub fn of(width: usize, height: usize, pixels: &[u8]) -> Self {
        const SAMPLES: usize = 24;
        let pixel = |x: usize, y: usize| {
            let at = (y.min(height - 1) * width + x.min(width - 1)) * 4;
            pixels.get(at..at + 4).map_or([0.0; 4], |pixel| {
                std::array::from_fn(|index| f32::from(pixel[index]) / 255.0)
            })
        };
        if width == 0 || height == 0 {
            return Self {
                spread: None,
                is_spot: false,
            };
        }
        let places = (0..SAMPLES * SAMPLES).map(|index| (index % SAMPLES, index / SAMPLES));
        let (mut sum, mut squares, mut is_cut) = (0.0, 0.0, false);
        for (x, y) in places {
            let [r, g, b, a] = pixel(x * width / SAMPLES, y * height / SAMPLES);
            let light = 0.299 * r + 0.587 * g + 0.114 * b;
            sum += light;
            squares += light * light;
            is_cut |= a < 0.9;
        }
        let count = (SAMPLES * SAMPLES) as f32;
        let spread = (squares / count - (sum / count).powi(2)).max(0.0).sqrt();

        // The same in 16 by 16 fields: how bright those at the edge are, and those in the middle.
        const FIELDS: usize = 16;
        let (mut edge, mut middle) = ((0.0, 0.0), (0.0, 0.0));
        for field in 0..FIELDS * FIELDS {
            let (x, y) = (field % FIELDS, field / FIELDS);
            let at = |place: usize, size: usize| (place * 2 + 1) * size / (FIELDS * 2);
            let [r, g, b, _] = pixel(at(x, width), at(y, height));
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let last = FIELDS - 1;
            if x == 0 || y == 0 || x == last || y == last {
                edge = (edge.0 + light, edge.1 + 1.0);
            } else if (6..10).contains(&x) && (6..10).contains(&y) {
                middle = (middle.0 + light, middle.1 + 1.0);
            }
        }
        Self {
            spread: (!is_cut).then_some(spread),
            is_spot: edge.0 / edge.1 < 0.06 && middle.0 / middle.1 > 0.4,
        }
    }
}

fn size(part: &Primitive) -> Vec3 {
    let points = part.mesh.positions.iter();
    let whole = siloxide::asset::Aabb::around(points.map(|point| Vec3::from(*point)));
    whole.map_or(Vec3::ZERO, |whole| whole.max - whole.min)
}

fn is_once(part: &Primitive) -> bool {
    const SLACK: f32 = 0.001;
    let whole = -SLACK..=1.0 + SLACK;
    let uvs = &part.mesh.uvs;
    !uvs.is_empty() && uvs.iter().flatten().all(|at| whole.contains(at))
}

/// Whether one sees through parts of it. The alpha of some says how much they reflect instead.
pub(crate) fn is_see_through(material: &ModelMaterial) -> bool {
    let own: Notes = notes(material.extras.as_deref());
    let is_mask = material.alpha == AlphaMode::Blend && alpha_is_mask(&own);
    material.alpha != AlphaMode::Opaque && !is_mask
}

fn is_sheet(part: &Primitive) -> bool {
    let mut sides = size(part).to_array();
    sides.sort_by(f32::total_cmp);
    sides[1] >= SHEET_SIDE && sides[0] <= sides[1] * FLATNESS
}

/// Whether it is a level sheet that faces up.
fn is_pool(part: &Primitive) -> bool {
    let normals = &part.mesh.normals;
    if normals.is_empty() {
        return false;
    }
    let up = normals.iter().map(|normal| normal[1]).sum::<f32>() / normals.len() as f32;
    let size = size(part);
    up >= 0.8 && size.y <= 0.25 * size.x.max(size.z) + 0.05
}

/// Whether it is as large as the faces of a sky, which are about a kilometre wide.
fn is_huge(part: &Primitive) -> bool {
    let size = size(part);
    let mut sides = size.to_array();
    sides.sort_by(f32::total_cmp);
    size.length() > HUGE && sides[1] >= SKY_SIDE
}

fn is_water(notes: &Notes) -> bool {
    let bitmap = notes.bitmap.as_deref().unwrap_or("").to_ascii_lowercase();
    let own = notes.surface.procedure.as_deref();
    // The procedure called water is not one: it bends what is behind a force field.
    notes.blending.as_deref() != Some("additive")
        && matches!(own, None | Some("" | "cycle"))
        && !bitmap.contains("waterfall")
        && !bitmap.contains("watersuit")
        && (notes.surface.water_alpha.is_some() || bitmap.contains("water"))
}

fn alpha_is_mask(notes: &Notes) -> bool {
    let text = |name: &str| {
        let value = notes.surface.txi.get(name).and_then(Value::as_str);
        value.unwrap_or("").trim().to_ascii_lowercase()
    };
    let blending = text("blending");
    notes.blending.as_deref() != Some("additive")
        && blending != "additive"
        && blending != "punchthrough"
        && ["envmaptexture", "bumpyshinytexture", "bumpmaptexture"]
            .iter()
            .any(|name| !text(name).is_empty())
}

fn around(surface: &SurfaceNotes) -> Option<Around> {
    let name = surface.envmap.as_deref()?;
    if name.is_empty() {
        return None;
    }
    let kind = surface.envmap_kind.as_deref();
    Some(match (surface.envmap_uris.as_slice(), kind) {
        ([file], Some("cube")) => Around::Cube(file.clone()),
        ([file], _) => Around::Ball(file.clone()),
        _ => Around::Sky,
    })
}

/// The features of one material. `is_sky` is whether its meshes were found to be a sky.
fn features(material: &ModelMaterial, meshes: &Meshes, is_sky: bool, is_spot: bool) -> Features {
    let notes: Notes = notes(material.extras.as_deref());
    let surface = &notes.surface;
    let is_once = !meshes.parts.is_empty() && meshes.parts.iter().all(|part| is_once(part));
    if is_sky {
        return Features {
            kind: Kind::Sky,
            is_once,
            ..Features::default()
        };
    }
    let is_blended = material.alpha == AlphaMode::Blend;
    let adds = notes.blending.as_deref() == Some("additive");
    let kind = if adds && surface.procedure.as_deref() == Some("water") {
        Kind::ForceField
    } else if adds {
        Kind::Glow
    } else if is_water(&notes) && meshes.parts.iter().any(|part| is_pool(part)) {
        Kind::Water
    } else if is_blended && material.double_sided && material.base_color_texture.is_some() {
        Kind::Decal
    } else {
        Kind::Solid
    };
    let relief = surface.bumpmap_uri.as_ref().map(|file| Relief {
        file: file.clone(),
        scale: surface.bump_scale.unwrap_or(1.0),
        is_height: surface.bump_is_height,
    });
    let cycle = surface.cycle.map(|cycle| {
        let count = |own: Option<f32>| own.unwrap_or(1.0).trunc();
        Vec3::new(
            count(cycle.numx),
            count(cycle.numy),
            cycle.fps.unwrap_or(0.0),
        )
    });
    Features {
        kind,
        around: around(surface).filter(|_| !adds),
        relief: relief.filter(|_| !adds),
        cycle: cycle.filter(|cycle| cycle.x >= 1.0 && cycle.y >= 1.0 && cycle.x * cycle.y > 1.0),
        water_alpha: surface.water_alpha.unwrap_or(0.6).clamp(0.05, 1.0),
        scrolls: meshes.scrolls,
        glows: meshes.glows,
        is_keyed: meshes.is_keyed && (adds && !is_spot || !adds && is_blended),
        alpha_is_mask: is_blended && alpha_is_mask(&notes),
        is_once,
        flutters: meshes.flutters,
        is_soft: kind == Kind::Glow && meshes.parts.iter().any(|part| is_sheet(part)),
        is_figure: false,
    }
}

/// The features of all materials of a model. `look` reads the picture of a material, for the few that depend on it.
pub fn of_model(
    model: &Model,
    changed: &Changed,
    look: impl Fn(&ModelMaterial) -> Option<Seen>,
) -> Vec<Features> {
    let mut meshes = vec![Meshes::default(); model.materials.len()];
    let is_body = model.nodes.iter().any(|node| node.skin.is_some());
    for node in &model.nodes {
        let Some(mesh) = node.mesh.and_then(|mesh| model.meshes.get(mesh)) else {
            continue;
        };
        let own = Own::of(node.extras.as_deref());
        let (glows, is_keyed) = changed.of_mesh(&node.name);
        for part in &mesh.primitives {
            let Some(all) = part.material.and_then(|index| meshes.get_mut(index)) else {
                continue;
            };
            all.parts.push(part);
            all.scrolls |= own.scroll != Vec4::ZERO;
            all.glows |= glows || own.illum != Vec3::ZERO;
            all.is_keyed |= is_keyed;
            all.flutters |= is_loose(node);
        }
    }
    let spread = |material: &ModelMaterial, meshes: &Meshes| {
        let notes: Notes = notes(material.extras.as_deref());
        let is_plain = material.alpha == AlphaMode::Opaque
            && material.occlusion_texture.is_none()
            && notes.lightmap.is_none()
            && notes.surface.envmap.is_none()
            && notes.blending.is_none();
        if !is_plain
            || !meshes
                .parts
                .iter()
                .any(|part| is_huge(part) && is_once(part))
        {
            return None;
        }
        look(material)?.spread
    };
    let spreads = model
        .materials
        .iter()
        .zip(&meshes)
        .map(|(own, on)| spread(own, on));
    let spreads: Vec<Option<f32>> = spreads.collect();
    // The lid of a sky may be all of one colour.
    let has_sky = spreads.iter().flatten().any(|spread| *spread >= SKY_SPREAD);
    let all = model.materials.iter().zip(&meshes).zip(spreads);
    all.map(|((material, meshes), spread)| {
        let is_sky = has_sky && spread.is_some();
        let is_spot = meshes.is_keyed && look(material).is_some_and(|seen| seen.is_spot);
        let own = features(material, meshes, is_sky, is_spot);
        Features {
            is_figure: is_body && own.is_keyed,
            ..own
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(surface: &str, rest: &str) -> ModelMaterial {
        ModelMaterial {
            extras: Some(format!(r#"{{"kotor":{{"surface":{{{surface}}}{rest}}}}}"#)),
            ..ModelMaterial::default()
        }
    }

    #[test]
    fn a_mesh_whose_alpha_stays_at_nothing_is_unseen_until_a_clip_shows_it() {
        let own = |statics: &str| {
            let extras = format!(r#"{{"kotor":{{"static_controllers":{{{statics}}}}}}}"#);
            Own::of(Some(&extras)).is_unseen
        };
        assert!(own(r#""alpha":[0.0]"#));
        assert!(!own(r#""alpha":[0.4]"#));
        assert!(!own(r#""selfillumcolor":[0.0,0.0,0.0]"#));
    }

    fn plain(material: &ModelMaterial) -> Features {
        features(material, &Meshes::default(), false, false)
    }

    #[test]
    fn a_mirror_needs_its_picture() {
        let cube = r#""envmap":"cm_a","envmap_uris":["../t/cm_a.dds"],"envmap_kind":"cube""#;
        let around = plain(&material(cube, "")).around;
        assert_eq!(around, Some(Around::Cube("../t/cm_a.dds".into())));
        let lost = r#""envmap":"cm_a","envmap_uris":[]"#;
        assert_eq!(plain(&material(lost, "")).around, Some(Around::Sky));
        let glow = material(cube, r#","blending":"additive""#);
        assert_eq!(plain(&glow).around, None);
        assert!(!plain(&glow).any());
    }

    #[test]
    fn water_is_told_from_force_fields_and_falls() {
        let sheet = |up: f32| Primitive {
            mesh: siloxide::asset::MeshData {
                positions: vec![[0.0; 3], [4.0, 0.0, 0.0], [0.0, 0.0, 4.0]],
                normals: vec![[0.0, up, 0.0]; 3],
                ..Default::default()
            }
            .into(),
            material: Some(0),
            extras: None,
        };
        let kind = |material: &ModelMaterial, up: f32| {
            let part = sheet(up);
            let meshes = Meshes {
                parts: vec![&part],
                ..Meshes::default()
            };
            features(material, &meshes, false, false).kind
        };
        let pool = material(r#""water_alpha":0.4"#, "");
        assert_eq!(kind(&pool, 1.0), Kind::Water);
        assert_eq!(kind(&pool, 0.0), Kind::Solid, "a window");
        let fall = material("", r#","bitmap":"syn_waterfall""#);
        assert_eq!(kind(&fall, 1.0), Kind::Solid);
        let field = material(r#""procedure":"water""#, r#","blending":"additive""#);
        assert_eq!(kind(&field, 1.0), Kind::ForceField);
    }

    #[test]
    fn a_picture_with_one_field_does_not_change() {
        let one = material(r#""cycle":{"numx":1,"numy":1,"fps":10}"#, "");
        assert_eq!(plain(&one).cycle, None);
        let four = material(r#""cycle":{"numx":2,"numy":2,"fps":10}"#, "");
        assert_eq!(plain(&four).cycle, Some(Vec3::new(2.0, 2.0, 10.0)));
    }

    #[test]
    fn only_a_body_that_comes_and_goes_is_a_figure() {
        let part = Primitive {
            mesh: siloxide::asset::MeshData::cuboid(Vec3::ONE).into(),
            material: Some(0),
            extras: None,
        };
        let clip = siloxide::asset::Clip {
            name: "on".to_owned(),
            duration: 1.0,
            extras: Some(
                r#"{"kotor":{"mesh_tracks":[{"name":"skin","controller":"alpha","columns":1,"times":[0.0,1.0],"values":[0.0,1.0]}]}}"#
                    .to_owned(),
            ),
            ..Default::default()
        };
        let keyed = Changed::read(&[clip.into()]);
        let is_figure = |skin: Option<usize>, changed: &Changed| {
            let model = Model {
                nodes: vec![siloxide::asset::ModelNode {
                    name: "skin".to_owned(),
                    mesh: Some(0),
                    skin,
                    ..Default::default()
                }],
                meshes: vec![siloxide::asset::ModelMesh {
                    primitives: vec![part.clone()],
                    ..Default::default()
                }],
                materials: vec![ModelMaterial {
                    alpha: AlphaMode::Blend,
                    ..Default::default()
                }],
                ..Default::default()
            };
            of_model(&model, changed, |_| None)[0].is_figure
        };
        assert!(is_figure(Some(0), &keyed), "someone made of light");
        assert!(!is_figure(None, &keyed), "a screen");
        assert!(!is_figure(Some(0), &Changed::default()), "hair");
    }

    #[test]
    fn a_mesh_says_how_its_picture_moves() {
        let own = Own::of(Some(
            r#"{"kotor":{"mesh":{"self_illum":[1.0,0.5,0.0],"uv_animation":{"direction":[0.1,0.2],"jitter":0.0}}}}"#,
        ));
        assert_eq!(own.illum, Vec3::new(1.0, 0.5, 0.0));
        assert_eq!(own.scroll, Vec4::new(0.1, -0.2, 0.0, 0.0));
        assert_eq!(Own::of(None), Own::default());
    }

    #[test]
    fn a_bright_spot_is_told_from_a_field() {
        let picture = |light: &dyn Fn(usize, usize) -> u8| {
            let pixels =
                (0..32 * 32).flat_map(|at| [light(at % 32, at / 32); 3].into_iter().chain([255]));
            Seen::of(32, 32, &pixels.collect::<Vec<u8>>())
        };
        let spot = picture(&|x, y| {
            if x.abs_diff(16) < 6 && y.abs_diff(16) < 6 {
                255
            } else {
                0
            }
        });
        assert!(spot.is_spot);
        let even = picture(&|_, _| 200);
        assert!(!even.is_spot);
        assert!(even.spread.is_some_and(|spread| spread < 0.01));
        let fading = picture(&|_, y| (y * 8) as u8);
        assert!(fading.spread.is_some_and(|spread| spread > SKY_SPREAD));
    }
}
