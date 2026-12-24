// SPDX-License-Identifier: GPL-3.0-or-later

//! `GetFirstObjectInShape`, `GetNextObjectInShape` and the persistent-object
//! iteration `GetFirstInPersistentObject`, `GetNextInPersistentObject`
//! (ADR-0012 amendment 5, `specs/scheduler.md` section 16).
//!
//! # Shapes
//!
//! A query selects the entities whose position lies in a shape, by kind
//! (`nObjectFilter`, a bit set of `OBJECT_TYPE_*`) and, with `bLineOfSight`,
//! by a clear line from the shape's centre (ADR-0024). The shapes, from the
//! profile's `SHAPE_*` constants and the `nwscript.nss` comment of routine
//! 128:
//!
//! | Shape | `fSize` | Test (integer millimetres, 128-bit) |
//! |---|---|---|
//! | `SHAPE_SPHERE` | radius | distance to `lTarget` at most `fSize`, three dimensions |
//! | `SHAPE_CUBE` | half a side | each coordinate within `fSize` of `lTarget` |
//! | `SHAPE_SPELLCYLINDER` | radius | on the ground plane, within `fSize` of the segment from `vOrigin` to `lTarget` |
//! | `SHAPE_CONE`, `SHAPE_SPELLCONE` | widest radius | on the ground plane, between the apex `vOrigin` and `lTarget`, within `t * fSize` of the axis at the fraction `t` along it |
//!
//! A dead creature is never in a shape. The
//! original removes a body about 3 s after death, so its area powers seldom
//! met one; Cotoroid keeps bodies 60 s (ADR-0025 amendment 20), and a corpse
//! listed here was struck by every area power that reached it.
//!
//! `OBJECT_TYPE_ITEM` in the filter also selects the items lying on the floor
//! (held by a floor container, `items/floor.rs`), by the container's position
//! with the same shape and line-of-sight tests; items in a pack or an ordinary
//! container never match. The object-type bit of an area-of-effect object
//! matches nothing: the core has no such object.
//!
//! `vOrigin` defaults to `[0,0,0]`, and the shipped spell scripts leave it out
//! (Force Lightning's `SHAPE_SPELLCYLINDER` from the caster to the target).
//! A cylinder or cone whose `vOrigin` is the zero vector starts at the
//! caller's position (`OBJECT_SELF`), as the `nwscript.nss` comment says it
//! normally is; a caller that is not an entity keeps the zero vector
//! (PROVISIONAL). Taken literally, the line ran
//! from the area's origin and caught creatures nowhere near the caster.
//!
//! A cylinder or cone whose axis has no length is the disc of radius
//! `fSize` around `lTarget`. The reference engines do not model the shapes
//! (reone throws "not implemented"; KotOR.js tests a sphere for every shape
//! with a strict "less than").
//!
//! # Order and iteration
//!
//! `GetFirst...` collects the matching entities once and orders them by
//! distance to `lTarget` (squared millimetres), nearest first, then by
//! handle; items lying on the floor follow the entities (PROVISIONAL, the
//! original's order is unknown), likewise by distance. `GetNext...` hands them out one by one. The list is a snapshot:
//! an entity destroyed since is skipped, one created since is not seen. The
//! iteration state belongs to the script **run** (the interpreter frame of
//! the nested `ExecuteScript` and of every hook, delay and action), is
//! dropped when the run ends, and so is never part of a save, which is
//! taken between ticks. A `GetNext...` with no `GetFirst...` in the run
//! answers `OBJECT_INVALID` (counted). Each of the two iterations has one
//! cursor per run; a second `GetFirst...` of the same kind replaces it.
//!
//! # Persistent objects
//!
//! In the shipped content "the object within a persistent object" is a
//! creature standing in a trigger or an encounter polygon (KotOR.js
//! iterates a trigger's occupants). `GetFirstInPersistentObject(oZone,
//! nResidentObjectType, nPersistentZone)` lists the occupants of the zone
//! the core tracks for the trigger phase, in handle order, filtered by the
//! object type (only creatures and the player occupy a zone); both
//! `PERSISTENT_ZONE_*` values read the same list. An object that is not a
//! trigger or an encounter answers `OBJECT_INVALID` (counted): the core has
//! no area-of-effect object.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, EngineType, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ItemId, Position, ScriptObject};

use super::objects;
use super::state::ObjectCursor;
use crate::geometry::quantise_mm;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Location as L, Object as O, Vector as V};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "GetFirstObjectInShape",
        O,
        &[I, F, L, I, I, V],
        get_first_object_in_shape,
    ),
    (
        "GetNextObjectInShape",
        O,
        &[I, F, L, I, I, V],
        get_next_object_in_shape,
    ),
    ("GetFirstObjectInArea", O, &[O, I], get_first_object_in_area),
    ("GetNextObjectInArea", O, &[O, I], get_next_object_in_area),
    (
        "GetFirstInPersistentObject",
        O,
        &[O, I, I],
        get_first_in_persistent_object,
    ),
    (
        "GetNextInPersistentObject",
        O,
        &[O, I, I],
        get_next_in_persistent_object,
    ),
];

/// The shapes (`SHAPE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// A sphere around the target.
    Sphere,
    /// A cube around the target.
    Cube,
    /// A cylinder from the origin to the target.
    Cylinder,
    /// A cone with its apex at the origin and its base at the target.
    Cone,
}

/// The `OBJECT_TYPE_*` bits of an entity kind, from the profile's constants.
struct TypeBits {
    creature: i32,
    door: i32,
    placeable: i32,
    waypoint: i32,
    trigger: i32,
    store: i32,
    encounter: i32,
    sound: i32,
    item: i32,
}

impl TypeBits {
    fn read(w: &World) -> Self {
        Self {
            creature: w.script_constant("OBJECT_TYPE_CREATURE", 1),
            trigger: w.script_constant("OBJECT_TYPE_TRIGGER", 4),
            door: w.script_constant("OBJECT_TYPE_DOOR", 8),
            waypoint: w.script_constant("OBJECT_TYPE_WAYPOINT", 32),
            placeable: w.script_constant("OBJECT_TYPE_PLACEABLE", 64),
            store: w.script_constant("OBJECT_TYPE_STORE", 128),
            encounter: w.script_constant("OBJECT_TYPE_ENCOUNTER", 256),
            sound: w.script_constant("OBJECT_TYPE_SOUND", 512),
            item: w.script_constant("OBJECT_TYPE_ITEM", 2),
        }
    }

    /// The bit of a kind; 0 for kinds with no `OBJECT_TYPE_*` (the synthetic
    /// entity and cameras).
    fn bit(&self, kind: EntityKind) -> i32 {
        match kind {
            EntityKind::Creature | EntityKind::Player => self.creature,
            EntityKind::Door => self.door,
            EntityKind::Placeable => self.placeable,
            EntityKind::Waypoint => self.waypoint,
            EntityKind::Trigger => self.trigger,
            EntityKind::Store => self.store,
            EntityKind::Encounter => self.encounter,
            EntityKind::Sound => self.sound,
            _ => 0,
        }
    }
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn position_of_vector(c: &ActionCall<'_>, i: usize) -> Position {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => Position::new(
            i64::from(quantise_mm(v.x)),
            i64::from(quantise_mm(v.y)),
            i64::from(quantise_mm(v.z)),
        ),
        _ => Position::default(),
    }
}

fn arg_location(w: &World, c: &ActionCall<'_>, i: usize) -> Option<Position> {
    let Some(HostValue::Engine(EngineType::Location, h)) = c.args.get(i) else {
        return None;
    };
    Some(w.script.as_ref()?.locations.get(h.0)?.position())
}

fn entity_value(e: Option<EntityId>) -> HostValue {
    HostValue::Object(e.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn sub(a: Position, b: Position) -> (i128, i128, i128) {
    (
        i128::from(a.x_mm) - i128::from(b.x_mm),
        i128::from(a.y_mm) - i128::from(b.y_mm),
        i128::from(a.z_mm) - i128::from(b.z_mm),
    )
}

/// Whether `p` lies in the shape (see the module docs). `size_mm` is the
/// script's `fSize` in millimetres (negative sizes contain nothing).
#[must_use]
pub fn in_shape(
    shape: Shape,
    size_mm: i64,
    target: Position,
    origin: Position,
    p: Position,
) -> bool {
    if size_mm < 0 {
        return false;
    }
    let r = i128::from(size_mm);
    let (dx, dy, dz) = sub(p, target);
    match shape {
        Shape::Sphere => dx * dx + dy * dy + dz * dz <= r * r,
        Shape::Cube => dx.abs() <= r && dy.abs() <= r && dz.abs() <= r,
        Shape::Cylinder | Shape::Cone => {
            // Ground plane. Axis from the origin to the target.
            let (ax, ay, _) = sub(target, origin);
            let (px, py, _) = sub(p, origin);
            let len2 = ax * ax + ay * ay;
            if len2 == 0 {
                return dx * dx + dy * dy <= r * r;
            }
            let dot = px * ax + py * ay;
            if dot < 0 || dot > len2 {
                return false;
            }
            // The squared perpendicular distance is cross^2 / len2.
            //   cylinder: cross^2 / len2 <= r^2        <=> cross^2 <= r^2 * len2
            //   cone:     cross^2 / len2 <= (r * dot / len2)^2
            //                                          <=> cross^2 * len2 <= (r * dot)^2
            // The products can pass 128 bits for coordinates near the world's
            // limit: a side that overflows is larger than the other.
            let cross = px * ay - py * ax;
            let (lhs, rhs) = if shape == Shape::Cone {
                (
                    cross.checked_mul(cross).and_then(|c2| c2.checked_mul(len2)),
                    r.checked_mul(dot).and_then(|v| v.checked_mul(v)),
                )
            } else {
                (
                    cross.checked_mul(cross),
                    r.checked_mul(r).and_then(|v| v.checked_mul(len2)),
                )
            };
            match (lhs, rhs) {
                (Some(l), Some(h)) => l <= h,
                // A limit too large to write down holds any distance that fits.
                (Some(_), None) => true,
                _ => false,
            }
        }
    }
}

fn shape_of(w: &World, value: i32) -> Option<Shape> {
    let is = |name: &str, fallback: i32| value == w.script_constant(name, fallback);
    if is("SHAPE_SPHERE", 4) {
        Some(Shape::Sphere)
    } else if is("SHAPE_CUBE", 2) {
        Some(Shape::Cube)
    } else if is("SHAPE_SPELLCYLINDER", 0) {
        Some(Shape::Cylinder)
    } else if is("SHAPE_CONE", 1) || is("SHAPE_SPELLCONE", 3) {
        Some(Shape::Cone)
    } else {
        None
    }
}

/// The entities a query selects, in iteration order.
fn collect(
    w: &World,
    shape: Shape,
    size_mm: i64,
    target: Position,
    origin: Position,
    line_of_sight: bool,
    filter: i32,
) -> (Vec<EntityId>, Vec<ItemId>) {
    let bits = TypeBits::read(w);
    let mut found: Vec<(i128, EntityId)> = w
        .entities
        .iter()
        .filter(|(_, e)| bits.bit(e.kind) & filter != 0)
        // A body is not in a shape: an area power
        // strikes no corpse.
        .filter(|(id, _)| !w.is_dead(**id))
        .filter(|(_, e)| in_shape(shape, size_mm, target, origin, e.position))
        .filter(|(_, e)| {
            !line_of_sight || w.line_of_sight_between(target, e.position).unwrap_or(true)
        })
        .map(|(id, e)| {
            let (dx, dy, dz) = sub(e.position, target);
            (dx * dx + dy * dy + dz * dz, *id)
        })
        .collect();
    found.sort_unstable();
    let mut lying: Vec<(i128, ItemId)> = if bits.item & filter != 0 {
        w.floor_item_positions()
            .into_iter()
            .filter(|(_, at)| in_shape(shape, size_mm, target, origin, *at))
            .filter(|(_, at)| {
                !line_of_sight || w.line_of_sight_between(target, *at).unwrap_or(true)
            })
            .map(|(item, at)| {
                let (dx, dy, dz) = sub(at, target);
                (dx * dx + dy * dy + dz * dz, item)
            })
            .collect()
    } else {
        Vec::new()
    };
    lying.sort_unstable();
    (
        found.into_iter().map(|(_, id)| id).collect(),
        lying.into_iter().map(|(_, item)| item).collect(),
    )
}

/// Hands out the next live object of a cursor: the entities first, then the
/// floor items. An entity destroyed or an item no longer on the floor (taken,
/// moved, destroyed) since the snapshot is skipped, so the entity to item
/// boundary and a change mid-iteration are safe. `OBJECT_INVALID` at the end.
fn advance(w: &World, cursor: &mut ObjectCursor) -> HostValue {
    while let Some(id) = cursor.list.get(cursor.next).copied() {
        cursor.next += 1;
        if w.contains(id) {
            return entity_value(Some(id));
        }
    }
    while let Some(item) = cursor.items.get(cursor.next_item).copied() {
        cursor.next_item += 1;
        if w.item_is_on_floor(item) {
            return HostValue::Object(objects::encode_item(item));
        }
    }
    entity_value(None)
}

/// The origin of a cylinder or cone: `vOrigin`, or the caller's position when
/// `vOrigin` is the zero vector (the default; see the module docs).
fn shape_origin(w: &mut World, c: &ActionCall<'_>, shape: Shape) -> Position {
    let given = position_of_vector(c, 5);
    if matches!(shape, Shape::Sphere | Shape::Cube) || given != Position::default() {
        return given;
    }
    let caller = match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) => w.entities.get(&e).map(|e| e.position),
        _ => None,
    };
    match caller {
        Some(at) => {
            w.objects.stats.shape_origin_from_caller += 1;
            at
        }
        None => given,
    }
}

fn get_first_object_in_shape(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.shape_first_calls += 1;
    let Some(shape) = shape_of(w, arg_int(&c, 0)) else {
        w.objects.stats.shape_unknown += 1;
        return Ok(entity_value(None));
    };
    let Some(target) = arg_location(w, &c, 2) else {
        return Ok(entity_value(None));
    };
    let size_mm = i64::from(quantise_mm(arg_float(&c, 1)));
    let origin = shape_origin(w, &c, shape);
    let (list, items) = collect(
        w,
        shape,
        size_mm,
        target,
        origin,
        arg_int(&c, 3) != 0,
        arg_int(&c, 4),
    );
    w.note_blast_shape((shape, size_mm, target, origin));
    w.objects.stats.shape_objects += (list.len() + items.len()) as u64;
    let mut cursor = ObjectCursor {
        list,
        items,
        ..ObjectCursor::default()
    };
    let first = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.shape = Some(cursor);
    }
    Ok(first)
}

fn get_next_object_in_shape(w: &mut World, _c: ActionCall<'_>) -> R {
    w.objects.stats.shape_next_calls += 1;
    let Some(mut cursor) = w
        .script
        .as_deref_mut()
        .and_then(|s| s.frames.last_mut())
        .and_then(|f| f.iterators.shape.take())
    else {
        w.objects.stats.shape_next_without_first += 1;
        return Ok(entity_value(None));
    };
    let next = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.shape = Some(cursor);
    }
    Ok(next)
}

/// The objects `GetFirstObjectInArea(oArea, nObjectFilter)` lists: every
/// entity of the kinds in the filter but the dead (ADR-0012 amendment 38,
/// `AREA-DEAD-001`, provisional), in handle order, then (with
/// `OBJECT_TYPE_ITEM` in the filter) every item lying on the floor, in item
/// handle order. The order of the two groups is PROVISIONAL (the original's
/// is unknown). Area-of-effect objects are never listed: the core has none. The world holds one
/// area, so `OBJECT_INVALID` (the default: the caller's area), the area
/// object and a live entity (the area it stands in) all name it; anything
/// else (the module, a destroyed object) names no area.
fn area_members(w: &World, c: &ActionCall<'_>) -> Option<(Vec<EntityId>, Vec<ItemId>)> {
    let named = arg_object(c, 0);
    if named != ObjectId::INVALID {
        match objects::decode(named) {
            Some(ScriptObject::Area) => {}
            Some(ScriptObject::Entity(e)) if w.contains(e) => {}
            _ => return None,
        }
    }
    let bits = TypeBits::read(w);
    let filter = arg_int(c, 1);
    let entities = w
        .entities
        .iter()
        .filter(|(_, e)| bits.bit(e.kind) & filter != 0)
        // The death script of the last foe counts the hostile creatures left
        // and ends the battle at none: its own body is not one of them.
        .filter(|(id, _)| !w.is_dead(**id))
        .map(|(id, _)| *id)
        .collect();
    let items = if bits.item & filter != 0 {
        w.floor_item_positions()
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    } else {
        Vec::new()
    };
    Some((entities, items))
}

fn get_first_object_in_area(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.area_first_calls += 1;
    let Some((list, items)) = area_members(w, &c) else {
        w.objects.stats.area_unknown += 1;
        return Ok(entity_value(None));
    };
    w.objects.stats.area_objects += (list.len() + items.len()) as u64;
    let mut cursor = ObjectCursor {
        list,
        items,
        ..ObjectCursor::default()
    };
    let first = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.area = Some(cursor);
    }
    Ok(first)
}

fn get_next_object_in_area(w: &mut World, _c: ActionCall<'_>) -> R {
    w.objects.stats.area_next_calls += 1;
    let Some(mut cursor) = w
        .script
        .as_deref_mut()
        .and_then(|s| s.frames.last_mut())
        .and_then(|f| f.iterators.area.take())
    else {
        w.objects.stats.area_next_without_first += 1;
        return Ok(entity_value(None));
    };
    let next = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.area = Some(cursor);
    }
    Ok(next)
}

fn zone_occupants(w: &World, c: &ActionCall<'_>) -> Option<Vec<EntityId>> {
    let ScriptObject::Entity(zone) = objects::decode(arg_object(c, 0))? else {
        return None;
    };
    let kind = w.entities.get(&zone)?.kind;
    if !matches!(kind, EntityKind::Trigger | EntityKind::Encounter) {
        return None;
    }
    let creature = w.script_constant("OBJECT_TYPE_CREATURE", 1);
    let filter = arg_int(c, 1);
    let inside = w.script.as_ref()?.occupants.get(&zone)?;
    // Only creatures and the player occupy a zone.
    Some(if filter & creature != 0 {
        inside.iter().copied().collect()
    } else {
        Vec::new()
    })
}

fn get_first_in_persistent_object(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.resident_first_calls += 1;
    let Some(list) = zone_occupants(w, &c) else {
        w.objects.stats.resident_not_a_zone += 1;
        return Ok(entity_value(None));
    };
    let mut cursor = ObjectCursor {
        list,
        ..ObjectCursor::default()
    };
    let first = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.resident = Some(cursor);
    }
    Ok(first)
}

fn get_next_in_persistent_object(w: &mut World, _c: ActionCall<'_>) -> R {
    w.objects.stats.resident_next_calls += 1;
    let Some(mut cursor) = w
        .script
        .as_deref_mut()
        .and_then(|s| s.frames.last_mut())
        .and_then(|f| f.iterators.resident.take())
    else {
        w.objects.stats.resident_next_without_first += 1;
        return Ok(entity_value(None));
    };
    let next = advance(w, &mut cursor);
    if let Some(frame) = w.script.as_deref_mut().and_then(|s| s.frames.last_mut()) {
        frame.iterators.resident = Some(cursor);
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64, z: i64) -> Position {
        Position::new(x, y, z)
    }

    #[test]
    fn sphere_is_inclusive_and_three_dimensional() {
        let t = p(0, 0, 0);
        assert!(in_shape(Shape::Sphere, 1000, t, t, p(1000, 0, 0)));
        assert!(!in_shape(Shape::Sphere, 1000, t, t, p(1001, 0, 0)));
        assert!(in_shape(Shape::Sphere, 1000, t, t, p(570, 570, 570)));
        assert!(!in_shape(Shape::Sphere, 1000, t, t, p(570, 570, 900)));
        assert!(!in_shape(Shape::Sphere, -1, t, t, t));
    }

    #[test]
    fn cube_takes_half_a_side_on_each_axis() {
        let t = p(10, 10, 10);
        assert!(in_shape(Shape::Cube, 500, t, t, p(510, 510, 510)));
        assert!(!in_shape(Shape::Cube, 500, t, t, p(511, 10, 10)));
        assert!(!in_shape(Shape::Cube, 500, t, t, p(10, 10, 511)));
    }

    #[test]
    fn cylinder_is_a_capsule_free_segment_tube() {
        let origin = p(0, 0, 0);
        let target = p(10_000, 0, 0);
        assert!(in_shape(
            Shape::Cylinder,
            1000,
            target,
            origin,
            p(5000, 1000, 0)
        ));
        assert!(!in_shape(
            Shape::Cylinder,
            1000,
            target,
            origin,
            p(5000, 1001, 0)
        ));
        // Before the origin and past the target are outside.
        assert!(!in_shape(
            Shape::Cylinder,
            1000,
            target,
            origin,
            p(-1, 0, 0)
        ));
        assert!(!in_shape(
            Shape::Cylinder,
            1000,
            target,
            origin,
            p(10_001, 0, 0)
        ));
        // Height is ignored on the ground plane.
        assert!(in_shape(
            Shape::Cylinder,
            1000,
            target,
            origin,
            p(5000, 0, 9000)
        ));
    }

    #[test]
    fn cone_widens_from_the_apex_to_the_target() {
        let origin = p(0, 0, 0);
        let target = p(10_000, 0, 0);
        // Halfway the radius is half the widest radius.
        assert!(in_shape(
            Shape::Cone,
            2000,
            target,
            origin,
            p(5000, 1000, 0)
        ));
        assert!(!in_shape(
            Shape::Cone,
            2000,
            target,
            origin,
            p(5000, 1001, 0)
        ));
        assert!(in_shape(
            Shape::Cone,
            2000,
            target,
            origin,
            p(10_000, 2000, 0)
        ));
        assert!(in_shape(Shape::Cone, 2000, target, origin, p(0, 0, 0)));
        assert!(!in_shape(Shape::Cone, 2000, target, origin, p(0, 1, 0)));
    }

    #[test]
    fn a_zero_length_axis_is_a_disc() {
        let t = p(0, 0, 0);
        assert!(in_shape(Shape::Cylinder, 1000, t, t, p(700, 700, 5000)));
        assert!(!in_shape(Shape::Cone, 1000, t, t, p(800, 800, 0)));
    }
}
