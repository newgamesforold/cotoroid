# SPDX-License-Identifier: GPL-3.0-or-later
#
# The frame bench's measurement, as a node, so that the same numbers
# come from the editor binary (smoke/frame_bench.gd adds one and drives the scene) and from an export:
#
#   Cotoroid.console.exe --resolution 1920x1080 --disable-vsync -- --bench-out=<json> \
#       [--bench-warm=<s>] [--bench-span=<s>] [--bench-load-timeout=<s>] [--bench-preset=<name>] --load=<save name>
#
# Waits for the module scene to load and for --bench-warm seconds (default 12), then samples for
# --bench-span seconds (default 20): frame time, GPU time, render CPU time, the main thread's process
# time, draw calls, the frame's phases and the module's section timers (frame_sections.gd). Writes the
# JSON, a picture at the start and one at the end next to it (not headless), prints FRAME_BENCH,
# FRAME_PHASES and FRAME_SECTIONS, and quits. A load that fails or takes longer than
# --bench-load-timeout (default 150 s) ends the run at once (FRAME_BENCH_FAILED <reason>, exit 3).
#
# --bench-preset sets a graphics preset (low, medium, high, ultra), which stays in the settings afterwards.
# The Siloxide frontend has the same options and result (frontends/siloxide/src/bench.rs), and
# tooling/frontend-bench.py compares the two.
#
# In a game start, `ensure(tree)` (title.gd calls it) adds the one probe when --bench-out= is given.
# A second call, or a smoke script that made its own probe, adds nothing: `active` is set by the
# first. A smoke script sets `begin_hook` (scene, now) and `frame_hook` (scene, now) -> bool and may add
# keys to `info`; a frame_hook that returns true has the frame's GPU time counted in gpu_live_ms.
extends Node

const FRAME_SECTIONS := preload("res://scripts/frame_sections.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")

## True once a probe exists (made by `ensure` or by a smoke script): the next one is refused.
static var active := false

## Called once when sampling begins, after `info` has its base keys and before the first picture.
var begin_hook := Callable()
## Called once per sampled frame; returns whether the frame counts as "live" (see the header).
var frame_hook := Callable()
## What the JSON's "info" holds; a smoke script adds its own keys in begin_hook.
var info := {}

var _warm := 12.0
var _span := 20.0
var _out := ""
var _load_timeout := 150.0
var _preset := ""
var _started := -1.0
var _load_s := 0.0
var _sampling := false
var _last := 0
# When counting begins: saving the picture stalls the game, which then catches up with several physics steps a frame.
const SETTLE := 0.5
var _count_from := 0.0
var _frame: Array = []
var _gpu: Array = []
var _gpu_live: Array = []
var _render_cpu: Array = []
var _process_ms: Array = []
var _draws: Array = []
# The phases of the main thread's frame (physics steps, the process callbacks, draw submission), in ms,
# and the module's section timers (frame_sections.gd), in ms by name.
var _phase := {"physics": [], "process": [], "draw": [], "other": []}
var _sections := {}
var _section_frames := 0
# The phases of the last complete frame, [physics, process, draw, other] ms, until taken.
var _closed: Array = []
var _t_physics := -1
var _frame_physics := -1
var _t_process := -1
var _t_pre := -1
var _t_post := -1
var _seen_module := false
var _quitting := false


## Whether the command line asks for a bench (--bench-out= among the user arguments).
static func wanted() -> bool:
	for arg in OS.get_cmdline_user_args():
		if String(arg).begins_with("--bench-out="):
			return true
	return false


## Adds the probe to the root when a bench is asked for and none exists yet. Safe to call twice.
static func ensure(tree: SceneTree) -> void:
	if active or not wanted():
		return
	active = true
	tree.root.add_child.call_deferred(load("res://scripts/frame_probe.gd").new())


## The puffs a modern smoke, steam or cloud view draws now (its built amount times the tier's share).
static func drawn(view: GPUParticles3D) -> int:
	return ceili(float(view.amount) * view.amount_ratio) if view.emitting else 0


static func stats(samples: Array) -> Dictionary:
	if samples.is_empty():
		return {"mean": 0.0, "p50": 0.0, "p95": 0.0, "p99": 0.0, "max": 0.0}
	var sorted := samples.duplicate()
	sorted.sort()
	var n := sorted.size()
	var sum := 0.0
	for x in sorted:
		sum += float(x)
	return {"mean": sum / n, "p50": sorted[n / 2], "p95": sorted[int(n * 0.95)], "p99": sorted[int(n * 0.99)], "max": sorted[n - 1]}


func _init() -> void:
	active = true
	name = "FrameProbe"
	process_mode = Node.PROCESS_MODE_ALWAYS
	# After every other node's _process, so that the section timers of the frame are all in.
	process_priority = 1000000


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--bench-warm="):
			_warm = arg.get_slice("=", 1).to_float()
		elif arg.begins_with("--bench-span="):
			_span = arg.get_slice("=", 1).to_float()
		elif arg.begins_with("--bench-out="):
			_out = arg.trim_prefix("--bench-out=")
		elif arg.begins_with("--bench-load-timeout="):
			_load_timeout = maxf(arg.get_slice("=", 1).to_float(), 5.0)
		elif arg.begins_with("--bench-preset="):
			_preset = arg.get_slice("=", 1)
	if _out.is_empty():
		push_error("frame_bench: --bench-out=<json> is required")
		_quitting = true
		get_tree().quit(2)
		return
	if _preset != "":
		var refused: String = SETTINGS.set_value(GRAPHICS.PRESET, _preset)
		if refused != "":
			push_error("frame_bench: " + refused)
			_quitting = true
			get_tree().quit(2)
			return
		SETTINGS.apply_graphics()
	RenderingServer.viewport_set_measure_render_time(get_tree().root.get_viewport_rid(), true)


func _process(_delta: float) -> void:
	if _quitting:
		return
	var scene := get_tree().current_scene
	if scene == null or not scene.scene_file_path.ends_with("module.tscn") or not scene.get("loaded"):
		_watch_load(scene)
		return
	var now := Time.get_ticks_msec() / 1000.0
	if _started < 0.0:
		_started = now
		# From engine start to the first frame with the module loaded (the save load and the area build).
		_load_s = now
	if not _sampling:
		if now - _started >= _warm:
			_begin_sampling(scene, now)
		return
	var usec := Time.get_ticks_usec()
	if now < _count_from:
		_last = usec
		FRAME_SECTIONS.take()
		_closed = []
		return
	_frame.append((usec - _last) / 1000.0)
	_last = usec
	var viewport := get_tree().root.get_viewport_rid()
	var gpu_now := RenderingServer.viewport_get_measured_render_time_gpu(viewport)
	_gpu.append(gpu_now)
	if frame_hook.is_valid() and bool(frame_hook.call(scene, now)):
		_gpu_live.append(gpu_now)
	_render_cpu.append(RenderingServer.viewport_get_measured_render_time_cpu(viewport))
	_process_ms.append(Performance.get_monitor(Performance.TIME_PROCESS) * 1000.0)
	_draws.append(Performance.get_monitor(Performance.RENDER_TOTAL_DRAW_CALLS_IN_FRAME))
	_take_phases()
	if now - _count_from >= _span:
		_finish()


# Once per sampled frame, at the end of its process phase (the probe runs last): the module's section
# totals of this frame, and the phases of the last complete frame (`_on_process_frame` closes a frame
# when the next one starts): the physics steps (the core's ticks run there), the process callbacks
# (scripts, animation players), draw submission (frame_pre_draw to frame_post_draw), and the rest
# (input, waits). Headless runs draw nothing, so they have sections but no phases.
func _take_phases() -> void:
	var sections := FRAME_SECTIONS.take()
	_section_frames += 1
	for key in sections:
		if not _sections.has(key):
			var zeros: Array = []
			zeros.resize(_section_frames - 1)
			zeros.fill(0.0)
			_sections[key] = zeros
		_sections[key].append(sections[key] / 1000.0)
	for key in _sections:
		if _sections[key].size() < _section_frames:
			_sections[key].append(0.0)
	if _closed.is_empty():
		return
	_phase.physics.append(_closed[0])
	_phase.process.append(_closed[1])
	_phase.draw.append(_closed[2])
	_phase.other.append(_closed[3])
	_closed = []


func _on_physics_frame() -> void:
	if _t_physics < 0:
		_t_physics = Time.get_ticks_usec()


func _on_process_frame() -> void:
	var now := Time.get_ticks_usec()
	# The frame that started at the last process_frame is complete once its draw has ended.
	if _t_process >= 0 and _t_pre >= _t_process and _t_post >= _t_pre:
		var start := _frame_physics if _frame_physics >= 0 and _frame_physics <= _t_process else _t_process
		var physics := (_t_process - start) / 1000.0
		var process := (_t_pre - _t_process) / 1000.0
		var draw := (_t_post - _t_pre) / 1000.0
		# From this frame's start (its physics, or its process) to the next frame's.
		var next_start := _t_physics if _t_physics >= 0 else now
		var whole := (next_start - start) / 1000.0
		_closed = [physics, process, draw, maxf(whole - physics - process - draw, 0.0)]
	_t_process = now
	_frame_physics = _t_physics
	_t_physics = -1


func _on_pre_draw() -> void:
	_t_pre = Time.get_ticks_usec()


func _on_post_draw() -> void:
	_t_post = Time.get_ticks_usec()


# Before the module has loaded: a load that failed (the module shows "load failed", or the game went
# back to the title) or that takes longer than --bench-load-timeout ends the run at once with the
# reason, instead of leaving a black window until the caller's timeout.
func _watch_load(scene: Node) -> void:
	var reason := ""
	if scene != null and scene.scene_file_path.ends_with("module.tscn"):
		_seen_module = true
		var text: String = str(scene.label.text) if scene.get("label") != null else ""
		if text.begins_with("load failed") or text.begins_with("returning to the main menu") or text.contains("cannot be combined"):
			reason = text.get_slice("\n", 0)
	elif scene != null and _seen_module:
		reason = "the game left the module scene (%s)" % scene.scene_file_path
	if reason == "" and Time.get_ticks_msec() / 1000.0 > _load_timeout:
		reason = "the module did not load within %d s" % int(_load_timeout)
	if reason != "":
		_quitting = true
		printerr("frame_bench: NO RESULT: %s" % reason)
		print("FRAME_BENCH_FAILED %s" % reason)
		get_tree().quit(3)


func _begin_sampling(scene: Node, now: float) -> void:
	_sampling = true
	_started = now
	var tree := get_tree()
	var root := tree.root
	FRAME_SECTIONS.on = true
	FRAME_SECTIONS.take()
	tree.physics_frame.connect(_on_physics_frame)
	tree.process_frame.connect(_on_process_frame)
	RenderingServer.frame_pre_draw.connect(_on_pre_draw)
	RenderingServer.frame_post_draw.connect(_on_post_draw)
	info = {
		"size": [root.size.x, root.size.y],
		"scale": root.scaling_3d_scale,
		"msaa": root.msaa_3d,
		"vsync": DisplayServer.window_get_vsync_mode(),
		"mode": DisplayServer.window_get_mode(),
		"max_fps": Engine.max_fps,
		"preset": str(SETTINGS.get_value(GRAPHICS.PRESET)),
		"adapter": RenderingServer.get_video_adapter_name(),
		"tick": scene.world.tick() if scene.get("world") != null else -1,
		"nodes": Performance.get_monitor(Performance.OBJECT_NODE_COUNT),
		"gpu_particles": _visible(scene, "GPUParticles3D"),
		"cpu_particles": _visible(scene, "CPUParticles3D"),
		"omni_lights": _visible(scene, "OmniLight3D"),
		"vram_mb": Performance.get_monitor(Performance.RENDER_VIDEO_MEM_USED) / 1048576.0,
		# Textures only (converter v19 stores them block-compressed).
		"texture_vram_mb": Performance.get_monitor(Performance.RENDER_TEXTURE_MEM_USED) / 1048576.0,
		"load_s": _load_s,
		"smoke_views": _smoke_views(scene),
	}
	if begin_hook.is_valid():
		begin_hook.call(scene, now)
	if DisplayServer.get_name() != "headless":
		var image := root.get_texture().get_image()
		image.resize(1280, maxi(1280 * root.size.y / maxi(root.size.x, 1), 1))
		image.save_png(_out.get_basename() + ".png")
	_last = Time.get_ticks_usec()
	_count_from = _last / 1000000.0 + SETTLE


func _visible(scene: Node, type: String) -> int:
	var count := 0
	for node in scene.find_children("*", type, true, false):
		if node is Node3D and node.is_visible_in_tree():
			count += 1
	return count


func _smoke_views(scene: Node) -> Dictionary:
	var out := {"views": 0, "fill": 0, "puffs": 0}
	for node in scene.find_children("*", "GPUParticles3D", true, false):
		var view := node as GPUParticles3D
		if not view.is_visible_in_tree() or not ["smoke", "steam", "cloud"].has(str(view.get_meta("fx_kind", ""))):
			continue
		out.views += 1
		out.fill += 1 if bool(view.get_meta("fx_fill", false)) else 0
		out.puffs += drawn(view)
	return out


# Which frames were the slowest ten, in order. Those of the game are spread out; many at the start are the probe's.
func _slowest_at() -> Array:
	var order := range(_frame.size())
	order.sort_custom(func(a: int, b: int) -> bool: return _frame[a] > _frame[b])
	var slowest := order.slice(0, 10)
	slowest.sort()
	return slowest


func _finish() -> void:
	_quitting = true
	var tree := get_tree()
	if DisplayServer.get_name() != "headless":
		var last := tree.root.get_texture().get_image()
		last.resize(1280, maxi(1280 * tree.root.size.y / maxi(tree.root.size.x, 1), 1))
		last.save_png(_out.get_basename() + "_end.png")
	var frame := stats(_frame)
	var gpu := stats(_gpu)
	var gpu_live := stats(_gpu_live)
	var result := {"count": _frame.size(), "live_frames": _gpu_live.size(), "gpu_live_ms": gpu_live, "frame_ms": frame, "gpu_ms": gpu, "render_cpu_ms": stats(_render_cpu),
		"process_ms": stats(_process_ms), "draws": stats(_draws), "slowest_at": _slowest_at(), "info": info}
	var phases := {}
	for key in _phase:
		phases[key] = stats(_phase[key])
	result["phases_ms"] = phases
	var sections := {}
	for key in _sections:
		sections[str(key)] = stats(_sections[key])
	result["sections_ms"] = sections
	var file := FileAccess.open(_out, FileAccess.WRITE)
	if file == null:
		push_error("frame_bench: cannot write the result file")
		tree.quit(2)
		return
	file.store_string(JSON.stringify(result))
	file.close()
	print("FRAME_BENCH frames=%d frame_p50=%.2f frame_p95=%.2f frame_p99=%.2f gpu_p50=%.2f vram_mb=%.0f live_frames=%d gpu_live_p50=%.2f texture_vram_mb=%.0f load_s=%.1f" % [
		_frame.size(), frame.p50, frame.p95, frame.p99, gpu.p50, info.vram_mb, _gpu_live.size(), gpu_live.p50,
		info.texture_vram_mb, info.load_s])
	# The frame's phases and the module's sections by mean, the largest first (ms a frame).
	print("FRAME_PHASES " + " ".join(PackedStringArray(phases.keys().map(func(k): return "%s=%.2f/%.2f" % [k, phases[k].mean, phases[k].p50]))))
	var names := sections.keys()
	names.sort_custom(func(a, b): return sections[a].mean > sections[b].mean)
	print("FRAME_SECTIONS " + " ".join(PackedStringArray(names.map(func(k): return "%s=%.3f" % [k, sections[k].mean]))))
	tree.quit()
