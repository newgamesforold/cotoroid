# SPDX-License-Identifier: GPL-3.0-or-later
#
# What a click can hit, and the halo that says so. Presentation only.
#
# The click box. An entity is picked by a box around what it looks like now, not by
# a sphere at a fixed height: a lootable corpse lies on the floor and is clicked
# there, a door that swings open is clicked where the door is. `posed_box` takes the
# node that holds the entity (the model, a head, weapons on hooks, a name label,
# debug dots) and returns the box, in that node's own space, of the visible
# meshes as they are posed this frame:
#   - a skinned mesh (a creature's body) is boxed by the posed positions of the bones
#     its skin binds, grown by BODY_PAD for the body's thickness; the mesh's own
#     bounds are those of the rest pose and do not follow the animation
#   - any other mesh is boxed by its bounds carried through its current transform
#     (rigid parts on a bone sit under a BoneAttachment3D, so that is posed too)
# Emitter quads, sprites, particles, labels and the debug dots of entities that have
# a model do not count. An entity with no mesh of its own is boxed by its debug dot,
# if it shows one, and otherwise gives an empty box: the caller falls back to the
# old sphere. A box is never smaller than MIN_EXTENT on any axis, so a small thing
# stays clickable.
# `ray_box` and `hit_distance` are the slab test, in the holder's space, ranking in
# world distance whatever scale the holder or model carries.
#
# The halo. `set_halo` outlines the same meshes through `material_overlay`
# (shaders/pick_halo_mask.gdshader marks the object in the stencil buffer, then
# shaders/pick_halo.gdshader draws an inverted hull of constant pixel width outside
# it. The outline is depth-tested (never through walls): a wall, a door
# frame or a body in front hides it where it covers it; the band is pulled a little towards
# the camera so the floor or the surface the object stands against does not swallow it). A door glows instead (shaders/pick_halo_glow.gdshader): it sits inset
# in its frame, which would hide or cut its outline. A mesh that already has an
# overlay (an emitter quad) is left alone; turning the halo off puts back exactly
# what was there.
# An object that shows nothing of its own (an "invisible placeable": the escape pod of the Endar
# Spire, a sewer ladder, a crystal formation, the remains beside a corpse; the game's models for
# them hold only a hidden box of 0.15 to 0.8 m) has no mesh of its own to outline or click. One
# resolver, `shape`, says once what it is made of, and the halo, the click (`shape_boxes`), the
# name and the marker all read that answer:
#   - "body": an entity beside it that takes no click (a corpse), outlined like its own mesh
#   - "fixture": room meshes standing at its spot by strict rules (`fixture_meshes`), outlined.
#     A room mesh whose overlay the floor shadows hold (fx_shadow.gd, the meshes near the party)
#     is outlined through an invisible copy added under it (GLOW_COPY_NAME), so neither takes the
#     slot from the other
#   - "marker": when neither rule is sure, a ring that faces the camera, drawn through
#     everything, at the model's hook (MARKER_HOOKS) or MARKER_HEIGHT over its feet. This is
#     the original game's way for every object: a reticle over a point, nothing outlined.
# `tooling/pick-audit.sh` lists what every such object in every module resolves to.

extends RefCounted

## Padding around the bones of a skinned mesh, metres.
const BODY_PAD := 0.12
## The radius, metres, of the capsule round each bone of a skinned body (`body_hit_distance`).
const LIMB_RADIUS := 0.18
## The smallest a click box gets on any axis, metres.
const MIN_EXTENT := 0.3
## Group of the debug dots module.gd puts on entities without a model.
const MARKER_GROUP := "entity_markers"
## Name prefix of the emitter quads (scripts/emitters.gd).
const EMITTER_PREFIX := "ProjectileFx"
## On a mesh with a halo: what its overlay was ({"overlay": Material or null}).
const HALO_META := "cotoroid_pick_halo"
const HALO_SHADER_PATH := "res://shaders/pick_halo.gdshader"
const HALO_MASK_SHADER_PATH := "res://shaders/pick_halo_mask.gdshader"
const HALO_GLOW_SHADER_PATH := "res://shaders/pick_halo_glow.gdshader"
const HALO_COLOUR := Color(1.0, 0.85, 0.2)
const HALO_WIDTH_PX := 3.0
## The largest extent a room mesh may have on the ground plane to count as a fixture; a wall,
## floor or hull is wider and is never adopted.
const ADOPT_MAX_EXTENT := 3.5
## How close, metres on the ground plane, a fixture's footprint must come to the object; of those,
## only the ones within FIXTURE_BAND of the nearest are taken. A ladder's use point stands up to a
## metre in front of it (Taris lower city); a crystal formation's meshes stand over its point, so
## the band keeps the rock 0.8 m off it out.
const FIXTURE_REACH := 1.3
const FIXTURE_BAND := 0.5
## A fixture taller than FIXTURE_TALL counts only when no wider than FIXTURE_NARROW on the ground:
## a ladder up a shaft is a single mesh 9 m tall and 1.3 m wide (the Taris sewers); the cliff
## behind a crystal formation, 2.3 m wide and 4.5 m tall, is not the formation.
const FIXTURE_TALL := 3.0
const FIXTURE_NARROW := 1.5
## A fixture must overlap the band from FIXTURE_BELOW under its feet to FIXTURE_ABOVE over them.
const FIXTURE_BELOW := 1.0
const FIXTURE_ABOVE := 2.5
## A fixture lower than FLAT_HEIGHT and at least FLAT_SPAN across on both ground axes is floor (a
## paving slab beside the remains on Dantooine, a step), not the object.
const FLAT_HEIGHT := 0.5
const FLAT_SPAN := 1.0
## How far, metres on the ground plane, a body (an entity that takes no click itself, such as a
## corpse) may stand from an object with no mesh of its own and be taken as its geometry: the
## remains of a dead Mandalorian are an invisible use point half a metre from his body.
const ADOPT_BODY_RADIUS := 1.5
## A marker goes on the first of these model hooks the object has (the reference engines put
## their reticle on hooks; KotOR.js tries talkdummy, camerahook, lookathook, headhook, and a camera
## hook is no place for a marker), else MARKER_HEIGHT over its feet.
const MARKER_HOOKS := ["lookathook", "talkdummy", "headhook"]
const MARKER_HEIGHT := 0.5
## The name and marker of an adopted shape float over its top, but no higher than this over the
## object's feet (a ladder is 9 m tall).
const ANCHOR_MAX_HEIGHT := 2.2
## On a holder with no mesh of its own: its resolved `shape` (see `shape`).
const SHAPE_META := "cotoroid_pick_shape"
## The render layer of room meshes lit by the baked lights (fx_shadow.gd's LAYER_BAKED).
const LAYER_BAKED := 2
## Name of the copy of an adopted room mesh that carries its outline (see the top of the file).
const GLOW_COPY_NAME := "PickOutlineCopy"
## Name of the beacon node `set_halo` adds to an object that shows no mesh.
const BEACON_NAME := "PickBeacon"
## The beacon (the reticle over a point) has a size on the screen, not in the world: 64 px up to
## 5 units from the camera, then linearly down to RETICLE_FLOOR_PX (16 px for a placeable or a door,
## 32 px for a creature) at 30 units and beyond (a behaviour description of the original's overhead
## reticle, provisional; a unit is a metre). `reticle_px` is the rule; BEACON_SHADER repeats it.
const RETICLE_NEAR_UNITS := 5.0
const RETICLE_FAR_UNITS := 30.0
const RETICLE_NEAR_PX := 64.0
const RETICLE_FLOOR_PX := 16.0
const RETICLE_FLOOR_CREATURE_PX := 32.0
## The beacon is depth-tested like the outline (no halo through walls). It faces
## the camera and is pulled 0.8 m towards it along its own view ray (no change on screen), so it
## stays in front of the hidden box or the surface it marks but behind a wall.
const BEACON_SHADER := """shader_type spatial;
render_mode unshaded, cull_disabled, blend_mix;
uniform vec4 halo_color : source_color = vec4(1.0, 0.85, 0.2, 1.0);
instance uniform float floor_px = 16.0;
const float PULL_M = 0.8;
const float NEAR_UNITS = 5.0;
const float FAR_UNITS = 30.0;
const float NEAR_PX = 64.0;
void vertex() {
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	MODELVIEW_NORMAL_MATRIX = mat3(MODELVIEW_MATRIX);
	vec3 centre = (MODELVIEW_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	float dist = length(centre);
	float t = clamp((dist - NEAR_UNITS) / (FAR_UNITS - NEAR_UNITS), 0.0, 1.0);
	float px = mix(NEAR_PX, floor_px, t);
	// The quad is one unit wide: scale it to px pixels at its distance.
	float per_px = 2.0 * max(-centre.z, 0.05) / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	vec4 view = vec4(centre + vec3(VERTEX.xy * px * per_px, 0.0), 1.0);
	dist = length(view.xyz);
	if (dist > 1e-4) {
		view.xyz *= max(dist - PULL_M, 0.05) / dist;
	}
	POSITION = PROJECTION_MATRIX * view;
}
void fragment() {
	float r = length(UV - vec2(0.5)) * 2.0;
	float ring = smoothstep(0.72, 0.8, r) * (1.0 - smoothstep(0.9, 0.98, r));
	ALBEDO = halo_color.rgb;
	ALPHA = ring;
}
"""

static var _halo_material: ShaderMaterial = null
static var _glow_material: ShaderMaterial = null
static var _invisible_material: ShaderMaterial = null
static var _beacon_material: ShaderMaterial = null


# ---- which meshes ----

## The visible meshes under `holder` that make up the object: not emitter quads, and
## not the debug dots unless the object has nothing else (a dot is then its body). With
## `despite_culling`, the holder's own visibility and its parents' are not asked (room culling
## hides the holder of an entity in a room out of view; what it is made of does not change).
static func surface_meshes(holder: Node3D, despite_culling := false) -> Array[MeshInstance3D]:
	var real: Array[MeshInstance3D] = []
	var dots: Array[MeshInstance3D] = []
	for node in holder.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		if not (_shown_below(mi, holder) if despite_culling else mi.is_visible_in_tree()):
			continue
		if String(mi.name).begins_with(EMITTER_PREFIX) or mi.name == BEACON_NAME:
			continue
		if mi.is_in_group(MARKER_GROUP):
			dots.append(mi)
		else:
			real.append(mi)
	return real if not real.is_empty() else dots


# ---- the click box ----

## The box, in `holder`'s space, of what the object looks like now. Empty (size zero)
## when it shows nothing.
static func posed_box(holder: Node3D) -> AABB:
	var meshes := surface_meshes(holder)
	if meshes.is_empty():
		return AABB()
	var to_local := holder.global_transform.affine_inverse()
	var box := AABB()
	var any := false
	for mi in meshes:
		var part := _mesh_box(mi, to_local)
		box = part if not any else box.merge(part)
		any = true
	return with_min_extent(box)


## Where the ray first enters any of `boxes` (holder space), or -1.
static func hit_distance_any(holder: Node3D, boxes: Array[AABB], origin: Vector3, direction: Vector3) -> float:
	var best := -1.0
	for box in boxes:
		var t := hit_distance(holder, box, origin, direction)
		if t >= 0.0 and (best < 0.0 or t < best):
			best = t
	return best


## Where the ray (world `origin`, unit `direction`) first meets the body of `holder` itself,
## or -1: the capsules of LIMB_RADIUS round the bones of its skinned meshes (each bound bone to
## its bound parent), or, for a holder with no skinned mesh, each mesh's own box. The click
## box (`posed_box`) is one box round all of it, arms, weapon and padding; in a crowd those
## overlap, and a click in the margin of a nearer body would take one meant for the body
## under the pointer (module.gd `pick_entity` ranks body hits before box hits).
static func body_hit_distance(holder: Node3D, origin: Vector3, direction: Vector3) -> float:
	var meshes := surface_meshes(holder)
	var best := -1.0
	var skinned := false
	for mi in meshes:
		var skeleton := _skeleton_of(mi)
		if skeleton == null:
			continue
		skinned = true
		var t := _bones_hit(mi.skin, skeleton, origin, direction)
		if t >= 0.0 and (best < 0.0 or t < best):
			best = t
	var to_local := holder.global_transform.affine_inverse()
	for mi in meshes:
		# On a skinned body only a rigid head (hung on its `headhook`) is body as well; a
		# weapon on a hand hook is not.
		if skinned and (_skeleton_of(mi) != null or not _on_head_hook(mi, holder)):
			continue
		var t := hit_distance(holder, with_min_extent(_mesh_box(mi, to_local)), origin, direction)
		if t >= 0.0 and (best < 0.0 or t < best):
			best = t
	return best


# Whether `mi` hangs under a node named `headhook` (any case) below `holder`.
static func _on_head_hook(mi: Node, holder: Node) -> bool:
	var node := mi.get_parent()
	while node != null and node != holder:
		if String(node.name).to_lower() == "headhook":
			return true
		node = node.get_parent()
	return false


# Where the ray first enters a capsule round the bones `skin` binds, or -1.
static func _bones_hit(skin: Skin, skeleton: Skeleton3D, origin: Vector3, direction: Vector3) -> float:
	var world := skeleton.global_transform
	var bound := {}
	for k in skin.get_bind_count():
		var bone := skin.get_bind_bone(k)
		if bone < 0 or bone >= skeleton.get_bone_count():
			bone = skeleton.find_bone(skin.get_bind_name(k))
		if bone >= 0:
			bound[bone] = true
	var best := -1.0
	for bone in bound:
		var a: Vector3 = world * skeleton.get_bone_global_pose(bone).origin
		var parent := skeleton.get_bone_parent(bone)
		var b: Vector3 = world * skeleton.get_bone_global_pose(parent).origin if bound.has(parent) else a
		var t := ray_capsule(origin, direction, a, b, LIMB_RADIUS)
		if t >= 0.0 and (best < 0.0 or t < best):
			best = t
	return best


## Where the ray (`origin`, unit `direction`) enters the capsule of `radius` round the segment
## `a`-`b` (a sphere when they meet): 0 when it starts inside, -1 for a miss.
static func ray_capsule(origin: Vector3, direction: Vector3, a: Vector3, b: Vector3, radius: float) -> float:
	var best := _first_hit(-1.0, ray_sphere(origin, direction, a, radius))
	var seg := b - a
	var length := seg.length()
	if length < 1e-6:
		return best
	best = _first_hit(best, ray_sphere(origin, direction, b, radius))
	# The side: the ray and its start carried onto the plane across the axis.
	var axis := seg / length
	var m := origin - a
	var md := direction - axis * direction.dot(axis)
	var mm := m - axis * m.dot(axis)
	var qa := md.dot(md)
	if qa < 1e-9:
		return best
	var qb := mm.dot(md)
	var qc := mm.dot(mm) - radius * radius
	var disc := qb * qb - qa * qc
	if disc < 0.0:
		return best
	var t := (-qb - sqrt(disc)) / qa
	if t < 0.0:
		if qc > 0.0:
			return best
		t = 0.0
	var u := (origin + direction * t - a).dot(axis)
	if u >= 0.0 and u <= length:
		best = _first_hit(best, t)
	return best


## Where the ray (`origin`, unit `direction`) enters the sphere of `radius` at `centre`: 0 when
## it starts inside, -1 for a miss.
static func ray_sphere(origin: Vector3, direction: Vector3, centre: Vector3, radius: float) -> float:
	var m := origin - centre
	var qb := m.dot(direction)
	var qc := m.dot(m) - radius * radius
	if qc > 0.0 and qb > 0.0:
		return -1.0
	var disc := qb * qb - qc
	if disc < 0.0:
		return -1.0
	return maxf(-qb - sqrt(disc), 0.0)


# The nearer of two hit distances, -1 standing for a miss.
static func _first_hit(best: float, t: float) -> float:
	if t < 0.0:
		return best
	return t if best < 0.0 or t < best else best


## `box` grown about its centre to at least MIN_EXTENT on each axis.
static func with_min_extent(box: AABB) -> AABB:
	var centre := box.get_center()
	var size := box.size.max(Vector3(MIN_EXTENT, MIN_EXTENT, MIN_EXTENT))
	return AABB(centre - size * 0.5, size)


# The box of one mesh in holder space.
static func _mesh_box(mi: MeshInstance3D, to_local: Transform3D) -> AABB:
	var skeleton := _skeleton_of(mi)
	if skeleton != null:
		var points := _bound_bone_points(mi.skin, skeleton)
		if not points.is_empty():
			var low: Vector3 = to_local * points[0]
			var high := low
			for p in points:
				var q: Vector3 = to_local * p
				low = low.min(q)
				high = high.max(q)
			var pad := Vector3(BODY_PAD, BODY_PAD, BODY_PAD)
			return AABB(low - pad, high - low + pad * 2.0)
	return (to_local * mi.global_transform) * mi.get_aabb()


# The skeleton a skinned mesh follows, or null for a mesh that is not skinned.
static func _skeleton_of(mi: MeshInstance3D) -> Skeleton3D:
	if mi.skin == null:
		return null
	return mi.get_node_or_null(mi.skeleton) as Skeleton3D


# The posed world positions of the bones `skin` binds.
static func _bound_bone_points(skin: Skin, skeleton: Skeleton3D) -> PackedVector3Array:
	var out := PackedVector3Array()
	var world := skeleton.global_transform
	for k in skin.get_bind_count():
		var bone := skin.get_bind_bone(k)
		if bone < 0 or bone >= skeleton.get_bone_count():
			bone = skeleton.find_bone(skin.get_bind_name(k))
		if bone < 0:
			continue
		out.append(world * skeleton.get_bone_global_pose(bone).origin)
	return out


## Where the ray (`origin`, unit `direction`, in the same space as `box`) enters
## `box`: the distance along the ray, 0 when it starts inside, or -1 for a miss.
static func ray_box(origin: Vector3, direction: Vector3, box: AABB) -> float:
	var t_near := 0.0
	var t_far := INF
	for axis in 3:
		var o := origin[axis]
		var d := direction[axis]
		var low := box.position[axis]
		var high := low + box.size[axis]
		if absf(d) < 1e-9:
			if o < low or o > high:
				return -1.0
			continue
		var t1 := (low - o) / d
		var t2 := (high - o) / d
		if t1 > t2:
			var swap := t1
			t1 = t2
			t2 = swap
		t_near = maxf(t_near, t1)
		t_far = minf(t_far, t2)
		if t_near > t_far:
			return -1.0
	return t_near


## The world ray (`origin`, unit `direction`) against `box` of `holder` (as
## `posed_box` returned it): the distance from `origin` in the world, or -1 for a
## miss. The ray is carried into the holder's space with the direction left
## un-normalised, so the parameter along it is the same in both spaces and a scaled
## holder ranks right.
static func hit_distance(holder: Node3D, box: AABB, origin: Vector3, direction: Vector3) -> float:
	var inverse := holder.global_transform.affine_inverse()
	return ray_box(inverse * origin, inverse.basis * direction, box)


# ---- the halo ----

## The shared halo material: the stencil mask, with the outline as its next pass. The
## outline draws after every mask of the object (its render priority is higher), so
## a head or weapon in front of the body does not cut the body's outline.
static func halo_material() -> ShaderMaterial:
	if _halo_material == null:
		var outline := ShaderMaterial.new()
		outline.shader = load(HALO_SHADER_PATH)
		outline.set_shader_parameter("halo_color", HALO_COLOUR)
		outline.set_shader_parameter("width_px", HALO_WIDTH_PX)
		outline.render_priority = 1
		var material := ShaderMaterial.new()
		material.shader = load(HALO_MASK_SHADER_PATH)
		material.render_priority = 0
		material.next_pass = outline
		_halo_material = material
	return _halo_material


## The shared door glow (shaders/pick_halo_glow.gdshader).
static func glow_material() -> ShaderMaterial:
	if _glow_material == null:
		var material := ShaderMaterial.new()
		material.shader = load(HALO_GLOW_SHADER_PATH)
		material.set_shader_parameter("halo_color", HALO_COLOUR)
		# After the door's own surfaces: a door whose texture has an alpha channel is drawn in the
		# blended pass too, and a glow sorted before its panel was covered by it.
		material.render_priority = 1
		_glow_material = material
	return _glow_material


## The base of an outline copy (`_put_outline_copy`): draws nothing, so only its overlay (the
## outline, depth-tested like every other) shows.
static func invisible_material() -> ShaderMaterial:
	if _invisible_material == null:
		var shader := Shader.new()
		shader.code = "shader_type spatial;
render_mode unshaded, depth_draw_never, cull_disabled, shadows_disabled;
void fragment() { ALPHA = 0.0; }
"
		_invisible_material = ShaderMaterial.new()
		_invisible_material.shader = shader
	return _invisible_material



## The texture whose alpha says where a surface drawn with `material` shows, when it is see-through
## (blended or cut out), else null: a plain material's alpha, a built surface material's (scripts/
## surface_materials.gd) `albedo_tex` when its shader blends or cuts.
static func see_through_texture(material: Material) -> Texture2D:
	if material is BaseMaterial3D:
		var base := material as BaseMaterial3D
		if base.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
			return base.albedo_texture
		return null
	if material is ShaderMaterial:
		var sm := material as ShaderMaterial
		if sm.shader == null:
			return null
		var code := sm.shader.code
		# ALPHA_IS_MASK: the texture's alpha is an env or bump mask, not opacity (a crystal formation
		# drawn whole at its node alpha, surface_materials.gd): not see-through by its texture.
		if code.contains("#define ALPHA_IS_MASK"):
			return null
		if code.contains("#define ALPHA_BLEND") or code.contains("#define ALPHA_SCISSOR"):
			return sm.get_shader_parameter("albedo_tex") as Texture2D
	return null


## Whether `mi` carries the halo.
static func has_halo(mi: MeshInstance3D) -> bool:
	return mi.has_meta(HALO_META)


## Turns the halo of `holder` on or off. On is idempotent and may be repeated every
## frame (a mesh that appeared since gets its outline); off restores every mesh to
## the overlay it had before, hidden ones included. `glow` lights the surface instead
## of outlining it (a door, whose edges its frame hides).
static func set_halo(holder: Node3D, on: bool, glow := false, beacon_radius := 0.6, beacon_height := 0.5, rooms: Node3D = null, bodies: Array = [], reticle_floor_px := RETICLE_FLOOR_PX) -> void:
	if holder == null or not is_instance_valid(holder):
		return
	if on:
		var s := shape(holder, rooms, bodies)
		var kind := String(s["kind"])
		_set_beacon(holder, kind == "marker", reticle_floor_px, s["anchor"])
		if kind == "own":
			for mi in surface_meshes(holder):
				_put_halo(mi, glow)
		for mi in s["meshes"]:
			if not is_instance_valid(mi):
				continue
			# Adopted meshes are outlined like meshes of its own (a glow under a translucent crystal
			# did not show, and a gold wash over a bright desk was a solid gold block). A room mesh
			# whose overlay something else holds (the floor shadows near the party) is outlined
			# through an invisible copy, so neither loses the slot.
			if kind == "fixture" and (mi as MeshInstance3D).material_overlay != null:
				_put_outline_copy(mi)
			else:
				_put_halo(mi, glow)
		return
	_set_beacon(holder, false, reticle_floor_px, Vector3.ZERO)
	var marked: Array = holder.find_children("*", "MeshInstance3D", true, false)
	if holder.has_meta(SHAPE_META):
		marked.append_array(holder.get_meta(SHAPE_META)["meshes"])
	for node in marked:
		var mi := node as MeshInstance3D
		if mi == null or not is_instance_valid(mi) or not mi.has_meta(HALO_META):
			continue
		var prior: Dictionary = mi.get_meta(HALO_META)
		if prior.has("copy"):
			var copy: Variant = prior["copy"]
			if is_instance_valid(copy):
				(copy as Node).get_parent().remove_child(copy)
				(copy as Node).queue_free()
		else:
			mi.material_overlay = prior["overlay"]
		mi.remove_meta(HALO_META)


# The halo on one mesh: skipped when it has one or an overlay of something else.
static func _put_halo(mi: MeshInstance3D, glow: bool, material: Material = null) -> void:
	if mi.has_meta(HALO_META) or mi.material_overlay != null:
		return
	mi.set_meta(HALO_META, {"overlay": mi.material_overlay})
	mi.set_instance_shader_parameter("halo_centre", mi.get_aabb().get_center())
	mi.material_overlay = material if material != null else (glow_material() if glow else halo_material())


# The outline on one adopted room mesh whose overlay something else holds (the floor shadows): a
# copy of it, under it, drawn invisibly (`invisible_material`) with the outline as its overlay. The
# mesh's own overlay is not touched. The copy leaves out the baked-light layer, which is how the
# floor shadows find room meshes.
static func _put_outline_copy(mi: MeshInstance3D) -> void:
	if mi.has_meta(HALO_META):
		return
	var copy := MeshInstance3D.new()
	copy.name = GLOW_COPY_NAME
	copy.mesh = mi.mesh
	copy.skeleton = NodePath()
	copy.material_override = invisible_material()
	copy.material_overlay = halo_material()
	copy.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var layers := mi.layers & ~LAYER_BAKED
	copy.layers = layers if layers != 0 else 1
	copy.set_instance_shader_parameter("halo_centre", mi.get_aabb().get_center())
	mi.add_child(copy)
	mi.set_meta(HALO_META, {"copy": copy})

## What an object is made of, for its halo, its click, its name and its marker: the one answer
## every caller reads (see the top of the file). A Dictionary:
##   `kind`    "own" (it shows meshes of its own), "body" (an entity beside it that takes no click),
##             "fixture" (room fixtures standing at its spot) or "marker" (none of these)
##   `meshes`  the adopted meshes (empty for "own" and "marker")
##   `anchor`  holder space: where its name and marker go (for "own": Vector3.ZERO, unused)
## An object with meshes of its own is asked again every call (a weapon or head may appear); one
## without is resolved once and kept on the holder (SHAPE_META), so the rules run once per object.
static func shape(holder: Node3D, rooms: Node3D = null, bodies: Array = []) -> Dictionary:
	if not surface_meshes(holder, true).is_empty():
		return {"kind": "own", "meshes": [] as Array[MeshInstance3D], "anchor": Vector3.ZERO}
	if holder.has_meta(SHAPE_META):
		return holder.get_meta(SHAPE_META)
	var s := resolve_shape(holder, rooms, bodies)
	holder.set_meta(SHAPE_META, s)
	return s


## The rules behind `shape` for an object with no mesh of its own, in order:
##   1. a body: the nearest of `bodies` (entities that take no click: a corpse, an inert placeable)
##      within ADOPT_BODY_RADIUS on the ground plane that shows meshes (the remains of a dead
##      Mandalorian are an invisible use point half a metre from his body)
##   2. fixtures: the room meshes standing at its spot (`fixture_meshes`)
##   3. a marker at the model's own hook (MARKER_HOOKS), else MARKER_HEIGHT above its feet: the
##      original game's way for every object (a reticle over a point; it outlines nothing)
static func resolve_shape(holder: Node3D, rooms: Node3D, bodies: Array = []) -> Dictionary:
	var at := holder.global_position
	var meshes: Array[MeshInstance3D] = []
	var kind := "marker"
	var body_gap := INF
	for b in bodies:
		var body := b as Node3D
		if body == null or not is_instance_valid(body) or body == holder:
			continue
		var gap := Vector2(body.global_position.x - at.x, body.global_position.z - at.z).length()
		if gap > ADOPT_BODY_RADIUS or gap >= body_gap:
			continue
		var found := surface_meshes(body, true)
		if not found.is_empty():
			meshes = found
			body_gap = gap
			kind = "body"
	if meshes.is_empty():
		meshes = fixture_meshes(holder, rooms)
		if not meshes.is_empty():
			kind = "fixture"
	var anchor := Vector3(0.0, MARKER_HEIGHT, 0.0)
	if kind == "marker":
		for hook_name in MARKER_HOOKS:
			var hook := holder.find_child(hook_name, true, false) as Node3D
			if hook != null:
				anchor = holder.to_local(hook.global_position)
				break
	else:
		# Over the middle of what it adopted, at its top but no higher than a name above a head.
		var to_local := holder.global_transform.affine_inverse()
		var box := _mesh_box(meshes[0], to_local)
		for k in range(1, meshes.size()):
			box = box.merge(_mesh_box(meshes[k], to_local))
		var centre := box.get_center()
		anchor = Vector3(centre.x, minf(box.end.y, ANCHOR_MAX_HEIGHT), centre.z)
	return {"kind": kind, "meshes": meshes, "anchor": anchor}


## The room fixtures that stand at the spot of an object with no mesh of its own: the visible
## meshes under `rooms` (never an outline copy) whose footprint comes within FIXTURE_REACH of its
## position on the ground plane (y is up), and of those within FIXTURE_BAND of the nearest, that
## are no wider than ADOPT_MAX_EXTENT on the ground,
## no taller than FIXTURE_TALL unless no wider than FIXTURE_NARROW (a ladder up a shaft counts, a
## cliff behind a crystal does not), that overlap the band from FIXTURE_BELOW under its feet to
## FIXTURE_ABOVE over them, that are not flat and wide (FLAT_HEIGHT, FLAT_SPAN: floor), and that are not see-through all over (the sheet of flecks floating over a crystal
## formation, a card of moss). Empty without `rooms`, or when none qualifies.
static func fixture_meshes(holder: Node3D, rooms: Node3D) -> Array[MeshInstance3D]:
	var out: Array[MeshInstance3D] = []
	if rooms == null or not is_instance_valid(rooms):
		return out
	var at := holder.global_position
	var gaps: Array[float] = []
	var nearest := INF
	for node in rooms.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi == null or mi.mesh == null or not _shown_in_room(mi, rooms) or mi.name == GLOW_COPY_NAME:
			continue
		var box := mi.global_transform * mi.get_aabb()
		var ground := maxf(box.size.x, box.size.z)
		if ground > ADOPT_MAX_EXTENT:
			continue
		if box.size.y > FIXTURE_TALL and ground > FIXTURE_NARROW:
			continue
		if box.position.y > at.y + FIXTURE_ABOVE or box.end.y < at.y - FIXTURE_BELOW:
			continue
		if box.size.y < FLAT_HEIGHT and minf(box.size.x, box.size.z) >= FLAT_SPAN:
			continue
		var gap := footprint_gap(box, at)
		if gap > FIXTURE_REACH:
			continue
		if _see_through_all_over(mi):
			continue
		out.append(mi)
		gaps.append(gap)
		nearest = minf(nearest, gap)
	var kept: Array[MeshInstance3D] = []
	for k in out.size():
		if gaps[k] <= nearest + FIXTURE_BAND:
			kept.append(out[k])
	return kept


## The click boxes, in `holder`'s space, of an object with no mesh of its own: one per mesh of
## its shape (a body beside it, or the fixtures at its spot), so the click lands on what lights up.
## One per mesh, not their union: a union of a crystal formation's fixtures would take the clicks
## meant for the next formation. Empty for a marker (the caller tests its sphere at the anchor).
static func shape_boxes(holder: Node3D, s: Dictionary) -> Array[AABB]:
	var out: Array[AABB] = []
	var to_local := holder.global_transform.affine_inverse()
	for mi in s.get("meshes", []):
		if not is_instance_valid(mi) or not (mi as MeshInstance3D).is_visible_in_tree():
			continue
		out.append(with_min_extent(_mesh_box(mi, to_local)))
	return out


# Whether every surface of `mi` is see-through (blended or cut out).
static func _see_through_all_over(mi: MeshInstance3D) -> bool:
	var count := mi.mesh.get_surface_count()
	if count == 0:
		return false
	for s in count:
		if see_through_texture(mi.get_active_material(s)) == null:
			return false
	return true


## How far `at` is from `box` on the ground plane (y is up): 0 when it stands over or under it.
static func footprint_gap(box: AABB, at: Vector3) -> float:
	var dx := maxf(0.0, maxf(box.position.x - at.x, at.x - box.end.x))
	var dz := maxf(0.0, maxf(box.position.z - at.z, at.z - box.end.z))
	return Vector2(dx, dz).length()


## The size in pixels of the reticle `distance` units from the camera: RETICLE_NEAR_PX up to
## RETICLE_NEAR_UNITS, then linearly down to `floor_px` at RETICLE_FAR_UNITS and beyond.
static func reticle_px(distance: float, floor_px := RETICLE_FLOOR_PX) -> float:
	var t := clampf((distance - RETICLE_NEAR_UNITS) / (RETICLE_FAR_UNITS - RETICLE_NEAR_UNITS), 0.0, 1.0)
	return lerpf(RETICLE_NEAR_PX, floor_px, t)


## Whether `holder` carries the beacon (see the top of the file).
static func has_beacon(holder: Node3D) -> bool:
	return holder != null and is_instance_valid(holder) and holder.get_node_or_null(NodePath(BEACON_NAME)) != null


# Adds (`want`) or removes the camera-facing ring on `holder`, at `at` (holder space: the anchor of
# its shape).
static func _set_beacon(holder: Node3D, want: bool, floor_px: float, at: Vector3) -> void:
	var existing := holder.get_node_or_null(NodePath(BEACON_NAME))
	if not want:
		if existing != null:
			holder.remove_child(existing)
			existing.queue_free()
		return
	if existing != null:
		return
	if _beacon_material == null:
		var shader := Shader.new()
		shader.code = BEACON_SHADER
		_beacon_material = ShaderMaterial.new()
		_beacon_material.shader = shader
		_beacon_material.set_shader_parameter("halo_color", HALO_COLOUR)
		_beacon_material.render_priority = 2
	var quad := QuadMesh.new()
	# One unit wide: the shader sizes it in pixels (`reticle_px`).
	quad.size = Vector2(1.0, 1.0)
	var mi := MeshInstance3D.new()
	mi.name = BEACON_NAME
	mi.mesh = quad
	mi.material_override = _beacon_material
	mi.position = at
	mi.set_instance_shader_parameter("floor_px", floor_px)
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	holder.add_child(mi)


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_halo_material = null
	_glow_material = null
	_invisible_material = null
	_beacon_material = null


# Whether `mi` is shown within its room: every node from it up to the room is visible, the room
# itself not asked (room culling hides whole rooms out of view, room_culling.gd, and an object's
# shape is resolved once, perhaps while its room is culled).
static func _shown_in_room(mi: Node3D, rooms: Node3D) -> bool:
	var node: Node = mi
	while node != null and node != rooms:
		if node.get_parent() == rooms:
			return true
		if node is Node3D and not (node as Node3D).visible:
			return false
		node = node.get_parent()
	return node == rooms


# Whether every node from `mi` up to `holder` (not `holder` itself) is visible.
static func _shown_below(mi: Node3D, holder: Node3D) -> bool:
	var node: Node = mi
	while node != null and node != holder:
		if node is Node3D and not (node as Node3D).visible:
			return false
		node = node.get_parent()
	return node == holder
