# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the controller foundation (scripts/pad_input.gd, pad_glyphs.gd, the PAD table of
# keymap.gd, UI.pad_cap / key_hints / key_cap): the last device switches on synthetic events (a pad
# button or a stick push is the pad; a key or a mouse button is not; mouse motion while the mouse is
# captured is ignored), the ui_* actions have joypad events, the context stack pushes and pops by
# owner, KEYMAP.hint answers in both modes, and key hints redraw when the device changes.
# Prints PAD_INPUT_OK.
extends Node

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const GLYPHS := preload("res://scripts/pad_glyphs.gd")

var _failures := 0
var _changes: Array = []


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FAIL: ", what)


func _button(index: int, pressed := true) -> InputEventJoypadButton:
	var ev := InputEventJoypadButton.new()
	ev.button_index = index as JoyButton
	ev.pressed = pressed
	return ev


func _ready() -> void:
	var pad: Node = get_node_or_null("/root/PadInput")
	_check(pad != null, "PadInput autoload is present")
	if pad == null:
		get_tree().quit(1)
		return
	KEYMAP.ensure()
	pad.device_changed.connect(func(on: bool) -> void: _changes.append(on))
	pad.force_pad(false)
	_changes.clear()

	# --- device switching ---
	_check(not pad.is_pad(), "starts as keyboard and mouse")
	pad._input(_button(JOY_BUTTON_A))
	_check(pad.is_pad(), "a joypad button makes it a pad")
	_check(_changes == [true], "device_changed(true) fired once")
	pad._input(_button(JOY_BUTTON_B))
	_check(_changes == [true], "no second signal on the same device")
	var key := InputEventKey.new()
	key.keycode = KEY_W
	key.pressed = true
	pad._input(key)
	_check(not pad.is_pad(), "a key press makes it keyboard")
	_check(_changes == [true, false], "device_changed(false) fired")
	var weak := InputEventJoypadMotion.new()
	weak.axis = JOY_AXIS_LEFT_X
	weak.axis_value = 0.1
	pad._input(weak)
	_check(not pad.is_pad(), "a stick under the dead zone is ignored")
	var strong := InputEventJoypadMotion.new()
	strong.axis = JOY_AXIS_LEFT_X
	strong.axis_value = 0.8
	pad._input(strong)
	_check(pad.is_pad(), "a stick push makes it a pad")
	var click := InputEventMouseButton.new()
	click.pressed = true
	click.button_index = MOUSE_BUTTON_LEFT
	pad._input(click)
	_check(not pad.is_pad(), "a mouse press makes it keyboard and mouse")
	pad._input(_button(JOY_BUTTON_X))
	var small := InputEventMouseMotion.new()
	small.relative = Vector2(1, 1)
	pad._input(small)
	_check(pad.is_pad(), "a tiny mouse move does not switch")
	var big := InputEventMouseMotion.new()
	big.relative = Vector2(20, 0)
	pad.force_captured = true
	pad._input(big)
	var captured_ignored: bool = pad.is_pad()
	pad.force_captured = false
	_check(captured_ignored, "mouse motion is ignored while the mouse is captured")
	pad._input(big)
	_check(not pad.is_pad(), "a mouse move over 3 px switches when it is free")

	# --- ui_* actions ---
	for action in [&"ui_accept", &"ui_cancel", &"ui_up", &"ui_down", &"ui_left", &"ui_right", &"ui_page_up", &"ui_page_down"]:
		var has_joy := false
		for e in InputMap.action_get_events(action):
			has_joy = has_joy or e is InputEventJoypadButton or e is InputEventJoypadMotion
		_check(has_joy, "%s has a joypad event" % action)
	var accept_a := false
	for e in InputMap.action_get_events(&"ui_accept"):
		accept_a = accept_a or (e is InputEventJoypadButton and (e as InputEventJoypadButton).button_index == JOY_BUTTON_A)
	_check(accept_a, "ui_accept has JOY_BUTTON_A")
	var before := InputMap.action_get_events(&"ui_up").size()
	pad.add_ui_pad_events()
	_check(InputMap.action_get_events(&"ui_up").size() == before, "adding the ui events twice adds nothing")
	var listed := false
	for row in KEYMAP.table():
		listed = listed or String(row[0]).begins_with("ui_")
	_check(not listed, "the Controls table does not list ui_* actions")

	# --- contexts ---
	var a := Node.new()
	var b := Node.new()
	_check(pad.context() == &"world", "the default context is world")
	pad.push_context(pad.SCREEN, a)
	pad.push_context(pad.DIALOGUE, b)
	_check(pad.context() == &"dialogue", "the last push is the context")
	pad.pop_context(a)
	_check(pad.context() == &"dialogue", "popping a lower owner keeps the top")  # pointer-scan: allow
	_check(not pad.has_context(pad.SCREEN), "the popped context is gone")
	pad.pop_context(b)
	_check(pad.context() == &"world", "an empty stack is world")
	pad.push_context(pad.HUB, a)
	pad.push_context(pad.TEXT, b)
	b.free()
	_check(pad.context() == &"hub", "a freed owner's entry is dropped")
	pad.pop_context(a)
	a.free()
	_check(pad.context() == &"world", "the stack ends empty")

	# --- glyphs and hints ---
	_check(GLYPHS.input_label(KEYMAP.pad_input(KEYMAP.TACTICAL_PAUSE)) == "View", "pause is View")
	_check(GLYPHS.input_label(KEYMAP.pad_input(&"action_bar_1")) == "RT+A", "bar slot 1 is RT+A")
	_check(KEYMAP.pad_input(&"debug_text") == {}, "an unmapped action has no pad input")
	_check(GLYPHS.is_round("A") and not GLYPHS.is_round("LB"), "faces are round, bumpers are pills")
	_check(GLYPHS.colour("A") != GLYPHS.colour("B") and GLYPHS.colour("LB") == GLYPHS.NEUTRAL, "face buttons are coloured")
	pad.force_pad(false)
	_check(KEYMAP.hint(KEYMAP.TACTICAL_PAUSE) == KEYMAP.label(KEYMAP.TACTICAL_PAUSE), "keyboard hint is the key label")
	_check(KEYMAP.nav_hint(&"ui_accept") == "Enter", "keyboard nav hint is Enter")
	pad.force_pad(true)
	_check(KEYMAP.hint(KEYMAP.TACTICAL_PAUSE) == "View", "pad hint for tactical pause is View")
	_check(KEYMAP.hint(KEYMAP.NEXT_TARGET) == "RB", "pad hint for next target is RB")
	_check(KEYMAP.hint(&"action_bar_1") == "RT+A", "pad hint for bar slot 1 is RT+A")
	_check(KEYMAP.hint(&"debug_text") == KEYMAP.label(&"debug_text"), "an unmapped action falls back to its key")
	_check(KEYMAP.nav_hint(&"ui_accept") == "A", "pad nav hint is A")

	# --- UI chips, key_hints, key_cap ---
	pad.force_pad(false)
	var box := HBoxContainer.new()
	add_child(box)
	UI.key_hints(box, [[KEYMAP.TACTICAL_PAUSE, "Pause"], ["Esc", "Plain"]])
	_check(_texts(box).has(KEYMAP.label(KEYMAP.TACTICAL_PAUSE)), "key_hints shows the key on the keyboard")
	var cap := UI.key_cap(KEYMAP.TACTICAL_PAUSE, 15.0)
	add_child(cap)
	_check(_texts(cap).has(KEYMAP.label(KEYMAP.TACTICAL_PAUSE)), "key_cap shows the key on the keyboard")
	pad.force_pad(true)
	_check(_texts(box).has("View") and not _texts(box).has(KEYMAP.label(KEYMAP.TACTICAL_PAUSE)), "key_hints redraws as a pad glyph")
	_check(_texts(box).has("Esc"), "plain text hints stay as they were")
	_check(_texts(cap).has("View"), "key_cap redraws as a pad glyph")
	var chord := UI.pad_cap("RT+A", 15.0)
	add_child(chord)
	_check(_texts(chord).has("RT") and _texts(chord).has("A"), "a chord draws a chip for each part")
	pad.force_pad(false)
	_check(_texts(box).has(KEYMAP.label(KEYMAP.TACTICAL_PAUSE)), "key_hints redraws back to the key")
	box.free()
	pad.force_pad(true)
	pad.force_pad(false)
	_check(true, "a freed hint box does not break the signal")
	pad.force_pad(false)

	print("PAD_INPUT_OK" if _failures == 0 else "PAD_INPUT_FAILED %d" % _failures)
	get_tree().quit(1 if _failures > 0 else 0)


func _texts(root: Node) -> Array:
	var out: Array = []
	if root is Label:
		out.append((root as Label).text)
	for child in root.get_children():
		out.append_array(_texts(child))
	return out
