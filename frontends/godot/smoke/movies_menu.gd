# SPDX-License-Identifier: GPL-3.0-or-later
#
# The start-up movies and the Movies menu item, headless:
#   (a) always: the start-up policy (movies_seen.gd `startup_due`), the seen list (record, dedupe,
#       sort, lowercase, persistence through a file, a corrupt file), the Settings row;
#   (b) with the install's movies (else skipped): the title scene with the shortest movie as its
#       start-up list, forced on: it plays over black before the menu, sets the first-launch flag,
#       the Esc that skips it and its key-up never reach the menu (which arms only after the
#       key-up), the Movies item lists the movie and the page plays it again and returns.
#   godot --headless --path frontends/godot res://smoke/movies_menu.tscn -- --tmp=<dir>
# Prints `movies_menu: name=value` lines, MOVIES_MENU_OK, MOVIES_MENU_PART_B_SKIPPED when the
# install has no movies, MOVIES_MENU_FAIL: <why> (exit 1). Counts only.
extends Node

const SEEN := preload("res://scripts/movies_seen.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const TITLE := preload("res://scripts/title.gd")


# What a `_unhandled_input` node (the menu) would see.
class Probe:
	extends Node
	var seen := 0

	func _unhandled_input(_event: InputEvent) -> void:
		seen += 1


var _tmp := ""


func _say(name: String, value: Variant) -> void:
	print("movies_menu: %s=%s" % [name, value])


func _fail(message: String) -> void:
	printerr("MOVIES_MENU_FAIL: ", message)
	get_tree().quit(1)


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--tmp="):
			_tmp = arg.substr(6)
	_run.call_deferred()


func _frames(count: int) -> void:
	for i in count:
		await get_tree().process_frame


func _key(code: Key, pressed: bool) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.physical_keycode = code
	event.pressed = pressed
	Input.parse_input_event(event)


func _run() -> void:
	if not _policy() or not _seen_list() or not _setting():
		return
	var catalogue := CotoroidMovie.new()
	var names := catalogue.list()
	if names.is_empty():
		print("MOVIES_MENU_PART_B_SKIPPED: no movies configured (%s)" % catalogue.last_error())
		print("MOVIES_MENU_OK")
		get_tree().quit(0)
		return
	var shortest := ""
	var shortest_length := 1.0e9
	for name in names:
		var probe := CotoroidMovie.new()
		if probe.open(name) and probe.duration_seconds() > 0.2 and probe.duration_seconds() < shortest_length:
			shortest = name
			shortest_length = probe.duration_seconds()
		probe.close()
	if shortest == "":
		_fail("no movie could be opened")
		return
	if not await _with_install(shortest):
		return
	print("MOVIES_MENU_OK")
	get_tree().quit(0)


# The policy as a table: (mode, already seen, already run, headless, forced) -> plays?
func _policy() -> bool:
	var rows := [
		["first", false, false, false, -1, true],
		["first", true, false, false, -1, false],
		["every", true, false, false, -1, true],
		["every", false, false, false, -1, true],
		["never", false, false, false, -1, false],
		["never", false, false, false, 1, true],
		["every", false, false, true, -1, false],
		["first", false, false, true, -1, false],
		["first", false, false, true, 1, true],
		["every", false, true, false, -1, false],
		["every", false, true, false, 1, true],
		["every", false, false, false, 0, false],
		["first", false, false, false, 0, false],
		["bogus", false, false, false, -1, true],
	]
	var bad := 0
	for row in rows:
		if SEEN.startup_due(row[0], row[1], row[2], row[3], row[4]) != row[5]:
			bad += 1
			printerr("policy row wrong: ", row)
	_say("policy", "rows=%d wrong=%d" % [rows.size(), bad])
	if bad > 0:
		_fail("start-up policy")
		return false
	return true


func _seen_list() -> bool:
	SEEN.reset()
	if not SEEN.list().is_empty() or SEEN.startup_seen:
		_fail("a fresh list must be empty")
		return false
	var first: bool = SEEN.add("Legal")
	var again: bool = SEEN.add("legal")
	var blank: bool = SEEN.add("  ")
	SEEN.add("biologo")
	SEEN.add("leclogo")
	_say("seen_add", "first=%s again=%s blank=%s list=%s" % [first, again, blank, ",".join(SEEN.list())])
	if not first or again or blank or ",".join(SEEN.list()) != "biologo,leclogo,legal" or not SEEN.has("LEGAL"):
		_fail("record, dedupe, sort, lowercase")
		return false
	# Headless without a file: nothing on disk.
	if SEEN.problem != "":
		_fail("headless must not write: %s" % SEEN.problem)
		return false
	# Persistence through a file (an explicit path is written even headless).
	if _tmp == "":
		_fail("--tmp=<dir> is required")
		return false
	var file := _tmp.path_join("movies.cfg")
	SEEN.reset()
	SEEN.path = file
	SEEN.add("zeta")
	SEEN.add("alpha")
	SEEN.add("zeta")
	SEEN.mark_startup_seen()
	SEEN.reset()
	var loaded: bool = SEEN.load_file()
	_say("seen_file", "loaded=%s list=%s startup_seen=%s" % [loaded, ",".join(SEEN.list()), SEEN.startup_seen])
	if not loaded or ",".join(SEEN.list()) != "alpha,zeta" or not SEEN.startup_seen:
		_fail("the file must bring back the list and the flag")
		return false
	# A corrupt file and a file of the wrong shape give nothing seen, never an error.
	var bad := FileAccess.open(file, FileAccess.WRITE)
	bad.store_string("[movies\nseen = (((")
	bad.close()
	SEEN.reset()
	SEEN.load_file()
	_say("seen_corrupt", "list=%d startup_seen=%s problem=%s" % [SEEN.list().size(), SEEN.startup_seen, SEEN.problem != ""])
	if SEEN.list().size() != 0 or SEEN.startup_seen or SEEN.problem == "":
		_fail("a corrupt file")
		return false
	var odd := FileAccess.open(file, FileAccess.WRITE)
	odd.store_string("[movies]\nstartup_seen = \"yes\"\nseen = [1, \"B\", \"b\", \"\"]\n")
	odd.close()
	SEEN.reset()
	SEEN.load_file()
	_say("seen_odd", "list=%s startup_seen=%s" % [",".join(SEEN.list()), SEEN.startup_seen])
	if ",".join(SEEN.list()) != "b" or SEEN.startup_seen:
		_fail("a file of the wrong shape")
		return false
	SEEN.reset()
	SEEN.path = SEEN.DEFAULT_PATH
	return true


func _setting() -> bool:
	var row: Variant = null
	for r in SETTINGS.table():
		if r[0] == SETTINGS.STARTUP_MOVIES:
			row = r
	if row == null:
		_fail("no startup-movies row")
		return false
	var values := PackedStringArray()
	for option in row[5]:
		values.append(str(option[0]))
	_say("setting", "key=%s default=%s options=%s" % [row[0], SETTINGS.defaults()[SETTINGS.STARTUP_MOVIES], ",".join(values)])
	var refused: String = SETTINGS.set_value(SETTINGS.STARTUP_MOVIES, "sometimes")
	var accepted: String = SETTINGS.set_value(SETTINGS.STARTUP_MOVIES, "every")
	var kept: Variant = SETTINGS.get_value(SETTINGS.STARTUP_MOVIES)
	SETTINGS.set_value(SETTINGS.STARTUP_MOVIES, "first")
	_say("setting_set", "refused=%s accepted=%s value=%s" % [refused != "", accepted == "", kept])
	if SETTINGS.defaults()[SETTINGS.STARTUP_MOVIES] != "first" or refused == "" or accepted != "" or kept != "every":
		_fail("the setting's default and validation")
		return false
	return true


func _title(forced: int, list: PackedStringArray) -> Node:
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.fade_in = 0.05
	title.startup_movies_force = forced
	title.startup_list_override = list
	add_child(title)
	return title


func _armed(title: Node, frames := 600) -> bool:
	for i in frames:
		if title.is_armed():
			return true
		await get_tree().process_frame
	return false


func _free(title: Node) -> void:
	title.queue_free()
	await _frames(2)


func _esc_event() -> InputEventKey:
	var event := InputEventKey.new()
	event.keycode = KEY_ESCAPE
	event.pressed = true
	return event


func _with_install(shortest: String) -> bool:
	# The real install's evolving backdrop would load the newest save: off for this run.
	SETTINGS.set_value(SETTINGS.EVOLVING_MENU, false)
	SEEN.reset()
	var probe := Probe.new()
	add_child(probe)

	# Headless, not forced: no movies; the menu is up and the Movies item is there.
	var quiet := _title(-1, PackedStringArray([shortest]))
	if not await _armed(quiet):
		_fail("the menu never armed")
		return false
	var item_here: bool = "movies" in quiet.item_ids()
	var layer_none: bool = quiet.movie_layer() == null
	_say("headless_default", "movies_item=%s layer_none=%s seen=%d" % [item_here, layer_none, SEEN.list().size()])
	if not item_here or not layer_none or not SEEN.list().is_empty() or SEEN.startup_seen:
		_fail("headless must skip the start-up movies")
		return false
	# The empty page says so.
	quiet.activate("movies")
	await _frames(2)
	var empty_line := false
	for label in quiet._page_list.find_children("*", "Label", true, false):
		if (label as Label).text == "No movies seen yet.":
			empty_line = true
	_say("empty_page", "page=%s says_none=%s buttons=%d" % [quiet.page(), empty_line, quiet._page_list.find_children("*", "Button", true, false).size()])
	if quiet.page() != "movies" or not empty_line:
		_fail("the empty Movies page")
		return false
	await _free(quiet)

	# Forced on: the movie plays over black before the menu exists; Esc skips it.
	SEEN.startup_run = false
	probe.seen = 0
	var title := _title(1, PackedStringArray([shortest]))
	await _frames(5)
	var layer: CanvasLayer = title.movie_layer()
	var during: bool = layer != null and layer.is_playing() and not title.is_armed() and title.backdrop == null
	_say("startup_playing", "playing=%s" % during)
	if not during:
		_fail("the start-up movie must play first, with no menu behind")
		return false
	_key(KEY_ESCAPE, true)
	var armed_early := false
	for i in 40:
		await get_tree().process_frame
		if title.is_armed():
			armed_early = true
	_say("startup_skipped", "flag=%s seen=%s armed_while_key_down=%s leaked=%d" % [SEEN.startup_seen, ",".join(SEEN.list()), armed_early, probe.seen])
	if not SEEN.startup_seen or not SEEN.has(shortest) or armed_early or probe.seen != 0:
		_fail("a skipped start-up movie: flag, seen list, no arming while the key is down, nothing leaked")
		return false
	_key(KEY_ESCAPE, false)
	if not await _armed(title):
		_fail("the menu never armed after the key-up")
		return false
	_say("startup_released", "armed=%s leaked=%d" % [title.is_armed(), probe.seen])
	if probe.seen != 0:
		_fail("the key-up leaked to the menu")
		return false

	# The Movies page lists it; choosing it plays it again; a skip returns to the page.
	title.activate("movies")
	await _frames(2)
	var buttons: Array = title._page_list.find_children("*", "Button", true, false)
	var names: Array = []
	for b in buttons:
		names.append(String(b.name))
	_say("page_lists", "buttons=%d match=%s" % [names.size(), names == ["movie_%s" % shortest]])
	if names != ["movie_%s" % shortest]:
		_fail("the page must list exactly the movie seen")
		return false
	(buttons[0] as Button).emit_signal("pressed")
	await _frames(4)
	if not layer.is_playing():
		_fail("choosing a movie must play it")
		return false
	_key(KEY_ESCAPE, true)
	await _frames(2)
	_key(KEY_ESCAPE, false)
	await _frames(2)
	_say("page_replayed", "playing=%s page=%s leaked=%d" % [layer.is_playing(), title.page(), probe.seen])
	if layer.is_playing() or title.page() != "movies" or probe.seen != 0:
		_fail("after the replay the page must be back, nothing leaked")
		return false
	title._unhandled_input(_esc_event())
	_say("page_back", "page='%s'" % title.page())
	if title.page() != "":
		_fail("Esc must close the Movies page")
		return false
	await _free(title)

	# A forced run whose movie cannot play sets nothing and never hangs.
	SEEN.reset()
	var missing := _title(1, PackedStringArray(["no_such_movie"]))
	var armed: bool = await _armed(missing)
	_say("startup_missing", "armed=%s flag=%s seen=%d" % [armed, SEEN.startup_seen, SEEN.list().size()])
	if not armed or SEEN.startup_seen or not SEEN.list().is_empty():
		_fail("a start-up list that cannot play must set nothing and never hang")
		return false
	await _free(missing)
	probe.queue_free()
	SETTINGS.set_value(SETTINGS.EVOLVING_MENU, true)
	return true
