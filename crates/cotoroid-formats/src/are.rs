// SPDX-License-Identifier: GPL-3.0-or-later

//! ARE: static area properties (typed view over a [`Gff`]).
//!
//! An `ARE ` file holds the area's tag and name, its lighting and fog, the
//! default camera style and the list of rooms. Colours are kept raw (`DWORD`,
//! as stored); the whole root struct is kept in [`Are::fields`], so fields this
//! view does not name (scripts, grass, weather flags, ...) are not lost.
//!
//! Labels follow the reference engines: reone
//! `include/reone/resource/parser/gff/are.h` (commit 9417f636) and xoreos
//! (commit 6774724d).
//!
//! Required: `Tag` (`CExoString`) and `Name` (`CExoLocString`). Every optional
//! field that is present must have the documented type, otherwise the view
//! fails with a [`ViewError`]. Each `Rooms` entry needs a `RoomName`.

use crate::gff::{Gff, LocString, Struct, Value};
use crate::gffview::{
    ViewError, ViewNote, ViewNoteKind, check_file_type, note, opt_bool, opt_f32, opt_int, opt_list,
    opt_resref_lower, opt_u32, req_locstring, req_string,
};

/// The `Map` struct: where the area's map picture lies against the world.
#[derive(Debug, Clone, PartialEq)]
pub struct AreMap {
    /// `MapResX`: the explored grid's columns, less one.
    pub res_x: i32,
    /// `NorthAxis`.
    pub north_axis: i32,
    /// `MapZoom`.
    pub map_zoom: i32,
    /// `MapPt1X`, `MapPt1Y`: a point on the map, 0..1.
    pub map_pt1: (f32, f32),
    /// `MapPt2X`, `MapPt2Y`.
    pub map_pt2: (f32, f32),
    /// `WorldPt1X`, `WorldPt1Y`: the world position of the first map point.
    pub world_pt1: (f32, f32),
    /// `WorldPt2X`, `WorldPt2Y`.
    pub world_pt2: (f32, f32),
}

impl AreMap {
    fn from_struct(s: &Struct) -> Result<Self, ViewError> {
        const CTX: &str = "Map";
        let int = |label: &'static str| -> Result<i32, ViewError> {
            Ok(opt_int(s, label, CTX)?
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0))
        };
        let pair = |x: &'static str, y: &'static str| -> Result<(f32, f32), ViewError> {
            Ok((
                opt_f32(s, x, CTX)?.unwrap_or(0.0),
                opt_f32(s, y, CTX)?.unwrap_or(0.0),
            ))
        };
        Ok(Self {
            res_x: int("MapResX")?,
            north_axis: int("NorthAxis")?,
            map_zoom: int("MapZoom")?,
            map_pt1: pair("MapPt1X", "MapPt1Y")?,
            map_pt2: pair("MapPt2X", "MapPt2Y")?,
            world_pt1: pair("WorldPt1X", "WorldPt1Y")?,
            world_pt2: pair("WorldPt2X", "WorldPt2Y")?,
        })
    }
}

/// One entry of the `Rooms` list.
#[derive(Debug, Clone, PartialEq)]
pub struct AreRoom {
    /// `RoomName`, as stored.
    pub name: String,
    /// `EnvAudio`.
    pub env_audio: Option<i64>,
    /// `AmbientScale`.
    pub ambient_scale: Option<f32>,
    /// `ForceRating`: KotOR II's signed room Force rating, which scales
    /// Force recovery by alignment. KotOR I's rooms have
    /// none.
    pub force_rating: Option<i64>,
}

/// The area's grass settings (`Grass_*` fields of the ARE root).
///
/// Labels and meaning follow reone `game/object/area.cpp` `loadGrass` (commit
/// 9417f636). No research spec covers grass yet (provisional, no research
/// request yet), so the fields are kept as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct AreGrass {
    /// `Grass_TexName`, lowercase; a 2x2 atlas of tuft pictures.
    pub tex_name: String,
    /// `Grass_Density`: tufts per square metre (before the renderer's factor).
    pub density: f32,
    /// `Grass_QuadSize`: the side of a tuft's quad, metres.
    pub quad_size: f32,
    /// `Grass_Ambient`, raw colour word (`0x00BBGGRR`).
    pub ambient: u32,
    /// `Grass_Diffuse`, raw colour word.
    pub diffuse: u32,
    /// `Grass_Emissive`, raw colour word.
    pub emissive: u32,
    /// `Grass_Prob_UL`, `_UR`, `_LL`, `_LR`: the weight of each atlas quarter,
    /// in that order.
    pub probabilities: [f32; 4],
}

impl AreGrass {
    /// Read the grass fields. Absent texture means no grass (`None`). A field
    /// of the wrong type counts as absent and adds a note: grass is
    /// decoration and must never fail an area.
    fn from_struct(r: &Struct, notes: &mut Vec<ViewNote>) -> Option<Self> {
        const CTX: &str = "ARE grass";
        let mut float = |label: &str| -> f32 {
            match r.get(label) {
                Some(Value::Float(f)) if f.is_finite() => *f,
                Some(Value::Float(_)) | None => 0.0,
                Some(_) => {
                    note(notes, CTX, ViewNoteKind::UnexpectedFieldType);
                    0.0
                }
            }
        };
        let density = float("Grass_Density");
        let quad_size = float("Grass_QuadSize");
        let probabilities = [
            float("Grass_Prob_UL"),
            float("Grass_Prob_UR"),
            float("Grass_Prob_LL"),
            float("Grass_Prob_LR"),
        ];
        let mut colour = |label: &str| -> u32 {
            match r.get(label) {
                None => 0,
                Some(v) => match v.as_integer().and_then(|i| u32::try_from(i).ok()) {
                    Some(w) => w,
                    None => {
                        note(notes, CTX, ViewNoteKind::UnexpectedFieldType);
                        0
                    }
                },
            }
        };
        let ambient = colour("Grass_Ambient");
        let diffuse = colour("Grass_Diffuse");
        let emissive = colour("Grass_Emissive");
        let tex_name = match r.get("Grass_TexName") {
            Some(Value::ResRef(t)) => t.as_str().to_ascii_lowercase(),
            Some(_) => {
                note(notes, CTX, ViewNoteKind::UnexpectedFieldType);
                String::new()
            }
            None => String::new(),
        };
        (!tex_name.is_empty()).then_some(Self {
            tex_name,
            density,
            quad_size,
            ambient,
            diffuse,
            emissive,
            probabilities,
        })
    }
}

/// A parsed ARE.
#[derive(Debug, Clone, PartialEq)]
pub struct Are {
    /// `Tag`, as stored.
    pub tag: String,
    /// `Name`.
    pub name: LocString,
    /// `SunAmbientColor`, raw.
    pub sun_ambient: Option<u32>,
    /// `SunDiffuseColor`, raw.
    pub sun_diffuse: Option<u32>,
    /// `DynAmbientColor`, raw.
    pub dynamic_ambient: Option<u32>,
    /// `SunFogColor`, raw.
    pub sun_fog_color: Option<u32>,
    /// `SunFogOn` (nonzero is true).
    pub sun_fog_on: Option<bool>,
    /// `SunFogNear`.
    pub sun_fog_near: Option<f32>,
    /// `SunFogFar`.
    pub sun_fog_far: Option<f32>,
    /// `CameraStyle` (a row of `camerastyle.2da`).
    pub camera_style: Option<i64>,
    /// `DefaultEnvMap`, lowercase; `None` when absent or empty.
    pub default_envmap: Option<String>,
    /// The `Rooms` list, in file order.
    pub rooms: Vec<AreRoom>,
    /// The `Grass_*` fields, when the area names a grass texture.
    pub grass: Option<AreGrass>,
    /// `WindPower` (0 when absent or not an integer).
    pub wind_power: i64,
    /// The `Map` struct, when the area has one.
    pub map: Option<AreMap>,
    /// The root struct (unknown fields kept).
    pub fields: Struct,
    /// Non-fatal observations.
    pub notes: Vec<ViewNote>,
}

const CONTEXT: &str = "ARE";

impl Are {
    /// Read an ARE view from a parsed GFF.
    ///
    /// # Errors
    ///
    /// [`ViewError`] when `Tag` or `Name` is missing, or when a field this view
    /// reads is present with the wrong type. A file type other than `ARE ` is
    /// only a note.
    pub fn from_gff(gff: &Gff) -> Result<Self, ViewError> {
        let mut notes = Vec::new();
        check_file_type(gff, *b"ARE ", CONTEXT, &mut notes);
        let r = &gff.root;
        let mut rooms = Vec::new();
        for (i, room) in opt_list(r, "Rooms", CONTEXT)?.iter().enumerate() {
            let ctx = format!("Rooms[{i}]");
            rooms.push(AreRoom {
                name: req_string(room, "RoomName", &ctx)?,
                env_audio: opt_int(room, "EnvAudio", &ctx)?,
                ambient_scale: opt_f32(room, "AmbientScale", &ctx)?,
                force_rating: opt_int(room, "ForceRating", &ctx)?,
            });
        }
        Ok(Self {
            tag: req_string(r, "Tag", CONTEXT)?,
            name: req_locstring(r, "Name", CONTEXT)?,
            sun_ambient: opt_u32(r, "SunAmbientColor", CONTEXT)?,
            sun_diffuse: opt_u32(r, "SunDiffuseColor", CONTEXT)?,
            dynamic_ambient: opt_u32(r, "DynAmbientColor", CONTEXT)?,
            sun_fog_color: opt_u32(r, "SunFogColor", CONTEXT)?,
            sun_fog_on: opt_bool(r, "SunFogOn", CONTEXT)?,
            sun_fog_near: opt_f32(r, "SunFogNear", CONTEXT)?,
            sun_fog_far: opt_f32(r, "SunFogFar", CONTEXT)?,
            camera_style: opt_int(r, "CameraStyle", CONTEXT)?,
            default_envmap: opt_resref_lower(r, "DefaultEnvMap", CONTEXT)?,
            rooms,
            grass: AreGrass::from_struct(r, &mut notes),
            wind_power: wind_power(r, &mut notes),
            map: r.get_struct("Map").map(AreMap::from_struct).transpose()?,
            fields: r.clone(),
            notes,
        })
    }
}

/// `WindPower`, leniently: a value of the wrong type is 0 with a note.
fn wind_power(r: &Struct, notes: &mut Vec<ViewNote>) -> i64 {
    match r.get("WindPower") {
        None => 0,
        Some(v) => v
            .as_integer()
            .and_then(|i| i64::try_from(i).ok())
            .unwrap_or_else(|| {
                note(notes, "ARE", ViewNoteKind::UnexpectedFieldType);
                0
            }),
    }
}
