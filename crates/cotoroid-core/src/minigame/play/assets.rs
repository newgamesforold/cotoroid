// SPDX-License-Identifier: GPL-3.0-or-later

//! What a real minigame reads from the content besides the area's `MiniGame`
//! struct (ADR-0049 decision 2): the follower tracks (the `track` animation of
//! each track model, the `modelhook` node's keys), the obstacle and pad
//! `hitbump` boxes, and the layout's track and obstacle placements.
//!
//! Floats are carried data here; they are quantised once, at read time, to
//! millimetres and microseconds. A missing track, hook or box is counted,
//! never fatal (ADR-0049 decision 11). The names `track`, `modelhook` and
//! `hitbump` are conventions of the model format used alike by every module.

use std::collections::BTreeMap;

use cotoroid_formats::lyt::Lyt;
use cotoroid_formats::mdl::{Animation, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, Mdl, Node};

use super::fixed::{PositionKey, Q30_ONE, RotationKey};
use crate::geometry::round_half_even_saturating;
use crate::minigame::MinigameDecl;

/// The animation a follower's track model plays.
const TRACK_ANIMATION: &str = "track";
/// The node whose keys are the follower's path.
const HOOK_NODE: &str = "modelhook";
/// The node whose box is an obstacle's or pad's collision shape.
const HITBOX_NODE: &str = "hitbump";
/// A gun bank's hook on its craft's models is this prefix and the bank's
/// `BankID`; the bullet leaves the gun model at its first node with the
/// second prefix (ADR-0049 amendment 12, provisional:).
const GUN_HOOK_PREFIX: &str = "gunbank";
const BULLET_HOOK_PREFIX: &str = "bullethook";

/// Which file of a model a read asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFile {
    /// The `.mdl`.
    Mdl,
    /// The `.mdx`.
    Mdx,
}

/// The path of one track model: the hook node's keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackAsset {
    /// Position keys, ascending in time.
    pub positions: Vec<PositionKey>,
    /// Rotation keys, ascending in time; empty when the hook has none.
    pub rotations: Vec<RotationKey>,
    /// The animation's length in microseconds.
    pub length_us: i64,
}

/// The collision box of one obstacle or pad model, in millimetres in the
/// model's own frame (the node's offset applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitboxAsset {
    /// Minimum corner.
    pub min_mm: [i64; 3],
    /// Maximum corner.
    pub max_mm: [i64; 3],
}

/// A track or obstacle the layout places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The model name, lowercase.
    pub name: String,
    /// Where it stands, in millimetres.
    pub position_mm: [i64; 3],
}

/// What loading found, for the counters. None of it is fatal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AssetCounts {
    /// Track models read with a usable `track` animation.
    pub tracks_read: u32,
    /// Track models that could not be read or parsed.
    pub tracks_missing: u32,
    /// Track models without a `track` animation.
    pub animations_missing: u32,
    /// Track models whose `track` animation has no `modelhook` position keys.
    pub hooks_missing: u32,
    /// Obstacle models read with a `hitbump` box.
    pub hitboxes_read: u32,
    /// Obstacle models without a readable `hitbump` box.
    pub hitboxes_missing: u32,
    /// Gun banks whose muzzle was found (a `gunbank<BankID>` hook on the
    /// follower's models).
    pub muzzles_read: u32,
}

/// Everything read for one minigame module.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayAssets {
    /// Track models by lowercase resref.
    pub tracks: BTreeMap<String, TrackAsset>,
    /// Where each followed model's `modelhook` node rests in the model's own
    /// frame, in millimetres (the sum of the rest positions up its parents).
    /// The animation's position keys are offsets from this rest position, so a
    /// follower's place is the layout's, plus this, plus the sampled key. Only
    /// models with a non-zero rest are listed.
    pub hook_rest: BTreeMap<String, [i64; 3]>,
    /// Hit boxes by lowercase model resref.
    pub hitboxes: BTreeMap<String, HitboxAsset>,
    /// Where each gun bank's shots start, in millimetres in its follower's own
    /// frame: the player's banks, then each enemy's, in the declaration's
    /// order. `None` for a bank with no hook.
    pub muzzles: Vec<Vec<Option<[i64; 3]>>>,
    /// Which way each gun bank fires: a Q30 unit vector in its follower's frame,
    /// in the order of `muzzles` and `None` where that is. It is the forward
    /// (+Y) axis of the gun model's `bullethook` turned by the static rotation
    /// of the `gunbank<BankID>` hook.
    pub muzzle_forwards: Vec<Vec<Option<[i32; 3]>>>,
    /// The layout's tracks, in file order.
    pub layout_tracks: Vec<Placement>,
    /// The layout's obstacles, in file order.
    pub layout_obstacles: Vec<Placement>,
    /// What loading found.
    pub counts: AssetCounts,
}

fn mm(unit: f32) -> i64 {
    round_half_even_saturating(f64::from(unit) * 1000.0)
}

fn mm32(unit: f32) -> i32 {
    i32::try_from(mm(unit).clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

fn micros(seconds: f32) -> i64 {
    round_half_even_saturating(f64::from(seconds) * 1_000_000.0)
}

fn q30(v: f32) -> i32 {
    let q = round_half_even_saturating(f64::from(v) * f64::from(Q30_ONE));
    i32::try_from(q.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

fn placements(list: &[cotoroid_formats::lyt::LytObject]) -> Vec<Placement> {
    list.iter()
        .filter(|o| !o.is_placeholder())
        .map(|o| Placement {
            name: o.key(),
            position_mm: [mm(o.position[0]), mm(o.position[1]), mm(o.position[2])],
        })
        .collect()
}

/// The path of the follower's hook in `animations`, or why there is none:
/// `Err(true)` no `track` animation, `Err(false)` no hook position keys.
fn track_of(animations: &[Animation]) -> Result<TrackAsset, bool> {
    let anim = animations
        .iter()
        .find(|a| a.name == TRACK_ANIMATION)
        .ok_or(true)?;
    let hook: &Node = anim
        .nodes
        .iter()
        .find(|n| n.name == HOOK_NODE)
        .ok_or(false)?;
    let keys = hook
        .controller(CONTROLLER_POSITION)
        .and_then(|c| c.vector_keys())
        .filter(|k| !k.is_empty())
        .ok_or(false)?;
    let positions: Vec<PositionKey> = keys
        .iter()
        .map(|(t, v)| PositionKey {
            time_us: micros(*t),
            mm: [mm32(v[0]), mm32(v[1]), mm32(v[2])],
        })
        .collect();
    let rotations: Vec<RotationKey> = hook
        .controller(CONTROLLER_ORIENTATION)
        .and_then(|c| c.orientation_keys())
        .unwrap_or_default()
        .iter()
        .map(|k| RotationKey {
            time_us: micros(k.time),
            // Stored w, x, y, z; the keys here are x, y, z, w.
            q30: [
                q30(k.quaternion[1]),
                q30(k.quaternion[2]),
                q30(k.quaternion[3]),
                q30(k.quaternion[0]),
            ],
        })
        .collect();
    Ok(TrackAsset {
        positions,
        rotations,
        length_us: micros(anim.length),
    })
}

/// The rest position of the `modelhook` node of a parsed model: the sum of the
/// rest positions of the node and its parents, in millimetres. `None` when the
/// model has no such node.
fn hook_rest_of(mdl: &Mdl) -> Option<[i64; 3]> {
    let index = mdl.node_index(HOOK_NODE)?;
    let mut offset = [0.0f32; 3];
    let mut at = Some(index);
    let mut hops = 0;
    while let Some(i) = at {
        let n = mdl.nodes.get(i)?;
        for (o, p) in offset.iter_mut().zip(n.position) {
            *o += p;
        }
        at = n.parent;
        hops += 1;
        if hops > mdl.nodes.len() {
            break;
        }
    }
    Some([mm(offset[0]), mm(offset[1]), mm(offset[2])])
}

/// A quaternion (w, x, y, z) product `a * b`.
fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// `v` turned by the quaternion `q` (w, x, y, z).
fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let u = [q[1], q[2], q[3]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(u, v).map(|c| 2.0 * c);
    let ut = cross(u, t);
    [
        v[0] + q[0] * t[0] + ut[0],
        v[1] + q[0] * t[1] + ut[1],
        v[2] + q[0] * t[2] + ut[2],
    ]
}

/// A node's rotation (w, x, y, z) and position in its model's frame, its
/// parents' rest transforms applied. `None` for a broken parent chain.
fn node_frame(mdl: &Mdl, index: usize) -> Option<([f32; 4], [f32; 3])> {
    let mut chain = Vec::new();
    let mut at = Some(index);
    while let Some(i) = at {
        chain.push(i);
        if chain.len() > mdl.nodes.len() {
            return None;
        }
        at = mdl.nodes.get(i)?.parent;
    }
    let mut r = [1.0f32, 0.0, 0.0, 0.0];
    let mut t = [0.0f32; 3];
    for &i in chain.iter().rev() {
        let n = mdl.nodes.get(i)?;
        let p = quat_rotate(r, n.position);
        t = [t[0] + p[0], t[1] + p[1], t[2] + p[2]];
        let o = n.orientation;
        let len = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2] + o[3] * o[3]).sqrt();
        if len.is_finite() && len > 1e-6 {
            r = quat_mul(r, o.map(|c| c / len));
        }
    }
    Some((r, t))
}

/// The first node whose lowercase name starts with `prefix` (or equals it).
fn node_named(mdl: &Mdl, name: &str, exact: bool) -> Option<usize> {
    mdl.nodes.iter().position(|n| {
        let lower = n.name.to_ascii_lowercase();
        if exact {
            lower == name
        } else {
            lower.starts_with(name)
        }
    })
}

/// Per follower, per bank: where its shots start (millimetres).
type Muzzles = Vec<Vec<Option<[i64; 3]>>>;
/// Per follower, per bank: which way its shots fly (a Q30 unit vector).
type MuzzleForwards = Vec<Vec<Option<[i32; 3]>>>;

/// Where each gun bank of each follower (player, then enemies) fires from, in
/// millimetres in the follower's frame: the hook `gunbank<BankID>` on the
/// first of the follower's models that has it, plus the gun model's first
/// `bullethook` node turned by the hook (the hook alone when the gun model has
/// none). Bank 0 of the Ebon Hawk's turret is the left barrel's tip, about
/// 1.3 m aside, 2.1 m ahead and 0.66 m up.
fn muzzles_of(
    decl: &MinigameDecl,
    parse: &mut dyn FnMut(&str) -> Option<std::rc::Rc<Mdl>>,
    counts: &mut AssetCounts,
) -> (Muzzles, MuzzleForwards) {
    let mut out = Vec::new();
    let mut forwards = Vec::new();
    for f in std::iter::once(&decl.player).chain(&decl.enemies) {
        let mut banks = Vec::with_capacity(f.gun_banks.len());
        let mut dirs = Vec::with_capacity(f.gun_banks.len());
        for b in &f.gun_banks {
            let hook = format!("{GUN_HOOK_PREFIX}{}", b.bank_id);
            let frame = f.models.iter().find_map(|m| {
                let mdl = parse(&m.model)?;
                let i = node_named(&mdl, &hook, true)?;
                node_frame(&mdl, i)
            });
            let Some((r, t)) = frame else {
                banks.push(None);
                dirs.push(None);
                continue;
            };
            let (tip_r, tip) = parse(&b.gun_model)
                .and_then(|g| {
                    let i = node_named(&g, BULLET_HOOK_PREFIX, false)?;
                    node_frame(&g, i)
                })
                .unwrap_or(([1.0, 0.0, 0.0, 0.0], [0.0; 3]));
            let p = quat_rotate(r, tip);
            // The shot flies along the bullet hook's forward (+Y), turned by
            // the hook's static rotation; no convergence at fire time.
            let forward = quat_rotate(r, quat_rotate(tip_r, [0.0, 1.0, 0.0]));
            counts.muzzles_read += 1;
            banks.push(Some([mm(t[0] + p[0]), mm(t[1] + p[1]), mm(t[2] + p[2])]));
            dirs.push(unit_q30(forward));
        }
        out.push(banks);
        forwards.push(dirs);
    }
    (out, forwards)
}

/// `v` as a Q30 unit vector, `None` when it has no length.
fn unit_q30(v: [f32; 3]) -> Option<[i32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < 1e-6 {
        return None;
    }
    Some(v.map(|c| q30(c / len)))
}

/// The `hitbump` box of a parsed model, the node's offset (the sum of the
/// rest positions up its parents) applied.
fn hitbox_of(mdl: &Mdl) -> Option<HitboxAsset> {
    let index = mdl.node_index(HITBOX_NODE)?;
    let node = mdl.nodes.get(index)?;
    let b = node.mesh.as_ref()?.bounding_box;
    let mut offset = [0.0f32; 3];
    let mut at = Some(index);
    let mut hops = 0;
    while let Some(i) = at {
        let n = mdl.nodes.get(i)?;
        for (o, p) in offset.iter_mut().zip(n.position) {
            *o += p;
        }
        at = n.parent;
        hops += 1;
        if hops > mdl.nodes.len() {
            break;
        }
    }
    let lo = [b[0] + offset[0], b[1] + offset[1], b[2] + offset[2]];
    let hi = [b[3] + offset[0], b[4] + offset[1], b[5] + offset[2]];
    Some(HitboxAsset {
        min_mm: [mm(lo[0]), mm(lo[1]), mm(lo[2])],
        max_mm: [mm(hi[0]), mm(hi[1]), mm(hi[2])],
    })
}

/// Reads the tracks of the declaration's players and enemies, the hit boxes
/// of the layout's obstacle models and the layout's placements.
///
/// `read` gives the bytes of a model file by lowercase resref (`None` when it
/// is not in the profile).
pub fn load(
    decl: &MinigameDecl,
    lyt: &Lyt,
    read: &mut dyn FnMut(&str, ModelFile) -> Option<Vec<u8>>,
) -> PlayAssets {
    let mut assets = PlayAssets {
        layout_tracks: placements(&lyt.tracks),
        layout_obstacles: placements(&lyt.obstacles),
        ..PlayAssets::default()
    };
    // Track models: the player's and the enemies', and the layout's own.
    let mut names: Vec<&str> = std::iter::once(&decl.player)
        .chain(&decl.enemies)
        .map(|f| f.name.as_str())
        .chain(assets.layout_tracks.iter().map(|p| p.name.as_str()))
        .filter(|n| !n.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut tracks = BTreeMap::new();
    let mut counts = AssetCounts::default();
    let mut hook_rest = BTreeMap::new();
    for name in names {
        let Some(bytes) = read(name, ModelFile::Mdl) else {
            counts.tracks_missing += 1;
            continue;
        };
        // The hook's rest position is read from the model proper, whether or not it
        // has a `track` animation: a pad that stands still still stands at it.
        // (A track model may carry meshes, so its `.mdx` is read too.)
        let mdx = read(name, ModelFile::Mdx).unwrap_or_default();
        let rest = Mdl::parse(&bytes, &mdx)
            .ok()
            .as_ref()
            .and_then(hook_rest_of)
            .filter(|r| *r != [0; 3]);
        if let Some(rest) = rest {
            hook_rest.insert(name.to_owned(), rest);
        }
        match Mdl::parse_animations(&bytes) {
            Ok((_, animations)) => match track_of(&animations) {
                Ok(track) => {
                    counts.tracks_read += 1;
                    tracks.insert(name.to_owned(), track);
                }
                Err(true) => counts.animations_missing += 1,
                Err(false) => counts.hooks_missing += 1,
            },
            Err(_) => counts.tracks_missing += 1,
        }
    }
    // Hit boxes: the models the layout places as obstacles and the area's
    // obstacle structs name.
    let mut models: Vec<&str> = assets
        .layout_obstacles
        .iter()
        .map(|p| p.name.as_str())
        .chain(decl.obstacles.iter().map(|o| o.name.as_str()))
        .filter(|n| !n.is_empty())
        .collect();
    models.sort_unstable();
    models.dedup();
    let mut hitboxes = BTreeMap::new();
    for name in models {
        let parsed = read(name, ModelFile::Mdl).and_then(|mdl| {
            let mdx = read(name, ModelFile::Mdx).unwrap_or_default();
            Mdl::parse(&mdl, &mdx).ok()
        });
        match parsed.as_ref().and_then(hitbox_of) {
            Some(b) => {
                counts.hitboxes_read += 1;
                hitboxes.insert(name.to_owned(), b);
            }
            None => counts.hitboxes_missing += 1,
        }
    }
    // Gun muzzles: the followers' models and their banks' gun models, each
    // parsed once.
    let mut parsed: BTreeMap<String, Option<std::rc::Rc<Mdl>>> = BTreeMap::new();
    let mut parse = |name: &str| -> Option<std::rc::Rc<Mdl>> {
        if name.is_empty() {
            return None;
        }
        parsed
            .entry(name.to_owned())
            .or_insert_with(|| {
                let mdl = read(name, ModelFile::Mdl)?;
                let mdx = read(name, ModelFile::Mdx).unwrap_or_default();
                Mdl::parse(&mdl, &mdx).ok().map(std::rc::Rc::new)
            })
            .clone()
    };
    (assets.muzzles, assets.muzzle_forwards) = muzzles_of(decl, &mut parse, &mut counts);
    assets.tracks = tracks;
    assets.hook_rest = hook_rest;
    assets.hitboxes = hitboxes;
    assets.counts = counts;
    assets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minigame::FollowerDecl;
    use cotoroid_formats::lyt::LytRoom;
    use cotoroid_formats::mdl::synthetic::{
        SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
    };
    use cotoroid_formats::mdl::{CONTROLLER_ORIENTATION, CONTROLLER_POSITION};
    use proptest::prelude::*;

    /// A track model with a `track` animation whose `modelhook` runs from the
    /// origin to `end` over `secs` seconds.
    fn track_model(name: &str, anim: &str, hook: &str, end: [f32; 3], secs: f32) -> Vec<u8> {
        let mut m = SyntheticModel::new(name);
        m.animations.push(SynAnimation {
            name: anim.to_owned(),
            length: secs,
            transition: 0.0,
            root: name.to_owned(),
            events: Vec::new(),
            nodes: vec![
                (name.to_owned(), None, Vec::new()),
                (
                    hook.to_owned(),
                    Some(0),
                    vec![
                        SynController {
                            type_id: CONTROLLER_POSITION,
                            column_count: 3,
                            times: vec![0.0, secs],
                            values: vec![0.0, 0.0, 0.0, end[0], end[1], end[2]],
                        },
                        SynController {
                            type_id: CONTROLLER_ORIENTATION,
                            column_count: 4,
                            times: vec![0.0, secs],
                            values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                        },
                    ],
                ),
            ],
        });
        m.build().0
    }

    /// A model with a `hitbump` mesh node offset by `at`.
    fn box_model(name: &str, node: &str, at: [f32; 3]) -> (Vec<u8>, Vec<u8>) {
        let mut m = SyntheticModel::new(name);
        let mut n = SynNode::dummy(node, Some(0));
        n.position = at;
        n.kind = SynKind::TriMesh(SynMesh {
            positions: vec![[-1.0, -2.0, 0.0], [3.0, 2.0, 4.0], [1.0, 0.0, 2.0]],
            faces: vec![[0, 1, 2]],
            render: true,
            ..SynMesh::default()
        });
        m.add(n);
        m.build()
    }

    fn lyt_with(tracks: &[(&str, [f32; 3])], obstacles: &[(&str, [f32; 3])]) -> Lyt {
        let obj = |(n, p): &(&str, [f32; 3])| LytRoom {
            name: (*n).to_owned(),
            position: *p,
        };
        Lyt {
            tracks: tracks.iter().map(obj).collect(),
            obstacles: obstacles.iter().map(obj).collect(),
            ..Lyt::default()
        }
    }

    fn decl_with(player: &str, enemy: &str, obstacle: &str) -> MinigameDecl {
        MinigameDecl {
            player: FollowerDecl {
                name: player.into(),
                ..FollowerDecl::default()
            },
            enemies: vec![FollowerDecl {
                name: enemy.into(),
                ..FollowerDecl::default()
            }],
            obstacles: vec![FollowerDecl {
                name: obstacle.into(),
                ..FollowerDecl::default()
            }],
            ..MinigameDecl::default()
        }
    }

    /// A model whose only node is a dummy `node` at `at`, turned by `q` (w, x, y, z).
    fn hook_model(name: &str, node: &str, at: [f32; 3], q: [f32; 4]) -> (Vec<u8>, Vec<u8>) {
        let mut m = SyntheticModel::new(name);
        let mut n = SynNode::dummy(node, Some(0));
        n.position = at;
        n.orientation = q;
        m.add(n);
        m.build()
    }

    #[test]
    fn a_gun_bank_muzzle_is_its_hook_plus_the_gun_s_bullet_hook_turned_by_the_hook() {
        // The hook (any case) is turned a quarter round z, so the gun's bullet
        // hook 2 m along +y lands 2 m along -x of the hook.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let (craft, craft_x) = hook_model("craft", "GunBank1", [1.0, 0.5, 0.25], [h, 0.0, 0.0, h]);
        let (gun, gun_x) = hook_model("gun", "bullethook0", [0.0, 2.0, 0.0], [1.0, 0.0, 0.0, 0.0]);
        let mut read = |n: &str, f: ModelFile| match (n, f) {
            ("craft", ModelFile::Mdl) => Some(craft.clone()),
            ("craft", ModelFile::Mdx) => Some(craft_x.clone()),
            ("gun", ModelFile::Mdl) => Some(gun.clone()),
            ("gun", ModelFile::Mdx) => Some(gun_x.clone()),
            _ => None,
        };
        let mut decl = decl_with("trk_p", "trk_e", "");
        decl.player.models = vec![crate::minigame::ModelDecl {
            model: "craft".into(),
            rotating: true,
        }];
        decl.player.gun_banks = vec![crate::minigame::GunBankDecl {
            bank_id: 1,
            gun_model: "gun".into(),
            ..crate::minigame::GunBankDecl::default()
        }];
        // An enemy bank with no hook on its (missing) models fires from its centre.
        decl.enemies[0].gun_banks = vec![crate::minigame::GunBankDecl::default()];
        let a = load(&decl, &Lyt::default(), &mut read);
        assert_eq!(a.muzzles.len(), 2);
        let m = a.muzzles[0][0].expect("player muzzle");
        assert!(
            (m[0] - -1000).abs() <= 1 && (m[1] - 500).abs() <= 1 && (m[2] - 250).abs() <= 1,
            "{m:?}"
        );
        assert_eq!(a.muzzles[1], vec![None]);
        assert_eq!(a.counts.muzzles_read, 1);
        // The shot's direction is the bullet hook's +y turned by the hook: -x;
        // a bank with no hook has none.
        let f = a.muzzle_forwards[0][0].expect("player direction");
        let one = Q30_ONE;
        assert!(
            (f[0] + one).abs() <= 1000 && f[1].abs() <= 1000 && f[2].abs() <= 1000,
            "{f:?}"
        );
        assert_eq!(a.muzzle_forwards[1], vec![None]);
    }

    #[test]
    fn a_gun_bank_tilted_by_its_hook_fires_down_and_inward() {
        // A hook pitched 5 degrees down about +x (the gun-bank's static
        // rotation) and a bullet hook with no rotation of its own: the shot
        // goes along +y tipped 5 degrees toward -z, not along +y.
        // sin and cos of half of -5 degrees.
        let (sin, cos) = (-0.043_619_39_f32, 0.999_048_2_f32);
        let (craft, craft_x) =
            hook_model("craft", "gunbank0", [1.3, 0.05, 0.66], [cos, sin, 0.0, 0.0]);
        let (gun, gun_x) = hook_model("gun", "bullethook0", [0.0, 2.0, 0.0], [1.0, 0.0, 0.0, 0.0]);
        let mut read = |n: &str, f: ModelFile| match (n, f) {
            ("craft", ModelFile::Mdl) => Some(craft.clone()),
            ("craft", ModelFile::Mdx) => Some(craft_x.clone()),
            ("gun", ModelFile::Mdl) => Some(gun.clone()),
            ("gun", ModelFile::Mdx) => Some(gun_x.clone()),
            _ => None,
        };
        let mut decl = decl_with("trk_p", "trk_e", "");
        decl.player.models = vec![crate::minigame::ModelDecl {
            model: "craft".into(),
            rotating: true,
        }];
        decl.player.gun_banks = vec![crate::minigame::GunBankDecl {
            bank_id: 0,
            gun_model: "gun".into(),
            ..crate::minigame::GunBankDecl::default()
        }];
        let a = load(&decl, &Lyt::default(), &mut read);
        let f = a.muzzle_forwards[0][0].expect("direction");
        // tan(-5 degrees) is -0.0874887.
        let slope = f64::from(f[2]) / f64::from(f[1]);
        assert!((slope - -0.087_488_7).abs() < 1e-5, "slope {slope}");
        assert!(f[0].abs() < 1000, "no sideways turn: {f:?}");
    }

    #[test]
    fn nothing_readable_is_counted_not_fatal() {
        let a = load(&MinigameDecl::default(), &Lyt::default(), &mut |_, _| None);
        assert_eq!(a.counts, AssetCounts::default());
        assert!(a.tracks.is_empty());
    }

    #[test]
    fn a_track_and_a_box_are_read_in_millimetres_and_microseconds() {
        let p = track_model("trk_p", "track", "modelhook", [0.0, 4980.0, 1.5], 48.0);
        let (obs, obs_mdx) = box_model("obs", "hitbump", [10.0, 0.0, 0.0]);
        let lyt = lyt_with(&[("trk_p", [1.0, 2.0, 3.0])], &[("obs", [5.0, 5.0, 0.0])]);
        let mut read = |n: &str, f: ModelFile| match (n, f) {
            ("trk_p", ModelFile::Mdl) => Some(p.clone()),
            ("obs", ModelFile::Mdl) => Some(obs.clone()),
            ("obs", ModelFile::Mdx) => Some(obs_mdx.clone()),
            _ => None,
        };
        let a = load(&decl_with("trk_p", "trk_gone", "obs"), &lyt, &mut read);
        let t = &a.tracks["trk_p"];
        assert_eq!(t.length_us, 48_000_000);
        assert_eq!(t.positions.len(), 2);
        assert_eq!(t.positions[1].time_us, 48_000_000);
        assert_eq!(t.positions[1].mm, [0, 4_980_000, 1_500]);
        assert_eq!(t.rotations.len(), 2);
        assert_eq!(t.rotations[0].q30, [0, 0, 0, Q30_ONE]);
        assert_eq!(a.layout_tracks[0].position_mm, [1000, 2000, 3000]);
        let b = a.hitboxes["obs"];
        // The builder writes a fixed unit box about the node, here offset by 10.
        assert_eq!(b.min_mm, [9_000, -1_000, -1_000]);
        assert_eq!(b.max_mm, [11_000, 1_000, 1_000]);
        assert_eq!(a.counts.tracks_read, 1);
        assert_eq!(a.counts.tracks_missing, 1, "trk_gone is not in the profile");
        assert_eq!(a.counts.hitboxes_read, 1);
    }

    #[test]
    fn the_hook_rest_position_is_read_whether_or_not_there_is_a_track() {
        // A model whose `modelhook` rests at (100, 100, 2.5) under a root at the
        // origin, with no `track` animation, and one resting at the origin.
        let mut m = SyntheticModel::new("still");
        let mut hook = SynNode::dummy("modelhook", Some(0));
        hook.position = [100.0, 100.0, 2.5];
        m.add(hook);
        // A mesh too: such a model cannot be parsed without its `.mdx`.
        let mut mesh = SynNode::dummy("scenery", Some(0));
        mesh.kind = SynKind::TriMesh(SynMesh {
            positions: vec![[-1.0, -2.0, 0.0], [3.0, 2.0, 4.0], [1.0, 0.0, 2.0]],
            faces: vec![[0, 1, 2]],
            render: true,
            ..SynMesh::default()
        });
        m.add(mesh);
        let (still, still_mdx) = m.build();
        let origin = track_model("trk_o", "track", "modelhook", [0.0, 1.0, 0.0], 1.0);
        let mut read = |n: &str, f: ModelFile| match (n, f) {
            ("still", ModelFile::Mdl) => Some(still.clone()),
            ("still", ModelFile::Mdx) => Some(still_mdx.clone()),
            ("trk_o", ModelFile::Mdl) => Some(origin.clone()),
            _ => None,
        };
        let lyt = lyt_with(&[("still", [0.0; 3])], &[]);
        let a = load(&decl_with("still", "trk_o", ""), &lyt, &mut read);
        assert_eq!(a.hook_rest.get("still"), Some(&[100_000, 100_000, 2_500]));
        assert!(
            !a.hook_rest.contains_key("trk_o"),
            "a zero rest is not listed"
        );
        assert_eq!(
            a.counts.animations_missing, 1,
            "still has no track animation"
        );
    }

    #[test]
    fn a_missing_track_or_hitbump_is_counted_not_fatal() {
        // A model without the `track` animation, one without the hook node,
        // an obstacle model whose box node has another name, one not present.
        let no_anim = track_model("a", "walk", "modelhook", [0.0, 1.0, 0.0], 1.0);
        let no_hook = track_model("b", "track", "other", [0.0, 1.0, 0.0], 1.0);
        let (no_box, no_box_mdx) = box_model("c", "somebox", [0.0; 3]);
        let lyt = lyt_with(&[], &[("c", [0.0; 3]), ("d", [0.0; 3])]);
        let mut read = |n: &str, f: ModelFile| match (n, f) {
            ("a", ModelFile::Mdl) => Some(no_anim.clone()),
            ("b", ModelFile::Mdl) => Some(no_hook.clone()),
            ("c", ModelFile::Mdl) => Some(no_box.clone()),
            ("c", ModelFile::Mdx) => Some(no_box_mdx.clone()),
            _ => None,
        };
        let mut decl = decl_with("a", "b", "c");
        decl.obstacles.clear();
        let a = load(&decl, &lyt, &mut read);
        assert!(a.tracks.is_empty());
        assert_eq!(a.counts.animations_missing, 1);
        assert_eq!(a.counts.hooks_missing, 1);
        assert_eq!(a.counts.hitboxes_missing, 2);
        assert_eq!(a.counts.hitboxes_read, 0);
    }

    proptest! {
        #[test]
        fn malformed_track_keys_never_panic(
            mdl in proptest::collection::vec(any::<u8>(), 0..400),
            mdx in proptest::collection::vec(any::<u8>(), 0..200),
        ) {
            let lyt = lyt_with(&[("t", [f32::NAN, f32::INFINITY, -1e30])], &[("o", [0.0; 3])]);
            let mut read = |_: &str, f: ModelFile| match f {
                ModelFile::Mdl => Some(mdl.clone()),
                ModelFile::Mdx => Some(mdx.clone()),
            };
            let a = load(&decl_with("t", "o", "o"), &lyt, &mut read);
            prop_assert!(a.layout_tracks.len() == 1);
        }

        #[test]
        fn a_mangled_valid_model_never_panics(cut in 0usize..2000, flip in 0usize..2000, byte in any::<u8>()) {
            let mut bytes = track_model("t", "track", "modelhook", [0.0, 9.0, 0.0], 3.0);
            if !bytes.is_empty() {
                let i = flip % bytes.len();
                bytes[i] = byte;
                bytes.truncate(bytes.len().saturating_sub(cut % bytes.len()));
            }
            let mut read = |_: &str, f: ModelFile| match f {
                ModelFile::Mdl => Some(bytes.clone()),
                ModelFile::Mdx => None,
            };
            let _ = load(&decl_with("t", "t", "t"), &lyt_with(&[], &[("t", [0.0; 3])]), &mut read);
        }
    }
}
