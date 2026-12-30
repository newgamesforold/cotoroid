# SPDX-License-Identifier: GPL-3.0-or-later
#
# Content camera smoke (protocol v11, ADR-0029 amendment 1): runs the real
# module scene (scenes/module.tscn), steps the core for --ticks=N and checks
# every frame that the Camera3D is where the core's camera directive puts it:
#   static    the camera is at the static camera's eye;
#   speakers  the camera is at the speaker shot's eye;
#   animated  the camera is at the camera model's `camerahook`, which moves
#             while the clip plays at the core's time.
# It prints
#     content_camera: shots=<n> static=<n> animated=<n> speakers=<n> fallback=<n> checked=<n> mismatches=<n> moved=<n> letterbox=<n> panel_hidden=<n> panel_shown=<n>
#     ticks=<n> hash=<hex>
# and exits 0 when no frame mismatched, at least one shot was seen and every
# animated shot moved the camera. The hash must equal `cotoroid-cli module
# run` with the same arguments (the content camera changes nothing in the
# core). Shots by kind are printed with the tick they started at.
#
# User args (after `--`): --profile= --module= (or --content= --cache=),
#   --ticks=N, --seed=S, --pc-class=... as the other module smokes,
#   --shot=T:<png>   save a viewport screenshot when the core reaches tick T
#                    (windowed runs only; repeatable; write outside
#                    the repository),
#   --hud=off        hide the debug text of the scene (cleaner screenshots),
#   --expect=<kind>  require at least one shot of that kind (static, animated,
#                    speakers; repeatable).
extends Node

const TOLERANCE := 0.002

var _ticks := 600
var _main: Node3D
var _world: CotoroidWorld
var _shots: Array[Dictionary] = []
var _expect: Array[String] = []
var _frames := 0
var _capturing := false
var _checked := 0
var _mismatches := 0
var _first_mismatch := ""
var _moved := 0
var _letterbox := 0
var _panel_hidden := 0
var _panel_shown := 0
var _last_serial := -1
var _kinds_seen := {}
var _animated_start := Vector3.ZERO
var _animated_moved := false
var _done := false
var _hud_off := false
var _was_taking := false
var _near_checked := 0
# The orbit camera when content took it, and how many times it came back the same
# (the camera returns unchanged when the leader has not moved).
var _orbit_before := {}
var _orbit_restored := 0


func _ready() -> void:
	var seed := 0
	var profile := ""
	var module := ""
	var content := ""
	var cache := ""
	var pc_classes := PackedStringArray()
	var pc_gender := ""
	var pc_appearance := ""
	var pc_abilities := ""
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--ticks="):
			_ticks = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--seed="):
			seed = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--shot="):
			var rest := arg.substr(7)
			_shots.append({"tick": rest.get_slice(":", 0).to_int(), "path": rest.substr(rest.find(":") + 1), "done": false})
		elif arg.begins_with("--expect="):
			_expect.append(arg.substr(9))
		elif arg == "--hud=off":
			_hud_off = true
		elif arg.begins_with("--pc-class="):
			pc_classes.append(arg.substr(11))
		elif arg.begins_with("--pc-gender="):
			pc_gender = arg.substr(12)
		elif arg.begins_with("--pc-appearance="):
			pc_appearance = arg.substr(16)
		elif arg.begins_with("--pc-abilities="):
			pc_abilities = arg.substr(15)
	_main = load("res://scenes/module.tscn").instantiate()
	_world = _main.get_node("World")
	_world.seed = seed
	_world.record = true
	_world.tick_limit = _ticks
	_world.pc_class = pc_classes
	_world.pc_gender = pc_gender
	_world.pc_appearance = pc_appearance
	_world.pc_abilities = pc_abilities
	add_child(_main)
	if _hud_off:
		_main.get_node("HUD").visible = false
	# The checks read the camera the module scene placed this frame, so this
	# node's _process runs after the module's (a higher priority runs later).
	process_priority = 100


func _process(_delta: float) -> void:
	if _done or _world == null:
		return
	if not _main.get("loaded"):
		_frames += 1
		if _frames > 5:
			printerr("content_camera: the module did not load: %s" % _world.last_error())
			_finish(3)
		return
	_check_frame()
	for shot in _shots:
		if not shot["done"] and _world.tick() >= shot["tick"] and not _capturing:
			shot["done"] = true
			_capture(shot)
	if _world.tick() >= _ticks and not _capturing:
		_finish(0)


func _check_frame() -> void:
	if _done or _world == null or not _main.get("loaded"):
		return
	var cam: Node = _main.get("_content_camera")
	var kind: String = _world.content_shot_kind()
	if _world.content_letterbox():
		_letterbox += 1
	if _world.dialogue_active():
		var shown: bool = _main.get("_dlg_panel").is_visible_in_tree()
		if shown:
			_panel_shown += 1
		else:
			_panel_hidden += 1
	var orbit_camera: Camera3D = _main.get("camera")
	if kind == "":
		# The orbit camera's near plane comes back with the camera.
		if _was_taking:
			_near_checked += 1
			_check_orbit_back()
			if not is_equal_approx(orbit_camera.near, float(cam._orbit_near)):
				_mismatch("the near plane %s was not restored (%s)" % [orbit_camera.near, cam._orbit_near])
		_was_taking = false
		_animated_check_end()
		return
	# While content owns the camera the near plane is CONTENT_NEAR, which clears a lip of
	# geometry in front of a static camera.
	if not _was_taking:
		_remember_orbit()
	_was_taking = true
	_near_checked += 1
	if not is_equal_approx(orbit_camera.near, float(cam.CONTENT_NEAR)):
		_mismatch("the near plane is %s during a %s shot, expected %s" % [orbit_camera.near, kind, cam.CONTENT_NEAR])
	_kinds_seen[kind] = _kinds_seen.get(kind, 0) + 1
	var serial: int = _world.content_shot_serial()
	if serial != _last_serial:
		_animated_check_end()
		_last_serial = serial
		print("shot: serial=%d kind=%s tick=%d text_chars=%d panel_wanted=%s %s" % [
			serial, kind, _world.tick(), _world.dialogue_entry_text().length(), _world.dialogue_panel_wanted(), _world.content_camera_text()
		])
	var camera: Camera3D = _main.get("camera")
	var eye := camera.global_position
	var expected := Vector3.ZERO
	var speaker: PackedVector3Array = cam.anchors_of(cam.participants[0])
	var listener: PackedVector3Array = cam.anchors_of(cam.participants[1])
	match kind:
		"static", "speakers":
			var pose: PackedVector3Array = _world.content_shot_pose(speaker, listener, eye, cam._blocker_bodies())
			if pose.size() != 3:
				# A held shot (angle 5) leaves the camera where it is.
				if kind == "speakers" and _world.content_dialog_readout()[3] == 1:
					return
				_mismatch("no pose for a %s shot" % kind)
				return
			expected = pose[0]
		"animated":
			var model: Node3D = cam._camera_model(_world.content_shot_model())
			var hook: Node = cam._find_node_ci(model, "camerahook") if model != null else null
			if not (hook is Node3D):
				# The cache has no usable camera model: the scene fell back
				# to the dialogue camera (counted by the scene).
				return
			expected = (hook as Node3D).global_position
			if _animated_start == Vector3.ZERO or not _animated_moved:
				if _animated_start == Vector3.ZERO:
					_animated_start = eye
				elif eye.distance_to(_animated_start) > 0.01:
					_animated_moved = true
	_checked += 1
	if eye.distance_to(expected) > TOLERANCE:
		_mismatch("%s: camera at %s, expected %s (tick %d)" % [kind, eye, expected, _world.tick()])


func _orbit_now() -> Dictionary:
	var p: PackedInt64Array = _world.position_mm(_main._focus())
	return {"yaw": _main._yaw, "pitch": _main._pitch, "distance": _main._distance, "at": Vector2(p[0], p[1]) / 1000.0}


func _remember_orbit() -> void:
	if _orbit_before.is_empty():
		_orbit_before = _orbit_now()


# Content gave the camera back: if the leader stands within the core's radius of where it
# stood, the orbit camera must be exactly as it was (the leader does not move in the opening).
func _check_orbit_back() -> void:
	if _orbit_before.is_empty():
		return
	var now := _orbit_now()
	if now["at"].distance_to(_orbit_before["at"]) <= _world.facing_restore_radius_m():
		for k in ["yaw", "pitch", "distance"]:
			if not is_equal_approx(now[k], _orbit_before[k]):
				_mismatch("the orbit camera %s came back %s, was %s (tick %d, now %s before %s)" % [k, now[k], _orbit_before[k], _world.tick(), now, _orbit_before])
				return
		_orbit_restored += 1
	_orbit_before = {}


# An animated shot must have moved the camera by its end: a flyby that stands
# still is not following its clip.
func _animated_check_end() -> void:
	if _animated_start != Vector3.ZERO:
		if _animated_moved:
			_moved += 1
		else:
			_mismatch("an animated shot never moved the camera")
	_animated_start = Vector3.ZERO
	_animated_moved = false


func _mismatch(text: String) -> void:
	_mismatches += 1
	if _first_mismatch == "":
		_first_mismatch = text


func _capture(shot: Dictionary) -> void:
	_capturing = true
	if DisplayServer.get_name() == "headless":
		print("shot: tick=%d skipped (headless)" % _world.tick())
		_capturing = false
		return
	await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	var err := image.save_png(shot["path"])
	print("shot: tick=%d size=%s err=%d out=%s %s" % [_world.tick(), image.get_size(), err, shot["path"], _world.content_camera_text()])
	_capturing = false


func _finish(code: int) -> void:
	_done = true
	_animated_check_end()
	var cam: Node = _main.get("_content_camera")
	var stats: Dictionary = cam.stats if cam != null else {}
	print("content_camera: shots=%d static=%d animated=%d speakers=%d fallback=%d checked=%d mismatches=%d moved=%d letterbox=%d panel_hidden=%d panel_shown=%d" % [
		stats.get("shots", 0), stats.get("static", 0), stats.get("animated", 0), stats.get("speakers", 0), stats.get("fallback", 0),
		_checked, _mismatches, _moved, _letterbox, _panel_hidden, _panel_shown
	])
	if _first_mismatch != "":
		printerr("content_camera: first mismatch: %s" % _first_mismatch)
	for kind in _expect:
		if not _kinds_seen.has(kind):
			printerr("content_camera: expected a %s shot, saw none" % kind)
			code = 1
	if code == 0 and (_mismatches > 0 or stats.get("shots", 0) == 0):
		code = 1
	print("content_camera: near_checked=%d" % _near_checked)
	print("content_camera: orbit_restored=%d" % _orbit_restored)
	if _main.get("_mouth_sync") != null:
		print("content_camera: mouths=%s" % JSON.stringify(_main._mouth_sync.counts))
	print("module=%s" % _world.module_name())
	print("ticks=%d hash=%s" % [_world.tick(), _world.determinism_hash()])
	get_tree().quit(code)
