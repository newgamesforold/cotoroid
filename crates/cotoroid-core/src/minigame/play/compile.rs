// SPDX-License-Identifier: GPL-3.0-or-later

//! The one quantisation boundary (ADR-0049 decision 4): the area's
//! `MiniGame` declaration (floats as stored) and the assets read from the
//! models and the layout become the integers a [`PlaySession`] steps on.
//! Nothing downstream of this file touches a float except the routine
//! boundary.
//!
//! [`PlaySession`]: super::session

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_protocol::MinigameKind;

use super::assets::{HitboxAsset, PlayAssets};
use super::fixed::micro_from_f32;
use crate::geometry::round_half_even_saturating;
use crate::minigame::{FollowerRole, GunBankDecl, MinigameDecl};

/// The ticks of a second.
pub const TICKS_PER_SECOND: i64 = 60;

/// The movement scale when the area gives none (M = 100).
const DEFAULT_MOVEMENT_PER_SEC_MICRO: i64 = 100_000_000;

/// One gun bank, in ticks, millimetres and micro-degrees.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompiledBank {
    /// The hit points a hit takes; a bank with none never fires.
    pub damage: i32,
    /// Ticks between two shots, at least 1.
    pub interval_ticks: u32,
    /// The bullet's travel per tick, in millimetres.
    pub speed_mm_per_tick: i64,
    /// Ticks a bullet lives, at least 1.
    pub life_ticks: u32,
    /// 1 hits the player, 2 the enemies that are not triggers.
    pub target_type: i32,
    /// Full cone angle of the enemy's fire about its forward, micro-degrees.
    pub horiz_spread_micro_deg: i64,
    /// As `horiz_spread_micro_deg`, vertical.
    pub vert_spread_micro_deg: i64,
    /// How far an enemy bank senses the craft, in millimetres.
    pub sensing_mm: i64,
    /// Aim deviation per axis, in micro-radians.
    pub inaccuracy_micro_rad: i64,
    /// Where its shots start, in millimetres in its follower's frame (the gun's
    /// muzzle); `None`: the follower's centre (ADR-0049 amendment 12).
    pub muzzle_mm: Option<[i64; 3]>,
    /// Which way its shots fly, a Q30 unit vector in its follower's frame (the
    /// gun's bullet hook turned by its hook); `None`: the
    /// aim or the aimed-at line, as before.
    pub muzzle_forward_q30: Option<[i32; 3]>,
}

/// One follower of the session, compiled. Index 0 is the player, then the
/// enemies, then the obstacles the layout places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledFollower {
    /// What it is.
    pub role: FollowerRole,
    /// The track model's resref (the follower's `Track`, or an obstacle's
    /// model), lowercase.
    pub name: String,
    /// Where the layout places its track or obstacle, in millimetres.
    pub layout_mm: [i64; 3],
    /// `Sphere_Radius`, in millimetres.
    pub radius_mm: i64,
    /// Hit points at the start.
    pub hit_points: i32,
    /// Maximum hit points.
    pub max_hit_points: i32,
    /// Ticks of invulnerability a start of it lasts.
    pub invince_ticks: u32,
    /// `Num_Loops`.
    pub num_loops: i32,
    /// A pickup or a trigger, not a target.
    pub trigger: bool,
    /// Minimum, maximum speed and acceleration per second (the player), in
    /// micro-units.
    pub min_speed_micro: i64,
    /// See `min_speed_micro`.
    pub max_speed_micro: i64,
    /// See `min_speed_micro`.
    pub accel_micro: i64,
    /// The start of the offset: units across a race, degrees on a turret,
    /// in micro.
    pub start_offset_micro: [i64; 3],
    /// Tunnel limits in micro.
    pub tunnel_pos_micro: [i64; 3],
    /// See `tunnel_pos_micro`.
    pub tunnel_neg_micro: [i64; 3],
    /// Axes the tunnel wraps on.
    pub tunnel_infinite: [bool; 3],
    /// Gun banks.
    pub banks: Vec<CompiledBank>,
    /// The collision box of an obstacle, when its model has one.
    pub hitbox: Option<HitboxAsset>,
    /// `Bump_Damage`: the hit points a touch of this follower gives the
    /// follower it touches.
    pub bump_damage: i32,
    /// Script resrefs by slot label.
    pub scripts: BTreeMap<String, String>,
}

/// A declaration and its assets, as integers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// `DoBumping`: followers push each other. Off in KotOR I.
    pub do_bumping: bool,
    /// Race, turret or other.
    pub kind: MinigameKind,
    /// `MovementPerSec` in micro (100 when not positive).
    pub movement_per_sec_micro: i64,
    /// `LateralAccel` in micro.
    pub lateral_accel_micro: i64,
    /// `UseInertia`.
    pub use_inertia: bool,
    /// Near and far clip in millimetres.
    pub clip_mm: (i64, i64),
    /// The followers by index.
    pub followers: Vec<CompiledFollower>,
    /// The assets the tracks are sampled from.
    pub assets: Arc<PlayAssets>,
}

fn mm(unit: f32) -> i64 {
    round_half_even_saturating(f64::from(unit) * 1000.0)
}

fn micro_vec(v: [f32; 3]) -> [i64; 3] {
    [
        micro_from_f32(v[0]),
        micro_from_f32(v[1]),
        micro_from_f32(v[2]),
    ]
}

/// Ticks of `seconds`, half to even.
fn ticks(seconds: f32) -> i64 {
    round_half_even_saturating(f64::from(seconds) * TICKS_PER_SECOND as f64)
}

fn u32_of(v: i64, min: u32) -> u32 {
    u32::try_from(v.max(i64::from(min))).unwrap_or(u32::MAX)
}

fn bank(
    b: &GunBankDecl,
    muzzle_mm: Option<[i64; 3]>,
    muzzle_forward_q30: Option<[i32; 3]>,
) -> CompiledBank {
    let per_second_mm = mm(b.speed);
    CompiledBank {
        damage: b.damage,
        interval_ticks: u32_of(ticks(b.rate_of_fire), 1),
        speed_mm_per_tick: round_half_even_saturating(per_second_mm as f64 / 60.0),
        life_ticks: u32_of(ticks(b.lifespan), 1),
        target_type: b.target_type,
        horiz_spread_micro_deg: micro_from_f32(b.horiz_spread),
        vert_spread_micro_deg: micro_from_f32(b.vert_spread),
        sensing_mm: mm(b.sensing_radius),
        inaccuracy_micro_rad: micro_from_f32(b.inaccuracy),
        muzzle_mm,
        muzzle_forward_q30,
    }
}

fn follower(
    f: &crate::minigame::FollowerDecl,
    role: FollowerRole,
    name: &str,
    layout_mm: [i64; 3],
    hitbox: Option<HitboxAsset>,
    muzzles: &[Option<[i64; 3]>],
    forwards: &[Option<[i32; 3]>],
) -> CompiledFollower {
    CompiledFollower {
        role,
        name: name.to_owned(),
        layout_mm,
        radius_mm: mm(f.sphere_radius),
        hit_points: f.hit_points,
        max_hit_points: f.max_hit_points.max(f.hit_points),
        invince_ticks: u32_of(ticks(f.invince_period), 0),
        num_loops: f.num_loops,
        trigger: f.trigger,
        min_speed_micro: micro_from_f32(f.min_speed),
        max_speed_micro: micro_from_f32(f.max_speed),
        accel_micro: micro_from_f32(f.accel_secs),
        start_offset_micro: micro_vec(f.start_offset),
        tunnel_pos_micro: micro_vec(f.tunnel_pos),
        tunnel_neg_micro: micro_vec(f.tunnel_neg),
        tunnel_infinite: [
            f.tunnel_inf[0] != 0.0,
            f.tunnel_inf[1] != 0.0,
            f.tunnel_inf[2] != 0.0,
        ],
        banks: f
            .gun_banks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                bank(
                    b,
                    muzzles.get(i).copied().flatten(),
                    forwards.get(i).copied().flatten(),
                )
            })
            .collect(),
        hitbox,
        bump_damage: f.bump_damage,
        scripts: f.scripts.clone(),
    }
}

/// Quantises the declaration and the assets. Followers are the player, the
/// enemies in file order, then one obstacle per placement of the layout (an
/// obstacle struct of the area with the same model name gives its scripts and
/// numbers). A track is placed by the first unused layout track of its name.
#[must_use]
pub fn compile(decl: &MinigameDecl, assets: &Arc<PlayAssets>) -> Compiled {
    let mut used = vec![false; assets.layout_tracks.len()];
    let mut place = |name: &str| -> [i64; 3] {
        for (i, p) in assets.layout_tracks.iter().enumerate() {
            if !used[i] && p.name == name {
                used[i] = true;
                return p.position_mm;
            }
        }
        [0; 3]
    };
    let mut followers = Vec::with_capacity(decl.follower_count());
    followers.push(follower(
        &decl.player,
        FollowerRole::Player,
        &decl.player.name,
        place(&decl.player.name),
        None,
        assets.muzzles.first().map_or(&[], Vec::as_slice),
        assets.muzzle_forwards.first().map_or(&[], Vec::as_slice),
    ));
    for (i, e) in decl.enemies.iter().enumerate() {
        followers.push(follower(
            e,
            FollowerRole::Enemy,
            &e.name,
            place(&e.name),
            None,
            assets.muzzles.get(i + 1).map_or(&[], Vec::as_slice),
            assets.muzzle_forwards.get(i + 1).map_or(&[], Vec::as_slice),
        ));
    }
    let blank = crate::minigame::FollowerDecl::default();
    for p in &assets.layout_obstacles {
        let d = decl
            .obstacles
            .iter()
            .find(|o| o.name == p.name)
            .unwrap_or(&blank);
        followers.push(follower(
            d,
            FollowerRole::Obstacle,
            &p.name,
            p.position_mm,
            assets.hitboxes.get(&p.name).copied(),
            &[],
            &[],
        ));
    }
    let m = micro_from_f32(decl.movement_per_sec);
    Compiled {
        do_bumping: decl.do_bumping,
        kind: MinigameKind::from_type(decl.kind),
        movement_per_sec_micro: if m > 0 {
            m
        } else {
            DEFAULT_MOVEMENT_PER_SEC_MICRO
        },
        lateral_accel_micro: micro_from_f32(decl.lateral_accel),
        use_inertia: decl.use_inertia,
        clip_mm: (mm(decl.near_clip), mm(decl.far_clip)),
        followers,
        assets: Arc::clone(assets),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minigame::play::assets::Placement;
    use crate::minigame::{FollowerDecl, GunBankDecl};

    fn decl() -> MinigameDecl {
        let mut player = FollowerDecl {
            name: "trk_p".into(),
            hit_points: 3000,
            sphere_radius: 40.0,
            invince_period: 0.3,
            accel_secs: 20.5,
            ..FollowerDecl::default()
        };
        player.gun_banks.push(GunBankDecl {
            damage: 30,
            rate_of_fire: 0.3,
            speed: 300.0,
            lifespan: 3.0,
            target_type: 2,
            ..GunBankDecl::default()
        });
        player.start_offset = [7.0, 0.0, 0.0];
        player.tunnel_inf = [0.0, 0.0, 1.0];
        MinigameDecl {
            kind: 2,
            movement_per_sec: 100.0,
            lateral_accel: 1200.0,
            near_clip: 0.1,
            far_clip: 2000.0,
            player,
            enemies: vec![FollowerDecl {
                name: "trk_e".into(),
                hit_points: 10,
                ..FollowerDecl::default()
            }],
            ..MinigameDecl::default()
        }
    }

    fn assets() -> Arc<PlayAssets> {
        Arc::new(PlayAssets {
            layout_tracks: vec![
                Placement {
                    name: "trk_e".into(),
                    position_mm: [1, 2, 3],
                },
                Placement {
                    name: "trk_p".into(),
                    position_mm: [4, 5, 6],
                },
            ],
            layout_obstacles: vec![Placement {
                name: "obs".into(),
                position_mm: [9, 9, 9],
            }],
            ..PlayAssets::default()
        })
    }

    #[test]
    fn compile_quantises_once() {
        let a = assets();
        let c = compile(&decl(), &a);
        assert_eq!(c, compile(&decl(), &a), "a pure function");
        assert_eq!(c.kind, MinigameKind::Turret);
        assert_eq!(c.movement_per_sec_micro, 100_000_000);
        assert_eq!(c.lateral_accel_micro, 1_200_000_000);
        assert_eq!(c.clip_mm, (100, 2_000_000));
        assert_eq!(c.followers.len(), 3);
        let p = &c.followers[0];
        assert_eq!(p.layout_mm, [4, 5, 6]);
        assert_eq!(p.radius_mm, 40_000);
        assert_eq!(p.invince_ticks, 18);
        assert_eq!(p.accel_micro, 20_500_000);
        assert_eq!(p.start_offset_micro, [7_000_000, 0, 0]);
        assert_eq!(p.tunnel_infinite, [false, false, true]);
        let b = &p.banks[0];
        assert_eq!(b.interval_ticks, 18, "0.3 s at 60 Hz");
        assert_eq!(b.speed_mm_per_tick, 5_000, "300 units per second");
        assert_eq!(b.life_ticks, 180);
        assert_eq!(c.followers[1].layout_mm, [1, 2, 3]);
        assert_eq!(c.followers[2].role, FollowerRole::Obstacle);
        assert_eq!(c.followers[2].layout_mm, [9, 9, 9]);
    }

    #[test]
    fn a_bank_with_no_rate_still_has_a_period_and_a_missing_movement_scale_is_100() {
        let mut d = decl();
        d.movement_per_sec = 0.0;
        d.player.gun_banks[0].rate_of_fire = 0.0;
        let c = compile(&d, &assets());
        assert_eq!(c.followers[0].banks[0].interval_ticks, 1);
        assert_eq!(c.movement_per_sec_micro, 100_000_000);
    }
}
