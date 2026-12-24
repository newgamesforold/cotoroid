# SPDX-License-Identifier: GPL-3.0-or-later
#
# Shadows of the actors under the modern effects tiers (scripts/modern_fx.gd). Owned by
# area_lighting.gd, which calls `update` each frame with the actor nodes it already has
# (the creatures and the player, as scripts/lightmap_probes.gd finds them).
#
#   tier 2+  a soft contact shadow under each of the nearest MAX_BLOBS actors: a pooled box
#            drawn by shaders/fx_shadow_blob.gdshader, which projects a soft dark disc onto
#            whatever upward surface is inside the box. The boxes are children of this node, not
#            of the actors, so the hover outline, the click box and the fades (which walk an
#            actor's meshes) never see one; each frame moves them to their actors, and each
#            reselect hands the pool to the actors nearest the camera. (Not a Decal: see the
#            shader's header.)
#   tier 3+  a real shadow on top: a DirectionalLight3D that shines from the area's own shadow light (the
#            sun outdoors, the nearest lamp the content marks as casting shadows indoors; area_lighting.gd
#            `shadow_lamp`), or along the actors' fill light where there is none, whose shadow map holds only
#            the actors (shadow_caster_mask), and an overlay on the room meshes near an actor
#            (shaders/fx_shadow_cast.gdshader) that turns that shadow into darkening. The overlay is
#            needed because a room's light is baked emission, which a shadow cannot darken. The
#            light lights nothing itself (its cull mask is the rooms' layer, and the overlay is
#            black). The contact blob stays, smaller and fainter, as the soft part under the feet: at its
#            full size it hid the real shadow of a high sun.
#
# Presentation only. Tier 0 and 1 have none.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const BLOB_SHADER_PATH := "res://shaders/fx_shadow_blob.gdshader"
const MAX_BLOBS := 8
## The lowest tier with the real shadow. It costs about 0.15 ms of GPU a frame at 1080p on a fast card, but over
## 4 ms on an integrated one, so the levels meant for those (fast and below) keep the contact shadow alone.
const REAL_TIER := MODERN_FX.FULL
const CAST_SHADER_PATH := "res://shaders/fx_shadow_cast.gdshader"
const LAYER_ACTORS := 1
const LAYER_BAKED := 2
## The layer bit the real shadow's map is drawn from (shadow_caster_mask), given to the near actors'
## meshes and to nothing else. LAYER_ACTORS will not do: every unlightmapped mesh is on it, the
## placeables, the doors and unlightmapped room surfaces too, so overhead banners and a blended
## floor grate shadowed the room in large patches, and since only the meshes near an actor carry
## the overlay that shows it, whole floor segments went dark and light as the party shuffled or the
## camera's nearest actors changed (Czerka office, m17ae_00a). No light,
## camera or probe selects on this bit, so it changes nothing else.
const LAYER_SHADOW_CASTER := 1 << 19
## The real shadow: actors that take part, how far beyond an actor's box a room mesh still gets the
## overlay, how many meshes are looked at each frame, and the shadow map's reach.
const MAX_REAL := 6
const REAL_REACH := 4.0
const MESHES_PER_FRAME := 150
## Nothing farther than this from the camera casts a shadow, and only the visible actors do (a behaviour
## description of the original, provisional; a unit is a metre).
const CASTER_UNITS := 35.0
const SHADOW_DISTANCE := CASTER_UNITS
## The shadow light adds no light to the rooms: its energy is only enough for it to count as a light.
const LIGHT_ENERGY := 0.002
## The lowest the shadow's light stands, degrees: a lamp level with an actor would draw its shadow across the room.
const MIN_ELEVATION := 25.0
## How fast the shadow goes when its light changes, and comes back from the new one (per second), and how fast
## its direction follows a lamp the actors walk past.
const LAMP_FADE := 4.0
const TURN_RATE := 6.0
## How dark the real shadow gets.
const CAST_STRENGTH := 0.8
## Actors farther than this from the camera get no blob.
const MAX_DISTANCE := CASTER_UNITS
const RESELECT_SECONDS := 0.2
## The box: width of the disc and the volume's height, metres.
const BLOB_SIZE := 1.8
const BLOB_HEIGHT := 1.0
const BLOB_CENTRE := 0.35
const BLOB_STRENGTH := 0.7
## The same beside a real shadow (REAL_TIER and up).
const BLOB_SIZE_REAL := 1.1
const BLOB_STRENGTH_REAL := 0.45
const META := &"cotoroid_shadow_blob"

var stats := {"blobs": 0, "assigned": 0, "real_meshes": 0}
var _camera: Camera3D
var _material: ShaderMaterial
var _pool: Array = []
# Box instance id -> the actor it follows.
var _hosts := {}
var _timer := 0.0
var _version := -1
var _host: Node
var _light: DirectionalLight3D
var _cast: ShaderMaterial
var _meshes: Array = []
var _overlaid := {}
var _near_positions: Array = []
var _cursor := 0
var _room_key := 0
var _scan_timer := 0.0
# The light the real shadow is drawn from now (an instance id, 0 for the fill light), how much of the shadow
# shows, and the direction its light shines.
var _lamp_id := 0
var _lamp_fade := 0.0
var _shine := Vector3.ZERO


func setup(camera: Camera3D, host: Node = null) -> void:
	_camera = camera
	_host = host


func reset() -> void:
	_end_real()
	_meshes.clear()
	_room_key = 0
	for blob in _pool:
		if is_instance_valid(blob):
			blob.queue_free()
	_pool.clear()
	stats.blobs = 0
	stats.assigned = 0


## Where the real shadow is wanted: the actor nearest the camera, or null when there is none.
func focus() -> Variant:
	return null if _near_positions.is_empty() else _near_positions[0]


## `actors` are the Node3Ds whose origin is at the feet; `lamp` is the area's shadow light the real shadow
## comes from, and `fill` the actors' fill light, whose direction it takes where there is no `lamp`.
func update(delta: float, actors: Array, fill: Node3D = null, lamp: Node3D = null) -> void:
	if _camera == null or not is_inside_tree():
		return
	if MODERN_FX.version != _version:
		_version = MODERN_FX.version
		_timer = 0.0
		if not MODERN_FX.at_least(MODERN_FX.FAST):
			_release()
		if not MODERN_FX.at_least(REAL_TIER):
			_end_real()
		_size_blobs()
	if not MODERN_FX.at_least(MODERN_FX.FAST):
		return
	_timer -= delta
	if _timer <= 0.0:
		_timer = RESELECT_SECONDS
		_assign(actors)
		if MODERN_FX.at_least(REAL_TIER):
			_pick_near(actors)
	_follow()
	if MODERN_FX.at_least(REAL_TIER):
		_update_real(delta, fill, lamp)
	elif _light != null:
		_end_real()


func _blob_material() -> ShaderMaterial:
	if _material == null:
		_material = ShaderMaterial.new()
		_material.shader = load(BLOB_SHADER_PATH)
		_material.set_shader_parameter("box_height", BLOB_HEIGHT)
		_material.set_shader_parameter("centre_height", BLOB_CENTRE)
	return _material


# The blobs' size and strength: smaller and fainter beside a real shadow.
func _size_blobs() -> void:
	var real := MODERN_FX.at_least(REAL_TIER)
	var width := BLOB_SIZE_REAL if real else BLOB_SIZE
	_blob_material().set_shader_parameter("strength", BLOB_STRENGTH_REAL if real else BLOB_STRENGTH)
	for blob in _pool:
		if is_instance_valid(blob):
			blob.scale = Vector3(width, BLOB_HEIGHT, width)


func _release() -> void:
	for blob in _pool:
		if is_instance_valid(blob) and blob.get_parent() != null:
			blob.get_parent().remove_child(blob)
	_hosts.clear()
	stats.assigned = 0


## Whether `actor` has a contact shadow now.
func has_blob(actor: Node3D) -> bool:
	return _hosts.values().has(actor)


# Puts each box under its actor's feet; a box whose actor went or is hidden does not show.
func _follow() -> void:
	for blob in _pool:
		if not is_instance_valid(blob) or blob.get_parent() == null:
			continue
		var actor: Variant = _hosts.get(blob.get_instance_id())
		# An actor out of the tree (a module change is tearing the scene down) has no global
		# position, and is_visible_in_tree() alone does not say so.
		var showing: bool = is_instance_valid(actor) and (actor as Node3D).is_inside_tree() and (actor as Node3D).is_visible_in_tree()
		blob.visible = showing
		if showing:
			blob.global_position = (actor as Node3D).global_position + Vector3(0.0, BLOB_CENTRE, 0.0)


# Hands the pool to the nearest actors, keeping the ones that already have one.
func _assign(actors: Array) -> void:
	var eye := _camera.global_position
	var near: Array = []
	for found in actors:
		var actor := found as Node3D
		if actor == null or not is_instance_valid(actor) or not actor.is_inside_tree() or not actor.is_visible_in_tree():
			continue
		var d2 := actor.global_position.distance_squared_to(eye)
		if d2 <= MAX_DISTANCE * MAX_DISTANCE:
			near.append([d2, actor])
	near.sort_custom(func(a, b): return a[0] < b[0])
	var wanted := {}
	for i in mini(MAX_BLOBS, near.size()):
		wanted[near[i][1].get_instance_id()] = near[i][1]
	# Free the blobs of actors that are no longer wanted.
	var free: Array = []
	var taken := {}
	for blob in _pool:
		if not is_instance_valid(blob):
			continue
		var host: Variant = _hosts.get(blob.get_instance_id())
		if blob.get_parent() != null and is_instance_valid(host) and wanted.has((host as Node).get_instance_id()):
			taken[(host as Node).get_instance_id()] = true
		else:
			if blob.get_parent() != null:
				blob.get_parent().remove_child(blob)
			_hosts.erase(blob.get_instance_id())
			free.append(blob)
	_pool = _pool.filter(func(b): return is_instance_valid(b))
	for id in wanted:
		if taken.has(id):
			continue
		var blob: MeshInstance3D = free.pop_back() if not free.is_empty() else _new_blob()
		add_child(blob)
		_hosts[blob.get_instance_id()] = wanted[id]
	stats.blobs = _pool.size()
	stats.assigned = wanted.size()


func _new_blob() -> MeshInstance3D:
	var box := BoxMesh.new()
	box.size = Vector3.ONE
	var blob := MeshInstance3D.new()
	blob.name = "ContactShadow"
	blob.mesh = box
	var width := BLOB_SIZE_REAL if MODERN_FX.at_least(REAL_TIER) else BLOB_SIZE
	blob.scale = Vector3(width, BLOB_HEIGHT, width)
	blob.material_override = _blob_material()
	blob.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	blob.set_meta(META, true)
	_pool.append(blob)
	return blob


# ---- the real shadow (REAL_TIER and up) ----

# The positions of the nearest actors, for the overlay's reach.
func _pick_near(actors: Array) -> void:
	var eye := _camera.global_position
	var near: Array = []
	for found in actors:
		var actor := found as Node3D
		if actor == null or not is_instance_valid(actor) or not actor.is_inside_tree() or not actor.is_visible_in_tree():
			continue
		var d2 := actor.global_position.distance_squared_to(eye)
		if d2 > CASTER_UNITS * CASTER_UNITS:
			continue
		near.append([d2, actor.global_position, actor])
	near.sort_custom(func(a, b): return a[0] < b[0])
	_near_positions.clear()
	for i in mini(MAX_REAL, near.size()):
		_near_positions.append(near[i][1])
		# Each reselect, so gear put on since and an actor newly among the nearest cast too.
		_mark_caster(near[i][2])


# Puts `actor`'s meshes on the shadow caster layer (LAYER_SHADOW_CASTER).
static func _mark_caster(actor: Node3D) -> void:
	var own := actor as GeometryInstance3D
	if own != null:
		own.layers |= LAYER_SHADOW_CASTER
	for found in actor.find_children("*", "GeometryInstance3D", true, false):
		var g := found as GeometryInstance3D
		if g.cast_shadow != GeometryInstance3D.SHADOW_CASTING_SETTING_OFF:
			g.layers |= LAYER_SHADOW_CASTER


## The direction light shines from `from` onto `at`, no lower than MIN_ELEVATION. Pure.
static func shine_from(from: Vector3, at: Vector3) -> Vector3:
	var d := at - from
	var flat := Vector2(d.x, d.z)
	var drop := maxf(-d.y, flat.length() * tan(deg_to_rad(MIN_ELEVATION)))
	return Vector3(d.x, -drop, d.z).normalized() if drop > 0.001 else Vector3.DOWN


# Points the shadow's light: from `lamp` onto the nearest actor, or as `fill` shines. The shadow of one light
# goes before the next one's comes, so it never jumps.
func _aim(delta: float, fill: Node3D, lamp: Node3D) -> void:
	var wanted := _shine
	if lamp != null and not _near_positions.is_empty():
		wanted = shine_from(lamp.global_position, _near_positions[0])
	elif lamp == null and fill != null:
		wanted = -fill.global_transform.basis.z
	var id := 0 if lamp == null else lamp.get_instance_id()
	if _shine == Vector3.ZERO:
		_lamp_id = id
		_lamp_fade = 1.0
		_shine = wanted
	elif id != _lamp_id:
		_lamp_fade = maxf(0.0, _lamp_fade - LAMP_FADE * delta)
		if _lamp_fade == 0.0:
			_lamp_id = id
			_shine = wanted
	else:
		_lamp_fade = minf(1.0, _lamp_fade + LAMP_FADE * delta)
		if _shine.distance_squared_to(wanted) > 1.0e-6:
			_shine = _shine.lerp(wanted, minf(1.0, TURN_RATE * delta)).normalized()
	_cast.set_shader_parameter("strength", CAST_STRENGTH * _lamp_fade)
	if _shine == Vector3.ZERO:
		return
	var up := Vector3.UP if absf(_shine.y) < 0.99 else Vector3.BACK
	_light.global_basis = Basis.looking_at(_shine, up)


func _update_real(delta: float, fill: Node3D, lamp: Node3D) -> void:
	if _light == null:
		_light = DirectionalLight3D.new()
		_light.name = "ActorShadow"
		_light.light_cull_mask = LAYER_BAKED
		_light.shadow_caster_mask = LAYER_SHADOW_CASTER
		_light.shadow_enabled = true
		_light.light_specular = 0.0
		_light.light_energy = LIGHT_ENERGY
		_light.light_bake_mode = Light3D.BAKE_DISABLED
		# Two maps, the nearer one for the party around the camera: in one map over the whole reach a leg is
		# a few texels wide.
		_light.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
		_light.directional_shadow_split_1 = 0.3
		_light.directional_shadow_blend_splits = true
		_light.directional_shadow_max_distance = SHADOW_DISTANCE
		_light.shadow_blur = 1.0
		# No bias: what casts into the map (actors) never shows it (rooms), so nothing can shadow itself, and
		# a bias takes the shadow off the feet.
		_light.shadow_bias = 0.0
		_light.shadow_normal_bias = 0.0
		add_child(_light)
		_cast = ShaderMaterial.new()
		_cast.shader = load(CAST_SHADER_PATH)
	_aim(delta, fill, lamp)
	_scan_timer -= delta
	if _scan_timer <= 0.0:
		_scan_timer = 1.0
		_scan_rooms()
	_cursor = _overlay_slice(_cursor)


func _end_real() -> void:
	if _light != null:
		remove_child(_light)
		_light.queue_free()
		_light = null
	for id in _overlaid:
		var held: Variant = _overlaid[id]
		if is_instance_valid(held):
			(held as MeshInstance3D).material_overlay = null
	_overlaid.clear()
	_cast = null
	_shine = Vector3.ZERO
	_lamp_id = 0
	stats.real_meshes = 0


# The room meshes that take a shadow (lit by the rooms' layer), with their boxes in world space;
# looked for again when the set of rooms changes.
func _scan_rooms() -> void:
	if _host == null:
		return
	var key := 0
	var rooms: Array = []
	for child in _host.get_children():
		var group := child as Node3D
		if group != null and String(group.name).begins_with("Rooms") and not group.is_queued_for_deletion():
			for room in group.get_children():
				rooms.append(room)
				key += room.get_instance_id()
	if key == _room_key:
		return
	_room_key = key
	_overlaid.clear()
	_meshes.clear()
	for room in rooms:
		for found in room.find_children("*", "MeshInstance3D", true, false):
			var mi := found as MeshInstance3D
			if mi != null and mi.mesh != null and (mi.layers & LAYER_BAKED) != 0 and mi.is_inside_tree():
				_meshes.append([mi, mi.global_transform * mi.mesh.get_aabb()])
	_cursor = 0


# Looks at the next MESHES_PER_FRAME meshes: one within REAL_REACH of a near actor gets the overlay,
# the others lose it. Returns the next cursor.
func _overlay_slice(from: int) -> int:
	var count := _meshes.size()
	if count == 0:
		return 0
	var to := mini(count, from + MESHES_PER_FRAME)
	for i in range(from, to):
		# A room removed since the last scan leaves a freed mesh here; `as` on a freed object raises,
		# so the validity is asked of the Variant first.
		var held: Variant = _meshes[i][0]
		if not is_instance_valid(held):
			continue
		var mi := held as MeshInstance3D
		if mi == null:
			continue
		var box: AABB = (_meshes[i][1] as AABB).grow(REAL_REACH)
		var near := false
		for p in _near_positions:
			if box.has_point(p):
				near = true
				break
		var id := mi.get_instance_id()
		if near and not _overlaid.has(id):
			mi.material_overlay = _cast
			_overlaid[id] = mi
		elif not near and _overlaid.has(id):
			mi.material_overlay = null
			_overlaid.erase(id)
	stats.real_meshes = _overlaid.size()
	return 0 if to >= count else to
