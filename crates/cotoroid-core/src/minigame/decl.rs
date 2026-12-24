// SPDX-License-Identifier: GPL-3.0-or-later

//! The `MiniGame` struct of an area file, read as carried data (ADR-0049
//! decision 2): floats stay as stored; the integer session quantises them
//! once in `play/compile.rs`.

use std::collections::BTreeMap;

use cotoroid_formats::gff::Struct;

/// The script slots of a minigame follower (the labels of the `Scripts`
/// struct in the area file).
pub const SCRIPT_LABELS: &[&str] = &[
    "OnCreate",
    "OnHeartbeat",
    "OnDamage",
    "OnDeath",
    "OnFire",
    "OnAccelerate",
    "OnBrake",
    "OnHitBullet",
    "OnHitFollower",
    "OnHitObstacle",
    "OnTrackLoop",
    "OnAnimEvent",
];

/// One follower of a minigame: the player's craft, an enemy (or pickup) or
/// an obstacle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FollowerDecl {
    /// The name the scripts can look it up by (`SWMG_GetObjectByName`): the
    /// track of the player and of an enemy, the model name of an obstacle,
    /// lowercase.
    pub name: String,
    /// `Hit_Points`.
    pub hit_points: i32,
    /// `Max_HPs`.
    pub max_hit_points: i32,
    /// `Sphere_Radius`.
    pub sphere_radius: f32,
    /// `Num_Loops`.
    pub num_loops: i32,
    /// `Trigger`: an enemy that is a pickup or a trigger, not a target.
    pub trigger: bool,
    /// `Invince_Period`: the seconds a follower stays invulnerable after
    /// `SWMG_StartInvulnerability` (the player's starts the session's).
    pub invince_period: f32,
    /// `Minimum_Speed`, `Maximum_Speed` and `Accel_Secs` (the player).
    pub min_speed: f32,
    /// See `min_speed`.
    pub max_speed: f32,
    /// See `min_speed`.
    pub accel_secs: f32,
    /// The gun banks (`Gun_Banks`), in file order.
    pub gun_banks: Vec<GunBankDecl>,
    /// The tunnel limits the player's craft starts with (`TunnelXPos` ...
    /// `TunnelZPos`, `TunnelXNeg` ... `TunnelZNeg`, `TunnelInfinite`).
    pub tunnel_pos: [f32; 3],
    /// See `tunnel_pos`.
    pub tunnel_neg: [f32; 3],
    /// See `tunnel_pos`.
    pub tunnel_inf: [f32; 3],
    /// Script resrefs by slot label, lowercase, empty ones left out.
    pub scripts: BTreeMap<String, String>,
    /// `Camera` model, lowercase.
    pub camera: String,
    /// `CameraRotate`.
    pub camera_rotate: [f32; 3],
    /// `Models`, in file order.
    pub models: Vec<ModelDecl>,
    /// `Sounds`: every resref field of the struct by label.
    pub sounds: BTreeMap<String, String>,
    /// `Start_Offset_X` ... `_Z`.
    pub start_offset: [f32; 3],
    /// `Target_Offset_X` ... `_Z`.
    pub target_offset: [f32; 3],
    /// `Bump_Damage`.
    pub bump_damage: i32,
}

/// One gun bank of a follower: what its `Bullet` does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GunBankDecl {
    /// `Bullet.Damage`: the hit points a hit takes.
    pub damage: i32,
    /// `Bullet.Rate_Of_Fire`: the seconds between two shots of the bank.
    pub rate_of_fire: f32,
    /// `Bullet.Speed`, units per second.
    pub speed: f32,
    /// `Bullet.Lifespan`, seconds.
    pub lifespan: f32,
    /// `Bullet.Target_Type`: 1 hits the player, 2 the enemies.
    pub target_type: i32,
    /// `Bullet.Bullet_Model`, lowercase.
    pub bullet_model: String,
    /// `Bullet.Collision_Sound`, lowercase.
    pub collision_sound: String,
    /// `BankID`.
    pub bank_id: i32,
    /// `Gun_Model`, lowercase.
    pub gun_model: String,
    /// `Fire_Sound`, lowercase.
    pub fire_sound: String,
    /// `Horiz_Spread`.
    pub horiz_spread: f32,
    /// `Vert_Spread`.
    pub vert_spread: f32,
    /// `Sensing_Radius`.
    pub sensing_radius: f32,
    /// `Inaccuracy`.
    pub inaccuracy: f32,
}

/// One entry of a follower's `Models` list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelDecl {
    /// `Model`, lowercase.
    pub model: String,
    /// `RotatingModel`.
    pub rotating: bool,
}

/// The `MiniGame` struct of an area file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MinigameDecl {
    /// `Type` (1 racing, 2 shooting; other values are kept).
    pub kind: i32,
    /// `MovementPerSec`.
    pub movement_per_sec: f32,
    /// `LateralAccel`.
    pub lateral_accel: f32,
    /// `UseInertia`: the craft steers with the lateral response.
    pub use_inertia: bool,
    /// `Near_Clip`.
    pub near_clip: f32,
    /// `Far_Clip`.
    pub far_clip: f32,
    /// `CameraViewAngle` in degrees.
    pub camera_view_angle: f32,
    /// `DoBumping`.
    pub do_bumping: bool,
    /// `Music`, lowercase.
    pub music: String,
    /// The player's craft.
    pub player: FollowerDecl,
    /// The enemies, in file order.
    pub enemies: Vec<FollowerDecl>,
    /// The obstacles, in file order.
    pub obstacles: Vec<FollowerDecl>,
}

fn lower(r: &cotoroid_formats::gff::ResRef) -> String {
    r.as_str().trim().to_ascii_lowercase()
}

fn int(s: &Struct, label: &str) -> i32 {
    s.get_integer(label)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0)
}

fn float(s: &Struct, label: &str) -> f32 {
    s.get_float(label).unwrap_or(0.0)
}

fn lower_ref(s: &Struct, label: &str) -> String {
    s.get_resref(label).map(lower).unwrap_or_default()
}

fn gun_bank(s: &Struct) -> GunBankDecl {
    let bullet = s
        .get_struct("Bullet")
        .or_else(|| s.get_list("Bullet").and_then(|l| l.first()));
    GunBankDecl {
        damage: bullet.map_or(0, |b| int(b, "Damage")),
        rate_of_fire: bullet.map_or(0.0, |b| float(b, "Rate_Of_Fire")),
        speed: bullet.map_or(0.0, |b| float(b, "Speed")),
        lifespan: bullet.map_or(0.0, |b| float(b, "Lifespan")),
        target_type: bullet.map_or(0, |b| int(b, "Target_Type")),
        bullet_model: bullet
            .map(|b| lower_ref(b, "Bullet_Model"))
            .unwrap_or_default(),
        collision_sound: bullet
            .map(|b| lower_ref(b, "Collision_Sound"))
            .unwrap_or_default(),
        bank_id: int(s, "BankID"),
        gun_model: lower_ref(s, "Gun_Model"),
        fire_sound: lower_ref(s, "Fire_Sound"),
        horiz_spread: float(s, "Horiz_Spread"),
        vert_spread: float(s, "Vert_Spread"),
        sensing_radius: float(s, "Sensing_Radius"),
        inaccuracy: float(s, "Inaccuracy"),
    }
}

fn vec3(s: &Struct, x: &str, y: &str, z: &str) -> [f32; 3] {
    [float(s, x), float(s, y), float(s, z)]
}

fn follower(s: &Struct, name_label: &str) -> FollowerDecl {
    let mut scripts = BTreeMap::new();
    if let Some(sc) = s.get_struct("Scripts") {
        for label in SCRIPT_LABELS {
            if let Some(r) = sc.get_resref(label) {
                let n = lower(r);
                if !n.is_empty() {
                    scripts.insert((*label).to_owned(), n);
                }
            }
        }
    }
    FollowerDecl {
        name: s
            .get_resref(name_label)
            .map(lower)
            .or_else(|| s.get_resref("Track").map(lower))
            .unwrap_or_default(),
        hit_points: int(s, "Hit_Points"),
        max_hit_points: int(s, "Max_HPs"),
        sphere_radius: float(s, "Sphere_Radius"),
        num_loops: int(s, "Num_Loops"),
        trigger: int(s, "Trigger") != 0,
        invince_period: float(s, "Invince_Period"),
        min_speed: float(s, "Minimum_Speed"),
        max_speed: float(s, "Maximum_Speed"),
        accel_secs: float(s, "Accel_Secs"),
        gun_banks: s
            .get_list("Gun_Banks")
            .map(|l| l.iter().map(gun_bank).collect())
            .unwrap_or_default(),
        tunnel_pos: vec3(s, "TunnelXPos", "TunnelYPos", "TunnelZPos"),
        tunnel_neg: vec3(s, "TunnelXNeg", "TunnelYNeg", "TunnelZNeg"),
        tunnel_inf: s.get_vector("TunnelInfinite").unwrap_or([0.0; 3]),
        scripts,
        camera: lower_ref(s, "Camera"),
        camera_rotate: s
            .get_vector("CameraRotate")
            .unwrap_or([float(s, "CameraRotate"), 0.0, 0.0]),
        models: s
            .get_list("Models")
            .map(|l| {
                l.iter()
                    .map(|m| ModelDecl {
                        model: lower_ref(m, "Model"),
                        rotating: int(m, "RotatingModel") != 0,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        sounds: s
            .get_struct("Sounds")
            .map(|sd| {
                sd.fields
                    .iter()
                    .filter_map(|f| match &f.value {
                        cotoroid_formats::gff::Value::ResRef(r) => {
                            Some((f.label.clone(), lower(r)))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        start_offset: vec3(s, "Start_Offset_X", "Start_Offset_Y", "Start_Offset_Z"),
        target_offset: vec3(s, "Target_Offset_X", "Target_Offset_Y", "Target_Offset_Z"),
        bump_damage: int(s, "Bump_Damage"),
    }
}

/// Reads the `MiniGame` struct of an area file's root; `None` when the area
/// declares no minigame.
#[must_use]
pub fn parse(are: &Struct) -> Option<MinigameDecl> {
    let mg = are.get_struct("MiniGame")?;
    let player = mg
        .get_struct("Player")
        .map(|p| follower(p, "Track"))
        .unwrap_or_default();
    Some(MinigameDecl {
        kind: int(mg, "Type"),
        movement_per_sec: mg.get_float("MovementPerSec").unwrap_or(0.0),
        lateral_accel: mg.get_float("LateralAccel").unwrap_or(0.0),
        use_inertia: int(mg, "UseInertia") != 0,
        near_clip: mg.get_float("Near_Clip").unwrap_or(0.0),
        far_clip: mg.get_float("Far_Clip").unwrap_or(0.0),
        camera_view_angle: mg.get_float("CameraViewAngle").unwrap_or(0.0),
        do_bumping: int(mg, "DoBumping") != 0,
        music: lower_ref(mg, "Music"),
        player,
        enemies: mg
            .get_list("Enemies")
            .map(|l| l.iter().map(|e| follower(e, "Track")).collect())
            .unwrap_or_default(),
        obstacles: mg
            .get_list("Obstacles")
            .map(|l| l.iter().map(|o| follower(o, "Name")).collect())
            .unwrap_or_default(),
    })
}

impl MinigameDecl {
    /// Every script resref the declaration names, sorted and without
    /// duplicates (the module loader loads them with the module's hooks).
    #[must_use]
    pub fn script_names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::iter::once(&self.player)
            .chain(&self.enemies)
            .chain(&self.obstacles)
            .flat_map(|f| f.scripts.values().cloned())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// The followers in index order: the player (0), the enemies, the
    /// obstacles.
    pub fn followers(&self) -> impl Iterator<Item = &FollowerDecl> {
        std::iter::once(&self.player)
            .chain(&self.enemies)
            .chain(&self.obstacles)
    }

    /// The number of followers.
    #[must_use]
    pub fn follower_count(&self) -> usize {
        1 + self.enemies.len() + self.obstacles.len()
    }
}

/// What a follower is, from its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowerRole {
    /// The player's craft.
    Player,
    /// An enemy (or a pickup, see [`FollowerDecl::trigger`]).
    Enemy,
    /// An obstacle.
    Obstacle,
}
