# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the real minigames' scene and HUD (scripts/minigame_view.gd and
# minigame_hud.gd, protocol v36, ADR-0049). The world is a stand-in object that answers the
# `minigame_*` calls with synthetic dictionaries (the shapes CotoroidWorld documents); no game
# content, no models (every follower is the marker sphere). It checks:
#   - nothing is drawn, and no camera is touched, while no session is open
#   - a session builds the craft, its followers and one node per obstacle from the scene
#   - the craft, followers and obstacle are placed from the view in the frontend's axes
#     (x, z, -y), a follower the core says is gone is hidden, a bullet gets a node while it
#     is in the view and loses it when it leaves
#   - the race camera sits behind and above the craft; the field of view is the scene's
#   - the held keys become minigame_set_input calls, and the race craft leans into the steer (the camera does not roll); the turret's mouse motion becomes
#     minigame_aim in degrees by the aim sensitivity
#   - the HUD shows the hit points and a notice for the craft's damage
#   - the end of the session clears the nodes, puts the field of view back and releases keys; so does the view leaving
#     the scene while a session is still open (a load during a race), the camera-frame rig on the camera included
#   - a camera-frame model is placed with its own `camera` node on the camera, so its readouts stand in front;
#     clips on different nodes run together (lanes), a clip moving the same nodes replaces the last and puts
#     the nodes it left back at rest, and a pose clip not played again is put back at rest (ADR-0049 am. 5);
#     a readout mesh parked past the original's 4:3 picture is not drawn until a clip brings it in; a pose clip (a clock digit)
#     changed every frame is set at once, so each frame shows exactly the last digit played
#   - a race shows no clock of its own and no "Fighter down" for a pad (a follower without guns)
#   - turret: the camera sits on the scene camera model's hook (in the aim's frame) and the craft's models turn
#     with the aim; the HUD draws no aim mark and the cockpit's own additive sight on the view axis is shown (the only
#     mark); the camera's near clip is the area's; readouts with no camera node ride the craft;
#     a session model's additive material is drawn additive (material_fixups.gd runs on it); only the model with gun hooks turns with the aim (the hull stays),
#     each bank's gun model stands on its `gunbank<n>` hook, and a bolt faces the way it flies, its face rolled to the camera
# Prints MINIGAME_VIEW_SMOKE_OK.
extends Node

const VIEW := preload("res://scripts/minigame_view.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")

const ONE := 1073741824

var _failures := 0


class FakeLighting:
	extends RefCounted
	const MAX_CAMERA_FAR := 6000.0
	var far_limit := 6000.0


class FakeModule:
	extends RefCounted
	var lighting := FakeLighting.new()


class StandIn:
	extends RefCounted
	var open := false
	var kind := "race"
	var serial := 0
	var tick := 0
	var gone: Array = []
	var aim_off := PackedInt64Array([0, 0, 0])
	var bullets: Array = []
	var inputs: Array = []
	var aims: Array = []
	var held := false
	var events: Array = []

	func has_module() -> bool:
		return true

	func minigame_open() -> bool:
		return open

	func minigame_kind() -> String:
		return kind if open else ""

	func minigame_serial() -> int:
		return serial

	func minigame_alpha() -> float:
		return 1.0

	func audio_clock_held() -> bool:
		return held

	func minigame_scene() -> Dictionary:
		var followers := [
			{"index": 0, "role": 0, "models": PackedStringArray(["swoop", "test_camera"]), "track": "t0", "track_position": PackedInt64Array([0, 0, 0]), "radius_mm": 1000, "sounds": [], "banks": []},
			{"index": 1, "role": 1, "models": PackedStringArray(["foe"]), "track": "t1", "track_position": PackedInt64Array([0, 0, 0]), "radius_mm": 1000, "sounds": [], "banks": [{"gun_model": "", "bullet_model": "", "fire_sound": "fire_snd", "collision_sound": "hit_snd"}]},
			{"index": 2, "role": 1, "models": PackedStringArray(["foe"]), "track": "t2", "track_position": PackedInt64Array([0, 0, 0]), "radius_mm": 1000, "sounds": [], "banks": []},
		]
		if kind == "turret":
			followers[0]["models"] = PackedStringArray(["test_cockpit", "test_hull", "test_hud_radar", "test_hud_gauge"])
			followers[0]["banks"] = [{"gun_model": "test_gun", "bullet_model": "", "fire_sound": "", "collision_sound": ""}]
		return {"kind": kind, "camera": "test_turretcam" if kind == "turret" else "cam", "camera_rotate_micro": PackedInt64Array([0, 0, 0]), "camera_view_angle_milli": 62000, "music": "",
			"followers": followers,
			"obstacles": [{"index": 3, "model": "rock", "position": PackedInt64Array([5000, 20000, 1000])}]}

	func minigame_view() -> Dictionary:
		var ident := PackedInt32Array([0, 0, 0, ONE])
		var fol := [
			{"index": 1, "position": PackedInt64Array([2000, 30000, 500]), "rotation_q30": ident, "hit_points": 10},
			{"index": 2, "position": PackedInt64Array([-2000, 40000, 500]), "rotation_q30": ident, "hit_points": 0},
		]
		return {"kind": kind, "clock_ticks": tick,
			"craft": {"position": PackedInt64Array([1000, 2000, 300]), "offset_micro": aim_off, "speed_milli": 40000, "target_speed_milli": 40000, "raises": 1, "hit_points": 7, "max_hit_points": 10, "invulnerable": false, "rotation_q30": ident},
			"followers": fol, "gone": PackedInt32Array(gone), "bullets": bullets, "speed_blur_milli": -1, "clip_mm": PackedInt64Array([100, 40000000])}

	func minigame_take_events() -> Array:
		var out := events
		events = []
		return out

	func minigame_set_input(steer: int, fire: bool, jump: bool) -> int:
		inputs.append([steer, fire, jump])
		return 1

	func minigame_aim(x: float, z: float) -> int:
		aims.append([x, z])
		return 1


func _ready() -> void:
	_run.call_deferred()


func _check(cond: bool, what: String) -> void:
	if not cond:
		_failures += 1
		print("minigame_view_smoke FAIL: ", what)


func _key(code: Key, pressed: bool) -> InputEventKey:
	var e := InputEventKey.new()
	e.keycode = code
	e.physical_keycode = code
	e.pressed = pressed
	return e


func _run() -> void:
	KEYMAP.ensure()
	var world := StandIn.new()
	var camera := Camera3D.new()
	camera.fov = 75.0
	add_child(camera)
	var view := VIEW.new()
	var module := FakeModule.new()
	view.setup(world, camera, Callable(self, "_no_model"), module)
	add_child(view)
	await get_tree().process_frame

	_check(not view.active(), "inactive without a session")
	_check(is_equal_approx(camera.fov, 75.0), "camera untouched without a session")
	var quiet := view.get_child_count()

	world.open = true
	world.serial = 1
	world.tick = 10
	await get_tree().process_frame
	await get_tree().process_frame
	_check(view.active(), "active with a session")
	# The stage's declared far clip (40 km) lifts the camera's far ceiling while the session is drawn (a sky box 9 km off).
	_check(is_equal_approx(module.lighting.far_limit, 40000.0), "far ceiling from the stage: %s" % module.lighting.far_limit)
	# The craft, two followers and one obstacle (the HUD was there already).
	_check(view.get_child_count() == quiet + 4, "nodes built from the scene: %d" % (view.get_child_count() - quiet))
	_check(is_equal_approx(camera.fov, 62.0), "field of view from the scene: %s" % camera.fov)
	var craft: Node3D = view._craft
	_check(craft != null and craft.position.is_equal_approx(Vector3(1.0, 0.3, -2.0)), "craft placed in x, z, -y: %s" % [craft.position])
	var foe: Node3D = view._nodes[1]
	_check(foe.position.is_equal_approx(Vector3(2.0, 0.5, -30.0)), "follower placed: %s" % [foe.position])
	var rock: Node3D = view._obstacles[0]
	_check(rock.position.is_equal_approx(Vector3(5.0, 1.0, -20.0)), "obstacle placed: %s" % [rock.position])
	_check(foe.visible, "a living follower is shown")
	# The race camera is behind (the craft looks along -z) and above.
	_check(camera.global_position.z > craft.position.z + 3.0 and camera.global_position.y > craft.position.y + 1.0, "chase camera behind and above: %s" % [camera.global_position])

	world.gone = [1]
	world.bullets = [{"id": 5, "shooter": 1, "bank": 0, "position": PackedInt64Array([0, 10000, 0])}]
	world.tick = 11
	await get_tree().process_frame
	_check(not (view._nodes[1] as Node3D).visible, "a follower that is gone is hidden")
	_check(view._bullets.has(5), "a bullet in the view has a node")
	world.bullets = []
	world.tick = 12
	await get_tree().process_frame
	_check(not view._bullets.has(5), "a bullet that left the view loses its node")

	# Held keys (the steer and fire actions are the key map's defaults).
	view._unhandled_input(_key(KEY_A, true))
	view._unhandled_input(_key(KEY_SPACE, true))
	await get_tree().process_frame
	_check(world.inputs.back() == [-1000, true, false], "A and Space: %s" % [world.inputs.back()])
	view._unhandled_input(_key(KEY_A, false))
	view._unhandled_input(_key(KEY_D, true))
	await get_tree().process_frame
	_check(world.inputs.back() == [1000, true, false], "D held, Space still held: %s" % [world.inputs.back()])
	view._unhandled_input(_key(KEY_D, false))
	view._unhandled_input(_key(KEY_SPACE, false))
	await get_tree().process_frame
	_check(world.inputs.back() == [0, false, false], "released: %s" % [world.inputs.back()])
	view._unhandled_input(_key(KEY_W, true))
	await get_tree().process_frame
	_check(world.inputs.back() == [0, false, true], "W jumps: %s" % [world.inputs.back()])
	view._unhandled_input(_key(KEY_W, false))
	await get_tree().process_frame
	_check(world.inputs.back() == [0, false, false], "W released: %s" % [world.inputs.back()])

	# The race craft leans into the steer: right held dips its right side, left dips its left, released levels it.
	# The core's rotation (identity here) is unchanged; the chase camera does not roll.
	view._unhandled_input(_key(KEY_D, true))
	for i in 120:
		await get_tree().process_frame
		if craft.basis.x.normalized().y < -0.3:
			break
	var right := craft.basis.x.normalized()
	_check(right.y < -0.3 and right.y > -sin(deg_to_rad(VIEW.BANK_MAX_DEG)) - 0.01, "leans right on D: %s" % [right])
	_check(absf(camera.global_basis.x.normalized().y) < 0.01, "the chase camera does not roll: %s" % [camera.global_basis.x])
	view._unhandled_input(_key(KEY_D, false))
	view._unhandled_input(_key(KEY_A, true))
	for i in 240:
		await get_tree().process_frame
		if craft.basis.x.normalized().y > 0.3:
			break
	_check(craft.basis.x.normalized().y > 0.3, "leans left on A: %s" % [craft.basis.x])
	view._unhandled_input(_key(KEY_A, false))
	for i in 240:
		await get_tree().process_frame
		if absf(craft.basis.x.normalized().y) < 0.01:
			break
	_check(absf(craft.basis.x.normalized().y) < 0.01, "level again when released: %s" % [craft.basis.x])

	# The HUD: hit points and a notice for the craft's damage.
	world.events = [{"type": "damaged", "follower": 0, "change": -3}]
	world.tick = 13
	await get_tree().process_frame
	_check(view._hud._hull_text.text.begins_with("Hull  7 / 10"), "hull text: %s" % view._hud._hull_text.text)
	_check(view._hud._notice.visible and view._hud._notice.text == "Hit  -3", "damage notice: %s" % view._hud._notice.text)

	# The race draws its own clock (camera model), so the HUD's is hidden.
	_check(not view._hud._clock.visible, "no HUD clock in a race")

	# The camera-frame model: its `camera` node sits on the camera, so the readouts stand in front of it.
	var cam_node := _rig_node(view, "camera")
	var light := _rig_node(view, "light")
	_check(cam_node != null and light != null, "camera-frame model built")
	if cam_node != null and light != null:
		_check(cam_node.global_position.distance_to(camera.global_position) < 0.01, "model camera on the camera: %s vs %s" % [cam_node.global_position, camera.global_position])
		var in_cam := camera.global_transform.affine_inverse() * light.global_position
		_check(in_cam.z < -1.0 and absf(in_cam.y) < 1.0, "light in front of the camera: %s" % [in_cam])
		# Lanes: the light's clip and a digit run together; the next digit replaces the last and puts it back at rest.
		var d0 := _rig_node(view, "digit0")
		var d1 := _rig_node(view, "digit1")
		var d2 := _rig_node(view, "digit2")
		var shown := Vector3(0.3, 3.2, 5.0)
		world.events = [{"type": "animation", "follower": 0, "animation": "S3", "looping": 1}, {"type": "animation", "follower": 0, "animation": "one0", "looping": 1}, {"type": "animation", "follower": 0, "animation": "one1", "looping": 1}]
		await get_tree().process_frame
		await get_tree().process_frame
		_check(light.position.is_equal_approx(Vector3(-0.5, 3.4, 5.0)), "light clip ran: %s" % [light.position])
		_check(d1.position.is_equal_approx(shown) and d0.position.y < -10.0, "digit 1 shown beside the light: %s %s" % [d1.position, d0.position])
		world.events = [{"type": "animation", "follower": 0, "animation": "one0", "looping": 1}, {"type": "animation", "follower": 0, "animation": "one2", "looping": 1}]
		await get_tree().process_frame
		await get_tree().process_frame
		_check(d2.position.is_equal_approx(shown) and d1.position.y < -10.0, "digit 2 replaced digit 1: %s %s" % [d2.position, d1.position])
		_check(light.position.is_equal_approx(Vector3(-0.5, 3.4, 5.0)), "the light's clip held: %s" % [light.position])
		world.events = [{"type": "animation", "follower": 0, "animation": "one0", "looping": 1}]
		await get_tree().process_frame
		await get_tree().process_frame
		_check(d0.position.is_equal_approx(shown) and d2.position.y < -10.0, "back to 0 when no digit clip is played: %s %s" % [d0.position, d2.position])
		_check(light.position.is_equal_approx(Vector3(-0.5, 3.4, 5.0)), "a clip with length is not put back: %s" % [light.position])
		# A digit that changes every frame (the race's milliseconds) is drawn every frame: a pose is set at once.
		for i in 6:
			var odd := i % 2 == 1
			world.events = [{"type": "animation", "follower": 0, "animation": "one2" if odd else "one1", "looping": 1}]
			await get_tree().process_frame
			var want := d2 if odd else d1
			var other := d1 if odd else d2
			_check(want.position.is_equal_approx(shown) and other.position.y < -10.0 and d0.position.y < -10.0, "a digit changed every frame is shown (frame %d): %s %s %s" % [i, want.position, other.position, d0.position])
		# A shake or boost clip moves `camerahook` (the camera node and the readouts together): the readouts hold
		# still on the screen and the camera takes the move instead (ADR-0049 amendment 6).
		var light_before := camera.global_transform.affine_inverse() * light.global_position
		var cam_before := camera.global_transform
		world.events = [{"type": "animation", "follower": 0, "animation": "boost", "looping": 0}]
		await get_tree().process_frame
		await get_tree().process_frame
		view._pin_rides()
		var light_now := camera.global_transform.affine_inverse() * light.global_position
		_check(light_now.is_equal_approx(light_before), "the readouts hold still under a boost: %s vs %s" % [light_now, light_before])
		_check(cam_node.global_position.distance_to(camera.global_position) < 0.01, "model camera still on the camera: %s" % [cam_node.global_position])
		_check(view._cam_offset.origin.is_equal_approx(Vector3(0.05, 0.0, 0.3)), "the camera takes the hook's move: %s" % [view._cam_offset.origin])
		await get_tree().process_frame
		var moved := cam_before.affine_inverse() * camera.global_position
		_check(moved.is_equal_approx(Vector3(0.05, 0.0, 0.3)), "the view pulls back: %s" % [moved])
		# A readout part the content parks past the 4:3 picture's edge is not drawn on a wider screen; a clip that
		# brings it into the picture shows it; a mesh hidden for another reason stays hidden.
		var chevron := _rig_node(view, "chevron") as MeshInstance3D
		var stray := _rig_node(view, "stray") as MeshInstance3D
		var hidden := _rig_node(view, "hidden") as MeshInstance3D
		view._pin_rides()
		_check(chevron.visible and not stray.visible and not hidden.visible, "a part parked past the 4:3 edge is hidden: chevron %s stray %s hidden %s" % [chevron.visible, stray.visible, hidden.visible])
		world.events = [{"type": "animation", "follower": 0, "animation": "meter1", "looping": 0}]
		await get_tree().process_frame
		await get_tree().process_frame
		view._pin_rides()
		_check(stray.visible and not hidden.visible, "a clip brings the parked part into the picture: stray %s at %s hidden %s" % [stray.visible, stray.position, hidden.visible])

	# A mesh whose static alpha is 0 (converter version 23: the start lights) waits unseen until a clip keys it.
	var unseen := MeshInstance3D.new()
	unseen.set_meta("extras", {"kotor": {"static_controllers": {"alpha": [0.0]}}})
	_check(MESH_FX._rest_alpha(unseen) == 0.0, "a mesh with static alpha 0 starts unseen")
	var seen := MeshInstance3D.new()
	seen.set_meta("extras", {"kotor": {"static_controllers": {"alpha": [0.5]}}})
	_check(MESH_FX._rest_alpha(seen) == 1.0 and MESH_FX._rest_alpha(MeshInstance3D.new()) == 1.0, "other meshes start as their material")
	unseen.free()
	seen.free()

	# The start lights shine in their own colours; the files have them nearly white.
	for lamp in MESH_FX.SIGNALS:
		var own := {"name": lamp}
		var sheet := {"name": lamp + MESH_FX.GLOW_SHEET}
		MESH_FX._mark_signal(own)
		MESH_FX._mark_signal(sheet)
		var lit := MESH_FX.signal_glow(own, Vector4(1.0, 1.0, 1.0, 1.0))
		var color: Vector3 = MESH_FX.SIGNALS[lamp]
		_check(Vector3(lit.x, lit.y, lit.z).is_equal_approx(color), "%s is lit in its colour: %s" % [lamp, lit])
		_check(MESH_FX.signal_glow(own, Vector4.ZERO) == Vector4.ZERO, "%s is dark until a clip lights it" % lamp)
		var around := MESH_FX.signal_glow(sheet, Vector4.ZERO)
		_check(around.w == 1.0 and around.x >= -1.0 and around.y >= -1.0 and around.z >= -1.0, "the glow round %s has its colour: %s" % [lamp, around])
	var other := {"name": "fuellight"}
	MESH_FX._mark_signal(other)
	_check(MESH_FX.signal_glow(other, Vector4(1.0, 1.0, 1.0, 1.0)) == Vector4(1.0, 1.0, 1.0, 1.0), "nothing else is coloured")

	# Effects: a shot, a bullet that hit, a craft destroyed, a pad used; counted by the effects node, never decided by it.
	world.bullets = [{"id": 9, "shooter": 1, "bank": 0, "position": PackedInt64Array([0, 10000, 0])}]
	world.tick = 14
	await get_tree().process_frame
	world.events = [{"type": "shot", "bullet": 9, "shooter": 1, "bank": 0}, {"type": "bullet_ended", "bullet": 9, "hit": 0}, {"type": "died", "follower": 1}, {"type": "died", "follower": 2}]
	world.bullets = []
	world.tick = 15
	await get_tree().process_frame
	_check(view._fx.counts["hits"] == 1, "a bullet that hit counts once: %s" % [view._fx.counts])
	_check(view._fx.counts["explosions"] == 1, "a craft destroyed counts once: %s" % [view._fx.counts])
	_check(view._dying.has(1), "a destroyed craft stays drawn for its death clip")
	# Follower 2 has no gun banks, like a race pad: it dies when used and does not explode (ADR-0049 amendment 4).
	_check(view._dying.has(2), "a used pad stays drawn for its own die clip")
	_check(not view._bullets.has(9), "the bullet that hit is gone")
	_check(view._fx.counts["flashes"] == 1, "the player's hit flashed once: %s" % [view._fx.counts])
	_check(view._hud._notice.text == "Fighter down", "a fighter with guns is announced: %s" % view._hud._notice.text)
	view._hud._notice.visible = false
	view._hud.notice({"type": "died", "follower": 2})
	_check(not view._hud._notice.visible, "a used pad (no guns) is not announced as a fighter down")
	world.open = false
	await get_tree().process_frame
	_check(not view.active() and view._serial == -1, "the end of the session is noticed")
	_check(is_equal_approx(camera.fov, 75.0), "field of view restored")
	_check(is_equal_approx(module.lighting.far_limit, 6000.0), "far ceiling back to the ordinary one: %s" % module.lighting.far_limit)
	# queue_free'd nodes leave the tree at the end of the frame.
	await get_tree().process_frame
	_check(view.get_child_count() == quiet, "nodes cleared: %d" % (view.get_child_count() - quiet))

	# A turret: the mouse turns the aim by degrees per pixel.
	world.kind = "turret"
	world.open = true
	world.serial = 2
	await get_tree().process_frame
	var motion := InputEventMouseMotion.new()
	motion.relative = Vector2(10.0, -4.0)
	view._unhandled_input(motion)
	var per_px := float(SETTINGS.get_value(SETTINGS.MINIGAME_AIM_SENSITIVITY))
	_check(world.aims.size() == 1 and is_equal_approx(world.aims[0][0], 4.0 * per_px) and is_equal_approx(world.aims[0][1], -10.0 * per_px), "mouse aim: %s" % [world.aims])
	# A stick does so for as long as it is pushed, right and down like the mouse; not while the game is paused.
	var per_frame := per_px * 700.0 * view.get_process_delta_time()
	world.aims.clear()
	view.pad_source = func() -> Dictionary: return {"steer": 0.0, "aim": Vector2(0.0, 1.0), "fire": false}
	await get_tree().process_frame
	view.pad_source = func() -> Dictionary: return {"steer": 0.5, "aim": Vector2(0.5, 0.0), "fire": false}
	await get_tree().process_frame
	_check(world.aims.size() == 2 and is_equal_approx(world.aims[0][0], -per_frame) and is_equal_approx(world.aims[1][1], -per_frame * 0.25), "stick aim: %s" % [world.aims])
	world.held = true
	await get_tree().process_frame
	world.held = false
	view.pad_source = func() -> Dictionary: return {"steer": 0.0, "aim": Vector2(0.1, 0.1), "fire": false}
	await get_tree().process_frame
	_check(world.aims.size() == 2, "no stick aim while paused or in the dead zone: %s" % [world.aims])
	view.pad_source = Callable()
	_check(camera.global_position.distance_to(view._craft.position + Vector3(0.0, 0.5, 0.6)) < 0.01, "turret camera on the hook: %s" % [camera.global_position])
	_check(camera.global_basis.z.is_equal_approx(Vector3(0, 0, 1)), "turret camera looks along the aim: %s" % [camera.global_basis.z])
	_check(view._hud._clock.visible, "the turret game keeps the HUD clock")
	# No crosshair of our own: the cockpit's gunsight plate is the only mark.
	_check(view._hud.get("_cross") == null, "the HUD draws no aim mark")
	# The camera's near clip is the area's.
	_check(is_equal_approx(camera.near, 0.1), "near clip from the area: %s" % camera.near)
	# The readouts with no camera node ride the craft (the cockpit's housings), not the camera.
	var radar := view._craft.find_child("test_hud_radar", true, false) as Node3D
	var gauge := view._craft.find_child("test_hud_gauge", true, false) as Node3D
	_check(radar != null and gauge != null, "readouts in the craft's models")
	_check(_rig_node(view, "test_hud_radar") == null, "readouts not on the camera rig")
	# The cockpit's own sight (additive, close ahead on the view axis) is drawn:it is the only aim mark.
	var sight := view._craft.find_child("sight", true, false) as Node3D
	var lamp := view._craft.find_child("lamp", true, false) as Node3D
	var strut := view._craft.find_child("strut", true, false) as Node3D
	_check(sight != null and sight.visible, "the cockpit's own sight is shown")
	_check(lamp != null and lamp.visible and strut != null and strut.visible, "a lamp off the axis and an opaque strut stay")
	# The session's models are built after the module's material pass: an additive glow still gets its blend.
	var glow := view._craft.find_child("glow", true, false) as MeshInstance3D
	var glow_mat: StandardMaterial3D = (glow.mesh as QuadMesh).material if glow != null else null
	_check(glow_mat != null and glow_mat.blend_mode == BaseMaterial3D.BLEND_MODE_ADD and glow_mat.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED, "an additive glow in a session model is drawn additive")
	# The bank's gun model stands on the cockpit's `gunbank0` hook.
	var gun: Node3D = view.gun_of(0, 0)
	_check(gun != null and gun.get_parent() != null and String(gun.get_parent().name) == "gunbank0", "the gun model on its hook")
	# The gun mount (the model with the gun hooks) turns with the aim (pitch up 10 degrees), with its readouts, its
	# guns and the camera; the hull (no gun hooks) keeps the craft's own rotation.
	world.aim_off = PackedInt64Array([10000000, 0, 0])
	await get_tree().process_frame
	var cockpit := view._craft.find_child("test_cockpit", true, false) as Node3D
	var hull := view._craft.find_child("test_hull", true, false) as Node3D
	_check(cockpit != null and cockpit.global_basis.is_equal_approx(camera.global_basis), "the gun mount turns with the aim: %s vs %s" % [cockpit.global_basis if cockpit != null else null, camera.global_basis])
	_check(hull != null and hull.global_basis.is_equal_approx(view._craft.global_basis) and not hull.global_basis.is_equal_approx(camera.global_basis), "the hull does not turn with the aim")
	if radar != null:
		_check(radar.global_basis.is_equal_approx(camera.global_basis), "the radar turns with the gun mount: %s" % [radar.global_basis])
	if gun != null:
		_check(gun.global_basis.is_equal_approx(camera.global_basis), "the gun turns with the mount")
	_check(-camera.global_basis.z.y > 0.15, "aim pitched up: %s" % [-camera.global_basis.z])
	# A bolt faces the way it flies (its last move), whatever its model's rest.
	world.bullets = [{"id": 11, "shooter": 0, "bank": 0, "position": PackedInt64Array([0, 10000, 0])}]
	world.tick += 1
	await get_tree().process_frame
	world.bullets = [{"id": 11, "shooter": 0, "bank": 0, "position": PackedInt64Array([5000, 10000, 0])}]
	world.tick += 1
	await get_tree().process_frame
	var bolt: Node3D = view._bullets.get(11)
	_check(bolt != null and (-bolt.global_basis.z).is_equal_approx(Vector3(1, 0, 0)), "a bolt faces its flight: %s" % [-bolt.global_basis.z if bolt != null else null])
	if bolt != null:
		# Rolled about its flight so the ribbon's face (local X) points at the camera, square to the flight.
		var to_cam := camera.global_position - bolt.global_position
		var perp := (to_cam - Vector3(1, 0, 0) * to_cam.x).normalized()
		_check(bolt.global_basis.x.normalized().is_equal_approx(perp) and bolt.global_basis.determinant() > 0.0, "the bolt's face turns to the camera: %s vs %s" % [bolt.global_basis.x, perp])
	world.bullets = []

	# A load while the session is still open replaces the view (module.gd `_after_restore`) without the session
	# closing first: the rig it hung on the camera goes with it and the field of view comes back (the race readouts stayed on the screen, their clock frozen over the next race's).
	_check(view.active() and _rigs_on(camera) == 1, "the session's rig is on the camera before the load")
	remove_child(view)
	view.queue_free()
	await get_tree().process_frame
	_check(_rigs_on(camera) == 0, "no rig left on the camera after the view is replaced: %d" % _rigs_on(camera))
	_check(is_equal_approx(camera.fov, 75.0), "field of view restored when the view is replaced: %s" % camera.fov)

	if _failures == 0:
		print("MINIGAME_VIEW_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _no_model(name: String, _sprites := true) -> Node3D:
	match name:
		"test_camera":
			return _camera_model()
		"test_turretcam":
			return _turret_camera_model()
		"test_hud_radar":
			return _readout("test_hud_radar", Vector3(-0.2, 0.0, -0.4), true)
		"test_hud_gauge":
			return _readout("test_hud_gauge", Vector3(0.2, 0.0, -0.45), false)
		"test_cockpit":
			return _cockpit()
		"test_hull", "test_gun":
			var plain := Node3D.new()
			plain.name = name
			var body := MeshInstance3D.new()
			body.mesh = BoxMesh.new()
			plain.add_child(body)
			return plain
	return null


# A gun cockpit: an additive sight plate 1.2 m ahead of the eye (0.5 up, 0.6 back) and just under its axis, an
# additive lamp well off the axis, and an opaque strut on the axis.
func _cockpit() -> Node3D:
	var root := Node3D.new()
	root.name = "test_cockpit"
	var hook := Node3D.new()
	hook.name = "gunbank0"
	hook.position = Vector3(1.3, 0.66, 0.0)
	root.add_child(hook)
	var glow := StandardMaterial3D.new()
	glow.set_meta("extras", {"kotor": {"blending": "additive"}})
	for part in [["sight", Vector3(0.0, 0.45, -0.6), glow], ["lamp", Vector3(0.6, 1.2, -0.4), glow], ["strut", Vector3(0.0, 0.5, -0.3), null]]:
		var mi := MeshInstance3D.new()
		mi.name = part[0]
		var quad := QuadMesh.new()
		quad.size = Vector2(0.1, 0.1)
		if part[2] != null:
			quad.material = part[2]
		mi.mesh = quad
		mi.position = part[1]
		root.add_child(mi)
	return root


# A turret's camera model as the converter gives one: a dummy, a hook turned a quarter round x (so its view, the
# converted -Y with -Z up, looks along -Z), and the view node; 0.5 m up and 0.6 m back in all.
func _turret_camera_model() -> Node3D:
	var root := Node3D.new()
	root.name = "test_turretcam"
	var dummy := Node3D.new()
	dummy.name = "dummy01"
	dummy.position = Vector3(0.0, 0.0, -0.5)
	root.add_child(dummy)
	var hook := Node3D.new()
	hook.name = "camerahook"
	hook.transform = Transform3D(Basis(Vector3.RIGHT, PI / 2.0), Vector3(0.0, 0.5, 1.1))
	dummy.add_child(hook)
	var view_node := Node3D.new()
	view_node.name = "camera02"
	hook.add_child(view_node)
	return root


# A readout with no camera node, under the model's own root dummy: a mark mesh and a dummy at one point with a dot
# mesh on it; the gauge also has a mesh parked 20 m off (a clip brings it in).
func _readout(name: String, at: Vector3, dot: bool) -> Node3D:
	var root := Node3D.new()
	root.name = name
	var inner := Node3D.new()
	inner.name = name + "_root"
	root.add_child(inner)
	var mark := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(0.02, 0.02)
	mark.mesh = quad
	mark.position = at
	inner.add_child(mark)
	var centre := Node3D.new()
	centre.position = at
	inner.add_child(centre)
	var piece := MeshInstance3D.new()
	piece.mesh = quad
	piece.position = Vector3(0.0, 0.05, 0.0) if dot else Vector3.ZERO
	centre.add_child(piece)
	if not dot:
		# A glow as the converter marks one (`extras.kotor.blending`): opaque until material_fixups.gd sees it.
		var glow := MeshInstance3D.new()
		glow.name = "glow"
		var glow_quad := QuadMesh.new()
		var glow_mat := StandardMaterial3D.new()
		glow_mat.set_meta("extras", {"kotor": {"blending": "additive"}})
		glow_quad.material = glow_mat
		glow.mesh = glow_quad
		glow.position = at
		inner.add_child(glow)
		var parked := MeshInstance3D.new()
		parked.mesh = quad
		parked.position = at + Vector3(0.0, -20.0, 0.0)
		inner.add_child(parked)
	return root


# A camera-frame model as the converter gives one: a `camera` node 6.6 m behind and 2.8 m above the origin,
# looking along its local -Y with -Z up (the original's -Z forward, +Y up after the axis change); a light and
# three digit meshes 1.6 m in front of it. Digit 0 is the rest pose ("one0" moves nothing); "one1" and "one2"
# each move the 0 away and their own digit in. "s3" moves the light. Pose clips have a token length.
func _camera_model() -> Node3D:
	var root := Node3D.new()
	root.name = "test_camera"
	var hook := Node3D.new()
	hook.name = "camerahook"
	root.add_child(hook)
	var cam := Node3D.new()
	cam.name = "camera"
	cam.transform = Transform3D(Basis(Vector3(1, 0, 0), Vector3(0, 0, 1), Vector3(0, -1, 0)), Vector3(0.0, 2.8, 6.6))
	hook.add_child(cam)
	var parked := Vector3(0.0, -50.0, 5.0)
	var shown := Vector3(0.3, 3.2, 5.0)
	for n in ["light", "digit0", "digit1", "digit2"]:
		var m := Node3D.new()
		m.name = n
		m.position = shown if n == "digit0" else parked
		if n == "light":
			m.position = Vector3(-0.5, 3.2, 5.0)
		hook.add_child(m)
	var lib := AnimationLibrary.new()
	lib.add_animation("s3", _clip({"camerahook/light": Vector3(-0.5, 3.4, 5.0)}, 1.0))
	# Meshes: a chevron in the picture, a stray parked just past the 4:3 edge (seen only on a wider screen) and
	# one hidden for another reason; "meter1" brings the stray into the picture.
	for n in ["chevron", "stray", "hidden"]:
		var mi := MeshInstance3D.new()
		mi.name = n
		var box := BoxMesh.new()
		box.size = Vector3(0.1, 0.1, 0.01)
		mi.mesh = box
		mi.position = Vector3(-2.0, 2.8, 5.0) if n == "stray" else Vector3(-0.5, 2.8, 5.0)
		mi.visible = n != "hidden"
		hook.add_child(mi)
	lib.add_animation("meter1", _clip({"camerahook/stray": Vector3(-0.3, 2.8, 5.0)}, 1.0))
	lib.add_animation("boost", _clip({"camerahook": Vector3(0.05, 0.0, 0.3)}, 1.0))
	lib.add_animation("one0", _clip({}, 0.001))
	lib.add_animation("one1", _clip({"camerahook/digit0": parked, "camerahook/digit1": shown}, 0.001))
	lib.add_animation("one2", _clip({"camerahook/digit0": parked, "camerahook/digit2": shown}, 0.001))
	var player := AnimationPlayer.new()
	player.add_animation_library("", lib)
	root.add_child(player)
	return root


func _clip(keys: Dictionary, length: float) -> Animation:
	var a := Animation.new()
	a.length = length
	for path in keys:
		var t := a.add_track(Animation.TYPE_POSITION_3D)
		a.track_set_path(t, NodePath(str(path)))
		a.position_track_insert_key(t, 0.0, keys[path])
	return a


func _rig_node(view: Node, name: String) -> Node3D:
	return (view._rig as Node).find_child(name, true, false) as Node3D


# The camera-frame rigs a view hung on `camera` that are still there (freed ones are not counted).
func _rigs_on(camera: Camera3D) -> int:
	var n := 0
	for c in camera.get_children():
		if str(c.name).begins_with("MinigameRig") and not c.is_queued_for_deletion():
			n += 1
	return n
