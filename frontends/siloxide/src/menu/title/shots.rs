// SPDX-License-Identifier: GPL-3.0-or-later
//! The views of places that can be behind the menu, and how the camera takes them. The rules of
//! `frontends/godot/scripts/title_shots.gd`, with the same table.

use std::path::Path;

use serde::Deserialize;
use siloxide::prelude::*;

/// The table that the frontends share.
const TABLE: &str = include_str!("../../../../godot/data/title_shots.json");

/// No wider and no higher than this, in degrees.
const WIDEST: f32 = 100.0;
const HIGHEST: f32 = 75.0;
/// How much room there is around what a shot is of, compared to its size.
const MARGIN: f32 = 1.1;

/// A view of a place. Places are in metres, in the space of its module.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TitleShot {
    #[serde(default)]
    pub id: String,
    /// The module that is shown, which need not be the one it is for.
    pub module: String,
    /// The modules it is for.
    #[serde(default)]
    regions: Vec<String>,
    /// How the names of the modules begin that it is for if they have none of their own.
    #[serde(default)]
    covers: Vec<String>,
    /// `sky` for only the sky and what is far away.
    #[serde(default)]
    kind: String,
    pub eye: [f32; 3],
    /// What it is of.
    subject: [f32; 3],
    /// Half of its width as seen from there, in degrees.
    #[serde(default = "usual_span")]
    span: f32,
    /// Where it is in the picture, from -1 at the bottom to 1 at the top.
    #[serde(default)]
    height: f32,
    /// The angle of view from the bottom to the top, in degrees.
    #[serde(default = "usual_fov")]
    fov: f32,
    /// More models that are put there.
    #[serde(default)]
    pub add: Vec<Added>,
}

/// A model that is not part of the module.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Added {
    pub model: String,
    pub at: [f32; 3],
    #[serde(default = "one")]
    pub scale: f32,
    /// Around x, y and z, in degrees.
    #[serde(default)]
    pub rot: [f32; 3],
}

fn usual_span() -> f32 {
    10.0
}

fn usual_fov() -> f32 {
    50.0
}

fn one() -> f32 {
    1.0
}

/// Where the camera looks: turned around and up, and its angle of view, all in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

#[derive(Debug, Deserialize)]
struct Table {
    shots: Vec<TitleShot>,
}

/// All views, from this file or else those that come with the program.
pub fn read(file: Option<&Path>) -> Vec<TitleShot> {
    let text = file.map_or_else(|| Ok(TABLE.to_owned()), std::fs::read_to_string);
    let table: Result<Table, BoxError> =
        (text.map_err(BoxError::from)).and_then(|text| Ok(serde_json::from_str(&text)?));
    match table {
        Ok(table) => table.shots,
        Err(error) => {
            log::warn!("there are no views for the title: {error}");
            Vec::new()
        }
    }
}

/// The view for someone whose last save is in this module.
pub fn find<'a>(shots: &'a [TitleShot], module: &str) -> Option<&'a TitleShot> {
    let module = module.to_lowercase();
    if module.is_empty() {
        return None;
    }
    let is_own = |shot: &&TitleShot| shot.module == module || shot.regions.contains(&module);
    let covers = |shot: &TitleShot| {
        let fitting = shot
            .covers
            .iter()
            .filter(|start| module.starts_with(*start));
        fitting.map(String::len).max().unwrap_or(0)
    };
    shots.iter().find(is_own).or_else(|| {
        // The first of those that say most of the name.
        let best = shots.iter().map(covers).max().filter(|most| *most > 0)?;
        shots.iter().find(|shot| covers(shot) == best)
    })
}

impl TitleShot {
    pub fn is_sky(&self) -> bool {
        self.kind == "sky"
    }

    /// Put what it is of into the middle of the part of the window from its left side up to `free`, a share of the width.
    /// If it does not fit in there the view gets wider.
    pub fn frame(&self, aspect: f32, free: f32) -> Frame {
        let to = Vec3::from(self.subject) - Vec3::from(self.eye);
        let to = to.try_normalize().unwrap_or(Vec3::NEG_Z);
        let cap = HIGHEST.min(fov_y(WIDEST, aspect));
        let mut fov = self.fov.clamp(10.0, HIGHEST).min(cap);
        let middle = free - 1.0;
        loop {
            let edge = (fov.to_radians() * 0.5).tan() * aspect;
            let at = (middle * edge).atan();
            let room = (at + edge.atan()).min(((free * 2.0 - 1.0) * edge).atan() - at);
            if room >= self.span.to_radians() * MARGIN || fov >= cap - 0.01 {
                break;
            }
            fov = (fov + 1.0).min(cap);
        }
        // Where that point of the window is as the camera sees it, and how to turn it there.
        let edge = (fov.to_radians() * 0.5).tan();
        let height = self.height.clamp(-1.0, 1.0);
        let seen = Vec3::new(middle * edge * aspect, height * edge, -1.0).normalize();
        let far = seen.y.hypot(seen.z);
        let phase = (-seen.z).atan2(seen.y);
        let swing = (to.y / far.max(0.0001)).clamp(-1.0, 1.0).acos();
        let level = to.y.clamp(-1.0, 1.0).asin();
        let [down, up] = [phase - swing, phase + swing];
        let pitch = if (up - level).abs() < (down - level).abs() {
            up
        } else {
            down
        };
        let ahead = seen.y * pitch.sin() + seen.z * pitch.cos();
        let yaw = (-to.x).atan2(-to.z) - (-seen.x).atan2(-ahead);
        Frame {
            yaw,
            pitch,
            fov: fov.to_radians(),
        }
    }
}

/// The angle from the bottom to the top for one from side to side, both in degrees.
fn fov_y(across: f32, aspect: f32) -> f32 {
    let edge = (across.to_radians() * 0.5).tan() / aspect.max(0.01);
    2.0 * edge.atan().to_degrees()
}

#[cfg(test)]
mod tests {
    use glam::EulerRot;

    use super::*;

    #[test]
    fn the_place_of_the_last_save_decides_the_view() {
        let shots = read(None);
        assert!(shots.len() > 10);
        let of = |module: &str| find(&shots, module).map(|shot| shot.id.as_str());
        assert_eq!(of("TAR_M03AA"), Some("taris"));
        assert_eq!(of("danm13"), Some("dantooine"));
        assert_eq!(of("danm14ad"), Some("dantooine_ruins"));
        assert_eq!(of("danm14aa"), Some("dantooine"));
        assert_eq!(of("nowhere"), None);
        assert_eq!(of(""), None);
    }

    /// Where something is in the window, from -1 to 1 both ways.
    fn seen(shot: &TitleShot, aspect: f32, free: f32) -> (Vec2, f32) {
        let frame = shot.frame(aspect, free);
        let turn = Quat::from_euler(EulerRot::YXZ, frame.yaw, frame.pitch, 0.0);
        let to = turn.inverse() * (Vec3::from(shot.subject) - Vec3::from(shot.eye));
        assert!(to.z < 0.0, "it is behind the camera");
        let edge = (frame.fov * 0.5).tan();
        let at = Vec2::new(to.x / -to.z / edge / aspect, to.y / -to.z / edge);
        (at, frame.fov.to_degrees())
    }

    #[test]
    fn what_a_view_is_of_is_beside_the_menu() {
        for shot in read(None) {
            for aspect in [4.0 / 3.0, 1.6, 16.0 / 9.0, 64.0 / 27.0, 32.0 / 9.0] {
                let (at, fov) = seen(&shot, aspect, 0.4);
                assert!((at.x + 0.6).abs() < 0.01, "{} is at {at}", shot.id);
                assert!((at.y - shot.height).abs() < 0.01, "{} is at {at}", shot.id);
                assert!(fov <= HIGHEST + 0.1);
            }
        }
    }
}
