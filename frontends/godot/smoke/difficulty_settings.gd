# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Difficulty option: on the synthetic module, the module
# scene gives its world the setting (default Normal, or the one in the settings file), the
# General page has the drop-down, changing it writes the file and reaches the same world, and
# a restored world is given the current setting again. User args as the other module smokes
# (--content --cache --module --hold-clock=1) plus --settings=<file> (never the real one;
# KOTOR_LAB_ROOT for the lab). One `difficulty_smoke: name=value` line per observation.
extends Node

const SETTINGS := preload("res://scripts/settings.gd")

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("difficulty_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _tap(code: Key) -> void:
	var down := InputEventKey.new()
	down.keycode = code
	down.pressed = true
	Input.parse_input_event(down)
	await _frames(2)
	var up := InputEventKey.new()
	up.keycode = code
	up.pressed = false
	Input.parse_input_event(up)
	await _frames(2)


func _find_button(root: Node, text: String) -> Button:
	for child in root.find_children("*", "Button", true, false):
		if child is Button and not (child is CheckBox) and (child as Button).text == text:
			return child
	return null


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("difficulty_smoke: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var pause = _main._pause
	var start: String = _world.difficulty()
	_say("start", "setting=%s world=%s" % [SETTINGS.get_value(SETTINGS.DIFFICULTY), start])

	await _tap(KEY_ESCAPE)
	var button := _find_button(pause, "Settings")
	_say("settings_button", button != null)
	if button != null:
		button.pressed.emit()
	await _frames(2)
	var picker := pause.find_child("gameplay_difficulty", true, false) as OptionButton
	_say("picker", "found=%s items=%d selected=%s" % [
		picker != null, picker.item_count if picker != null else 0, picker.get_item_text(picker.selected) if picker != null else "",
	])
	if picker != null:
		picker.select(2)
		picker.item_selected.emit(2)
	await _frames(3)
	_say("changed", "setting=%s world=%s file=%s" % [
		SETTINGS.get_value(SETTINGS.DIFFICULTY), _world.difficulty(),
		FileAccess.get_file_as_string(SETTINGS.path).contains("difficulty=\"difficult\""),
	])
	if picker != null:
		picker.select(0)
		picker.item_selected.emit(0)
	await _frames(3)
	_say("easy", "setting=%s world=%s" % [SETTINGS.get_value(SETTINGS.DIFFICULTY), _world.difficulty()])
	_say("bad_value", SETTINGS.set_value(SETTINGS.DIFFICULTY, "brutal") != "")

	# A restored world is rebuilt by _after_restore, which gives the new world the setting. A synthetic
	# module cannot be restored (a restore needs an installed profile), so the world is moved off the
	# setting by hand and the scene's own rebuild is run: it must put the setting back.
	await _tap(KEY_ESCAPE)
	await _tap(KEY_ESCAPE)
	SETTINGS.set_value(SETTINGS.DIFFICULTY, "difficult")
	_world.set_difficulty("easy")
	await _frames(3)
	var before: String = _world.difficulty()
	await _main._after_restore()
	await _frames(3)
	_world = _main.get_node("World")
	_say("rebuild", "before=%s after=%s setting=%s" % [before, _world.difficulty(), SETTINGS.get_value(SETTINGS.DIFFICULTY)])
	print("DIFFICULTY_SMOKE_DONE")
	get_tree().quit(0)
