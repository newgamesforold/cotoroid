# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects gallery's keys, pressed through the viewport as a player would. Run as a script,
# headless, synthetic. Prints EFFECTS_GALLERY_KEYS_OK.
extends SceneTree

const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _frames := 0
var _gallery: Node
var _failures := 0


func _initialize() -> void:
	change_scene_to_file.call_deferred("res://smoke/effects_gallery.tscn")


func _process(_delta: float) -> bool:
	_frames += 1
	if _frames == 10:
		_gallery = current_scene
		_check_keys()
		print("EFFECTS_GALLERY_KEYS_OK" if _failures == 0 else "EFFECTS_GALLERY_KEYS_FAILED")
		quit(0 if _failures == 0 else 1)
	return false


func _check_keys() -> void:
	var stations: int = _gallery.STATIONS.size()
	var first: int = _gallery.get("_index")
	_press(KEY_RIGHT)
	_expect(_gallery.get("_index") == (first + 1) % stations, "Right moves to the next station")
	_press(KEY_LEFT)
	_expect(_gallery.get("_index") == first, "Left moves back")
	_press(KEY_LEFT)
	_expect(_gallery.get("_index") == (first + stations - 1) % stations, "Left wraps round")
	_press(KEY_RIGHT)
	for tier in [0, 2, 4, 1, 3]:
		_press(KEY_0 + tier)
		_expect(MODERN_FX.tier == tier, "key %d sets the tier" % tier)
	_press(KEY_SPACE)
	_expect(_gallery.get("_index") == first, "Space stays on the station")


func _press(key: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = key
	event.pressed = true
	root.push_input(event)


func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		print("FAILED: ", what)
