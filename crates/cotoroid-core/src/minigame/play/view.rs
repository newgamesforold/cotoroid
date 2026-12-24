// SPDX-License-Identifier: GPL-3.0-or-later

//! What a frontend asks of the open real session once: the static scene
//! (`Query::MinigameScene`, ADR-0049 decision 9). The moving state is in the
//! snapshot (`World::play_view`). Resrefs and integers only.

use cotoroid_protocol::{
    FollowerSceneView, GunBankSceneView, MinigameSceneView, ObstacleSceneView, Position,
};

use super::fixed::micro_from_f32;
use crate::minigame::FollowerRole;
use crate::world::World;

impl World {
    /// The scene of the open session, or `None` when no real session is open.
    #[must_use]
    pub(crate) fn minigame_scene_view(&self) -> Option<MinigameSceneView> {
        let p = self.minigame.play.as_ref()?;
        let decl = self.minigame.decl.as_ref()?;
        let c = &p.compiled;
        let pos = |a: [i64; 3]| Position {
            x_mm: a[0],
            y_mm: a[1],
            z_mm: a[2],
        };
        let mut followers = Vec::new();
        let mut obstacles = Vec::new();
        for (i, f) in c.followers.iter().enumerate() {
            let index = u16::try_from(i).unwrap_or(u16::MAX);
            if f.role == FollowerRole::Obstacle {
                // The box about where it stands, as the contact test has it.
                let hit_box = f.hitbox.map(|b| {
                    let at = |c: [i64; 3]| {
                        pos([
                            c[0].saturating_add(f.layout_mm[0]),
                            c[1].saturating_add(f.layout_mm[1]),
                            c[2].saturating_add(f.layout_mm[2]),
                        ])
                    };
                    [at(b.min_mm), at(b.max_mm)]
                });
                obstacles.push(ObstacleSceneView {
                    index,
                    model: f.name.clone(),
                    position: pos(f.layout_mm),
                    hit_box,
                });
                continue;
            }
            let Some(d) = decl.followers().nth(i) else {
                continue;
            };
            followers.push(FollowerSceneView {
                index,
                role: u8::from(f.role == FollowerRole::Enemy),
                models: d.models.iter().map(|m| m.model.clone()).collect(),
                track: f.name.clone(),
                track_position: pos(f.layout_mm),
                radius_mm: f.radius_mm,
                sounds: d
                    .sounds
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                banks: d
                    .gun_banks
                    .iter()
                    .map(|b| GunBankSceneView {
                        gun_model: b.gun_model.clone(),
                        bullet_model: b.bullet_model.clone(),
                        fire_sound: b.fire_sound.clone(),
                        collision_sound: b.collision_sound.clone(),
                    })
                    .collect(),
            });
        }
        let rot = decl.player.camera_rotate;
        Some(MinigameSceneView {
            kind: c.kind,
            followers,
            obstacles,
            camera: decl.player.camera.clone(),
            camera_rotate_micro: [
                micro_from_f32(rot[0]),
                micro_from_f32(rot[1]),
                micro_from_f32(rot[2]),
            ],
            camera_view_angle_milli: micro_from_f32(decl.camera_view_angle) / 1000,
            music: decl.music.clone(),
        })
    }
}
