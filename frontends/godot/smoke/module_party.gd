# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of scripts/module.gd's party handling (ADR-0027): loads
# scenes/module.tscn with the same user args as the module smoke test
# (--content=<dir> --cache=<dir> --module=<m>), presses Tab to cycle the
# leader through the party, and prints one `party_smoke: name=value` line per
# observation:
#   player            the player's entity index
#   leader_start      the leader's index before any key (the player)
#   leader_tab1..3    the leader's index after each Tab press (the next
#                     member, the one after, then the player again)
#   camera_gap_tab1   |distance from the camera to the leader's focus point
#                     minus the orbit distance| after the first Tab (the
#                     camera follows the leader: ~0)
#   camera_kept_tab1  the orbit camera's yaw, pitch and distance are the same after
#                     the first Tab as before it (a change of leader
#                     no longer swings the camera behind the new one; the camera
#                     is first turned to a yaw the party members do not face)
#   hud_has_party     the HUD shows the party line
#   tab_results       the command results of the three presses
extends Node

const SETTLE_FRAMES := 8

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _key(keycode: Key, pressed: bool) -> void:
	var ev := InputEventKey.new()
	ev.keycode = keycode
	ev.pressed = pressed
	_main._unhandled_input(ev)


func _say(name: String, value: Variant) -> void:
	print("party_smoke: %s=%s" % [name, value])


func _tab() -> void:
	_key(KEY_TAB, true)
	_key(KEY_TAB, false)


func _run() -> void:
	# The module's load script joins the members at tick 1.
	await _frames(SETTLE_FRAMES)
	if not _main.get("loaded"):
		printerr("module_party: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	_say("player", _world.player_index())
	_say("leader_start", _world.leader_index())
	var results: Array[String] = []
	# Turn the orbit camera away from every facing, so a snap behind a leader would show.
	_main.set("_yaw", 2.0)
	_main.set("_pitch", -0.4)
	_main.set("_distance", 4.5)
	var before := [_main.get("_yaw"), _main.get("_pitch"), _main.get("_distance")]
	for n in 3:
		_tab()
		await _frames(SETTLE_FRAMES)
		_say("leader_tab%d" % (n + 1), _world.leader_index())
		results.append(_world.last_result())
		if n == 0:
			_say("camera_kept_tab1", [_main.get("_yaw"), _main.get("_pitch"), _main.get("_distance")] == before)
			var camera: Camera3D = _main.get_node("Camera3D")
			var focus := _world.interpolated_position(_world.leader_index()) + Vector3(0.0, 1.2, 0.0)
			_say("camera_gap_tab1", absf(camera.global_position.distance_to(focus) - float(_main.get("_distance"))))
	_say("hud_has_party", (_main.get_node("HUD/Label") as Label).text.contains("party "))
	_say("tab_results", "|".join(results))
	await _manage_checks()
	get_tree().quit(0)


# P opens the party screen in manage mode on the real world (no core selection), holds the clock like the
# other screens without touching the tactical pause, clicking a member card opens the real sheet for that
# member and the panel returns, and P closes it (the stand-in smoke `party_manage.tscn` does the rest).
#   manage_opens       P shows the panel with manage mode on and the core's selection closed
#   manage_hold        the clock hold is on while it is open and off after P; the tactical pause the player had is kept
#   manage_no_command  the core's last result is the same before and after (no ChooseParty or CancelPartySelection)
#   manage_sheet       a member card opens the sheet on that member and hides the panel
#   manage_back        the sheet closed: the panel is back, the hold is on again
func _manage_checks() -> void:
	var panel = _main.get("_party")
	var sheet = _main.get("_sheet")
	var result_before: String = _world.last_result()
	for paused in [true, false]:
		_world.set_tactical_pause(paused)
		_key(KEY_P, true)
		_key(KEY_P, false)
		await _frames(SETTLE_FRAMES)
		if paused:
			_man("manage_opens", "visible=%s manage=%s selection=%s" % [panel.panel_visible(), panel.manage_open(), _world.party_screen_open()])
			_man("manage_hold_on", _world.inventory_open())
			var buttons: Array = panel.find_children("Sheet*", "Button", true, false)
			_man("manage_character_buttons", buttons.size())
			buttons[buttons.size() - 1].pressed.emit()
			await _frames(SETTLE_FRAMES)
			_man("manage_sheet", "open=%s hidden=%s" % [sheet.is_open(), not panel.panel_visible()])
			sheet.close()
			await _frames(SETTLE_FRAMES)
			_man("manage_back", "visible=%s manage=%s hold=%s" % [panel.panel_visible(), panel.manage_open(), _world.inventory_open()])
		var ev := InputEventKey.new()
		ev.keycode = KEY_P
		ev.pressed = true
		panel._unhandled_key_input(ev)
		await _frames(SETTLE_FRAMES)
		_man("manage_closed_paused_%s" % paused, "visible=%s hold=%s pause=%s" % [panel.panel_visible(), _world.inventory_open(), _world.tactical_pause()])
	_man("manage_no_command", _world.last_result() == result_before)


func _man(name: String, value: Variant) -> void:
	print("party_smoke: %s=%s" % [name, value])
