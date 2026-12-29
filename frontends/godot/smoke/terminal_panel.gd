# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the computer terminal screen (scripts/terminal_panel.gd). Loads
# scenes/module.tscn on a synthetic module whose creature starts a conversation of
# ConversationType 1 (a computer) at load, adds a TerminalPanel to the scene and drives it
# the way the scene will: refresh() every frame, handle_key() and the rows' `pressed`. User
# args as the other module smokes (--content=<dir> --cache=<dir> --module=<m>,
# --hold-clock=1). The conversation: entry 0 (a long text) offers "Yes"/"No"; "Yes" leads to
# entry 1 which offers "Back" (to entry 0 again) and "Done"; "No" and "Done" end it.
# Prints one `term_smoke: name=value` line per observation; all must be true:
#   term_shown, term_no_letterbox, term_kind, term_heading_terminal,
#   term_backdrop_strength (0.1), term_backdrop_takes_strength (the shader has that uniform),
#   term_reveal_completes_on_key (a key during the typing finishes it and nothing else
#   happens: same node, still shown), term_rows_after_reveal (two rows once the core awaits),
#   term_rows_are_buttons, term_lock_holds (an answer inside the safety delay is ignored),
#   term_click_selects (a row's `pressed` after the delay moves to entry 1),
#   term_digit_selects (key 1 on entry 1 returns to entry 0), term_revisit_no_lock (an
#   answer at once on the revisited entry is taken), term_digit_consumed (a digit with no
#   such reply is consumed and changes nothing), term_hidden_after (the screen closes with
#   the conversation), term_parts_spent (a part spent by a reply that returns to the same
#   screen is counted off the header).
#   term_computer_type, term_phosphor (7cffc4 for every terminal, one of the other computer type is no longer tinted).
extends Node


var _main: Node3D
var _world: CotoroidWorld
var _panel


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("term_smoke: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame
		_panel.refresh()


func _key(code: Key) -> bool:
	var e := InputEventKey.new()
	e.keycode = code
	e.pressed = true
	return _panel.handle_key(e)


# Frames run faster than the wall clock under --fixed-fps and the typing is wall-clock, so the
# wait is bounded by a minute as well as by `limit` frames. Every caller waits for something that
# has to happen, so a long limit costs time only where the test fails; 8 s was too short on a busy machine.
func _until(cond: Callable, limit: int) -> bool:
	var n := 0
	var end := Time.get_ticks_msec() + 60000
	while not cond.call() and n < limit and Time.get_ticks_msec() < end:
		await _frames(1)
		n += 1
	return cond.call()


# Waits `seconds` of wall-clock time (the panel's safety delay is real time; under --fixed-fps
# engine timers run faster than that).
func _real_wait(seconds: float) -> void:
	var end := Time.get_ticks_msec() + int(seconds * 1000.0)
	while Time.get_ticks_msec() < end:
		await _frames(1)


func _run() -> void:
	await get_tree().physics_frame
	if not _main.get("loaded"):
		printerr("terminal_panel: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	# The module's own terminal screen (module.gd builds it and refreshes it every frame).
	_panel = _main.get("_terminal")
	await _until(func(): return _world.dialogue_active(), 100000)
	await _frames(2)
	_say("term_kind", _world.dialogue_kind() == "computer")
	_say("term_shown", _panel.is_showing() and _panel.panel.visible)
	_say("term_no_letterbox", not _world.content_letterbox())
	# The scene shows behind the grid: the shader ignores `modulate`, so its own strength counts.
	var grid: ShaderMaterial = _panel._backdrop.material
	_say("term_backdrop_strength", grid.get_shader_parameter("strength"))
	_say("term_backdrop_takes_strength", grid.shader.get_shader_uniform_list().any(
		func(u: Dictionary) -> bool: return u.name == "strength"))
	_say("term_heading_terminal", _panel.title_text() == "TERMINAL")
	_say("term_no_feed_at_first", not _panel.feed_showing())
	# The colour follows the conversation's ComputerType (the Rust test passes the type).
	_say("term_computer_type", _world.dialogue_computer_type())
	_say("term_phosphor", _panel.phosphor_html())
	if "--phosphor-only" in OS.get_cmdline_user_args():
		get_tree().quit(0)
		return
	# The conversation is held by a creature here, as a droid's repair menu is.
	_say("term_repair_header", _panel.stats_text())
	var first: int = _world.dialogue_node()
	var first_text: String = _world.dialogue_entry_text()

	# A key while the text types finishes it and does nothing else.
	var typing: bool = _panel.is_revealing()
	var used := _key(KEY_SPACE)
	_say("term_reveal_completes_on_key", "typing=%s used=%s done=%s node_same=%s shown=%s" % [
		typing, used, not _panel.is_revealing(), _world.dialogue_node() == first, _panel.is_showing(),
	])

	# The rows come when the core awaits a reply.
	await _until(func(): return _panel.rows_ready(), 100000)
	# Windowed look (`--shot=<png>`, a Windows path outside the repository): the screen with
	# its replies, after the open animation has settled.
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shot="):
			await _real_wait(0.6)
			await RenderingServer.frame_post_draw
			var err := get_viewport().get_texture().get_image().save_png(arg.substr(7))
			_say("term_shot", "err=%d" % err)
	var rows: Array = _panel.rows()
	_say("term_rows_after_reveal", "count=%d visible=%s awaiting=%s" % [
		rows.size(), rows.size() == 4 and rows[0].visible and rows[1].visible, _world.dialogue_awaiting_reply(),
	])
	var all_buttons := rows.size() > 0
	for r in rows:
		all_buttons = all_buttons and r is Button
	_say("term_rows_are_buttons", all_buttons)

	# The safety delay: an answer straight away is ignored; after it, a click answers.
	_key(KEY_1)
	await _frames(2)
	_say("term_lock_holds", _world.dialogue_node() == first)
	await _real_wait(0.6)
	await _frames(2)
	rows[0].pressed.emit()
	await _until(func(): return _world.dialogue_node() != first, 100000)
	var second: int = _world.dialogue_node()
	_say("term_click_selects", "moved=%s" % [second != first])

	# Entry 1: wait for its rows (the panel refreshes first, so the old rows are not taken
	# for new ones), wait out the delay, answer "Back" with key 1.
	await _frames(3)
	await _until(func(): return _panel.rows_ready(), 100000)
	await _real_wait(0.5)
	await _frames(2)
	_say("term_digit_consumed", "used=%s node_same=%s" % [_key(KEY_9), _world.dialogue_node() == second])
	_key(KEY_1)
	await _until(func(): return _world.dialogue_entry_text() == first_text, 100000)
	_say("term_digit_selects", "back=%s new_node=%s" % [_world.dialogue_entry_text() == first_text, _world.dialogue_node() != first])

	# The revisited entry takes an answer as soon as its rows show (no safety delay).
	await _frames(3)
	await _until(func(): return _panel.rows_ready(), 100000)
	var hub: int = _world.dialogue_node()
	_key(KEY_3)
	await _until(func(): return _world.dialogue_node() != hub, 100000)
	_say("term_revisit_no_lock", "moved=%s" % [_world.dialogue_node() != hub])

	# This screen's camera is the area's: the scene shows, the console goes to the bottom.
	await _frames(3)
	_say("term_camera_feed", "feed=%s kind=%s dim=%s" % [
		_panel.feed_showing(), _world.content_shot_kind(), _panel._dim.visible,
	])
	# Windowed look (`--shot-feed=<png>`).
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shot-feed="):
			await _until(func(): return _panel.rows_ready(), 100000)
			await _real_wait(0.3)
			await RenderingServer.frame_post_draw
			_say("term_feed_shot", "err=%d" % get_viewport().get_texture().get_image().save_png(arg.substr(12)))
	await _until(func(): return _panel.rows_ready(), 100000)
	_say("term_blank_reply", _panel.rows()[0].text)

	# Info returns to the first screen: spent, with no prompt. Yes still has Done below it.
	await _frames(3)
	await _until(func(): return _panel.rows_ready(), 100000)
	await _real_wait(0.5)
	await _frames(2)
	_key(KEY_1)
	await _until(func(): return _world.dialogue_entry_text() == first_text, 100000)
	await _frames(3)
	await _until(func(): return _panel.rows_ready(), 100000)
	_say("term_feed_ends", "feed=%s dim=%s" % [_panel.feed_showing(), _panel._dim.visible])
	_say("term_spent_reply", "yes=%s no=%s info=%s prompt=%s" % [
		_world.dialogue_reply_exhausted(0), _world.dialogue_reply_exhausted(1),
		_world.dialogue_reply_exhausted(2), _panel.rows()[2].text.begins_with("·"),
	])
	var info: Button = _panel.rows()[2]
	var dim := info.get_theme_color("font_color")
	for _i in _panel.rows().size():
		if _panel._focus == 2:
			break
		_key(KEY_DOWN)
	_say("term_spent_stays_dim", "%s" % [
		_panel._focus == 2 and info.get_theme_color("font_color") == dim
		and info.get_theme_color("font_hover_color") == dim,
	])
	# Parts comes back to this screen and spends the repair part a moment later: the header
	# counts it off while the screen stays up.
	var menu: int = _world.dialogue_node()
	_key(KEY_4)
	await _until(func(): return _world.dialogue_node() != menu, 100000)
	await _frames(3)
	await _until(func(): return _panel.rows_ready(), 100000)
	await _until(func(): return _panel.stats_text().begins_with("PARTS 0"), 100000)
	_say("term_parts_spent", "same_text=%s header=%s" % [
		_world.dialogue_entry_text() == first_text, _panel.stats_text().get_slice(" · ", 0),
	])
	await _real_wait(0.6)
	await _frames(2)
	_key(KEY_2)
	await _until(func(): return not _world.dialogue_active(), 100000)
	_say("term_ended", not _world.dialogue_active())
	await _until(func(): return not _panel.is_showing(), 30)
	_say("term_hidden_after", not _panel.is_showing() and not _panel.panel.visible)
	get_tree().quit(0)
