# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/module.gd's input handling: loads scenes/module.tscn
# with the same user args as the module smoke test (--content=<dir>
# --cache=<dir> --module=<m>, or --profile=<p> --module=<m>), feeds it key and
# mouse events directly, and prints one `input_smoke: name=value` line per
# observation:
#   debug_default       debug_click_move before any key (must be false)
#   click_off           the last result after a floor click with the toggle
#                       off (must be empty: nothing was sent)
#   plain_digit_off     debug_click_move after a plain 5 (false: the digits are reserved)
#   toggled_on          debug_click_move after Ctrl+5 (true)
#   hud_on              the HUD shows "debug click-to-move: ON"
#   click_on            the last result after a floor click with the toggle on
#                       (a result line: a MoveIntent was sent and answered)
#   toggled_off         debug_click_move after Ctrl+5 again (false)
#   gaits               the player's gait after W, W+Shift, W (Shift released) and no
#                       key, joined by commas ("run,walk,run,")
#   steers              command ids issued by those key changes, joined
#   camera_yaw_sign     the Q key's camera yaw sign while held (1)
#   pause_key           world.tactical_pause() before, after Space, after Space with the
#                       pause menu open (the world ignores it) and after Space with the
#                       menu closed (false,true,true,false)
#   pause_planning      whether Space opened planning and whether it closed again
#   pause_pitch         whether the camera kept its mouse-look tilt while planning
#   pause_yaw           whether holding Q turned the camera while planning
#   pause_pad           whether View paused, kept pad input, and kept mouse planning closed
#   sprite_key          _model_sprites at start (--no-model-sprites) and after Ctrl+8
#                       twice (false,true,false)
extends Node

const SETTLE_FRAMES := 6

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _key(keycode: Key, pressed: bool, ctrl := false, shift := false) -> void:
	var ev := InputEventKey.new()
	ev.keycode = keycode
	ev.pressed = pressed
	ev.ctrl_pressed = ctrl
	ev.shift_pressed = shift
	_main._unhandled_input(ev)


func _left_click(at: Vector2) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = MOUSE_BUTTON_LEFT
	ev.pressed = true
	ev.position = at
	_main._unhandled_input(ev)


func _say(name: String, value: Variant) -> void:
	print("input_smoke: %s=%s" % [name, value])


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("module_input: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	# Click where the player stands: the pick ray from there hits the floor.
	var camera: Camera3D = _main.get_node("Camera3D")
	var centre := camera.unproject_position(_world.interpolated_position(_world.player_index()))

	_say("debug_default", _main.get("debug_click_move"))
	_left_click(centre)
	await _frames(SETTLE_FRAMES)
	_say("click_off", "'%s'" % _world.last_result())

	_key(KEY_5, true)
	_key(KEY_5, false)
	_say("plain_digit_off", _main.get("debug_click_move"))
	_key(KEY_5, true, true)
	_key(KEY_5, false, true)
	await _frames(SETTLE_FRAMES)
	_say("toggled_on", _main.get("debug_click_move"))
	_say("hud_on", (_main.get_node("HUD/Label") as Label).text.contains("debug click-to-move: ON"))
	_left_click(centre)
	await _frames(SETTLE_FRAMES)
	_say("click_on", "'%s'" % _world.last_result())
	_key(KEY_5, true, true)
	_key(KEY_5, false, true)
	_say("toggled_off", _main.get("debug_click_move"))

	# Steering from the keys: W runs, W+Shift walks, releasing Shift runs, releasing W
	# stops. Each observation waits for the core to answer.
	var gaits: Array[String] = []
	var player := _world.player_index()
	var before := _world.last_result()
	_key(KEY_W, true)
	await _frames(SETTLE_FRAMES)
	gaits.append(_world.entity_gait(player))
	_key(KEY_SHIFT, true, false, true)
	await _frames(SETTLE_FRAMES)
	gaits.append(_world.entity_gait(player))
	_key(KEY_SHIFT, false)
	await _frames(SETTLE_FRAMES)
	gaits.append(_world.entity_gait(player))
	_key(KEY_W, false)
	await _frames(SETTLE_FRAMES)
	gaits.append(_world.entity_gait(player))
	_say("gaits", ",".join(gaits))
	_say("last_result", "'%s' (before keys: '%s')" % [_world.last_result(), before])
	# Ctrl+8 turns the sprites of single particle emitters off and on.
	var sprites: Array[String] = [str(_main.get("_model_sprites"))]
	_key(KEY_8, true, true)
	_key(KEY_8, false, true)
	sprites.append(str(_main.get("_model_sprites")))
	_key(KEY_8, true, true)
	_key(KEY_8, false, true)
	sprites.append(str(_main.get("_model_sprites")))
	_say("sprite_key", ",".join(sprites))
	_key(KEY_Q, true)
	_say("camera_yaw_sign", _world.input_camera_yaw_sign())
	_key(KEY_Q, false)
	# Space is the tactical pause outside a conversation (a flag; the clock holds in a
	# windowed scene only).
	var pauses: Array[String] = [str(_world.tactical_pause())]
	_key(KEY_SPACE, true)
	_key(KEY_SPACE, false)
	pauses.append(str(_world.tactical_pause()))
	var controls: Node = _main.get("_control")
	var planning: bool = controls.planning
	_main.set("_pitch", 0.2)
	await _frames(SETTLE_FRAMES)
	_say("pause_pitch", is_equal_approx(_main.get("_pitch"), 0.2))
	var yaw_before: float = _main.get("_yaw")
	_key(KEY_Q, true)
	await _frames(SETTLE_FRAMES)
	_key(KEY_Q, false)
	_say("pause_yaw", "%s" % (planning and float(_main.get("_yaw")) > yaw_before))
	_main.get("_pause").open()
	_key(KEY_SPACE, true)
	_key(KEY_SPACE, false)
	pauses.append(str(_world.tactical_pause()))
	_main.get("_pause").close()
	_key(KEY_SPACE, true)
	_key(KEY_SPACE, false)
	pauses.append(str(_world.tactical_pause()))
	_say("pause_key", ",".join(pauses))
	_say("pause_planning", "%s,%s" % [planning, controls.planning])
	await _frames(SETTLE_FRAMES)
	var view := InputEventJoypadButton.new()
	view.button_index = JOY_BUTTON_BACK
	view.pressed = true
	Input.parse_input_event(view)
	await _frames(SETTLE_FRAMES)
	_say("pause_pad", "%s,%s,%s" % [_world.tactical_pause(), controls.pad_active, controls.planning])
	get_tree().quit(0)
