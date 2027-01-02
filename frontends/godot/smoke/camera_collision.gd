# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the orbit camera's collision (scripts/module.gd, provisional):
# loads scenes/module.tscn with the same user args as the module
# smoke test (--content=<dir> --cache=<dir> --module=<m>) and prints one
# `camera_collision: name=value` line per observation:
#   free_gap          |camera distance to its target minus the wanted distance|
#                     with nothing in the way (~0)
#   wall_distance     the camera's distance to its target with a synthetic wall
#                     (a box on the room layer) 2.0 m from the target on the
#                     camera's side; the wall's face is at 1.95 m
#   wall_in_front     the camera stays on the target's side of the wall
#   pulled_in_at_once the camera was pulled in on the first frames
#   tight_distance    the same with the wall's face 0.25 m from the target, nearer than the
#                     camera's own least distance: it still stays in front
#   window_distance   how far the camera may go from a target 1.4 m before an additive surface with
#                     a wall of the core and no drawn one before it: the glass of a window
#   glow_distance     the same beside that wall, where the surface is a glow: all of the 3 m
#   beside_window     the same when the camera looks past the leader's head from behind that wall
#   glass_hides_bar   a point behind the glass is hidden from the hit-point bars
#   eased_out         one frame after the wall is gone the camera is not yet
#                     back at the wanted distance (no pop)
#   back_gap          |distance minus the wanted distance| 1.5 s later (~0)
#   wanted_kept       _distance is unchanged by all of it
#   scenery_placeables    how many placeables the core offers no act for (static or
#                     not useable); scenery_pickable how many of them take a click (0:
#                     their boxes would take clicks meant for what stands inside)
#   undrawn_creatures     how many creatures are not drawn
#   undrawn_pickable      how many of them can be clicked or aimed at (0)
#   placeable_pick_matches_offer  every placeable takes a click exactly when the core
#                     offers one
#   door_layer_closed the door body's layer is the module's CAMERA_LAYER_DOOR
#                     while the door is closed
#   door_blocks_ray   a ray down through the closed door's mesh hits it
#   door_open         the core opened the door after an Interact
#   door_layer_open   whether the door body is on the door layer once open (0)
#   door_hides_bar_closed, door_hides_bar_swinging  a point behind the door is hidden from
#                     the hit-point bars while it is closed and while it swings open
#   door_layer_swung  the door body's layer once the swing is over (0)
#   door_open_ray     a ray through the open door's mesh hits nothing
#   door_pickable_closed  the closed door can take a click
#   door_pickable_open    the open door cannot (its sphere would take clicks
#                     meant for creatures beyond the doorway)
#   door_box_picked a click on the screen point of the closed door's box
#                     centre picks the door (the posed click box, scripts/pick_halo.gd)
#   far_click_nothing     a click far from every entity picks nothing
#   door_halo             hovering the door puts the halo on its meshes exactly when the
#                     core offers it a click, and moving the hover off takes it away
extends Node

const SETTLE_FRAMES := 8
const WANTED := 6.0

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _say(name: String, value: Variant) -> void:
	print("camera_collision: %s=%s" % [name, value])


func _target() -> Vector3:
	return _world.interpolated_position(_world.leader_index()) + Vector3(0.0, 1.2, 0.0)


func _gap() -> float:
	var camera: Camera3D = _main.get_node("Camera3D")
	return camera.global_position.distance_to(_target())


# A ray straight down through the first triangle of the door body's first shape.
func _ray_through_door(body: StaticBody3D) -> bool:
	var collider: CollisionShape3D = body.get_child(0)
	var faces: PackedVector3Array = (collider.shape as ConcavePolygonShape3D).get_faces()
	var centre: Vector3 = collider.global_transform * ((faces[0] + faces[1] + faces[2]) / 3.0)
	var space := _main.get_world_3d().direct_space_state
	var query := PhysicsRayQueryParameters3D.create(
		centre + Vector3(0.0, 2.0, 0.0), centre - Vector3(0.0, 2.0, 0.0), _main.CAMERA_LAYER_DOOR
	)
	return not space.intersect_ray(query).is_empty()


# A point past the door's first face, seen from the camera.
func _beyond_door(body: StaticBody3D) -> Vector3:
	var collider: CollisionShape3D = body.get_child(0)
	var faces: PackedVector3Array = (collider.shape as ConcavePolygonShape3D).get_faces()
	var centre: Vector3 = collider.global_transform * ((faces[0] + faces[1] + faces[2]) / 3.0)
	var from: Vector3 = _main.camera.global_position
	return centre + (centre - from).normalized() * 0.5


# The click box and the halo through the module (the pure functions are
# in smoke/pick_halo.gd).
func _check_pick_and_halo(door: int) -> void:
	var holder: Node3D = _main.get("_nodes")[door]
	var box: AABB = _main.PICK_HALO.posed_box(holder)
	var centre: Vector3 = holder.global_transform * box.get_center()
	var camera: Camera3D = _main.get_node("Camera3D")
	var screen := camera.unproject_position(centre)
	_say("door_box_size", box.size)
	_say("door_box_picked", not camera.is_position_behind(centre) and _main.pick_entity(screen) == door)
	_say("far_click_nothing", _main.pick_entity(Vector2(-5000.0, -5000.0)) == -1)
	_main.hover_entity(door)
	await _frames(2)
	var meshes: Array = _main.PICK_HALO.surface_meshes(holder)
	var every := not meshes.is_empty()
	for mi in meshes:
		every = every and _main.PICK_HALO.has_halo(mi)
	_say("door_halo", every == _world.is_affordance(door) and _main.is_haloed(door) == every)
	_main.hover_entity(-1)
	await _frames(2)
	var none := true
	for mi in meshes:
		none = none and not _main.PICK_HALO.has_halo(mi) and mi.material_overlay == null
	_say("door_halo_off", none)


# The reticle can see a placeable's raised mesh while its fallback aim point is offscreen.
func _check_soft_placeable() -> void:
	var item := -1
	for i in _world.entity_count():
		if _world.entity_kind(i) == "placeable" and _world.is_affordance(i):
			item = i
			break
	if item < 0:
		_say("soft_placeable", "fixture missing")
		return
	var holder: Node3D = _main._node_at(item)
	var mesh := MeshInstance3D.new()
	mesh.mesh = BoxMesh.new()
	holder.add_child(mesh)
	mesh.global_position = holder.global_position + Vector3.UP * 3.0
	# Two meshes on the leader leave a gap through the middle of the leader's click box.
	var leader: Node3D = _main._node_at(_main._focus())
	var pieces: Array[MeshInstance3D] = []
	for side in [-0.4, 0.4]:
		var piece := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.25, 0.25, 0.25)
		piece.mesh = box
		leader.add_child(piece)
		piece.global_position = mesh.global_position + Vector3(float(side), 0.0, 1.0)
		pieces.append(piece)
	# Let the cached click box refresh before placing the camera by hand.
	await _frames(2)
	var camera: Camera3D = _main.camera
	var previous := camera.global_transform
	camera.look_at_from_position(mesh.global_position + Vector3.BACK * 2.0, mesh.global_position)
	var size: Vector2 = _main.get_viewport().get_visible_rect().size
	var exact: bool = _main.pick_entity(size * 0.5) == item
	var candidate := false
	for row in _main._soft_candidates():
		candidate = candidate or int(row["index"]) == item
	_say("soft_placeable", "exact=%s candidate=%s target=%s" % [exact, candidate, _main._soft_target_now() == item])
	var origin := camera.global_position
	var through_piece := origin + (pieces[0].global_position - origin) * 2.0
	var box_hit: bool = _main._pick_distance(_main._focus(), origin, Vector3.FORWARD) >= 0.0
	_say("soft_party_body", "box_hit=%s gap_covered=%s body_covered=%s" % [box_hit, _main._party_covers(mesh.global_position, item), _main._party_covers(through_piece, item)])
	camera.global_transform = previous
	for piece in pieces:
		piece.free()
	mesh.free()


# Mouse look's soft target (control_style.gd, branch action-camera): with the camera turned
# toward the closed door, the soft target and the hover are the door, the pointer is the screen
# centre, the camera has the shoulder framing, and a click at the centre acts on the door. A
# headless run cannot capture the mouse, so the soft target is forced on (`force_soft`). Turned
# away, the door is not the target; turned off, the cursor is the pointer again.
func _check_soft_target(door: int) -> void:
	var control = _main._control
	var focus: int = _main._focus()
	var d: Vector3 = _world.interpolated_position(door) - _world.interpolated_position(focus)
	var facing := atan2(-d.x, -d.z)
	control.force_soft = true
	# The halo check above pinned the hover (a screenshot tool); the soft target needs it free.
	_main._hover_pinned = false
	_main._yaw = facing
	_main._pitch = -0.25
	await get_tree().create_timer(0.5).timeout
	_say("soft", "target=%s hovered=%s centre=%s shoulder=%.1f dist=%.0f" % [control.target == door, _main._hovered == door, _main.POINTER.centre, control.shoulder, Vector2(d.x, d.z).length()])
	_main._yaw = facing + PI
	await _frames(3)
	_say("soft_turned_away", control.target == door)
	# Turned so the leader's own body hides the door from the camera (a
	# box behind the leader was outlined across him): the door is not the target.
	var door_point: Vector3 = _world.interpolated_position(door) + Vector3(0.0, (_main.PICK_SPHERES["door"] as Vector2).y, 0.0)
	# Level, so the line to the door crosses the leader's body rather than passing over the head.
	_main._pitch = 0.0
	var covered := false
	for step in 25:
		_main._yaw = facing + (float(step) - 12.0) * 0.05
		await _frames(2)
		if _main._party_covers(door_point, door):
			covered = true
			break
	await _frames(2)
	_say("soft_covered", "found=%s target=%s" % [covered, control.target == door])
	_main._yaw = facing
	_main._pitch = -0.25
	await _frames(3)
	var size: Vector2 = _main.get_viewport().get_visible_rect().size
	_say("soft_click", _main.click_entity(size * 0.5) >= 0)
	control.force_soft = false
	await _frames(2)
	_say("soft_off", "centre=%s target=%d" % [_main.POINTER.centre, control.target])


# An additive surface across the first room of the synthetic module, 0.4 m behind the wall that its
# walkmesh has and nobody draws, and beside that wall too.
func _check_window() -> void:
	var room := Node3D.new()
	var mesh := PlaneMesh.new()
	mesh.orientation = PlaneMesh.FACE_X
	mesh.size = Vector2(4.0, 4.0)
	var material := StandardMaterial3D.new()
	material.set_meta("extras", {"kotor": {"blending": "additive"}})
	mesh.material = material
	var glass := MeshInstance3D.new()
	glass.mesh = mesh
	room.add_child(glass)
	_main.add_child(room)
	room.position = Vector3(3.9, 1.2, -2.5)
	_main._add_camera_collision(room, _main.CAMERA_LAYER_ROOM)
	_main._add_camera_collision(room, _main.CAMERA_LAYER_GLOW)
	await _frames(2)
	for row in [["window_distance", -1.5], ["glow_distance", -3.5]]:
		_main._camera_limit = INF
		var head := Vector3(2.5, 1.2, row[1])
		_say(row[0], "%.3f" % _main._camera_clearance(head, head, Vector3.RIGHT, 3.0))
	# Aimed beside the head, already past the wall: 0.2 m before the glass.
	_main._camera_limit = INF
	_say("beside_window", "%.3f" % _main._camera_clearance(Vector3(3.2, 1.2, -1.5), Vector3(3.6, 1.2, -1.5), Vector3.RIGHT, 3.0))
	var camera: Camera3D = _main.camera
	var previous := camera.global_transform
	camera.global_position = Vector3(3.0, 1.2, -1.5)
	_say("glass_hides_bar", not _main._camera_sees(Vector3(4.5, 1.2, -1.5)))
	camera.global_transform = previous
	room.free()


func _run() -> void:
	await _frames(SETTLE_FRAMES)
	if not _main.get("loaded"):
		printerr("camera_collision: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var camera: Camera3D = _main.get_node("Camera3D")
	_main.set("_distance", WANTED)
	await _frames(SETTLE_FRAMES)
	_say("free_gap", absf(_gap() - WANTED))

	# A wall 2 m from the target, on the camera's side.
	var dir := (camera.global_position - _target()).normalized()
	var wall := StaticBody3D.new()
	wall.collision_layer = _main.CAMERA_LAYER_ROOM
	wall.collision_mask = 0
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(40.0, 40.0, 0.1)
	shape.shape = box
	wall.add_child(shape)
	_main.add_child(wall)
	wall.global_transform = Transform3D(Basis.looking_at(dir, Vector3.UP), _target() + dir * 2.0)
	await _frames(2)
	var pulled := _gap()
	_say("wall_distance", "%.3f" % pulled)
	_say("wall_in_front", pulled < 2.0)
	_say("pulled_in_at_once", pulled < WANTED - 1.0)

	wall.global_position = _target() + dir * 0.3
	await _frames(2)
	_say("tight_distance", "%.3f" % _gap())

	wall.free()
	await _frames(1)
	_say("eased_out", _gap() < WANTED - 0.5)
	await get_tree().create_timer(1.5).timeout
	_say("back_gap", "%.3f" % absf(_gap() - WANTED))
	_say("wanted_kept", is_equal_approx(float(_main.get("_distance")), WANTED))

	await _check_window()

	# The door: blocks while closed, not once the core has opened it.
	var door := -1
	for i in _world.entity_count():
		if _world.entity_kind(i) == "door":
			door = i
			break
	# Placeables: one the core offers nothing for takes no click.
	var scenery := 0
	var scenery_picked := 0
	var matches := true
	for i in _world.entity_count():
		if _world.entity_kind(i) != "placeable":
			continue
		var offered: bool = _world.is_affordance(i)
		matches = matches and _main.pickable(i) == offered
		if not offered:
			scenery += 1
			if _main.pickable(i):
				scenery_picked += 1
	# A creature that is not drawn takes none either.
	var undrawn := 0
	var undrawn_picked := 0
	for i in _world.entity_count():
		if _world.entity_kind(i) == "creature" and _world.entity_hidden(i):
			undrawn += 1
			if _main.pickable(i) or _world.is_affordance(i):
				undrawn_picked += 1
	_say("undrawn_creatures", undrawn)
	_say("undrawn_pickable", undrawn_picked)
	_say("scenery_placeables", scenery)
	_say("scenery_pickable", scenery_picked)
	_say("placeable_pick_matches_offer", matches)
	var bodies: Dictionary = _main.get("_door_bodies")
	if door < 0 or not bodies.has(door):
		_say("door_layer_closed", "no door body")
		get_tree().quit(0)
		return
	var body: StaticBody3D = bodies[door]
	_say("door_layer_closed", body.collision_layer == _main.CAMERA_LAYER_DOOR)
	_say("door_blocks_ray", _ray_through_door(body))
	_say("door_hides_bar_closed", not _main._camera_sees(_beyond_door(body)))
	_say("door_pickable_closed", _main.pickable(door))
	await _check_pick_and_halo(door)
	await _check_soft_placeable()
	await _check_soft_target(door)
	_world.interact(door)
	var waited := 0
	while not _world.entity_open(door) and waited < 3000:
		await _frames(1)
		waited += 1
	_say("door_open", _world.entity_open(door))
	_say("door_result", "'%s' reject '%s' after %d frames" % [_world.last_result(), _world.last_reject(), waited])
	await _frames(3)
	_say("door_layer_open", body.collision_layer & _main.CAMERA_LAYER_DOOR)
	# Still swinging: the camera may pass, a hit-point bar behind it stays hidden. Then neither.
	_say("door_hides_bar_swinging", not _main._camera_sees(_beyond_door(body)))
	var swung: int = Time.get_ticks_msec() + _main.DOOR_SWING_MSEC + 100
	while Time.get_ticks_msec() < swung:
		await _frames(1)
	_main._update_door_collision()
	_say("door_layer_swung", body.collision_layer)
	_say("door_open_ray", _ray_through_door(body))
	_say("door_pickable_open", _main.pickable(door))
	get_tree().quit(0)
