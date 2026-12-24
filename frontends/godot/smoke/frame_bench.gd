# SPDX-License-Identifier: GPL-3.0-or-later
#
# Frame times of a loaded module, for tooling/frame-bench.sh. Run as a script so that the module
# scene is the current scene, as in play:
#
#   godot --path frontends/godot -s res://smoke/frame_bench.gd -- --bench-out=<json> \
#       [--bench-warm=<s>] [--bench-span=<s>] <the module's own arguments>
#
# The measurement itself is scripts/frame_probe.gd, which also runs in an export (the installed game
# takes `-- --bench-out=<json> --load=<save>` and benches itself, no script needed); this script adds
# the probe and, on top of it, the scene drivers below.
#
# Waits for the module to load and for --bench-warm seconds, then samples for --bench-span seconds.
# Options for what the camera and the scene do while it samples (all off by default):
#   --bench-zoom=<m>        hold the orbit camera this far from the leader (close-up combat)
#   --bench-orbit=<deg>     turn the orbit camera this many degrees a second (a moving camera)
#   --bench-fightcam=<m>    put the camera <m> metres to the side of the leader and the nearest other
#                           creature, looking at their midpoint (a fight seen close up), if one is within 30 m
#   --bench-smokecam=<m>    put the camera <m> metres from the smoke emitter that draws the most puffs (fill smoke
#                           first), on the side towards the leader, looking at it; under 0.5 it stands in the smoke
#                           and looks level through it
#   --bench-cam=x,y,z,lx,ly,lz  hold the camera at the world point x,y,z looking at lx,ly,lz, with the interface
#                           hidden (the same view with and without --classic-fx; the leader and every fill smoke
#                           emitter are printed)
#   --bench-hide=<prefix>   hide every node whose name starts with <prefix> (which emitter makes what you see)
#   --bench-unpause         take the tactical pause off when sampling starts (a save that loads paused)
#   --bench-nades=<n>       every --bench-nade-every seconds (default 4) throw <n> explosions of the
#                           game's grenade class (the model comes from the gallery's picks file under
#                           output folder of the gallery, never from this repository) round the leader
#   --bench-load-timeout=<s>  give up (and quit at once, with the reason) if the module has not loaded by then
#                           (default 150); a load that fails ends the run at once too (FRAME_BENCH_FAILED <reason>)
# The result also has the GPU time of the frames in which an explosion was alive (gpu_live_p50).
# Writes the JSON, a picture next to it (not headless), and prints FRAME_BENCH <numbers>.
extends SceneTree

const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const PICK := preload("res://smoke/effects_gallery_pick.gd")
const FRAME_PROBE := preload("res://scripts/frame_probe.gd")

var _zoom := 0.0
var _orbit := 0.0
var _fightcam := 0.0
var _smokecam := -1.0
var _smoke_view: GPUParticles3D
var _fixed_cam: PackedFloat64Array = []
var _hide := ""
var _bench_camera: Camera3D
var _unpause := false
var _scene: Node
var _nades := 0
var _nade_every := 4.0
var _nade_next := 0.0
var _grenade := {}
var _last_sample := 0.0
var _probe: Node


func _initialize() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--bench-zoom="):
			_zoom = arg.get_slice("=", 1).to_float()
		elif arg.begins_with("--bench-orbit="):
			_orbit = arg.get_slice("=", 1).to_float()
		elif arg == "--bench-unpause":
			_unpause = true
		elif arg.begins_with("--bench-fightcam="):
			_fightcam = arg.get_slice("=", 1).to_float()
		elif arg.begins_with("--bench-smokecam="):
			_smokecam = arg.get_slice("=", 1).to_float()
		elif arg.begins_with("--bench-hide="):
			_hide = arg.get_slice("=", 1)
		elif arg.begins_with("--bench-cam="):
			_fixed_cam = arg.get_slice("=", 1).split_floats(",")
			if _fixed_cam.size() != 6:
				push_error("frame_bench: --bench-cam needs six numbers")
				_fixed_cam = []
		elif arg.begins_with("--bench-nades="):
			_nades = arg.get_slice("=", 1).to_int()
		elif arg.begins_with("--bench-nade-every="):
			_nade_every = maxf(arg.get_slice("=", 1).to_float(), 0.5)
	if not FRAME_PROBE.wanted():
		push_error("frame_bench: --bench-out=<json> is required")
		quit(2)
		return
	# The probe sets FRAME_PROBE.active itself, so the game's own hook (title.gd) adds no second one.
	_probe = FRAME_PROBE.new()
	_probe.begin_hook = _begin_sampling
	_probe.frame_hook = _drive_scene
	root.add_child(_probe)
	change_scene_to_file.call_deferred("res://scenes/module.tscn")


# Sampling begins (called by the probe, which has put the base keys in its `info`).
func _begin_sampling(scene: Node, now: float) -> void:
	var info: Dictionary = _probe.info
	_nade_next = now
	_last_sample = now
	_scene = scene
	if _unpause and scene.get("world") != null and scene.world.tactical_pause():
		scene.world.set_tactical_pause(false)
	if _fightcam > 0.0:
		RenderingServer.frame_pre_draw.connect(_fight_camera)
	if _nades > 0:
		_grenade = _find_grenade(scene)
		if _grenade.is_empty():
			printerr("frame_bench: no grenade model (run the effects gallery with --profile first); --bench-nades ignored")
			_nades = 0
	info["zoom"] = _zoom
	info["orbit"] = _orbit
	info["nades"] = _nades
	info["fightcam"] = _fightcam
	info["smokecam"] = _smokecam
	if _smokecam >= 0.0:
		_smoke_view = _pick_smoke(scene)
		if _smoke_view == null:
			printerr("frame_bench: no smoke view in the scene; --bench-smokecam ignored")
		else:
			RenderingServer.frame_pre_draw.connect(_smoke_camera)
			_smoke_camera()
			print("frame_bench: smoke camera on %s at %s" % [info.smoke_target, _smoke_view.global_position])
	if _smokecam >= 0.0 or _fixed_cam.size() == 6:
		var leader_world: Object = scene.get("world")
		if leader_world != null:
			print("frame_bench: leader at %s" % [leader_world.interpolated_position(int(scene.call("_focus")))])
		# Every smoke, steam and cloud view, to pick a --bench-cam from: where it stands, its model node, whether it is fill
		# smoke, the puffs it asks for and draws, its haze body, and the size and alpha factors its tier gives it.
		for node in scene.find_children("*", "GPUParticles3D", true, false):
			var view := node as GPUParticles3D
			if not ["smoke", "steam", "cloud"].has(str(view.get_meta("fx_kind", ""))):
				continue
			var material := view.material_override as ShaderMaterial
			print("frame_bench: %s %s %s fill %s demand %d drawn %d haze %s scale %.2f gain %s" % [view.get_meta("fx_kind"),
				view.global_position, view.get_parent().name, view.get_meta("fx_fill", false), int(view.get_meta("fx_demand", 0)),
				FRAME_PROBE.drawn(view), view.get_meta("fx_haze_on", false), float(view.get_meta("fx_scale_k", 1.0)),
				material.get_shader_parameter("gain") if material != null else "-"])
	if _hide != "":
		var hidden := 0
		for node in scene.find_children(_hide + "*", "Node3D", true, false):
			(node as Node3D).visible = false
			hidden += 1
		info["hidden"] = hidden
		print("frame_bench: hid %d nodes named %s*" % [hidden, _hide])
	if _fixed_cam.size() == 6:
		info["cam"] = Array(_fixed_cam)
		# A still of the world: a conversation's veil or letterbox would cover it.
		for layer in scene.find_children("*", "CanvasLayer", true, false):
			(layer as CanvasLayer).visible = false
		RenderingServer.frame_pre_draw.connect(_fixed_camera)
		_fixed_camera()


# ---- what the camera and the scene do while sampling (the options in the header) ----

# Once per sampled frame (called by the probe): hold the zoom, turn the camera, throw the explosions
# when due. Returns whether an explosion is alive, which the probe counts as a live frame.
func _drive_scene(scene: Node, now: float) -> bool:
	var dt := now - _last_sample
	_last_sample = now
	if _zoom > 0.0:
		scene.set("_distance", _zoom)
	if _orbit != 0.0:
		scene.set("_yaw", float(scene.get("_yaw")) + deg_to_rad(_orbit) * dt)
	if _nades > 0 and now >= _nade_next:
		_nade_next = now + _nade_every
		_throw(scene)
	return _explosions_live(scene) > 0


# How many explosion effects are alive now (visual_fx.gd owns them).
func _explosions_live(scene: Node) -> int:
	var fx: Variant = scene.get("_visual_fx")
	if not fx is Node:
		return 0
	var count := 0
	for child in (fx as Node).get_children():
		if child.get_script() == EXPLOSION:
			count += 1
	return count


# The newest gallery picks file's first grenade-class model that classifies as an explosion
# here: {"resref", "spec"}, or {} (the picks file holds resrefs only and lives in the gallery's output folder).
func _find_grenade(scene: Node) -> Dictionary:
	var dir := PICK.log_dir()
	var newest := ""
	var newest_time := 0
	for file in DirAccess.get_files_at(dir):
		if file.begins_with("picks-") and file.ends_with(".json"):
			var t := FileAccess.get_modified_time(dir.path_join(file))
			if t > newest_time:
				newest_time = t
				newest = dir.path_join(file)
	if newest == "":
		return {}
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(newest))
	if not parsed is Dictionary:
		return {}
	for cand in parsed.get("candidates", {}).get("grenade", []):
		var model: Node3D = scene.instance_model(str(cand.get("resref", "")))
		if model == null:
			continue
		var spec: Dictionary = EXPLOSION.classify(model)
		model.free()
		if not spec.is_empty():
			print("frame_bench: grenade class model found (%d picks)" % parsed.candidates.grenade.size())
			return {"resref": str(cand.resref), "spec": spec}
	return {}


# `_nades` explosions on a ring of 3 m round the leader, as visual_fx.gd would play them.
func _throw(scene: Node) -> void:
	var fx: Node = scene.get("_visual_fx")
	var world: Object = scene.get("world")
	var leader: int = scene.call("_focus")
	var centre: Vector3 = world.interpolated_position(leader)
	for k in _nades:
		var angle := TAU * float(k) / float(_nades)
		var at := centre + Vector3(cos(angle), 0.0, sin(angle)) * (3.0 if _nades > 1 else 0.0)
		var root: Node3D = EXPLOSION.new()
		root.build(_grenade.spec)
		root.top_level = true
		fx.add_child(root)
		root.global_position = at
		root.set_meta("lift", 0.0)
		fx._live.append({"node": root, "left": float(_grenade.spec.life), "offset": Vector3.ZERO})
		fx._leave_scorch(root, at)


# Just before each frame is drawn (after the module has placed its own camera): stands the camera
# beside the leader and the nearest other living creature, looking at the middle of the pair.
func _fight_camera() -> void:
	if _scene == null or not is_instance_valid(_scene):
		return
	var world: Object = _scene.get("world")
	var camera: Camera3D = _scene.get("camera")
	if world == null or camera == null:
		return
	var leader: int = _scene.call("_focus")
	var from: Vector3 = world.interpolated_position(leader)
	var best := -1
	var best_gap := 30.0
	for i in int(world.entity_count()):
		if i == leader or str(world.entity_kind(i)) != "creature" or not world.entity_alive(i):
			continue
		var gap := from.distance_to(world.interpolated_position(i))
		if gap < best_gap:
			best_gap = gap
			best = i
	if best < 0:
		return
	_probe.info["fight_gap_m"] = best_gap
	var other: Vector3 = world.interpolated_position(best)
	var mid := (from + other) * 0.5 + Vector3(0.0, 1.0, 0.0)
	var along := other - from
	along.y = 0.0
	var side := along.cross(Vector3.UP).normalized() if along.length() > 0.05 else Vector3.RIGHT
	camera.global_position = mid + side * _fightcam + Vector3(0.0, 0.5, 0.0)
	camera.look_at(mid)


# ---- smoke (--bench-smokecam) ----

# The smoke view the camera looks at: fill smoke before any other, then the most puffs drawn.
func _pick_smoke(scene: Node) -> GPUParticles3D:
	var best: GPUParticles3D = null
	var best_key := -1
	for node in scene.find_children("*", "GPUParticles3D", true, false):
		var view := node as GPUParticles3D
		var kind := str(view.get_meta("fx_kind", ""))
		if not view.is_visible_in_tree() or not view.emitting or not (kind == "smoke" or kind == "cloud"):
			continue
		var key := FRAME_PROBE.drawn(view) + (100000 if bool(view.get_meta("fx_fill", false)) else 0)
		if key > best_key:
			best_key = key
			best = view
	if best != null:
		_probe.info["smoke_target"] = {"kind": str(best.get_meta("fx_kind")), "fill": bool(best.get_meta("fx_fill", false)), "puffs": FRAME_PROBE.drawn(best)}
	return best


# Just before each frame is drawn: the camera `_smokecam` metres from the chosen emitter, on the leader's side of it,
# a metre up, looking at a point a metre above the emitter.
func _smoke_camera() -> void:
	if _scene == null or not is_instance_valid(_scene) or not is_instance_valid(_smoke_view):
		return
	var world: Object = _scene.get("world")
	if world == null:
		return
	var camera := _own_camera()
	var at := _smoke_view.global_position
	var toward: Vector3 = world.interpolated_position(int(_scene.call("_focus"))) - at
	toward.y = 0.0
	var side := toward.normalized() if toward.length() > 0.05 else Vector3.BACK
	var look := at + Vector3(0.0, 1.0, 0.0)
	camera.global_position = look + side * _smokecam + Vector3(0.0, 0.2, 0.0)
	# Inside the smoke (under half a metre) the camera looks level through it, away from the leader: aimed at the
	# point just below it, `look_at` warned every frame (target and up colinear), and the warnings cost 40 ms a frame.
	camera.look_at(look if _smokecam >= 0.5 else camera.global_position - side)


# Just before each frame is drawn: the camera where --bench-cam put it.
func _fixed_camera() -> void:
	if _scene == null or not is_instance_valid(_scene):
		return
	var camera := _own_camera()
	camera.global_position = Vector3(_fixed_cam[0], _fixed_cam[1], _fixed_cam[2])
	camera.look_at(Vector3(_fixed_cam[3], _fixed_cam[4], _fixed_cam[5]))


# The bench's own camera, made current every frame: the module's camera, a conversation's or a cutscene's would
# otherwise take the view back. It copies the lens of the camera it replaces.
func _own_camera() -> Camera3D:
	if not is_instance_valid(_bench_camera):
		var was := root.get_viewport().get_camera_3d()
		_bench_camera = Camera3D.new()
		_bench_camera.name = "BenchSmokeCamera"
		if was != null:
			_bench_camera.fov = was.fov
			_bench_camera.near = was.near
			_bench_camera.far = was.far
			_bench_camera.cull_mask = was.cull_mask
			_bench_camera.environment = was.environment
			_bench_camera.attributes = was.attributes
		_scene.add_child(_bench_camera)
	if not _bench_camera.current:
		_bench_camera.make_current()
	return _bench_camera
