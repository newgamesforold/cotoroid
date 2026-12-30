# SPDX-License-Identifier: GPL-3.0-or-later
#
# Plays scenes/module.tscn in a window from a list of steps, as a player would: keys, controller buttons, clicks on
# named buttons, objects used and people talked to by tag. It takes a picture where a step asks for one. The module takes its
# own user args (--profile=, --from-cotoroid-save=, --load=, --module=, --mute ...). Args of this scene:
#   --steps=<file>     one step a line, `#` starts a comment
#   --out=<prefix>     pictures are <prefix>-<name>.png
#   --size=WxH         the window's size (default 1600x900)
# Steps:
#   wait <seconds>                 real time
#   key <Key> [seconds]            press (and hold) a key by Godot's name of it (Space, I, Escape, Shift+Tab)
#   pad <button> [seconds]         a joypad button by number (0 A, 1 B, 2 X, 3 Y, 4 Back, 6 Start, 9 LB, 10 RB, 11-14 D-pad)
#   stick <axis> <value> <seconds> hold a joypad axis
#   click <text>                   left click on the first visible button whose text, name or tooltip holds <text>
#   use <tag> [n]                  the leader goes to and uses the nth object or person with that tag
#   go <x> <y>                     the leader walks to a place of the area (the game's coordinates)
#   script <resref> [tag]          run a script of the module on an object (default: the leader)
#   until <what> [seconds]         dialogue, reply, talked (no conversation), minigame, store, upgrade, pazaak, swoop, still,
#                                  or module=<name>; the time is a limit (default 30), after it the run goes on and says so
#   talk <seconds> [n,n,...]       go through the conversation: take reply n of each choice in turn (then the first), skip lines
#   shot <name>                    a picture
#   buttons                        print the visible buttons (node names, whether enabled)
#   tags                           print the tags and kinds of everything here
#   mouths                         print how many lines moved a mouth, and how many of them by their words (`said`)
#   where                          print the module, leader, party size and what is open
#   node <entity>                 print where the body of entity <entity> is drawn and what it is made of
#   anim <entity>                 print the clip entity <entity> plays
#   tracks <entity> <a> <b>       print the tracks clip <a> of that body has and clip <b> lacks
#   call <method> [int args]       call a method of the world and print the result
# Prints `step: ...` lines; PLAY_STEPS_DONE at the end. Exit 3: the module did not load.
extends Node

const LOAD_WAIT_MS := 120000

var _main: Node3D
var _world: CotoroidWorld
var _out := ""
var _size := Vector2i(1600, 900)
var _steps := PackedStringArray()


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--steps="):
			_steps = FileAccess.get_file_as_string(arg.substr(8)).split("\n")
		elif arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--size="):
			var wh := arg.substr(7).split("x")
			_size = Vector2i(wh[0].to_int(), wh[1].to_int())
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run()


func _run() -> void:
	var start := Time.get_ticks_msec()
	while not _main.get("loaded"):
		if Time.get_ticks_msec() - start > LOAD_WAIT_MS:
			printerr("play_steps: the module did not load")
			get_tree().quit(3)
			return
		await get_tree().process_frame
	_world = _main.get_node("World")
	# After the module has applied its own graphics settings (the desktop-sized borderless window).
	DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, false)
	DisplayServer.window_set_size(_size)
	print("step: loaded in %d ms" % (Time.get_ticks_msec() - start))
	await _uncovered(60.0)
	print("step: in view after %d ms" % (Time.get_ticks_msec() - start))
	await _wait(0.5)
	for line in _steps:
		var text := line.get_slice("#", 0).strip_edges()
		if text != "":
			print("step: ", text)
			await _step(text.split(" ", false))
	print("PLAY_STEPS_DONE")
	get_tree().quit(0)


# Until the loading screen has gone.
func _uncovered(seconds: float) -> void:
	var start := Time.get_ticks_msec()
	while Time.get_ticks_msec() - start < seconds * 1000.0:
		if not get_tree().get_nodes_in_group("loading_veil").any(func(v: Node) -> bool: return v.covering()):
			return
		await get_tree().process_frame


func _wait(seconds: float) -> void:
	await get_tree().create_timer(seconds, true, false, true).timeout


func _number(p: PackedStringArray, i: int, fallback: float) -> float:
	return p[i].to_float() if p.size() > i else fallback


func _step(p: PackedStringArray) -> void:
	match p[0]:
		"wait":
			await _wait(_number(p, 1, 1.0))
		"key":
			await _key(p[1], _number(p, 2, 0.05))
		"pad":
			await _pad(p[1].to_int(), _number(p, 2, 0.05))
		"stick":
			await _stick(p[1].to_int(), p[2].to_float(), _number(p, 3, 1.0))
		"click":
			await _click(" ".join(p.slice(1)))
		"use":
			_use(p[1], int(_number(p, 2, 1)))
		"go":
			print("  command ", _world.move_to(_world.leader_index(), Vector3(p[1].to_float(), 0.0, -p[2].to_float())))
		"script":
			var on := _find(p[2], 1) if p.size() > 2 else _world.leader_index()
			print("  forced: ", _world.force_script(_world.audio_tick() + 1, p[1], on))
		"until":
			await _until(p[1], _number(p, 2, 30.0))
		"talk":
			await _talk(p[1].to_float(), p[2].split(",") if p.size() > 2 else PackedStringArray())
		"shot":
			await _shot(p[1])
		"buttons":
			for b in _buttons(get_tree().root):
				print("  button: %s%s" % [b.name, " (off)" if b.disabled else ""])
		"tags":
			for i in _world.entity_count():
				print("  %d %s %s" % [i, _world.entity_kind(i), _world.entity_tag(i)])
		"mouths":
			print("  mouths %s" % JSON.stringify(_main._mouth_sync.counts))
		"where":
			_where()
		"mem":
			_mem()
		"node":
			_node(int(_number(p, 1, 0)))
		"anim":
			var who := int(_number(p, 1, 0))
			var body: AnimationPlayer = _main._body_players[who]
			print("  clip %s (cue %d, loops %s), player %s at %.2f, playing %s" % [_main._playing_body_clip[who], _main._playing_serial[who], _main._playing_loop[who],
				body.assigned_animation if body != null else "none", body.current_animation_position if body != null and body.is_playing() else -1.0, body != null and body.is_playing()])
		"tracks":
			var b: AnimationPlayer = _main._body_players[int(_number(p, 1, 0))]
			var have := {}
			for k in b.get_animation(p[3]).get_track_count():
				have["%s/%d" % [b.get_animation(p[3]).track_get_path(k), b.get_animation(p[3]).track_get_type(k)]] = true
			var a := b.get_animation(p[2])
			for k in a.get_track_count():
				if not have.has("%s/%d" % [a.track_get_path(k), a.track_get_type(k)]):
					print("  only in %s: %s type %d, %d keys" % [p[2], a.track_get_path(k), a.track_get_type(k), a.track_get_key_count(k)])
			print("  %d and %d tracks, deterministic %s, reset on save %s" % [a.get_track_count(), have.size(), b.deterministic, b.reset_on_save])
		"call":
			var args := []
			for a in p.slice(2):
				args.append(a.to_int() if a.is_valid_int() else a)
			print("  ", _world.callv(p[1], args))
		_:
			printerr("play_steps: unknown step ", p[0])


func _node(i: int) -> void:
	var model: Node3D = _main._body_models.get(i, null)
	print("  hidden %s, at %s, model %s" % [_world.entity_hidden(i), _world.interpolated_position(i), model])
	if model == null:
		return
	print("  drawn %s at %s, scale %s" % [model.is_visible_in_tree(), model.global_position, model.global_basis.get_scale()])
	for found in model.find_children("*", "MeshInstance3D", true, false):
		var m := found as MeshInstance3D
		print("  mesh %s shown %s, box %s, transparency %.2f" % [m.name, m.is_visible_in_tree(), m.global_transform * m.get_aabb(), m.transparency])


func _where() -> void:
	var open: Array = []
	for what in ["dialogue", "container", "minigame", "store", "upgrade", "pazaak", "swoop"]:
		if _is(what):
			open.append(what)
	print("  in %s, leader %s, party %d, open %s" % [_world.module_name(), _world.entity_tag(_world.leader_index()), _world.party_members().size(), open])


func _shot(shot_name: String) -> void:
	for i in 3:
		await RenderingServer.frame_post_draw
	get_viewport().get_texture().get_image().save_png("%s-%s.png" % [_out, shot_name])


func _key(key_name: String, seconds: float) -> void:
	var code := OS.find_keycode_from_string(key_name)
	for pressed: bool in [true, false]:
		var e := InputEventKey.new()
		e.keycode = (code & KEY_CODE_MASK) as Key
		e.physical_keycode = e.keycode
		e.shift_pressed = (code & KEY_MASK_SHIFT) != 0
		e.pressed = pressed
		Input.parse_input_event(e)
		await _wait(seconds if pressed else 0.1)


func _pad(button: int, seconds: float) -> void:
	for pressed: bool in [true, false]:
		var e := InputEventJoypadButton.new()
		e.button_index = button as JoyButton
		e.pressed = pressed
		Input.parse_input_event(e)
		await _wait(seconds if pressed else 0.15)


func _stick(axis: int, value: float, seconds: float) -> void:
	for v: float in [value, 0.0]:
		var e := InputEventJoypadMotion.new()
		e.axis = axis as JoyAxis
		e.axis_value = v
		Input.parse_input_event(e)
		await _wait(seconds if v != 0.0 else 0.1)


func _buttons(from: Node) -> Array:
	return from.find_children("*", "BaseButton", true, false).filter(func(b: BaseButton) -> bool: return b.is_visible_in_tree())


func _click(what: String) -> void:
	var want := what.to_lower()
	for b: BaseButton in _buttons(get_tree().root):
		var text: String = (b as Button).text if b is Button else ""
		if want in text.to_lower() or want == String(b.name).to_lower() or (text == "" and want in b.tooltip_text.to_lower()):
			var at := b.get_global_transform_with_canvas() * (b.size * 0.5)
			var move := InputEventMouseMotion.new()
			move.position = at
			move.global_position = at
			get_viewport().push_input(move)
			await get_tree().process_frame
			for pressed: bool in [true, false]:
				var e := InputEventMouseButton.new()
				e.button_index = MOUSE_BUTTON_LEFT
				e.position = at
				e.global_position = at
				e.pressed = pressed
				get_viewport().push_input(e)
				await get_tree().process_frame
			await _wait(0.2)
			return
	print("  no visible button for that")


func _find(tag: String, nth: int) -> int:
	var left := nth
	for i in _world.entity_count():
		if String(_world.entity_tag(i)).to_lower() == tag.to_lower():
			left -= 1
			if left == 0:
				return i
	return -1


func _use(tag: String, nth: int) -> void:
	var i := _find(tag, nth)
	print("  %s is entity %d, command %d" % [tag, i, _world.interact(i) if i >= 0 else -1])


func _is(what: String) -> bool:
	if what.begins_with("module="):
		return String(_world.module_name()).to_lower() == what.substr(7).to_lower() and bool(_main.get("loaded"))
	match what:
		"dialogue": return _world.dialogue_active()
		"reply": return _world.dialogue_awaiting_reply()
		"talked": return not _world.dialogue_active()
		"container": return _world.container_open()
		"minigame": return _world.minigame_open()
		"store": return _world.store_open()
		"upgrade": return _world.upgrade_screen_open()
		"pazaak": return _world.pazaak_open()
		"swoop": return _world.swoop_screen_open()
	return false


func _until(what: String, seconds: float) -> void:
	var start := Time.get_ticks_msec()
	var last := Vector3.INF
	while Time.get_ticks_msec() - start < seconds * 1000.0:
		if what == "still":
			var at := _world.interpolated_position(_world.leader_index())
			if at.distance_to(last) < 0.01:
				return
			last = at
			await _wait(0.5)
		elif _is(what):
			if what.begins_with("module="):
				await _uncovered(60.0)
			print("  after %.1f s" % ((Time.get_ticks_msec() - start) / 1000.0))
			return
		else:
			await get_tree().process_frame
	print("  NOT in %.0f s" % seconds)
	_where()


func _talk(seconds: float, choices: PackedStringArray) -> void:
	var start := Time.get_ticks_msec()
	var taken := 0
	var lines := 0
	var last := -1
	while _world.dialogue_active() and Time.get_ticks_msec() - start < seconds * 1000.0:
		if _world.dialogue_node() != last:
			last = _world.dialogue_node()
			lines += 1
			await _wait(0.6)
		if _world.dialogue_awaiting_reply():
			var n := choices[taken].to_int() if taken < choices.size() else 1
			taken += 1
			await _key(str(clampi(n, 1, maxi(1, _world.dialogue_reply_count()))), 0.05)
		else:
			await _key("Space", 0.05)
		await _wait(0.15)
	print("  %d lines, %d replies, %s" % [lines, taken, "still talking" if _world.dialogue_active() else "over"])


# What the scene holds in memory: the engine's own, the graphics card's, and the clips of the models.
func _mem() -> void:
	var mb := func(m: int) -> float: return Performance.get_monitor(m) / 1048576.0
	print("  memory: engine %.0f MB, video %.0f MB (textures %.0f, buffers %.0f), objects %d, resources %d, nodes %d" % [mb.call(Performance.MEMORY_STATIC),
		mb.call(Performance.RENDER_VIDEO_MEM_USED), mb.call(Performance.RENDER_TEXTURE_MEM_USED), mb.call(Performance.RENDER_BUFFER_MEM_USED),
		Performance.get_monitor(Performance.OBJECT_COUNT), Performance.get_monitor(Performance.OBJECT_RESOURCE_COUNT), Performance.get_monitor(Performance.OBJECT_NODE_COUNT)])
	var libraries := {}
	var stack: Array[Node] = [get_tree().root]
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		stack.append_array(n.get_children())
		if n is AnimationPlayer:
			for l in n.get_animation_library_list():
				libraries[n.get_animation_library(l)] = String(n.get_path()).right(110)
	var rows := []
	var clips := {}
	for l: AnimationLibrary in libraries:
		var keys := 0
		var tracks := 0
		for a in l.get_animation_list():
			var clip := l.get_animation(a)
			tracks += clip.get_track_count()
			clips[clip] = true
			for k in clip.get_track_count():
				keys += clip.track_get_key_count(k)
		rows.append([keys, tracks, l.get_animation_list().size(), libraries[l]])
	rows.sort_custom(func(a: Array, b: Array) -> bool: return a[0] > b[0])
	print("  distinct clips %d" % clips.size())
	print("  clip libraries: %d, keys %d, tracks %d" % [rows.size(), rows.reduce(func(n: int, r: Array) -> int: return n + r[0], 0), rows.reduce(func(n: int, r: Array) -> int: return n + r[1], 0)])
	for r in rows.slice(0, 40):
		print("  %9d keys %7d tracks %4d clips %s" % r)
