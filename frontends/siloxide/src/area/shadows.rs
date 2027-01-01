// SPDX-License-Identifier: GPL-3.0-or-later
//! The shadows of people. Light maps know nothing of who walks about, so a sun that lights nothing takes away from the baked light
//! where someone is in its way. Under open sky it shines from the area's own sun. Among lamps it shines from overhead, and each
//! lamp leans the shadow a little away from itself, so that it is short and never jumps from one lamp to the next. In an area where
//! nothing throws shadows it comes from where the light comes that keeps people from looking flat. Under everyone's feet there is a
//! soft dark patch as well.

use siloxide::asset::{Ray, Transform};
use siloxide::gpu::Cull;
use siloxide::prelude::*;
use siloxide::render::{Light, Material, RenderError, Shadow, ShadowCasting, SurfaceShader};
use siloxide::world::{SharedMaterial, SoftShadow3d};

use super::light::{BAKED, CASTERS, FLOOR, SHADE, SHADED};
use super::orbit::ROOM;
use super::room_light::{CEILING, CHEST, Person};
use super::tiers::{Level, Tiers};

/// Nobody further from the camera than this throws a shadow, in metres.
const FAR: f32 = 35.0;
/// How dark it gets, from a sun and among lamps.
const DARKNESS: f32 = 0.8;
const LAMP_DARKNESS: f32 = 0.6;
/// The lowest a sun stands, in degrees. A lower one would throw the shadow across the whole street.
const LOWEST: f32 = 25.0;
/// The same among lamps, where the shadow is short: a body of 1.8 m throws one of 1 m at most.
const LAMP_LOWEST: f32 = 60.0;
/// A lamp that reaches this far, in metres, is a sun.
const SUN_RADIUS: f32 = 100.0;
/// A shadow goes to where it should be with this time constant, in seconds. It never fades to come back from elsewhere.
const EASE: f32 = 1.0;
/// The longest step it takes at once, in seconds, so that it does not jump when a frame took long.
const LONGEST_STEP: f32 = 0.05;
/// In a new area it is where it should be at once for so long, in seconds, until the rooms are there.
const SETTLES: f32 = 0.3;
/// Another sun has to be this much nearer to take over.
const HOLD: f32 = 0.8;
/// Someone else has to be this much nearer to the camera for the shadow to be meant for them.
const FOCUS_HOLD: f32 = 0.5;
/// The camera of a scene that moves this far in a frame, in metres, shows another shot.
const CUT: f32 = 1.5;
/// So many frames after a scene its camera may still be the one that is there.
const SCENE_ENDS: u8 = 2;
/// How dark the patch is at the feet, alone and beside a real shadow.
const PATCH: f32 = 0.7;
const PATCH_BESIDE: f32 = 0.45;

/// A lamp that throws shadows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caster {
    pub node: NodeId,
    pub at: Vec3,
    pub range: f32,
    pub brightness: f32,
}

/// The sun that throws the shadow of someone at a place: the nearest that reaches there, or the one that did it before.
#[must_use]
pub fn choose(suns: &[Caster], at: Vec3, held: Option<NodeId>) -> Option<Caster> {
    let reach = suns.iter().filter_map(|lamp| {
        let distance = lamp.at.distance(at);
        let hold = if Some(lamp.node) == held { HOLD } else { 1.0 };
        (distance <= lamp.range).then_some((lamp, distance * hold))
    });
    reach
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(lamp, _)| *lamp)
}

/// How far a shadow leans, in metres across the floor for each metre of height, if the light goes this way.
#[must_use]
pub fn lean_of(way: Vec3) -> Vec2 {
    Vec2::new(way.x, way.z) / (-way.y).max(0.01)
}

/// The same for the light of a sun on someone.
#[must_use]
pub fn lean_from(sun: Vec3, at: Vec3) -> Vec2 {
    let way = at - sun;
    let flat = Vec2::new(way.x, way.z);
    let down = (-way.y).max(flat.length() * LOWEST.to_radians().tan());
    if down > 0.001 {
        flat / down
    } else {
        Vec2::ZERO
    }
}

/// The same among lamps. Each leans the shadow away from itself by its share of the light there, which goes to nothing where the
/// lamp ends. Two on opposite sides leave it under the feet.
#[must_use]
pub fn lean_among(lamps: &[Caster], at: Vec3) -> Vec2 {
    let chest = at + Vec3::Y * CHEST;
    let (mut sum, mut whole) = (Vec2::ZERO, 0.0);
    for lamp in lamps {
        let away = chest - lamp.at;
        let distance = away.length();
        if distance >= lamp.range || distance < 0.001 {
            continue;
        }
        let edge = 1.0 - distance / lamp.range;
        let weight = lamp.brightness * edge * edge;
        sum += Vec2::new(away.x, away.z) / distance * weight;
        whole += weight;
    }
    if whole > 0.0 {
        sum / whole / LAMP_LOWEST.to_radians().tan()
    } else {
        Vec2::ZERO
    }
}

/// Whom the shadow is meant for: the leader, or whoever is nearest to the camera, until someone else is much nearer.
#[must_use]
pub fn focus(
    people: &[Person],
    eye: Vec3,
    leader: Option<NodeId>,
    held: Option<NodeId>,
) -> Option<Person> {
    let away = |person: &Person| person.at.distance(eye);
    let near = || people.iter().filter(|person| away(person) <= FAR);
    let find = |node: Option<NodeId>| near().find(|person| Some(person.body) == node);
    if let Some(leader) = find(leader) {
        return Some(*leader);
    }
    let nearest = near().min_by(|a, b| away(a).total_cmp(&away(b)))?;
    let held = find(held).filter(|held| away(nearest) > away(held) * FOCUS_HOLD);
    Some(*held.unwrap_or(nearest))
}

/// What the shadows go by.
#[derive(Debug)]
pub struct Seen<'a> {
    /// The lamps that throw shadows and are lit now, or nothing in an area that has none.
    pub lamps: Option<&'a [Caster]>,
    pub people: &'a [Person],
    /// Where the camera is.
    pub eye: Vec3,
    /// Whether a scene holds it.
    pub is_scene: bool,
    /// The body of whom the player controls.
    pub leader: Option<NodeId>,
    /// The way of the light that keeps people from looking flat.
    pub usual: Vec3,
}

/// How a shadow lies.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Lie {
    lean: Vec2,
    darkness: f32,
}

impl Lie {
    /// Go towards another.
    fn ease(self, to: Self, delta: f32) -> Self {
        let share = 1.0 - (-delta / EASE).exp();
        Self {
            lean: self.lean.lerp(to.lean, share),
            darkness: self.darkness + (to.darkness - self.darkness) * share,
        }
    }
}

/// The shadow of everyone in the present area.
#[derive(Debug)]
pub struct Shadows {
    node: Option<NodeId>,
    sun: Option<NodeId>,
    /// The body of whom it is meant for.
    focus: Option<NodeId>,
    /// How it lies now, and how it should.
    now: Lie,
    goal: Lie,
    /// For so long, in seconds, it is at once where it should be.
    settles: f32,
    eye: Option<Vec3>,
    /// How many frames ago a scene held the camera, counted down.
    scene: u8,
}

impl Default for Shadows {
    fn default() -> Self {
        Self {
            node: None,
            sun: None,
            focus: None,
            now: Lie::default(),
            goal: Lie::default(),
            settles: SETTLES,
            eye: None,
            scene: 0,
        }
    }
}

impl Shadows {
    pub fn update(
        &mut self,
        tree: &mut Tree,
        stage: NodeId,
        seen: &Seen<'_>,
        tiers: &Tiers,
        delta: f32,
    ) {
        show_shade(tree, tiers.at_least(Level::Full));
        if !tiers.at_least(Level::Full) {
            if let Some(node) = self.node.take() {
                tree.free(node);
            }
            *self = Self::default();
            return;
        }
        if self.is_cut(seen.eye, seen.is_scene) {
            self.settles = self.settles.max(f32::EPSILON);
        }
        let delta = delta.min(LONGEST_STEP);
        let held = self.focus.filter(|_| self.settles <= 0.0);
        let leader = seen.leader.filter(|_| !seen.is_scene);
        let focus = focus(seen.people, seen.eye, leader, held);
        self.focus = focus.map(|person| person.body);
        if let Some(person) = focus {
            self.goal = self.aim(tree, stage, seen, person.at);
        }
        if self.settles > 0.0 {
            self.now = self.goal;
            if focus.is_some() {
                self.settles -= delta;
            }
        } else {
            self.now = self.now.ease(self.goal, delta);
        }
        let node = *self.node.get_or_insert_with(|| {
            let node = tree.spawn_3d(stage, "shadow", Transform::default());
            tree.insert(node, Light3d(sun()));
            node
        });
        let Lie { lean, darkness } = self.now;
        let way = Vec3::new(lean.x, -1.0, lean.y).normalize();
        if let Some(spatial) = tree.get_mut::<Spatial>(node) {
            spatial.local.rotation = Quat::from_rotation_arc(Vec3::NEG_Z, way);
        }
        if let Some(Light3d(light)) = tree.get_mut(node)
            && let Some(shadow) = &mut light.shadow
        {
            shadow.baked_share = darkness;
        }
    }

    /// Whether a scene shows another shot. The player's own camera never does: a wall can push it that far.
    fn is_cut(&mut self, eye: Vec3, is_scene: bool) -> bool {
        let moved = self.eye.replace(eye).map(|before| before.distance(eye));
        let was_scene = self.scene > 0;
        self.scene = if is_scene {
            SCENE_ENDS
        } else {
            self.scene.saturating_sub(1)
        };
        (is_scene || was_scene) && moved.is_some_and(|moved| moved > CUT)
    }

    /// How the shadow of someone should lie.
    fn aim(&mut self, tree: &Tree, stage: NodeId, seen: &Seen<'_>, at: Vec3) -> Lie {
        let Some(lamps) = seen.lamps else {
            self.sun = None;
            return Lie {
                lean: lean_of(seen.usual),
                darkness: DARKNESS,
            };
        };
        let (suns, lamps): (Vec<Caster>, Vec<Caster>) =
            lamps.iter().partition(|lamp| lamp.range >= SUN_RADIUS);
        // The sun of an area with streets and houses reaches into the houses too.
        let sun = choose(&suns, at, self.sun).filter(|_| !is_under_roof(tree, stage, at));
        self.sun = sun.map(|sun| sun.node);
        match sun {
            Some(sun) => Lie {
                lean: lean_from(sun.at, at),
                darkness: DARKNESS,
            },
            None => Lie {
                lean: lean_among(&lamps, at),
                darkness: LAMP_DARKNESS,
            },
        }
    }
}

/// Whether a room is over the head of someone at a place.
fn is_under_roof(tree: &Tree, stage: NodeId, at: Vec3) -> bool {
    let up = Ray::new(at + Vec3::Y * CHEST, Vec3::Y);
    tree.cast_ray(stage, &up, CEILING.0, ROOM).is_some()
}

/// It gives no light, but its shadow takes a share of what is baked.
fn sun() -> Light {
    let shadow = Shadow {
        casters: CASTERS,
        distance: FAR,
        baked_share: DARKNESS,
        splits: [0.3, 1.0, 1.0],
        blur: 1.0,
        ..Shadow::default()
    };
    Light {
        layers: SHADED | SHADE,
        specular: 0.0,
        baked: true,
        fog_energy: 0.0,
        ..Light::directional(Vec3::NEG_Z, Vec3::ONE, 1.0)
    }
    .with_shadow(shadow)
}

/// Sunlit ground has no baked light for a shadow to take from. So a sheet lies on it that is white, which changes nothing,
/// but where a shadow takes its share. No lamp lights it.
const SHEET: &str = "
render_mode blend_mul, depth_draw_never, fog_disabled, specular_disabled, diffuse_lambert;

fn surface(in: SurfaceIn, s: ptr<function, Surface>) {
    s.albedo = vec3f(1.0);
    s.baked = vec3f(1.0);
    s.roughness = 1.0;
    s.specular = 0.0;
}

fn light(l: LightIn, out: ptr<function, LightOut>) {}
";
/// Before the other see-through things, which lie on the ground and are not darkened with it.
const SHEET_PRIORITY: i8 = -20;

/// One that marks such a sheet.
#[derive(Debug, Clone, Copy)]
struct Sheet;

/// The materials of the sheets, one for each way to leave out sides. A resource of the tree.
#[derive(Debug, Default)]
struct Sheets(Vec<(Cull, SharedMaterial)>);

/// Lay such a sheet on a mesh of the ground.
pub fn shade(tree: &mut Tree, ground: NodeId, cull: Cull) {
    let Some(mesh) = tree.get::<Mesh3d>(ground).map(|own| own.instance.mesh) else {
        return;
    };
    let known = tree.resource::<Sheets>().and_then(|sheets| {
        let mut sheets = sheets.0.iter();
        sheets.find(|(own, _)| *own == cull)
    });
    let material = match known {
        Some((_, known)) => known.id(),
        None => match sheet(tree, cull) {
            Ok(material) => {
                let id = material.id();
                if tree.resource::<Sheets>().is_none() {
                    tree.insert_resource(Sheets::default());
                }
                if let Some(sheets) = tree.resource_mut::<Sheets>() {
                    sheets.0.push((cull, material));
                }
                id
            }
            Err(error) => {
                log::error!("could not lay shadows on the ground: {error}");
                return;
            }
        },
    };
    let node = tree.spawn_3d(ground, "shade", Transform::default());
    let mut own = Mesh3d::new(mesh, material);
    own.instance.layers = SHADE;
    own.instance.shadow = ShadowCasting::Off;
    tree.insert(node, own);
    tree.insert(node, Sheet);
    tree.set_visible(node, false);
}

fn sheet(tree: &mut Tree, cull: Cull) -> Result<SharedMaterial, RenderError> {
    let mut material = Material::new(&SurfaceShader::new("shade on the ground", SHEET)?);
    material.state.cull = cull;
    material.priority = SHEET_PRIORITY;
    tree.share_material(material)
}

fn show_shade(tree: &mut Tree, is_shown: bool) {
    let sheets = tree.iter::<Sheet>().map(|(node, _)| node);
    let wrong = sheets.filter(|node| tree.visible(*node) != is_shown);
    for node in wrong.collect::<Vec<_>>() {
        tree.set_visible(node, is_shown);
    }
}

/// Lay a soft dark patch under someone's feet, or change the one that is there.
pub fn lay_patch(tree: &mut Tree, body: NodeId, tiers: &Tiers) {
    let strength = match tiers {
        tiers if tiers.at_least(Level::Full) => PATCH_BESIDE,
        tiers if tiers.at_least(Level::Fast) => PATCH,
        _ => 0.0,
    };
    let own = tree.children(body).iter().copied();
    let own = own
        .collect::<Vec<_>>()
        .into_iter()
        .find(|node| tree.get::<SoftShadow3d>(*node).is_some());
    let node = match own {
        Some(node) => node,
        None if strength > 0.0 => match tree.add_soft_shadow(body, BAKED | FLOOR) {
            Some(node) => node,
            None => return,
        },
        None => return,
    };
    if let Some(patch) = tree.get_mut::<SoftShadow3d>(node) {
        patch.strength = strength;
    }
    if let Some(Decal3d(decal)) = tree.get_mut(node) {
        decal.fade = Some((FAR - 5.0, 5.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes() -> [NodeId; 2] {
        let mut tree = Tree::new();
        let root = tree.root();
        [tree.spawn(root, "a"), tree.spawn(root, "b")]
    }

    fn lamp(node: NodeId, at: Vec3, range: f32) -> Caster {
        Caster {
            node,
            at,
            range,
            brightness: 1.0,
        }
    }

    #[test]
    fn a_shadow_stays_with_its_sun_until_another_is_much_nearer() {
        let nodes = nodes();
        let suns = [(nodes[0], 0.0), (nodes[1], 10.0)];
        let suns = suns.map(|(node, x)| lamp(node, Vec3::X * x, 8.0));
        let found = |x: f32, held| choose(&suns, Vec3::X * x, held).map(|sun| sun.node);
        assert_eq!(found(4.9, None), Some(nodes[0]));
        assert_eq!(found(5.2, None), Some(nodes[1]));
        assert_eq!(found(5.2, Some(nodes[0])), Some(nodes[0]));
        assert_eq!(found(7.0, Some(nodes[0])), Some(nodes[1]));
        assert_eq!(found(40.0, None), None);
    }

    #[test]
    fn a_low_sun_throws_no_endless_shadow() {
        let level = lean_from(Vec3::new(500.0, 1.0, 0.0), Vec3::Y);
        assert!((level.x + 1.0 / LOWEST.to_radians().tan()).abs() < 1e-3);
        let steep = lean_from(Vec3::Y * 500.0, Vec3::ZERO);
        assert_eq!(steep, Vec2::ZERO);
        assert_eq!(lean_of(Vec3::new(1.0, -2.0, 0.0)), Vec2::X * 0.5);
    }

    #[test]
    fn lamps_lean_a_shadow_a_little_and_it_never_jumps() {
        let [a, b] = nodes();
        let both = [
            lamp(a, Vec3::new(-4.0, 4.0, 0.0), 10.0),
            lamp(b, Vec3::new(4.0, 4.0, 0.0), 10.0),
        ];
        assert_eq!(lean_among(&[], Vec3::ZERO), Vec2::ZERO);
        assert!(lean_among(&both[..1], Vec3::ZERO).x > 0.1);
        assert!(lean_among(&both, Vec3::ZERO).length() < 1e-3);
        let level = lean_among(&[lamp(a, Vec3::new(-3.0, 1.0, 0.0), 10.0)], Vec3::ZERO);
        assert!((level.x - 1.0 / LAMP_LOWEST.to_radians().tan()).abs() < 1e-3);
        let walk = (0..=60).map(|step| Vec3::X * (step as f32 * 0.1 - 3.0));
        let leans: Vec<Vec2> = walk.map(|at| lean_among(&both, at)).collect();
        for step in leans.windows(2) {
            assert!(step[0].distance(step[1]) < 0.05, "{step:?}");
        }
    }

    #[test]
    fn a_shadow_is_meant_for_the_leader_or_for_who_is_nearest() {
        let [a, b] = nodes();
        let people = |x: f32| {
            [(a, 4.0), (b, x)].map(|(body, x)| Person {
                body,
                at: Vec3::X * x,
            })
        };
        let found = |x: f32, leader, held| {
            focus(&people(x), Vec3::ZERO, leader, held).map(|person| person.body)
        };
        assert_eq!(found(-5.0, None, None), Some(a));
        assert_eq!(found(-3.0, None, None), Some(b));
        assert_eq!(found(-3.0, None, Some(a)), Some(a));
        assert_eq!(found(-1.0, None, Some(a)), Some(b));
        assert_eq!(found(-1.0, Some(a), Some(b)), Some(a));
        assert_eq!(found(-40.0, Some(b), None), Some(a));
        assert_eq!(focus(&[], Vec3::ZERO, None, Some(a)).map(|p| p.body), None);
    }

    #[test]
    fn only_a_scene_cuts() {
        let mut shadows = Shadows::default();
        let mut moves = |x: f32, is_scene| shadows.is_cut(Vec3::X * x, is_scene);
        assert!(!moves(0.0, false));
        assert!(!moves(5.0, false), "a wall pushed the camera");
        assert!(moves(10.0, true));
        assert!(!moves(11.0, true), "it glides");
        assert!(moves(20.0, false), "the scene is over");
        assert!(!moves(20.0, false));
        assert!(!moves(30.0, false));
    }

    #[test]
    fn a_shadow_eases_to_where_it_should_be() {
        let goal = Lie {
            lean: Vec2::X,
            darkness: LAMP_DARKNESS,
        };
        let from = Lie {
            lean: -Vec2::X,
            darkness: DARKNESS,
        };
        let first = from.ease(goal, LONGEST_STEP);
        assert!(first.lean.distance(from.lean) < 0.1);
        let last = (0..160).fold(from, |lie, _| {
            let next = lie.ease(goal, LONGEST_STEP);
            assert!(next.darkness >= LAMP_DARKNESS - 1e-3, "it never fades out");
            next
        });
        assert!(last.lean.distance(goal.lean) < 0.01);
    }
}
