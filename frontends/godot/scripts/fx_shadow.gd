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
#   tier 3+  a real shadow on top: a DirectionalLight3D that shines from the area's sun under open sky
#            (area_lighting.gd `shadow_lamp`), from overhead among an area's lamps, which each lean it a little
#            (`lean_among`), or along the actors' fill light where there is neither, whose shadow map holds only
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
## The lowest the shadow's light stands, degrees: a low sun would draw a shadow across the whole street.
const MIN_ELEVATION := 25.0
## The same among lamps, where the shadow is short and close to the feet: a body of 1.8 m casts 1 m at most.
const LAMP_ELEVATION := 60.0
## The shadow's direction and darkness ease to where they should be (time constant, seconds). It never fades out
## to come back from another lamp: walking through a row of lamps, that blinked at every one.
const EASE_SECONDS := 1.0
## The longest step of the easing (seconds): a frame held up by loading would carry the shadow over in one jump.
const MAX_STEP := 0.05
## In a new area nothing eases for this long (seconds, a long frame counted as MAX_STEP), until its lamps and roofs are
## known.
const SNAP_SECONDS := 0.3
## The shadow is aimed for one actor (`focus`): the `leader`, or in a scene the one nearest the camera, until another is
## this much nearer.
const FOCUS_KEEP := 0.5
## How dark the real shadow gets, from a sun and among lamps.
const CAST_STRENGTH := 0.8
const LAMP_STRENGTH := 0.6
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
## The character the player controls, null while a scene holds the camera.
var leader: Node3D
# The actor the shadow is aimed for (an instance id).
var _focus_id := 0
# How far the shadow leans (metres across the floor for each metre of height) and how dark it is: now, and where both ease to.
# While `_snap` (seconds) is above 0 they go there at once.
var _lean := Vector2.ZERO
var _strength := 0.0
var _goal_lean := Vector2.ZERO
var _goal_strength := 0.0
var _snap := SNAP_SECONDS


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


## The camera has cut to another shot: the shadow takes the actor now nearest and goes where it belongs in one frame.
## Called before the area's light for `focus` is chosen.
func cut(actors: Array) -> void:
	if MODERN_FX.at_least(REAL_TIER):
		_focus_id = 0
		_pick_near(actors)
		_snap = maxf(_snap, 0.001)


## Where the real shadow is wanted: the leader, or the actor nearest the camera (FOCUS_KEEP), or null when there is none.
func focus() -> Variant:
	return null if _near_positions.is_empty() else _near_positions[0]


## `actors` are the Node3Ds whose origin is at the feet; `sun` is the area's far shadow light, if one reaches them;
## `lamps` its near ones ([position, range, light, brightness], area_lighting.gd), and null in an area with no shadow
## light at all, where the shadow falls as the actors' `fill` light shines.
func update(delta: float, actors: Array, fill: Node3D = null, sun: Node3D = null, lamps: Variant = null) -> void:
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
	var settling := _snap > 0.0 and MODERN_FX.at_least(REAL_TIER)
	if settling:
		_focus_id = 0
	if _timer <= 0.0 or settling:
		_timer = RESELECT_SECONDS
		_assign(actors)
		if MODERN_FX.at_least(REAL_TIER):
			_pick_near(actors)
			_set_goal(fill, sun, lamps)
	_follow()
	if MODERN_FX.at_least(REAL_TIER):
		_update_real(delta)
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
	var led := is_instance_valid(leader) and near.any(func(n): return n[2] == leader)
	for i in range(1, near.size()):
		if near[i][2] == leader if led else near[i][2].get_instance_id() == _focus_id \
				and near[0][0] > near[i][0] * FOCUS_KEEP * FOCUS_KEEP:
			near.push_front(near.pop_at(i))
			break
	_focus_id = 0 if near.is_empty() else near[0][2].get_instance_id()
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


## How far a shadow at `at` leans among `lamps` ([position, range, light, brightness]), metres across the floor for each
## metre of height. The light is overhead, and each lamp in reach leans it away by its share of the light here, which goes
## to nothing at its range. Two on opposite sides leave the shadow under the feet, where the nearest of them would throw
## it from one side to the other. The first lamp to come into reach takes the whole lean; `_aim` eases into it. Pure.
static func lean_among(lamps: Array, at: Vector3) -> Vector2:
	var chest := at + Vector3.UP
	var sum := Vector2.ZERO
	var total := 0.0
	for lamp in lamps:
		var away: Vector3 = chest - (lamp[0] as Vector3)
		var distance := away.length()
		if distance >= float(lamp[1]) or distance < 0.001:
			continue
		var edge := 1.0 - distance / float(lamp[1])
		var weight := float(lamp[3]) * edge * edge
		sum += Vector2(away.x, away.z) / distance * weight
		total += weight
	return Vector2.ZERO if total <= 0.0 else sum / total / tan(deg_to_rad(LAMP_ELEVATION))


## The lean of a light that shines along `shine` (downwards). Pure.
static func lean_of(shine: Vector3) -> Vector2:
	return Vector2(shine.x, shine.z) / maxf(-shine.y, 0.01)


# Where the shadow's direction and darkness should be, for the actor in focus.
func _set_goal(fill: Node3D, sun: Node3D, lamps: Variant) -> void:
	if _near_positions.is_empty():
		return
	_goal_strength = CAST_STRENGTH
	if sun != null:
		_goal_lean = lean_of(shine_from(sun.global_position, _near_positions[0]))
	elif lamps is Array:
		_goal_lean = lean_among(lamps, _near_positions[0])
		_goal_strength = LAMP_STRENGTH
	elif fill != null:
		_goal_lean = lean_of(-fill.global_transform.basis.z)


# Points the shadow's light, easing to the goal.
func _aim(delta: float) -> void:
	var step := minf(delta, MAX_STEP)
	var share := 1.0 if _snap > 0.0 else 1.0 - exp(-step / EASE_SECONDS)
	if not _near_positions.is_empty():
		_snap -= step
	_lean = _lean.lerp(_goal_lean, share)
	_strength = lerpf(_strength, _goal_strength, share)
	_cast.set_shader_parameter("strength", _strength)
	# The up axis is a level one: the light is often near overhead.
	_light.global_basis = Basis.looking_at(Vector3(_lean.x, -1.0, _lean.y), Vector3.BACK)


func _update_real(delta: float) -> void:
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
	_aim(delta)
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
	_snap = SNAP_SECONDS
	_focus_id = 0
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
