# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Game files page of the Settings screen (ADR-0061 decision 11, specs/installer.md section 6):
# the install Cotoroid found and how, its edition and language, the K1CP state, where the caches
# are and how big, a Search-again button, and the files in the game's override folder that
# Cotoroid did not use (types it does not read, subfolders, names that differ only in case), and
# names over 16 characters, which it reads but the original game shortens. "Copy report" puts
# names, types and sizes on the clipboard, never contents.
# Presentation only: the numbers come from a CotoroidSetup (or a stand-in). In a developer
# checkout the page describes the configuration file's install.
#
# The original game's saves: a count, the unreadable ones with their reason, and "Import N new saves".
#
# KotOR II (experimental): the switch that turns it on (CotoroidSetup `k2_setting()` and
# `set_k2_enabled()`, ADR-0064 amendment 13), dimmed with the reason while it cannot be changed.
# While it is on: how to switch to it, or what is missing, and "Add KotOR II" while it can be added
# (`k2_addable()`: not set up, or its folder is gone), which calls `add_k2` (the title opens the first-run screen on KotOR II alone,
# amendment 12). `k2_changed` is called after a change, so the main menu follows.
#
# Test hooks (smoke/first_run.gd): `copy` replaces the clipboard write, `model`, `saves`, `copy_report()`,
# `rescan()`, `importable_saves()`, `import_saves()`, `add_k2`.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const SETTINGS_SCREEN := preload("res://scripts/settings_screen.gd")
const FIRST_RUN := preload("res://scripts/first_run.gd")

## Most unused files listed per group; the copied report holds them all.
const LIST_LIMIT := 60

var setup: Object = null
var model: Dictionary = {}
## The original saves as CotoroidSetup `original_saves()` lists them.
var saves: Dictionary = {}
var _importing := false
## Opens the screen that adds KotOR II; the title sets it (no button without it).
var add_k2 := Callable()
## Called after KotOR II was turned on or off; the title sets it.
var k2_changed := Callable()
## Writes text to the clipboard; the smokes replace it.
var copy: Callable = func(text: String) -> void:
	if DisplayServer.has_feature(DisplayServer.FEATURE_CLIPBOARD):
		DisplayServer.clipboard_set(text)

var _list: VBoxContainer
var _status: Label
var _cache_label: Label
var _tree: Node = null


## Fills `body` with the page for `setup_object`; `on_back` returns to the Settings page and `pages`
## is the page list's map of page key -> Callable (settings_screen.gd `page`). Returns the control
## to focus.
func build(body: VBoxContainer, setup_object: Object, on_back: Callable, pages := {}) -> Control:
	setup = setup_object
	var made := SETTINGS_SCREEN.page(body, "gamefiles", "Game files",
		"The copy of the game Cotoroid reads. It is never changed.", pages, on_back)
	_tree = body
	var scroll := ScrollContainer.new()
	scroll.name = "gamefiles_scroll"
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(scroll, 0.0, SETTINGS_SCREEN.SCROLL_HEIGHT)
	made["card"].add_child(scroll)
	_list = VBoxContainer.new()
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_list, 0.4)
	scroll.add_child(_list)
	_status = UI.text("", "small", UI.DIM, true)
	_status.name = "gamefiles_status"
	made["card"].add_child(_status)
	var row := HBoxContainer.new()
	UI.gap(row, 0.6)
	row.alignment = BoxContainer.ALIGNMENT_END
	made["card"].add_child(row)
	var rescan_button := UI.button("Search again", rescan)
	rescan_button.name = "rescan"
	row.add_child(rescan_button)
	var copy_button := UI.button("Copy report", copy_report)
	copy_button.name = "copy_report"
	row.add_child(copy_button)
	_load()
	return rescan_button


func _load() -> void:
	model = setup.game_files()
	_render()


## Re-checks the install (finding it again if it moved) and redraws.
func rescan() -> void:
	var m: Dictionary = setup.rescan()
	if m.has("error"):
		_set_status(String(m["error"]), UI.ERROR)
		return
	model = m
	_render()
	_set_status("Searched again.", UI.OK)


## Copies the report (names, types and sizes only).
func copy_report() -> void:
	if model.has("report"):
		copy.call(String(model["report"]))
		_set_status("Report copied.", UI.OK)


func _set_status(text: String, colour: Color) -> void:
	if _status != null and is_instance_valid(_status):
		_status.text = text
		_status.add_theme_color_override("font_color", colour)


func _render() -> void:
	UI.clear(_list)
	if model.has("error"):
		_list.add_child(UI.text(String(model["error"]), "body", UI.WARN, true))
		# The way out when KotOR II is the configured game but is turned off.
		_render_k2()
		return
	_list.add_child(UI.text("This game", "caption"))
	_list.add_child(UI.list_row("Folder", "", String(model.get("root", ""))))
	_list.add_child(UI.list_row("Found by", "", String(model.get("found_by_text", ""))))
	if not bool(model.get("still_valid", true)):
		_list.add_child(UI.text("This folder no longer passes the check. Search again to find the game.", "small", UI.ERROR, true))
	var edition: Variant = model.get("edition")
	_list.add_child(UI.list_row("Edition", "", String(edition) if edition != null else "Unknown edition"))
	var lang: Variant = model.get("language")
	_list.add_child(UI.list_row("Language", "", String(lang) if lang != null else "Unknown"))
	_list.add_child(UI.list_row("K1CP", "", _k1cp_line(model.get("k1cp", {}))))
	_list.add_child(UI.list_row("Content", "", String(model.get("profile", ""))))
	_render_k2()
	_list.add_child(UI.text("Caches", "caption"))
	_list.add_child(UI.list_row("Folder", "", String(model.get("cache_root", ""))))
	_cache_label = UI.text("Measuring...", "body", UI.GOLD)
	var cache_row := UI.row_frame()
	var line := HBoxContainer.new()
	cache_row.add_child(line)
	var cap := UI.text("Size", "body")
	cap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(cap)
	line.add_child(_cache_label)
	_list.add_child(cache_row)
	_measure_cache.call_deferred()
	_render_saves()
	_render_override()


# The KotOR II switch, and what to do next while it is on.
func _render_k2() -> void:
	if not setup.has_method("k2_setting"):
		return
	var state: Dictionary = setup.k2_setting()
	_list.add_child(UI.text("KotOR II (experimental)", "caption"))
	var on := bool(state.get("on", false))
	var row := ["k2_enabled", "Turn on KotOR II", "bool", null,
		"Play Knights of the Old Republic II with Cotoroid. It is less tested than KotOR I: expect bugs. Turning it off keeps your saves."]
	var box := SETTINGS_SCREEN._check_row(_list, row, func(_key: String) -> bool: return on, func(_key: String, want: bool) -> void: set_k2(want), "k2_enabled")
	if not bool(state.get("can_change", false)):
		box.disabled = true
		_list.add_child(UI.text(String(state.get("why", "")), "small", UI.DIM, true))
	if not on:
		return
	if bool(state.get("ready", false)):
		_list.add_child(UI.text("KotOR II is set up. Choose Switch game on the main menu to change between the games.", "small", UI.DIM, true))
		return
	if not add_k2.is_valid() or not setup.has_method("k2_addable") or not bool(setup.k2_addable()):
		_list.add_child(UI.text(String(state.get("problem", "")), "small", UI.WARN, true))
		return
	if String(state.get("lost", "")) != "":
		_list.add_child(UI.text("KotOR II is no longer in %s. Add it again from where it is now; your saves are kept." % String(state["lost"]), "small", UI.WARN, true))
	else:
		_list.add_child(UI.text("Not set up. Add your copy of Knights of the Old Republic II to play it from Cotoroid too; KotOR I stays as it is.", "small", UI.DIM, true))
	var b := UI.button("Add KotOR II", add_k2)
	b.name = "add_k2"
	_list.add_child(b)


## Turns KotOR II on or off and redraws; a refusal puts the tick back and says why.
func set_k2(on: bool) -> void:
	var made: Dictionary = setup.set_k2_enabled(on)
	# Not while the tick box is still handling the click that got here.
	_after_k2.call_deferred(String(made.get("error", "")), on)


func _after_k2(problem: String, on: bool) -> void:
	if _list == null or not is_instance_valid(_list):
		return
	_render()
	var box := _list.find_child("k2_enabled", true, false) as Control
	if box != null:
		UI.focus(box)
	if problem != "":
		_set_status(problem, UI.ERROR)
		return
	_set_status("KotOR II is on." if on else "KotOR II is off.", UI.OK)
	if k2_changed.is_valid():
		k2_changed.call()


func _measure_cache() -> void:
	if _cache_label == null or not is_instance_valid(_cache_label):
		return
	var c: Dictionary = setup.cache_size()
	if c.has("error") or not bool(c.get("exists", false)):
		_cache_label.text = "Not built yet" if not c.has("error") else "Unknown"
		return
	_cache_label.text = FIRST_RUN.format_bytes(int(c.get("bytes", 0)))


func _k1cp_line(k: Dictionary) -> String:
	var via := String(k.get("via", "")) if k.get("via") != null else ""
	var where := " (in the game folder)" if via == "game_folder" else (" (through Cotoroid's mod list)" if via == "mod_manager" else "")
	match String(k.get("state", "missing")):
		"found":
			return "%s%s" % [FIRST_RUN.k1cp_text(k), where]
		"older":
			var text := "%s%s, older than %s" % [FIRST_RUN.k1cp_text({"state": "found", "version": k.get("version"), "hotfix": k.get("hotfix")}), where, String(k.get("latest", "the newest"))]
			return text
		"applied":
			var v := String(k.get("version", "")) if k.get("version") != null else ""
			return ("K1CP %s" % v if v != "" else "K1CP") + where
		"unknown_version":
			return "K1CP, unknown version%s" % where
	return "Not applied"


# The original game's saves: how many there are, and one button that imports every one not imported
# yet (the first-run screen has the per-save list). The originals are only read.
func _render_saves() -> void:
	_list.add_child(UI.text("The original game's saves", "caption"))
	saves = setup.original_saves() if setup.has_method("original_saves") else {"error": "Not available in this build."}
	if saves.has("error"):
		_list.add_child(UI.text(String(saves["error"]), "small", UI.DIM, true))
		return
	var list: Array = saves.get("saves", [])
	if list.is_empty():
		_list.add_child(UI.text("None were found for this copy of the game.", "small", UI.DIM, true))
		return
	_list.add_child(UI.text(FIRST_RUN.saves_summary(list), "small", UI.DIM, true))
	for s in list:
		if not bool(s.get("readable", false)):
			_list.add_child(UI.list_row(String(s.get("name", s.get("folder_name", ""))), "cannot be read", String(s.get("reason", ""))))
	var paths := importable_saves()
	if paths.is_empty():
		return
	var b := UI.button("Import %d new %s" % [paths.size(), "save" if paths.size() == 1 else "saves"], import_saves)
	b.name = "import_saves"
	_list.add_child(b)


## The saves that can be imported (readable, not imported yet).
func importable_saves() -> PackedStringArray:
	var out := PackedStringArray()
	for s in saves.get("saves", []):
		if bool(s.get("readable", false)) and not bool(s.get("imported", false)):
			out.append(String(s.get("path", "")))
	return out


## Imports every save not imported yet, then redraws.
func import_saves() -> void:
	var paths := importable_saves()
	if paths.is_empty() or _importing:
		return
	if not setup.start_import(paths):
		_set_status("Cannot import: %s" % String(setup.last_error()), UI.ERROR)
		return
	_importing = true
	_set_status("Importing %d saves..." % paths.size(), UI.CYAN)
	var p: Dictionary = setup.poll()
	while String(p.get("state", "")) == "running":
		if _tree == null or not is_instance_valid(_tree) or not _tree.is_inside_tree():
			_importing = false
			return
		await _tree.get_tree().process_frame
		p = setup.poll()
	_importing = false
	var r: Variant = p.get("result")
	var lines: Array = FIRST_RUN.import_lines(String(p.get("state", "")), String(p.get("message", "")), r if r is Dictionary else {})
	_render()
	if not lines.is_empty():
		_set_status(String(lines[0][0]) + ("" if lines.size() == 1 else " %d could not be imported; their reasons are listed above." % (lines.size() - 1)), lines[0][1])


func _render_override() -> void:
	var o: Dictionary = model.get("override", {})
	_list.add_child(UI.text("The game's override folder", "caption"))
	if not bool(o.get("present", false)):
		_list.add_child(UI.text("There is no override folder.", "small", UI.DIM, true))
		return
	_list.add_child(UI.list_row("Read by Cotoroid", "", str(int(o.get("used", 0)))))
	_list.add_child(UI.list_row("Ignored by the original game too", "", str(int(o.get("ignored_by_game", 0)))))
	var u: Dictionary = model.get("unused", {})
	var groups := [
		["unsupported", "Types Cotoroid does not read"],
		["in_subfolders", "In subfolders (not read)"],
		["long_names", "Names over 16 characters (read; the original game shortens them)"],
	]
	var any := false
	for g in groups:
		var files: Array = u.get(g[0], [])
		if files.is_empty():
			continue
		any = true
		_list.add_child(UI.text("%s (%d)" % [g[1], files.size()], "caption", UI.WARN))
		var shown := 0
		for f in files:
			if shown >= LIST_LIMIT:
				_list.add_child(UI.text("...and %d more in the report." % (files.size() - shown), "small"))
				break
			var type_text := String(f.get("type", ""))
			_list.add_child(UI.list_row(String(f.get("name", "")), type_text if type_text != "" else "no type", FIRST_RUN.format_bytes(int(f.get("size", 0)))))
			shown += 1
	var dups: Array = u.get("case_duplicates", [])
	if not dups.is_empty():
		any = true
		_list.add_child(UI.text("Names that differ only in case (%d)" % dups.size(), "caption", UI.WARN))
		for d in dups:
			_list.add_child(UI.list_row(" | ".join(PackedStringArray(d)), "", ""))
	if not any:
		_list.add_child(UI.text("Every file there was read or is ignored by the original game too.", "small", UI.OK, true))
