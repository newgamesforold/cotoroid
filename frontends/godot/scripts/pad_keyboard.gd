# SPDX-License-Identifier: GPL-3.0-or-later
#
# PadKeyboard: the on-screen keyboard (autoload, project.godot [autoload]). While the last input
# was a pad, a LineEdit that takes focus (and is editable) gets this modal over it: a grid of keys
# the D-pad moves through, so every text field of the game (a save name, the search boxes, the
# creation name, a file dialog's path) works from a pad with no change of its own. A keyboard or
# mouse player never sees it. Presentation only.
#
#   A (or Enter)   types the focused key        X   backspace          Y   space
#   LT / RT        cursor left / right          Start   done: writes the text back, emits
#   B              cancel: the field is untouched      `text_submitted` as Enter would
#
# The text is edited in a buffer and written to the field on Done only. LineEdit.max_length is
# respected. While open it holds the pad's TEXT context and takes its events before the screens
# do (it keeps itself the last child of the root, so its `_input` runs first). A field that has the
# focus and was closed with B opens again on A.
#
# Tests and the smoke call `open_for(line_edit)`, `type_text`, `backspace`, `done`, `cancel`.
extends Node

const UI := preload("res://scripts/ui_kit.gd")

const ROWS_PLAIN := ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm.,-", "@/:;?!+=_#"]
const ROWS_SHIFT := ["!@#$%^&*()", "QWERTYUIOP", "ASDFGHJKL\"", "ZXCVBNM<>~", "[]{}|\\`%&*"]
const TRIGGER_ON := 0.6
const LAYER := 200

var _target: LineEdit
var _layer: CanvasLayer
var _relay: Node
var _grid: GridContainer
var _preview: Label
var _text := ""
var _caret := 0
var _shift := false
var _closing := false
var _trigger_down := {}


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	get_viewport().gui_focus_changed.connect(_on_focus_changed)
	get_tree().node_added.connect(_on_node_added)


# A window (a FileDialog) has its own viewport, and so its own focus signal.
func _on_node_added(node: Node) -> void:
	if node is Window and not (node as Window).gui_focus_changed.is_connected(_on_focus_changed):
		(node as Window).gui_focus_changed.connect(_on_focus_changed)


func is_open() -> bool:
	return _layer != null and is_instance_valid(_layer)


func text() -> String:
	return _text


func caret() -> int:
	return _caret


func is_shift() -> bool:
	return _shift


func target() -> LineEdit:
	return _target


func _on_focus_changed(control: Control) -> void:
	if _closing or is_open() or not (control is LineEdit):
		return
	if PadInput.is_pad():
		open_for(control as LineEdit)


## Opens the keyboard over `field` (false when it is not editable or one is already open).
func open_for(field: LineEdit) -> bool:
	if is_open() or field == null or not field.editable or not field.is_inside_tree():
		return false
	_target = field
	_text = field.text
	_caret = _text.length()
	_shift = false
	_trigger_down.clear()
	_build()
	PadInput.push_context(PadInput.TEXT, self)
	return true


func _build() -> void:
	# Over the field's own window: an embedded FileDialog draws above the root's layers.
	var host: Node = _target.get_window()
	_layer = CanvasLayer.new()
	_layer.name = "PadKeyboardLayer"
	_layer.layer = LAYER
	_layer.process_mode = Node.PROCESS_MODE_ALWAYS
	host.add_child(_layer)
	_relay = Relay.new()
	_relay.keyboard = self
	_relay.process_mode = Node.PROCESS_MODE_ALWAYS
	host.add_child(_relay)
	var made: Array = UI.modal(26.0)
	var root: Control = made[0]
	var body: VBoxContainer = made[1]
	_layer.add_child(root)
	var title := _target.placeholder_text if _target.placeholder_text != "" else "Type"
	body.add_child(UI.text(title, "section"))
	_preview = UI.text("", "body", UI.GOLD)
	_preview.name = "Preview"
	UI.min_size(_preview, 22.0, 2.0)
	body.add_child(_preview)
	body.add_child(UI.rule())
	_grid = GridContainer.new()
	_grid.columns = 10
	UI.gap(_grid, 0.25)
	body.add_child(_grid)
	_fill_grid()
	var bottom := HBoxContainer.new()
	UI.gap(bottom, 0.25)
	bottom.add_child(_special("Shift", "Shift", toggle_shift))
	bottom.add_child(_special("Space", "Space", func() -> void: type_text(" ")))
	bottom.add_child(_special("Back", "Backspace", backspace))
	bottom.add_child(_special("Left", "<", func() -> void: move_caret(-1)))
	bottom.add_child(_special("Right", ">", func() -> void: move_caret(1)))
	var finish := UI.primary("Done", done)
	finish.name = "Done"
	bottom.add_child(finish)
	var quit := UI.button("Cancel", cancel)
	quit.name = "Cancel"
	quit.alignment = HORIZONTAL_ALIGNMENT_CENTER
	bottom.add_child(quit)
	body.add_child(bottom)
	var hints := HBoxContainer.new()
	body.add_child(hints)
	_hints(hints)
	_refresh()
	var first := _grid.get_child(0) as Control
	_focus_key.call_deferred(first)


func _hints(box: HBoxContainer) -> void:
	for pair in [["A", "Type"], ["X", "Backspace"], ["Y", "Space"], ["LT", "Left"], ["RT", "Right"], ["Start", "Done"], ["B", "Cancel"]]:
		box.add_child(UI.pad_cap(pair[0], float(UI.u)))
		box.add_child(UI.text(pair[1], "small"))
		box.add_child(UI.spacer(0.4))


# Focus a key once it is in the tree, unless the keyboard closed in the meantime.
func _focus_key(key: Control) -> void:
	if is_open():
		UI.focus(key)


func _special(key_name: String, label: String, on_press: Callable) -> Button:
	var b := UI.button(label, on_press)
	b.name = key_name
	b.alignment = HORIZONTAL_ALIGNMENT_CENTER
	b.focus_mode = Control.FOCUS_ALL
	return b


func _fill_grid() -> void:
	for child in _grid.get_children():
		_grid.remove_child(child)
		child.queue_free()
	var rows: Array = ROWS_SHIFT if _shift else ROWS_PLAIN
	for row in rows:
		for ch in String(row):
			var b := UI.button(ch, type_text.bind(ch))
			b.name = "Key_%d" % ch.unicode_at(0)
			b.alignment = HORIZONTAL_ALIGNMENT_CENTER
			UI.min_size(b, 2.2, 2.2)
			_grid.add_child(b)


func _refresh() -> void:
	if _preview != null:
		_preview.text = _text.substr(0, _caret) + "|" + _text.substr(_caret)


## Types `s` at the cursor, as far as the field's max_length allows.
func type_text(s: String) -> void:
	if not is_open():
		return
	for ch in s:
		if _target.max_length > 0 and _text.length() >= _target.max_length:
			break
		_text = _text.substr(0, _caret) + ch + _text.substr(_caret)
		_caret += 1
	_refresh()


func backspace() -> void:
	if not is_open() or _caret <= 0:
		return
	_text = _text.substr(0, _caret - 1) + _text.substr(_caret)
	_caret -= 1
	_refresh()


func move_caret(step: int) -> void:
	if not is_open():
		return
	_caret = clampi(_caret + step, 0, _text.length())
	_refresh()


func toggle_shift() -> void:
	if not is_open():
		return
	_shift = not _shift
	var focused := _grid.get_viewport().gui_get_focus_owner()
	var slot := focused.get_index() if focused != null and focused.get_parent() == _grid else -1
	_fill_grid()
	if slot >= 0 and slot < _grid.get_child_count():
		_focus_key.call_deferred(_grid.get_child(slot))


## Writes the text to the field and emits `text_submitted`, as Enter would.
func done() -> void:
	if not is_open():
		return
	var field := _target
	var changed := field.text != _text
	var text_now := _text
	_close()
	if not is_instance_valid(field):
		return
	if changed:
		field.text = text_now
		field.caret_column = _caret_clamped(field, _caret)
		field.text_changed.emit(text_now)
	field.text_submitted.emit(text_now)


func cancel() -> void:
	if is_open():
		_close()


func _caret_clamped(field: LineEdit, column: int) -> int:
	return clampi(column, 0, field.text.length())


func _close() -> void:
	var field := _target
	var layer := _layer
	var relay := _relay
	_layer = null
	_relay = null
	_target = null
	PadInput.pop_context(self)
	if is_instance_valid(layer):
		layer.queue_free()
	if is_instance_valid(relay):
		relay.queue_free()
	if is_instance_valid(field) and field.is_inside_tree():
		_closing = true
		field.grab_focus()
		_closing = false


## Called by the relay (an event of the field's window while open).
func handle_event(event: InputEvent, viewport: Viewport) -> void:
	if event is InputEventJoypadButton:
		var button := event as InputEventJoypadButton
		if not button.pressed:
			return
		match button.button_index:
			JOY_BUTTON_X:
				backspace()
			JOY_BUTTON_Y:
				type_text(" ")
			JOY_BUTTON_START:
				done()
			JOY_BUTTON_B:
				cancel()
			_:
				return
		viewport.set_input_as_handled()
	elif event is InputEventJoypadMotion:
		var motion := event as InputEventJoypadMotion
		if motion.axis != JOY_AXIS_TRIGGER_LEFT and motion.axis != JOY_AXIS_TRIGGER_RIGHT:
			return
		var down := motion.axis_value > TRIGGER_ON
		if down and not _trigger_down.get(motion.axis, false):
			move_caret(-1 if motion.axis == JOY_AXIS_TRIGGER_LEFT else 1)
		_trigger_down[motion.axis] = down
		viewport.set_input_as_handled()
	elif event is InputEventKey and (event as InputEventKey).pressed and (event as InputEventKey).keycode == KEY_ESCAPE:
		cancel()
		viewport.set_input_as_handled()


func _input(event: InputEvent) -> void:
	if not is_open():
		_reopen(event)




# A field that kept the focus after B opens again on A.
func _reopen(event: InputEvent) -> void:
	if not (event is InputEventJoypadButton) or not PadInput.is_pad():
		return
	if not (event as InputEventJoypadButton).pressed or (event as InputEventJoypadButton).button_index != JOY_BUTTON_A:
		return
	var focused := get_viewport().gui_get_focus_owner()
	if focused is LineEdit and open_for(focused as LineEdit):
		get_viewport().set_input_as_handled()


## A non-native FileDialog just opened for a pad: focus its file list, not its path field (which
## would open this keyboard over it). The path field still gets the keyboard when the player moves to it.
func focus_dialog(dialog: Window) -> void:
	if not is_instance_valid(dialog):
		return
	if is_open():
		cancel()
	for tree in dialog.find_children("*", "Tree", true, false):
		if (tree as Tree).is_visible_in_tree():
			(tree as Tree).grab_focus()
			return


## Forwards the events of the field's own window to the keyboard while it is open.
class Relay extends Node:
	var keyboard: Node

	func _input(event: InputEvent) -> void:
		if is_instance_valid(keyboard) and keyboard.is_open():
			keyboard.handle_event(event, get_viewport())
