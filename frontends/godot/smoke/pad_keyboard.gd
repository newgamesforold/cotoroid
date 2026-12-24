# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the pad keyboard (scripts/pad_keyboard.gd): a LineEdit that takes focus while
# the last input was a pad opens it; the keys type, X backspaces, Y spaces, the triggers move the
# cursor, Start writes the text back and submits, B cancels, max_length is respected, and it stays
# shut for a keyboard player and for a field that cannot be edited. Prints PAD_KEYBOARD_OK.
extends Node

var _failures := 0
var _field: LineEdit
var _submitted: Array = []
var _changed := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		push_error("pad_keyboard: " + what)


func _button(index: int) -> void:
	var down := InputEventJoypadButton.new()
	down.button_index = index
	down.pressed = true
	get_viewport().push_input(down)
	var up := InputEventJoypadButton.new()
	up.button_index = index
	up.pressed = false
	get_viewport().push_input(up)


func _trigger(axis: int) -> void:
	for value in [1.0, 0.0]:
		var motion := InputEventJoypadMotion.new()
		motion.axis = axis
		motion.axis_value = value
		get_viewport().push_input(motion)


func _focus(field: Control) -> void:
	if field.has_focus():
		field.release_focus()
	field.grab_focus()
	await get_tree().process_frame


func _ready() -> void:
	var holder := Control.new()
	add_child(holder)
	_field = LineEdit.new()
	_field.max_length = 6
	_field.text = "ab"
	_field.text_submitted.connect(func(t: String) -> void: _submitted.append(t))
	_field.text_changed.connect(func(_t: String) -> void: _changed += 1)
	holder.add_child(_field)
	await get_tree().process_frame

	# A keyboard / mouse player never sees it.
	PadInput.force_pad(false)
	await _focus(_field)
	_check(not PadKeyboard.is_open(), "closed for the keyboard and mouse")

	# A pad opens it over the field, with the field's text.
	PadInput.force_pad(true)
	await _focus(_field)
	_check(PadKeyboard.is_open(), "opens when a field takes focus with a pad")
	_check(PadKeyboard.text() == "ab", "shows the field's text")
	_check(PadInput.context() == PadInput.TEXT, "holds the text context")

	# Keys: a key press, backspace on X, space on Y, the shift row.
	var key := _find_button(get_tree().root, "Key_99")
	_check(key != null, "a key for c exists")
	if key != null:
		key.pressed.emit()
	_check(PadKeyboard.text() == "abc", "a key types")
	_button(JOY_BUTTON_X)
	_check(PadKeyboard.text() == "ab", "X is backspace")
	_button(JOY_BUTTON_Y)
	_check(PadKeyboard.text() == "ab ", "Y is space")
	_trigger(JOY_AXIS_TRIGGER_LEFT)
	_check(PadKeyboard.caret() == 2, "LT moves the cursor left")
	PadKeyboard.type_text("Z")
	_check(PadKeyboard.text() == "abZ ", "typing goes in at the cursor")
	_trigger(JOY_AXIS_TRIGGER_RIGHT)
	_check(PadKeyboard.caret() == 4, "RT moves the cursor right")
	PadKeyboard.toggle_shift()
	_check(PadKeyboard.is_shift() and _find_button(get_tree().root, "Key_65") != null, "shift gives capitals")
	PadKeyboard.type_text("0123456789")
	_check(PadKeyboard.text().length() == 6, "max_length caps the text")

	# Start writes the text back and submits, as Enter does.
	_button(JOY_BUTTON_START)
	await get_tree().process_frame
	_check(not PadKeyboard.is_open(), "Start closes it")
	_check(_field.text == "abZ 01", "Start writes the text back")
	_check(_submitted == ["abZ 01"], "Start emits text_submitted")
	_check(_changed == 1, "Start emits text_changed once")
	_check(_field.has_focus(), "the field has the focus again: %s" % get_viewport().gui_get_focus_owner())
	_check(not PadKeyboard.is_open(), "closing does not reopen it")
	_check(PadInput.context() != PadInput.TEXT, "the text context is released")

	# B cancels and leaves the field alone.
	await _focus(_field)
	_check(PadKeyboard.is_open(), "opens again")
	PadKeyboard.backspace()
	PadKeyboard.type_text("q")
	_button(JOY_BUTTON_B)
	await get_tree().process_frame
	_check(not PadKeyboard.is_open(), "B closes it")
	_check(_field.text == "abZ 01" and _submitted.size() == 1, "B leaves the field untouched")

	# A on the focused field opens it again.
	_button(JOY_BUTTON_A)
	_check(PadKeyboard.is_open(), "A on a focused field reopens it")
	PadKeyboard.cancel()
	await get_tree().process_frame

	# A field that cannot be edited does not open it.
	var locked := LineEdit.new()
	locked.editable = false
	holder.add_child(locked)
	await get_tree().process_frame
	await _focus(locked)
	_check(not PadKeyboard.is_open(), "closed for a read-only field")

	# Back to the keyboard: closed.
	PadInput.force_pad(false)
	await _focus(_field)
	_check(not PadKeyboard.is_open(), "closed again for the keyboard")
	PadInput.force_pad(true)
	PadInput.force_pad(false)

	if _failures == 0:
		print("PAD_KEYBOARD_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _find_button(node: Node, button_name: String) -> Button:
	if node is Button and node.name == button_name:
		return node as Button
	for child in node.get_children():
		var found := _find_button(child, button_name)
		if found != null:
			return found
	return null
