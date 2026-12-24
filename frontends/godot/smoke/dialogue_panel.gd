# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the conversation panel (scripts/dialogue_panel.gd) on a synthetic module.
# Loads scenes/module.tscn (user args as the other module smokes: --content=<dir> --cache=<dir>
# --module=<m>, --hold-clock=1, --mute, --no-model-sprites, --settings=<file>) and instantiates
# a panel of its own against the module's World; the keys are sent to `panel.handle_key` and the
# clicks as the rows' `pressed` signal / the panel's `gui_input`, so the module's own copy never
# sees them. Prints one `dialogue_smoke: name=value` line per observation and
# `dialogue_smoke: done checks=N` at the end. Every check must print `=true`:
#   dlg_heading_is_name dlg_rows_disabled_while_speaking dlg_line_is_italic_text
#   dlg_panel_click_skips dlg_rows_are_buttons dlg_click_locked_ignored dlg_digit_locked_ignored
#   dlg_click_selects dlg_empty_line_hidden dlg_digit_selects dlg_wheel_opens_history
#   dlg_catcher_closes_history dlg_h_toggles_history dlg_history_has_reply dlg_esc_closes_then_passes
#   dlg_up_down_enter dlg_hidden_after_end dlg_history_cleared dlg_bars_slide_in dlg_bars_slide_out
#   dlg_reply_names_its_key
#
# The synthetic DLG the Rust side writes (a creature starts it at load; skippable = 1):
#   entries: 0 "First synthetic line." -> replies [0 "Alpha.", 1 "Beta.", 2 "Gamma, <abutton>."]
#            1 (no text)               -> replies [3 "Delta."]
#            2 "Second synthetic line." -> replies [1 "Beta.", 2 "Gamma."]
#            3 "Goodbye."              -> no replies
#   replies: 0 "Alpha." -> entry 1;  1 "Beta." -> entry 3;  2 "Gamma." -> none (ends);
#            3 "Delta." -> entry 2.     starting: [entry 0]
# The run: skip entry 0, ignore a click and a digit while the safety delay runs, click Alpha,
# see the empty entry 1 (no line), answer Delta with the digit 1, open the history on entry 2,
# then Down/Up/Down/Down and Enter answer Gamma, which ends the conversation.
extends Node


var _main: Node3D
var _world: CotoroidWorld
var _panel: CanvasLayer
var _checks := 0
# The letterbox bars' slide (content_camera.gd): every amount seen strictly
# between 0 and 1 while they come in, and the largest seen.
var _bars_between := false
var _bars_max := 0.0


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _process(_delta: float) -> void:
	if _panel != null:
		_panel.refresh()
	if _main != null and _main.get("_content_camera") != null:
		var a: float = _main.get("_content_camera").bar_amount()
		if a > 0.0 and a < 1.0:
			_bars_between = true
		_bars_max = maxf(_bars_max, a)


func _say(name: String, value: Variant) -> void:
	print("dialogue_smoke: %s=%s" % [name, value])


func _check(name: String, ok: bool) -> void:
	_checks += 1
	_say(name, ok)


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


# Waits until `cond` holds (or `limit` frames pass); returns whether it did.
func _until(cond: Callable, limit := 400) -> bool:
	var n := 0
	while not cond.call() and n < limit:
		await _frames(1)
		n += 1
	return cond.call()


# The safety delay is real time (the panel's presentation), the frames of a fixed-fps run are not.
func _unlock() -> void:
	var n := 0
	while _panel.input_locked() and n < 100000:
		await _frames(1)
		n += 1


func _key(code: Key) -> bool:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.physical_keycode = code
	ev.pressed = true
	var used: bool = _panel.handle_key(ev)
	await _frames(2)
	return used


func _mouse(button: MouseButton, target: Control) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = button
	ev.pressed = true
	ev.position = Vector2(5.0, 5.0)
	target.gui_input.emit(ev)
	await _frames(2)


func _history_has(text: String, you: bool) -> bool:
	for h in _panel.history_entries():
		if h["you"] == you and str(h["text"]).contains(text):
			return true
	return false


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("dialogue_panel: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	# The module's own conversation panel (module.gd builds it and refreshes it every frame).
	_panel = _main.get("_dialogue")
	if not await _until(func(): return _world.dialogue_active() and _panel.is_showing()):
		printerr("dialogue_panel: no conversation")
		get_tree().quit(4)
		return

	# Entry 0, still being spoken.
	var tag: String = _world.entity_tag(_world.dialogue_speaker_index())
	var name: String = _world.dialogue_speaker_name()
	var head: Label = _panel.heading_label()
	_say("speaker", "name_empty=%s heading_visible=%s" % [name == "", head.visible])
	_check("dlg_heading_is_name", (name == "" and not head.visible) or (head.text == name.to_upper() and (tag == name or head.text != tag.to_upper())))
	var rows: Array = _panel.rows()
	var speaking_ok := rows.size() == 3 and not _world.dialogue_awaiting_reply()
	for row in rows:
		speaking_ok = speaking_ok and row.disabled and row.modulate.a < 0.5
	_check("dlg_rows_disabled_while_speaking", speaking_ok)
	var line: Label = _panel.line_label()
	_check("dlg_line_is_italic_text", line.visible and line.text == _world.dialogue_entry_text() and line.text.begins_with("First synthetic line"))
	# A click on the panel (not on a row) skips the line.
	_check("dlg_panel_click_skips", _world.dialogue_can_skip())
	await _mouse(MOUSE_BUTTON_LEFT, _panel.panel)
	var asked := await _until(func(): return _world.dialogue_awaiting_reply())
	_say("panel_click", "awaiting=%s" % asked)

	# Entry 0, replies offered; the safety delay has just started.
	await _frames(1)
	rows = _panel.rows()
	var buttons := rows.size() == 3
	for row in rows:
		buttons = buttons and row is Button and not row.disabled
	_check("dlg_rows_are_buttons", buttons)
	var first := _world.dialogue_node()
	var locked: bool = _panel.input_locked()
	rows[0].pressed.emit()
	await _frames(2)
	_check("dlg_click_locked_ignored", locked and _world.dialogue_node() == first and _world.dialogue_awaiting_reply())
	var used := await _key(KEY_1)
	_check("dlg_digit_locked_ignored", used and _world.dialogue_node() == first and _world.dialogue_awaiting_reply())
	await _unlock()
	# A reply that names the button that picks it shows what does it here, and follows the device.
	var picks := [_panel.rows()[2].body]
	for pad in [true, false]:
		PadInput.force_pad(pad)
		await _frames(2)
		picks.append(_panel.rows()[2].body)
	get_viewport().gui_release_focus()
	_say("picks", picks)
	_check("dlg_reply_names_its_key", picks == ["Gamma, 3.", "Gamma, A.", "Gamma, 3."])
	rows = _panel.rows()
	rows[0].pressed.emit()
	await _until(func(): return _world.dialogue_node() != first or not _world.dialogue_active())
	_check("dlg_click_selects", _world.dialogue_node() != first and _history_has("Alpha", true))

	# Entry 1 has no text: no line, but its reply is on offer.
	await _until(func(): return _world.dialogue_awaiting_reply() and _panel.rows().size() == 1)
	await _frames(1)
	_check("dlg_empty_line_hidden", _world.dialogue_entry_text() == "" and not _panel.line_label().visible and _panel.is_showing())
	await _unlock()
	var empty_node := _world.dialogue_node()
	await _key(KEY_1)
	await _until(func(): return _world.dialogue_node() != empty_node)
	_check("dlg_digit_selects", _world.dialogue_node() != empty_node and _history_has("Delta", true))

	# Entry 2: the history log.
	await _until(func(): return _world.dialogue_awaiting_reply() and _panel.rows().size() == 2)
	await _frames(1)
	await _mouse(MOUSE_BUTTON_WHEEL_UP, _panel.panel)
	_check("dlg_wheel_opens_history", _panel.history_open())
	await _mouse(MOUSE_BUTTON_LEFT, _panel._catcher)
	_check("dlg_catcher_closes_history", not _panel.history_open())
	await _key(KEY_H)
	var opened: bool = _panel.history_open()
	await _key(KEY_H)
	_check("dlg_h_toggles_history", opened and not _panel.history_open())
	_check("dlg_history_has_reply", _history_has("First synthetic line", false) and _history_has("Alpha", true) and _history_has("Second synthetic line", false) and _history_has("Delta", true))
	await _key(KEY_H)
	var esc_closed := await _key(KEY_ESCAPE)
	var closed: bool = not _panel.history_open()
	var esc_again := await _key(KEY_ESCAPE)
	_check("dlg_esc_closes_then_passes", esc_closed and closed and not esc_again)

	# Up / Down wrap across the two rows; Enter answers the focused one (Gamma ends it).
	await _unlock()
	rows = _panel.rows()
	var focus := []
	for step in [KEY_DOWN, KEY_UP, KEY_DOWN, KEY_DOWN]:
		await _key(step)
		var at := -1
		for i in rows.size():
			if rows[i].has_focus():
				at = i
		focus.append(at)
	_say("focus_path", focus)
	await _key(KEY_ENTER)
	await _until(func(): return not _world.dialogue_active())
	_check("dlg_up_down_enter", focus == [0, 1, 0, 1] and not _world.dialogue_active())
	await _frames(2)
	_check("dlg_hidden_after_end", not _panel.is_showing() and not _panel.panel.is_visible_in_tree())
	_check("dlg_history_cleared", _panel.history_entries().is_empty())
	# The bars came in through the slide, not at once, and go out again after
	# the end (half a second of frames at most, with slack).
	var cam = _main.get("_content_camera")
	_check("dlg_bars_slide_in", _bars_between and _bars_max == 1.0)
	_check("dlg_bars_slide_out", await _until(func(): return cam.bar_amount() == 0.0, 600))
	var line_font: Font = _panel.line_label().get_theme_font("font")
	_check("dlg_line_font_is_saira_italic", line_font is FontVariation and line_font.base_font != null and line_font.base_font.get_font_style() & TextServer.FONT_ITALIC != 0)
	var tagged: Array = _panel.split_tag("[Persuade] Some words.")
	_check("dlg_tag_split", tagged[0] == "PERSUADE" and tagged[2] == "Some words.")
	var failed: Array = _panel.split_tag("[FAILURE] Some words.")
	_check("dlg_tag_any_case", failed[0] == "FAILURE" and failed[2] == "Some words.")
	var direction: Array = _panel.split_tag("[Leave.]")
	_check("dlg_stage_direction_stays", direction[0] == "" and direction[2] == "[Leave.]")
	_say("done", "checks=%d" % _checks)
	get_tree().quit(0)
