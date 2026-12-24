# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of skipping a cutscene and of the Settings screen. Loads
# scenes/module.tscn on a synthetic module whose creature starts a conversation at load:
# four spoken lines (each an entry with a script that adds a journal entry), then a reply
# menu. User args as the other module smokes (--content=<dir> --cache=<dir> --module=<m>,
# --hold-clock=1) plus --settings=<file> (the settings file, never the real one) and
#   --mode=skip          the conversation is skippable: Esc once shows the prompt, the
#                        window runs out, Esc twice skips to the reply menu
#   --mode=space         the same conversation, Space on each line instead
#   --mode=unskippable   the conversation is not skippable (the file's flag): Esc has its
#                        other meaning, Space skips nothing; the Settings page turns
#                        "Allow skipping every cutscene" on, the file is written, Esc
#                        twice then skips to the menu; the file round trip and a corrupt
#                        file are checked at the end
# and prints one `skip_smoke: name=value` line per observation. The `final` line (the node
# of the reply menu, the replies and the journal) must be the same in the three modes.
extends Node

const SETTINGS := preload("res://scripts/settings.gd")

var _main: Node3D
var _world: CotoroidWorld
var _mode := "skip"


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--mode="):
			_mode = arg.get_slice("=", 1)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("skip_smoke: %s=%s" % [name, value])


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


func _final() -> String:
	return "node=%d awaiting=%s replies=%d journal=%s" % [
		_world.dialogue_node(), _world.dialogue_awaiting_reply(), _world.dialogue_reply_count(),
		str(_world.journal_text()),
	]


func _find_button(root: Node, text: String) -> Button:
	for child in root.find_children("*", "Button", true, false):
		if child is Button and not (child is CheckBox) and (child as Button).text == text:
			return child
	return null


# Waits until the conversation is not being skipped (or `limit` frames pass).
func _await_skip_end(skip, limit: int) -> void:
	var n := 0
	while skip.is_skipping() and n < limit:
		await _frames(1)
		n += 1


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("cutscene_skip: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var skip = _main._skip
	var pause = _main._pause
	_say("mode", _mode)
	var n := 0
	while not _world.dialogue_active() and n < 300:
		await _frames(1)
		n += 1
	_say("started", "active=%s awaiting=%s can_skip=%s replies=%d" % [
		_world.dialogue_active(), _world.dialogue_awaiting_reply(), _world.dialogue_can_skip(), _world.dialogue_reply_count(),
	])
	_say("host_option", _world.skip_every_cutscene())
	var first_node := _world.dialogue_node()

	if _mode == "real":
		# A real module (--profile=k1-patched --module=end_m01aa): what the opening conversation
		# allows, and what Esc twice does to it. Counts and flags only, no text.
		_say("real_kind", "kind=%s node=%d tick=%d" % [_world.dialogue_kind(), first_node, _world.tick()])
		var before := _world.tick()
		await _tap(KEY_ESCAPE)
		_say("real_first_esc", "prompt=%s menu=%s" % [skip.prompt_visible(), pause.is_open()])
		if skip.prompt_visible():
			await _skip_with_second_esc(skip, pause)
			_say("real_after", "active=%s node=%d tick=%d (was %d)" % [
				_world.dialogue_active(), _world.dialogue_node(), _world.tick(), before,
			])
		get_tree().quit(0)
		return

	if _mode == "space":
		var presses := 0
		while not _world.dialogue_awaiting_reply() and presses < 12:
			await _tap(KEY_SPACE)
			presses += 1
		_say("space_presses", presses)
		_say("pause_menu", pause.is_open())
		_say("final", _final())
		get_tree().quit(0)
		return

	if _mode == "skip":
		# One Esc shows the prompt and skips nothing; the window runs out after about 2 s.
		await _tap(KEY_ESCAPE)
		_say("first_esc", "prompt=%s text='%s' skipping=%s menu=%s node_same=%s" % [
			skip.prompt_visible(), skip.prompt_text(), skip.is_skipping(), pause.is_open(),
			_world.dialogue_node() == first_node,
		])
		await _frames(60)
		_say("inside_window", "prompt=%s node_same=%s" % [skip.prompt_visible(), _world.dialogue_node() == first_node])
		await _frames(75)
		_say("window_expired", "prompt=%s node_same=%s still_speaking=%s" % [
			skip.prompt_visible(), _world.dialogue_node() == first_node, not _world.dialogue_awaiting_reply(),
		])
		# An Esc after the window is a first Esc again, not a skip.
		await _tap(KEY_ESCAPE)
		_say("esc_after_window", "prompt=%s skipping=%s node_same=%s" % [
			skip.prompt_visible(), skip.is_skipping(), _world.dialogue_node() == first_node,
		])
		await _skip_with_second_esc(skip, pause)
		_say("final", _final())
		get_tree().quit(0)
		return

	# --mode=unskippable
	_say("flag", "can_skip=%s" % _world.dialogue_can_skip())
	await _tap(KEY_ESCAPE)
	_say("esc_unskippable", "prompt=%s menu=%s" % [skip.prompt_visible(), pause.is_open()])
	await _tap(KEY_ESCAPE)
	_say("esc_closes", not pause.is_open())
	await _tap(KEY_SPACE)
	await _tap(KEY_ENTER)
	_say("space_enter", "node_same=%s" % [_world.dialogue_node() == first_node])
	await _tap(KEY_ESCAPE)
	var menu_first: bool = pause.is_open()
	await _tap(KEY_ESCAPE)
	await _tap(KEY_ESCAPE)
	await _tap(KEY_ESCAPE)
	_say("esc_twice_nothing", "menu_first=%s node_same=%s skipping=%s lines=%d" % [
		menu_first, _world.dialogue_node() == first_node, skip.is_skipping(), skip.lines_skipped,
	])
	_say("file_before", FileAccess.file_exists(SETTINGS.path))

	# The Settings page: pause menu, Settings, the checkbox.
	await _tap(KEY_ESCAPE)
	var button := _find_button(pause, "Settings")
	_say("settings_button", button != null)
	if button != null:
		button.pressed.emit()
	await _frames(2)
	_say("settings_page", pause.page())
	var boxes: Array = pause.find_children("*", "CheckBox", true, false)
	_say("checkboxes", boxes.size())
	var box: CheckBox = null
	for b in boxes:
		if (b as CheckBox).text == "Allow skipping every cutscene":
			box = b
			break
	_say("box_text", box.text if box != null else "")
	_say("box_initial", "pressed=%s option=%s" % [box.button_pressed if box != null else "?", _world.skip_every_cutscene()])
	if box != null:
		box.button_pressed = true
	await _frames(2)
	_say("toggled_on", "option=%s file=%s value=%s" % [
		_world.skip_every_cutscene(), FileAccess.file_exists(SETTINGS.path), SETTINGS.get_value(SETTINGS.SKIP_ALL),
	])
	await _tap(KEY_ESCAPE)
	_say("esc_from_settings", pause.page())
	await _tap(KEY_ESCAPE)
	_say("menu_closed", not pause.is_open())
	_say("can_skip_now", _world.dialogue_can_skip())
	await _skip_with_second_esc(skip, pause)
	_say("final", _final())

	# The file: what was written reads back; a corrupt file, a wrong-typed value and a
	# missing file all give the defaults.
	var reread: bool = SETTINGS.load_file()
	_say("round_trip", "read=%s value=%s problem='%s'" % [reread, SETTINGS.get_value(SETTINGS.SKIP_ALL), SETTINGS.problem])
	var text := FileAccess.get_file_as_string(SETTINGS.path)
	_say("file_text", text.replace("\n", "|"))
	_write(SETTINGS.path, "[[[ this is not a config file\n= = =\n")
	var corrupt: bool = SETTINGS.load_file()
	_say("corrupt", "read=%s value=%s problem=%s" % [corrupt, SETTINGS.get_value(SETTINGS.SKIP_ALL), SETTINGS.problem != ""])
	_write(SETTINGS.path, "[cutscenes]\nskip_all=\"yes\"\n")
	var wrong: bool = SETTINGS.load_file()
	_say("wrong_type", "read=%s value=%s" % [wrong, SETTINGS.get_value(SETTINGS.SKIP_ALL)])
	_write(SETTINGS.path, "[updates]\ncheck_patches=false\n[cutscenes]\nskip_all=true\n")
	var old_key: bool = SETTINGS.load_file()
	_say("old_key", "read=%s value=%s problem='%s'" % [old_key, SETTINGS.get_value(SETTINGS.SKIP_ALL), SETTINGS.problem])
	DirAccess.remove_absolute(SETTINGS.path)
	var missing: bool = SETTINGS.load_file()
	_say("missing", "read=%s value=%s problem='%s'" % [missing, SETTINGS.get_value(SETTINGS.SKIP_ALL), SETTINGS.problem])
	get_tree().quit(0)


func _write(path: String, text: String) -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file != null:
		file.store_string(text)
		file.close()


# Esc, then Esc again inside the window: the skip runs to the reply menu.
func _skip_with_second_esc(skip, pause) -> void:
	if not skip.prompt_visible():
		await _tap(KEY_ESCAPE)
	var start := _world.tick()
	var key := InputEventKey.new()
	key.keycode = KEY_ESCAPE
	key.pressed = true
	Input.parse_input_event(key)
	await _frames(1)
	var during: bool = skip.is_skipping()
	# Other keys are ignored while the skip is under way.
	var ignored := InputEventKey.new()
	ignored.keycode = KEY_TAB
	ignored.pressed = true
	Input.parse_input_event(ignored)
	var up := InputEventKey.new()
	up.keycode = KEY_ESCAPE
	up.pressed = false
	Input.parse_input_event(up)
	await _await_skip_end(skip, 120)
	await _frames(2)
	_say("skip", "was_skipping=%s lines=%d stopped=%s awaiting=%s ticks=%d menu=%s prompt=%s" % [
		during, skip.lines_skipped, skip.stopped_because, _world.dialogue_awaiting_reply(),
		_world.tick() - start, pause.is_open(), skip.prompt_visible(),
	])
