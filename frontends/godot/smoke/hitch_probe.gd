# SPDX-License-Identifier: GPL-3.0-or-later
#
# Finds the frames that stall while a scripted event plays, and what they spent their time on. Run as a
# script so that the module scene is the current scene, as in play:
#
#   godot --path frontends/godot --resolution 1280x720 -w --disable-vsync -s res://smoke/hitch_probe.gd -- \
#       --load=<save> --profile=<p> --start-veil=1 --mute --settings=<cfg> \
#       [--hitch-target=<index>] [--hitch-ms=<ms>] [--hitch-warm=<s>] [--hitch-span=<s>] [--hitch-shot=<png>]
#       [--hitch-nodes]
#
# Loads the save, waits --hitch-warm seconds (default 3), then for --hitch-span seconds (default 20) sends
# the leader at the entity --hitch-target (as a click on it does, again whenever nothing else goes on),
# answers a conversation with its first reply and skips a line after two seconds. Every frame longer
# than --hitch-ms (default 25) is printed with the core's tick, the frame's phases, the pipelines compiled in
# it, the timers of load_profile.gd that ran in it and the module's largest sections:
#   HITCH tick=<n> ms=<t> physics= process= draw= pipelines=<canvas,mesh,surface,draw,specialization> ...
# and at the end one line, `HITCH_SUMMARY frames= p50= over= worst= lost=` (lost: the time over
# --hitch-ms, summed). --hitch-nodes also prints, for every frame that compiled a pipeline, the meshes and particles
# that were added or took another material since the frame before (HITCH_NODE lines); looking for
# them costs a few milliseconds a frame, so read the times from a run without it. To see a first start's compiles, point APPDATA at an empty folder. Counts and
# times only, never text. HITCH_REHEARSAL says what each part of effect_rehearsal.gd took on the main
# thread under the loading screen (its drawing, which compiles the most, is not in it).
extends SceneTree

const LOAD_PROFILE := preload("res://scripts/load_profile.gd")
const FRAME_SECTIONS := preload("res://scripts/frame_sections.gd")
const PIPELINES := [
	Performance.PIPELINE_COMPILATIONS_CANVAS, Performance.PIPELINE_COMPILATIONS_MESH,
	Performance.PIPELINE_COMPILATIONS_SURFACE, Performance.PIPELINE_COMPILATIONS_DRAW,
	Performance.PIPELINE_COMPILATIONS_SPECIALIZATION,
]
## Longest time to wait for the load, in seconds.
const LOAD_TIMEOUT := 120.0
## How often the leader is sent on and a line may be skipped, in seconds.
const DRIVE_EVERY := 0.5
const SKIP_AFTER := 2.0

var _target := -1
var _limit := 25.0
var _warm := 3.0
var _span := 20.0
var _shot := ""
var _loaded_at := -1.0
var _sampling := false
var _done := false
var _drive_next := 0.0
var _line_since := 0.0
var _line := -1
var _frames: Array = []
var _over := 0
var _lost := 0.0
var _worst := 0.0
var _last := 0
var _t_physics := -1
var _t_process := -1
var _t_pre := -1
var _t_post := -1
var _pipelines: Array = []
var _nodes := false
var _looks := {}


func _initialize() -> void:
	for arg in OS.get_cmdline_user_args():
		var value := arg.get_slice("=", 1)
		if arg.begins_with("--hitch-target="):
			_target = value.to_int()
		elif arg.begins_with("--hitch-ms="):
			_limit = value.to_float()
		elif arg.begins_with("--hitch-warm="):
			_warm = value.to_float()
		elif arg.begins_with("--hitch-span="):
			_span = value.to_float()
		elif arg.begins_with("--hitch-shot="):
			_shot = arg.trim_prefix("--hitch-shot=")
		elif arg == "--hitch-nodes":
			_nodes = true
	LOAD_PROFILE.enable()
	physics_frame.connect(_on_physics)
	process_frame.connect(_on_frame)
	RenderingServer.frame_pre_draw.connect(func() -> void: _t_pre = Time.get_ticks_usec())
	RenderingServer.frame_post_draw.connect(func() -> void: _t_post = Time.get_ticks_usec())
	change_scene_to_file.call_deferred("res://scenes/module.tscn")


func _on_physics() -> void:
	if _t_physics < 0:
		_t_physics = Time.get_ticks_usec()


# A frame ends where the next one starts: at its first physics step, or here when it has none.
func _on_frame() -> void:
	var now := Time.get_ticks_usec()
	var seconds := now / 1000000.0
	var scene := current_scene
	if _done:
		return
	if scene == null or not scene.get("loaded") or scene.get("_module_rebuilding"):
		if seconds > LOAD_TIMEOUT:
			_done = true
			print("HITCH_FAILED the module did not load")
			quit(3)
		return
	if _loaded_at < 0.0:
		_loaded_at = seconds
	var world: Object = scene.get("world")
	if not _sampling:
		if seconds - _loaded_at >= _warm:
			_sampling = true
			if world.tactical_pause():
				world.set_tactical_pause(false)
			var rehearsed := PackedStringArray()
			var rehearsal := 0.0
			for phase in LOAD_PROFILE._usec:
				if str(phase).begins_with("rehears"):
					rehearsal = LOAD_PROFILE.ms("rehearsal_total")
					rehearsed.append("%s=%.1f/%d" % [str(phase).trim_prefix("rehearse_"), LOAD_PROFILE.ms(phase), LOAD_PROFILE.count(phase)])
			print("HITCH_REHEARSAL ms=%.1f %s" % [rehearsal, " ".join(rehearsed)])
			LOAD_PROFILE.enable()
			FRAME_SECTIONS.on = true
			FRAME_SECTIONS.take()
			_pipelines = _pipeline_counts()
			_loaded_at = seconds
			print("HITCH_START tick=%d" % world.tick())
	else:
		_close_frame(world, now)
		_drive(world, seconds)
		if seconds - _loaded_at >= _span:
			_finish(world)
	_last = _t_physics if _t_physics >= 0 else now
	_t_process = now
	_t_physics = -1


func _pipeline_counts() -> Array:
	return PIPELINES.map(func(m): return int(Performance.get_monitor(m)))


func _close_frame(world: Object, now: int) -> void:
	var next := _t_physics if _t_physics >= 0 else now
	var ms := (next - _last) / 1000.0
	_frames.append(ms)
	var sections := FRAME_SECTIONS.take()
	var counts := _pipeline_counts()
	if _nodes:
		_note_nodes(world, counts != _pipelines)
	if ms > _limit:
		_over += 1
		_lost += ms - _limit
		_worst = maxf(_worst, ms)
		var parts := PackedStringArray()
		parts.append("HITCH tick=%d ms=%.1f physics=%.1f process=%.1f draw=%.1f" % [world.tick(), ms,
			(_t_process - _last) / 1000.0, (_t_pre - _t_process) / 1000.0, (_t_post - _t_pre) / 1000.0])
		var compiled := PackedStringArray()
		for i in counts.size():
			compiled.append(str(counts[i] - _pipelines[i]))
		parts.append("pipelines=" + ",".join(compiled))
		for phase in LOAD_PROFILE._usec:
			if LOAD_PROFILE.ms(phase) >= 1.0:
				parts.append("%s=%.1f/%d" % [phase, LOAD_PROFILE.ms(phase), LOAD_PROFILE.count(phase)])
		var names := sections.keys()
		names.sort_custom(func(a, b): return sections[a] > sections[b])
		for section in names.slice(0, 3):
			if sections[section] >= 1000:
				parts.append("%s=%.1f" % [section, sections[section] / 1000.0])
		for model in LOAD_PROFILE.models:
			parts.append("model:%s" % model[0])
		print(" ".join(parts))
	_pipelines = counts
	LOAD_PROFILE.enable()


# What each mesh and particle node of the scene draws with; prints what changed when `say`.
func _note_nodes(world: Object, say: bool) -> void:
	var looks := {}
	for node in root.find_children("*", "GeometryInstance3D", true, false):
		var g := node as GeometryInstance3D
		var look := [g.material_override, g.material_overlay, g.transparency > 0.0, g.is_visible_in_tree()]
		if g is MeshInstance3D and g.mesh != null:
			for i in g.mesh.get_surface_count():
				look.append(g.get_active_material(i))
		looks[g.get_instance_id()] = look
		if say and not _looks.is_empty() and _looks.get(g.get_instance_id()) != look:
			var said := PackedStringArray()
			for part in look:
				if part is ShaderMaterial and part.shader != null:
					said.append("shader:%s#%d" % [part.shader.resource_path.get_file(), hash(part.shader.code)])
				else:
					said.append(part.get_class() if part is Object else str(part))
			print("HITCH_NODE tick=%d %s %s %s" % [world.tick(), "changed" if _looks.has(g.get_instance_id()) else "new",
				str(root.get_path_to(g)).right(90), " ".join(said)])
	_looks = looks


func _drive(world: Object, seconds: float) -> void:
	if seconds < _drive_next:
		return
	_drive_next = seconds + DRIVE_EVERY
	if world.dialogue_active():
		var node: int = world.dialogue_node()
		if node != _line:
			_line = node
			_line_since = seconds
		elif seconds - _line_since > SKIP_AFTER:
			world.skip_node()
			world.select_reply(0)
	elif _target >= 0:
		_line = -1
		world.interact(_target)


func _finish(world: Object) -> void:
	_done = true
	if _shot != "":
		root.get_texture().get_image().save_png(_shot)
	var sorted := _frames.duplicate()
	sorted.sort()
	print("HITCH_SUMMARY tick=%d frames=%d p50=%.1f over=%d worst=%.1f lost=%.1f" % [world.tick(), sorted.size(),
		sorted[sorted.size() / 2] if not sorted.is_empty() else 0.0, _over, _worst, _lost])
	quit()
