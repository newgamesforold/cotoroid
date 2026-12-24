# SPDX-License-Identifier: GPL-3.0-or-later
#
# Plays a recorded playtest run in the module scene and photographs every conversation shot, so that the scenes the
# bot went through headlessly can be looked at. The start save is the module's own `--load=`. Args of this scene:
#   --run=<folder>     the recording (header.json, commands.jsonl)
#   --out=<prefix>     pictures are <prefix>-<number>.jpg, their list <prefix>.tsv
#   --seen=<file>      shots already photographed, one a line; new ones are added, so runs can share it
#   --speed=<n>        how fast time runs outside conversations (default 16)
#   --limit=<seconds>  real time before it gives up (default 280)
#   --look=<n>:<x>:<y> at picture n, lists what lies behind the point x, y (0 to 1) and what it looks like without each
# The list: number, module, conversation, node, entry, kind of shot, angle, seconds into a flight, the speaker's tag,
# and where the speaker's head is: `seen`, `hidden` (a wall between), `off` (out of the picture) or `none`.
# Prints RUN_REPLAY_DONE at the end with the module, the tick and the number of rejected commands.
extends Node

const SIZE := Vector2i(1280, 720)
const FLIGHT_STEP := 2.5
const FLIGHT_SHOTS := 8

var _main: Node3D
var _world: CotoroidWorld
var _run := ""
var _out := ""
var _seen_path := ""
var _seen := {}
var _list: FileAccess
var _speed := 16.0
var _limit := 280.0
var _count := 0
var _serial := -1
var _flight_next := 0.0
var _flight_key := ""
var _flight_shots := 0
var _busy := false
var _playing := false
var _module := ""
var _look := ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--run="):
			_run = arg.substr(6)
		elif arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--seen="):
			_seen_path = arg.substr(7)
		elif arg.begins_with("--speed="):
			_speed = arg.substr(8).to_float()
		elif arg.begins_with("--look="):
			_look = arg.substr(7)
		elif arg.begins_with("--limit="):
			_limit = arg.substr(8).to_float()
	if _seen_path != "" and FileAccess.file_exists(_seen_path):
		for line in FileAccess.get_file_as_string(_seen_path).split("\n", false):
			_seen[line] = true
	_list = FileAccess.open(_out + ".tsv", FileAccess.WRITE)
	# After the world, whose ticks run in its own physics step.
	process_physics_priority = 1000
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_start()


func _start() -> void:
	# No tick runs before the run starts.
	_world = _main.get_node("World")
	while not _main.get("loaded"):
		_world.set_physics_process(false)
		await get_tree().process_frame
	_world.set_physics_process(false)
	DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, false)
	DisplayServer.window_set_size(SIZE)
	DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
	print("run_replay: ", _world.play_recorded_run(_run), " commands from tick ", _world.tick())
	_world.set_physics_process(true)
	_playing = true
	_pace(false)
	await get_tree().create_timer(_limit, true, false, true).timeout
	print("run_replay: out of time")
	_finish()


# Fast between the conversations; in one, a tick at a time so that no shot is passed over.
func _pace(talking: bool) -> void:
	var speed := 4.0 if talking else _speed
	Engine.time_scale = speed
	Engine.physics_ticks_per_second = 240 if talking else 60
	_world.max_steps_per_frame = 1 if talking else int(_speed) + 2


func _physics_process(_delta: float) -> void:
	if not _playing or _busy:
		return
	if _world.recorded_run_over():
		_finish()
		return
	if _world.module_name() != _module:
		_module = _world.module_name()
		print("run_replay: %s, tick %d, memory: engine %.0f MB, video %.0f MB, %d nodes, %d without a parent" % [_module, _world.tick(),
			Performance.get_monitor(Performance.MEMORY_STATIC) / 1048576.0, Performance.get_monitor(Performance.RENDER_VIDEO_MEM_USED) / 1048576.0,
			Performance.get_monitor(Performance.OBJECT_NODE_COUNT), Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT)])
	# The run was played without a screen, so nothing in it closes a tutorial window.
	var tutorial: Object = _main._presentation.tutorial_window if _main._presentation != null else null
	if tutorial != null and tutorial.is_open():
		tutorial.dismiss()
	var shot := _world.conversation_shot_name()
	if (shot != "") != (Engine.physics_ticks_per_second == 240):
		_pace(shot != "")
	if shot == "":
		return
	var flight := _world.content_shot_kind() == "animated"
	if _world.content_shot_serial() != _serial:
		_serial = _world.content_shot_serial()
		var key := "%s %s" % [_world.module_name(), shot]
		_flight_key = ""
		if not _seen.has(key):
			_seen[key] = true
			if flight:
				_flight_key = key
				_flight_next = _world.content_shot_time() + FLIGHT_STEP
				_flight_shots = 1
			_photograph(key)
	elif flight and _flight_key != "" and _world.content_shot_time() >= _flight_next and _flight_shots < FLIGHT_SHOTS:
		_flight_next += FLIGHT_STEP
		_flight_shots += 1
		_photograph(_flight_key)


# The world stands still for a moment, so that the camera and the clips of this shot are in place.
func _photograph(key: String) -> void:
	_busy = true
	_world.set_physics_process(false)
	Engine.time_scale = 1.0
	await get_tree().create_timer(0.3, true, false, true).timeout
	while get_tree().get_nodes_in_group("loading_veil").any(func(v: Node) -> bool: return v.covering()):
		await get_tree().process_frame
	await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	image.resize(640, 360, Image.INTERPOLATE_LANCZOS)
	_count += 1
	image.save_jpg("%s-%04d.jpg" % [_out, _count], 0.85)
	var speaker := _world.dialogue_speaker_index()
	_list.store_line("\t".join(["%04d" % _count, "\t".join(key.split(" ")), _world.content_shot_kind(), "%.1f" % _world.content_shot_time(),
		_world.entity_tag(speaker) if speaker >= 0 else "-", _sight_of(speaker)]))
	_list.flush()
	if _look != "" and int(_look.get_slice(":", 0)) == _count:
		await _what_is_at(Vector2(_look.get_slice(":", 1).to_float(), _look.get_slice(":", 2).to_float()))
	_world.set_physics_process(true)
	_busy = false
	_pace(true)


# The meshes on the ray through `at` (0 to 1 across the picture), nearest box first, and the colour there
# without each.
func _what_is_at(at: Vector2) -> void:
	var camera := get_viewport().get_camera_3d()
	var point := at * get_viewport().get_visible_rect().size
	var from := camera.project_ray_origin(point)
	var along := camera.project_ray_normal(point)
	var rows := []
	for found in get_tree().root.find_children("*", "VisualInstance3D", true, false):
		var v := found as VisualInstance3D
		if not v.is_visible_in_tree() or v is Light3D:
			continue
		var box := v.global_transform * v.get_aabb()
		var hit: Variant = from if box.has_point(from) else box.intersects_ray(from, along)
		if hit != null:
			rows.append([from.distance_to(hit), v])
	rows.sort_custom(func(a: Array, b: Array) -> bool: return a[0] < b[0])
	print("run_replay: camera at %s, looking along %s: %s" % [from, along, await _colour_at(at)])
	for r in rows.slice(0, 25):
		var v: VisualInstance3D = r[1]
		v.hide()
		var without := await _colour_at(at)
		v.show()
		print("  %.2f m, without it %s: %s %s %s" % [r[0], without, String(v.get_path()).right(120), v.get_class(), v.get_aabb().size])


func _colour_at(at: Vector2) -> Color:
	for n in 2:
		await RenderingServer.frame_post_draw
	var image := get_viewport().get_texture().get_image()
	return image.get_pixel(int(at.x * image.get_width()), int(at.y * image.get_height()))


func _sight_of(speaker: int) -> String:
	if speaker < 0:
		return "none"
	var camera := get_viewport().get_camera_3d()
	var head := _world.interpolated_position(speaker) + Vector3(0.0, 1.5, 0.0)
	if not camera.is_position_in_frustum(head):
		return "off"
	return "hidden" if _world.content_sight_blocked(camera.global_position, head, []) else "seen"


func _finish() -> void:
	if not _playing:
		return
	_playing = false
	if _seen_path != "":
		var f := FileAccess.open(_seen_path, FileAccess.READ_WRITE if FileAccess.file_exists(_seen_path) else FileAccess.WRITE)
		var before := {}
		for line in f.get_as_text().split("\n", false):
			before[line] = true
		f.seek_end()
		for key: String in _seen:
			if not before.has(key):
				f.store_line(key)
	print("RUN_REPLAY_DONE %s tick %d, %d pictures, %d rejected" % [_world.module_name(), _world.audio_tick(), _count, _world.recorded_run_rejected()])
	get_tree().quit(0)
