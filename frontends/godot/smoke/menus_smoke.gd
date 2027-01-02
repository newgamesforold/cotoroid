# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the pause menu, the death screen and the message log
# against a stand-in world: no module, no content, no game files.
# The three scripts take any object with the calls of CotoroidWorld they use, so
# this checks their own logic (pages, Esc, the clock hold, greyed saves, what a
# failed load does) without a core. `smoke/module_pause.tscn` runs the real thing.
# One `menus_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/menus_smoke.tscn
extends Node

const SAVE_LOAD := preload("res://scripts/save_load.gd")
const PAUSE_MENU := preload("res://scripts/pause_menu.gd")
const DEATH_SCREEN := preload("res://scripts/death_screen.gd")
const ENDING_SCREEN := preload("res://scripts/ending_screen.gd")
const MESSAGE_LOG := preload("res://scripts/message_log.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const MARKUP := preload("res://scripts/report_markup.gd")


# The calls the menus make of CotoroidWorld, recorded.
class FakeWorld:
	extends RefCounted
	var dead := false
	var holds: Array = []
	var releases := 0
	var rows: Array = []
	var loads: Array = []
	var load_ok := true
	var save_ok := true
	var saved: Array = []
	var existing := {}
	var serial := 0
	var lines := PackedStringArray()
	var ticks := 100
	var skip_all := false
	var stand_in := false
	var level := "normal"
	var tactics := "classic"
	var enemy := "classic"
	var companion_healing := true
	var companion_buffs := true
	var ended := false
	var kind := ""
	var credits := PackedStringArray()
	var last := "the core says no"
	var deletes: Array = []
	var renames: Array = []

	func set_skip_every_cutscene(on: bool) -> void:
		skip_all = on

	func set_minigame_stand_in(on: bool) -> void:
		stand_in = on

	func set_difficulty(name: String) -> int:
		level = name
		return 0

	func difficulty() -> String:
		return level

	func set_party_tactics(name: String) -> int:
		tactics = name
		return 0

	func party_tactics() -> String:
		return tactics

	func set_enemy_tactics(name: String) -> int:
		enemy = name
		return 0

	func enemy_tactics() -> String:
		return enemy

	func set_companion_items(healing: bool, buffs: bool) -> int:
		companion_healing = healing
		companion_buffs = buffs
		return 0

	func companion_healing_items() -> bool:
		return companion_healing

	func companion_buff_items() -> bool:
		return companion_buffs

	func has_module() -> bool:
		return true

	func tick() -> int:
		return ticks

	func player_dead() -> bool:
		return dead

	func game_ended() -> bool:
		return ended

	func game_end_kind() -> String:
		return kind

	func credit_lines() -> PackedStringArray:
		return credits

	func message_log_serial() -> int:
		return serial

	func message_log() -> PackedStringArray:
		return lines

	func list_saves(_profile) -> Array:
		return rows

	func load_saved(_profile, file) -> bool:
		loads.append(file)
		return load_ok

	func last_error() -> String:
		return last

	func delete_saved(_profile, file) -> bool:
		for i in rows.size():
			if rows[i]["file"] == file:
				rows.remove_at(i)
				deletes.append(file)
				return true
		last = "there is no save %s any more" % file
		return false

	func rename_saved(_profile, file, new_name) -> bool:
		for row in rows:
			if row["name"] == new_name:
				last = "a save named %s already exists: choose another name" % new_name
				return false
		for row in rows:
			if row["file"] == file:
				row["name"] = new_name
				row["file"] = new_name + ".cotsav"
				renames.append(new_name)
				return true
		last = "there is no save %s any more" % file
		return false

	func input_release_all() -> void:
		releases += 1

	func set_inventory_open(on: bool) -> void:
		holds.append(on)

	func save_name_problem(name: String) -> String:
		return "no folders in a name" if (name.is_empty() or "/" in name) else ""

	func save_named_exists(_profile, name: String) -> bool:
		return existing.has(name.strip_edges())

	func save_named(name: String) -> bool:
		if not save_ok:
			return false
		saved.append(name.strip_edges())
		existing[name.strip_edges()] = true
		return true


# A world with runs (the interface of the adapter: `run`, `character`, `class_name`, `level` on
# each row, `current_run`, `rename_run`, `delete_run`); a save's `file` is run/name.cotsav.
class RunWorld:
	extends FakeWorld
	var current := ""
	var run_renames: Array = []
	var run_deletes: Array = []

	func current_run() -> String:
		return current

	func rename_run(_profile, run, new_name) -> bool:
		for row in rows:
			if row["run"] == new_name:
				last = "a run named %s already exists" % new_name
				return false
		for row in rows:
			if row["run"] == run:
				row["run"] = new_name
				row["file"] = "%s/%s.cotsav" % [new_name, row["name"]]
		run_renames.append(new_name)
		return true

	func delete_run(_profile, run) -> bool:
		var left: Array = rows.filter(func(r): return r["run"] != run)
		if left.size() == rows.size():
			last = "there is no run %s any more" % run
			return false
		rows = left
		run_deletes.append(run)
		return true


var _loaded_count := 0


func _say(name: String, value: Variant) -> void:
	print("menus_smoke: %s=%s" % [name, value])


func _esc() -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = KEY_ESCAPE
	ev.pressed = true
	return ev


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


# The lists' own buttons; the Rename and Delete buttons of the rows are `_manage_buttons`.
func _buttons(box: Node) -> Array:
	return box.find_children("*", "Button", true, false).filter(func(b): return not b.has_meta("save_manage"))


func _manage_buttons(box: Node) -> Array:
	return box.find_children("*", "Button", true, false).filter(func(b): return b.has_meta("save_manage"))


func _button_named(box: Node, text: String) -> Button:
	for b in _buttons(box):
		if b.text == text:
			return b
	return null


func _row(name: String, loadable := true, unreadable := false) -> Dictionary:
	return {
		"name": name, "file": name + ".cotsav", "modified": 1000, "size": 10,
		"module": "m_" + name, "area": "a_" + name, "tick": 42, "profile": "k1-patched", "protocol": 1,
		"loadable": loadable, "unreadable": unreadable,
		"reason": "" if loadable else "not for this build",
	}


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	await _pause()
	await _load_search()
	await _manage_saves()
	await _runs()
	await _long_list()
	await _graphics_page()
	await _death()
	await _ending()
	await _message_log()
	await _report()
	get_tree().quit(0)


# Types into whatever has the focus, through the viewport, as the keyboard does.
func _type(text: String) -> void:
	for c in text:
		var ev := InputEventKey.new()
		ev.keycode = OS.find_keycode_from_string(c.to_upper())
		ev.unicode = c.unicode_at(0)
		ev.pressed = true
		get_viewport().push_input(ev)
	await _frames(1)


func _press(code: Key) -> void:
	get_viewport().push_input(_key(code))
	await _frames(2)


func _row_names(box: Node) -> Array:
	var names: Array = []
	for b in _buttons(box):
		names.append(b.get_meta("save_name"))
	return names


func _area_row(name: String, area: String, loadable := true) -> Dictionary:
	var row := _row(name, loadable)
	row["area_name"] = area
	return row


# The search box of a Load page: real key presses, so the focus and Esc are the player's.
func _load_search() -> void:
	var fake := FakeWorld.new()
	fake.rows = [_area_row("Refused one", "Enclave", false), _area_row("alpha", "Upper City"), _area_row("beta", "Enclave")]
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(1)
	menu.open()
	menu.show_page("load")
	await _frames(2)
	var field: LineEdit = menu._body.find_child("SaveSearch", true, false)
	_say("search_has_focus", get_viewport().gui_get_focus_owner() == field)
	await _type("ENC")
	_say("search_typed", "text=%s rows=%s" % [field.text, _row_names(menu._list_box)])
	field.text = "enc be"
	field.text_changed.emit(field.text)
	await _frames(1)
	_say("search_words", _row_names(menu._list_box))
	await _press(KEY_ESCAPE)
	_say("search_esc_clears", "page=%s text='%s' rows=%d" % [menu.page(), field.text, _row_names(menu._list_box).size()])
	await _type("zzz")
	_say("search_none", "rows=%d note=%s" % [_row_names(menu._list_box).size(), (menu._list_box.get_child(0) as Label).text])
	await _press(KEY_ESCAPE)
	menu._on_pick("alpha.cotsav")
	field.text = "beta"
	field.text_changed.emit(field.text)
	await _frames(1)
	_say("search_drops_hidden_pick", "selected='%s' load_disabled=%s" % [menu._selected, menu._load_button.disabled])
	await _press(KEY_ENTER)
	var owner := get_viewport().gui_get_focus_owner()
	_say("search_enter_first_row", owner is Button and owner.get_meta("save_name", "") == "beta")
	field.grab_focus()
	await _frames(1)
	await _press(KEY_ESCAPE)
	await _press(KEY_DOWN)
	owner = get_viewport().gui_get_focus_owner()
	_say("search_down_skips_refused", owner is Button and owner.get_meta("save_name", "") == "alpha")
	field.grab_focus()
	await _frames(1)
	await _press(KEY_ESCAPE)
	_say("search_esc_empty_steps_back", menu.page())
	menu.close()
	menu.queue_free()
	await _frames(1)
	# No saves: no box, and nothing to type into.
	fake.rows = []
	var empty := PAUSE_MENU.new()
	empty.setup(fake, "k1-patched")
	add_child(empty)
	await _frames(1)
	empty.open()
	empty.show_page("load")
	_say("search_absent_without_saves", empty._body.find_child("SaveSearch", true, false) == null)
	empty.close()
	empty.queue_free()
	await _frames(1)
	# The death screen's list is the same box; a row it keeps still loads.
	fake.rows = [_area_row("alpha", "Upper City"), _area_row("beta", "Enclave")]
	var death := DEATH_SCREEN.new()
	death.setup(fake, "k1-patched")
	add_child(death)
	await _frames(1)
	death.show_page("load")
	await _frames(1)
	var death_field: LineEdit = death._body.find_child("SaveSearch", true, false)
	death_field.text = "upper"
	death_field.text_changed.emit(death_field.text)
	await _frames(1)
	var kept := _buttons(death._body.find_child("SaveSearch", true, false).get_parent())
	var names: Array = []
	for b in kept:
		if b.has_meta("save_name"):
			names.append(b.get_meta("save_name"))
	_say("search_death_rows", names)
	death.queue_free()
	await _frames(1)


func _row_button(box: Node, save_name: String) -> Button:
	for b in _buttons(box):
		if b.has_meta("save_name") and b.get_meta("save_name") == save_name:
			return b
	return null


# A folder of thousands of saves: the list opens on its first rows, builds the rest as it is
# scrolled to, and search and the chosen save reach every one of them.
func _long_list() -> void:
	var fake := FakeWorld.new()
	for i in 2500:
		fake.rows.append(_row("save %04d" % i))
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(1)
	menu.open()
	var began := Time.get_ticks_usec()
	menu.show_page("load")
	await _frames(3)
	print("menus_smoke_time: open_ms=%.1f" % ((Time.get_ticks_usec() - began) / 1000.0))
	var box: Control = menu._list_box
	var at_open := _buttons(box).size()
	_say("long_list_opens_short", at_open < 300 and at_open >= 60)
	var bar: VScrollBar = (box.get_parent() as ScrollContainer).get_v_scroll_bar()
	bar.value = bar.max_value
	await _frames(2)
	_say("long_list_grows", _buttons(box).size() > at_open)
	for i in 100:
		bar.value = bar.max_value
		await _frames(1)
	_say("long_list_scrolls_to_all", "%d last=%s" % [_buttons(box).size(), _row_button(box, "save 2499") != null])
	menu.show_page("load")
	await _frames(2)
	var search := menu.find_child("SaveSearch", true, false) as LineEdit
	search.text = "2498"
	search.text_changed.emit("2498")
	await _frames(1)
	_say("long_list_search", _buttons(menu._list_box).map(func(b): return b.get_meta("save_name")))
	search.text = ""
	search.text_changed.emit("")
	menu._on_pick("save 2000.cotsav")
	menu._on_pick("save 0070.cotsav")
	await _frames(1)
	_say("long_list_one_chosen", _buttons(menu._list_box).filter(func(b): return b.button_pressed).map(func(b): return b.get_meta("save_name")))
	menu.close()
	menu.queue_free()


func _modal(menu: Node) -> Node:
	return menu.find_child("SaveManage", true, false)


# Rename and Delete on the rows of the Load list (and the Save page's list, and the death screen's):
# two buttons a row, also on a dimmed row; delete asks, Esc cancels only the modal; a taken name is
# refused in the modal; the list is built again from a fresh listing.
func _manage_saves() -> void:
	var fake := FakeWorld.new()
	fake.rows = [_row("alpha"), _row("beta"), _row("broken", false, true)]
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(1)
	menu.open()
	menu.show_page("load")
	await _frames(2)
	var counts: Array = []
	for name in ["alpha", "beta", "broken"]:
		var row := _row_button(menu._list_box, name)
		counts.append("%s=%d" % [name, _manage_buttons(row).size()])
	_say("manage_row_buttons", counts)
	# Two-line rows: the name has its own line, the area and date go under it; Rename and Delete
	# show on the chosen row only (no row has focus or the mouse here), and their keys under the list.
	menu._on_pick("alpha.cotsav")
	await _frames(1)
	var row_shown: Array = []
	for name in ["alpha", "beta"]:
		row_shown.append("%s=%s" % [name, _manage_buttons(_row_button(menu._list_box, name)).all(func(b): return b.visible)])
	_say("manage_shown_on_chosen", row_shown)
	var detail := _row_button(menu._list_box, "alpha").find_child("Detail", true, false) as Label
	_say("manage_row_detail", detail != null and "  ·  " in detail.text)
	_say("manage_hints", menu._list_box.get_parent().get_parent().get_children().filter(func(c): return c.name == "SaveHints").size())
	var broken := _row_button(menu._list_box, "broken")
	_say("manage_dimmed_row_buttons_work", "row_disabled=%s buttons_disabled=%s" % [broken.disabled, _manage_buttons(broken).any(func(b): return b.disabled)])
	var stop: bool = _manage_buttons(broken)[0].mouse_filter == Control.MOUSE_FILTER_STOP
	_say("manage_buttons_stop_mouse", stop)
	# Clicking a row's button does not pick the row.
	menu._on_pick("alpha.cotsav")
	_manage_buttons(_row_button(menu._list_box, "beta"))[1].emit_signal("pressed")
	await _frames(2)
	var modal := _modal(menu)
	_say("manage_delete_asks", "modal=%s selected=%s deletes=%s" % [modal != null, menu._selected, fake.deletes])
	var cancel := modal.find_child("Cancel", true, false) as Button
	_say("manage_delete_focus_cancel", get_viewport().gui_get_focus_owner() == cancel)
	var ask: Array = modal.find_children("*", "Label", true, false).filter(func(l): return "cannot be undone" in l.text)
	_say("manage_delete_words", ask.size() == 1 and "'beta'" in ask[0].text)
	await _press(KEY_ESCAPE)
	await _frames(1)
	_say("manage_esc_cancels_modal_only", "modal=%s open=%s page=%s deletes=%s" % [_modal(menu) != null, menu.is_open(), menu.page(), fake.deletes])
	# Delete the chosen row: it goes, and nothing is chosen.
	menu._on_pick("beta.cotsav")
	_manage_buttons(_row_button(menu._list_box, "beta"))[1].emit_signal("pressed")
	await _frames(2)
	(_modal(menu).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("manage_delete_removes_row", "rows=%s deletes=%s selected='%s' load_disabled=%s" % [_row_names(menu._list_box), fake.deletes, menu._selected, menu._load_button.disabled])
	# Rename to a taken name is refused in the modal, which stays.
	_manage_buttons(_row_button(menu._list_box, "alpha"))[0].emit_signal("pressed")
	await _frames(2)
	modal = _modal(menu)
	var edit := modal.find_child("NewName", true, false) as LineEdit
	_say("manage_rename_prefilled", "text=%s selected=%s" % [edit.text, edit.get_selected_text()])
	edit.text = "broken"
	edit.text_submitted.emit("broken")
	await _frames(1)
	var shown: Array = modal.find_children("*", "Label", true, false).filter(func(l): return l.visible and "already exists" in l.text)
	_say("manage_rename_taken_refused", "modal=%s reason=%s renames=%s" % [_modal(menu) != null, shown.size() == 1, fake.renames])
	edit.text = "gamma"
	(modal.find_child("Rename", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("manage_rename_done", "modal=%s rows=%s renames=%s" % [_modal(menu) != null, _row_names(menu._list_box), fake.renames])
	# The keys on a focused row: F2 renames, Delete deletes; Esc closes each.
	var gamma := _row_button(menu._list_box, "gamma")
	gamma.grab_focus()
	await _press(KEY_F2)
	_say("manage_f2", _modal(menu) != null and _modal(menu).action == "rename")
	await _press(KEY_ESCAPE)
	await _frames(1)
	gamma = _row_button(menu._list_box, "gamma")
	gamma.grab_focus()
	await _press(KEY_DELETE)
	_say("manage_delete_key", _modal(menu) != null and _modal(menu).action == "delete")
	await _press(KEY_ESCAPE)
	await _frames(1)
	_say("manage_keys_cancel_leave_rows", _row_names(menu._list_box))
	# The Save page's list has them too, and keeps the typed name.
	menu.show_page("save")
	menu._name_edit.text = "typed name"
	_say("manage_save_page_buttons", _manage_buttons(menu._names_box).size())
	_manage_buttons(_row_button(menu._names_box, "gamma"))[1].emit_signal("pressed")
	await _frames(2)
	(_modal(menu).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("manage_save_page_after", "page=%s typed=%s rows=%s" % [menu.page(), menu._name_edit.text, _row_names(menu._names_box)])
	menu.close()
	menu.queue_free()
	await _frames(1)
	# The death screen's list.
	var other := FakeWorld.new()
	other.rows = [_row("one"), _row("two", false)]
	var death := DEATH_SCREEN.new()
	death.setup(other, "k1-patched")
	add_child(death)
	await _frames(1)
	death.show_page("load")
	await _frames(1)
	_say("manage_death_buttons", _manage_buttons(death._body).size())
	_manage_buttons(_row_button(death._body, "two"))[1].emit_signal("pressed")
	await _frames(2)
	(death.find_child("SaveManage", true, false).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("manage_death_after", "page=%s rows=%s" % [death.page(), _buttons(death._body).filter(func(b): return b.has_meta("save_name")).map(func(b): return b.get_meta("save_name"))])
	death.queue_free()
	await _frames(1)


func _run_row(name: String, run: String, modified: int, character := "", cls := "", level := 0) -> Dictionary:
	var row := _area_row(name, "Area of " + run if run != "" else "Area", true)
	row["run"] = run
	row["file"] = ("%s/%s.cotsav" % [run, name]) if run != "" else name + ".cotsav"
	row["modified"] = modified
	row["character"] = character
	row["class_name"] = cls
	row["level"] = level
	return row


func _run_world() -> RunWorld:
	var w := RunWorld.new()
	# Newest first, as list_saves gives them: the Unsorted save is the newest of all and still last.
	w.rows = [
		_run_row("loose", "", 9000),
		_run_row("quick", "Hero", 5000, "Hero", "Soldier", 5),
		_run_row("alpha", "Second", 4000, "Ember", "Scout", 3),
		_run_row("alpha", "Hero", 3000, "Hero", "Soldier", 2),
	]
	w.current = "Second"
	return w


func _list_titles(box: Node) -> Array:
	return _buttons(box).filter(func(b): return b.has_meta("save_name")).map(func(b): return b.get_meta("save_name"))


func _runs_in(box: Node) -> Array:
	return _buttons(box).filter(func(b): return b.has_meta("save_file")).map(func(b): return b.get_meta("save_file"))


# Runs: one playthrough's saves in a folder. The run list comes first when there are several, the
# pause menu and death screen open on the current run, Back steps saves -> runs -> previous page,
# the Save page shows the current run only, and a run can be renamed or deleted (Unsorted cannot).
func _runs() -> void:
	var entries: Array = SAVE_LOAD.runs(_run_world().rows)
	_say("runs_order", entries.map(func(e): return "%s=%d" % [e["title"], e["count"]]))
	_say("runs_detail", SAVE_LOAD.run_detail(entries[0]).begins_with("Soldier, level 5") and "2 saves" in SAVE_LOAD.run_detail(entries[0]))
	_say("runs_in_run_equal_names", "%s %s" % [SAVE_LOAD.in_run(_run_world().rows, "Hero").size(), SAVE_LOAD.in_run(_run_world().rows, "Second").size()])
	# Pause menu, current run Second: opens on its saves with an All runs button.
	var fake := _run_world()
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(1)
	menu.open()
	menu.show_page("load")
	await _frames(2)
	_say("runs_pause_opens_on_current", "rows=%s all_runs=%s" % [_row_names(menu._list_box), menu.find_child("AllRuns", true, false) != null])
	menu._unhandled_key_input(_esc())
	await _frames(1)
	_say("runs_pause_direct_back_leaves", menu.page())
	menu.show_page("load")
	await _frames(2)
	(menu.find_child("AllRuns", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("runs_pause_run_list", "titles=%s search=%s load_button=%s" % [_list_titles(menu._list_box), menu.find_child("SaveSearch", true, false) != null, menu._load_button != null])
	_say("runs_pause_unsorted_no_manage", "hero=%d unsorted=%d" % [_manage_buttons(_row_button(menu._list_box, "Hero")).size(), _manage_buttons(_row_button(menu._list_box, "Unsorted")).size()])
	_row_button(menu._list_box, "Hero").emit_signal("pressed")
	await _frames(2)
	_say("runs_pause_pick_run", "rows=%s files=%s search=%s" % [_row_names(menu._list_box), _runs_in(menu._list_box), menu.find_child("SaveSearch", true, false) != null])
	menu._unhandled_key_input(_esc())
	await _frames(2)
	_say("runs_pause_back_to_list", "page=%s titles=%s" % [menu.page(), _list_titles(menu._list_box)])
	menu._unhandled_key_input(_esc())
	await _frames(1)
	_say("runs_pause_back_from_list", menu.page())
	# The same name in two runs loads the right file.
	menu.show_page("load")
	await _frames(2)
	(menu.find_child("AllRuns", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_row_button(menu._list_box, "Second").emit_signal("pressed")
	await _frames(2)
	_row_button(menu._list_box, "alpha").emit_signal("pressed")
	menu._on_load_pressed()
	_say("runs_pause_loads_file_of_run", fake.loads)
	# Save page: the current run's saves only; none when the game has no run yet.
	menu.open()
	menu.show_page("save")
	await _frames(1)
	_say("runs_save_page_current_run", _row_names(menu._names_box))
	fake.current = ""
	menu.show_page("save")
	await _frames(1)
	var line := menu._names_box.find_children("*", "Label", true, false).filter(func(l): return "first save starts a new run" in l.text)
	_say("runs_save_page_no_run", "rows=%s line=%s" % [_row_names(menu._names_box), line.size()])
	# No current run: the Load page starts at the run list.
	menu.show_page("load")
	await _frames(2)
	_say("runs_pause_no_current_run_list", _list_titles(menu._list_box))
	# Rename a run (Unsorted has no buttons); a taken name is refused with the reason.
	fake.current = "Second"
	menu.show_page("main")
	menu.show_page("load")
	await _frames(2)
	(menu.find_child("AllRuns", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_manage_buttons(_row_button(menu._list_box, "Second"))[0].emit_signal("pressed")
	await _frames(2)
	var edit := _modal(menu).find_child("NewName", true, false) as LineEdit
	_say("runs_rename_prefilled", "text=%s selected=%s" % [edit.text, edit.get_selected_text()])
	edit.text = "Hero"
	_modal(menu).confirm()
	_say("runs_rename_taken_refused", "modal=%s renames=%s reason=%s" % [_modal(menu) != null, fake.run_renames, _modal(menu).find_children("*", "Label", true, false).any(func(l): return "already exists" in l.text)])
	edit.text = "Renamed"
	_modal(menu).confirm()
	await _frames(2)
	_say("runs_rename_done", "renames=%s titles=%s page=%s" % [fake.run_renames, _list_titles(menu._list_box), menu.page()])
	# Delete asks with the number of saves, Cancel has the focus; deleting removes the run.
	_manage_buttons(_row_button(menu._list_box, "Hero"))[1].emit_signal("pressed")
	await _frames(2)
	var ask := _modal(menu).find_children("*", "Label", true, false).filter(func(l): return "Delete run" in l.text)
	_say("runs_delete_asks", ask.map(func(l): return l.text))
	_say("runs_delete_focus_cancel", get_viewport().gui_get_focus_owner() == _modal(menu).find_child("Cancel", true, false))
	(_modal(menu).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("runs_delete_done", "deletes=%s titles=%s" % [fake.run_deletes, _list_titles(menu._list_box)])
	# A refusal from the adapter is shown in the modal.
	fake.last = "the folder is in use"
	fake.run_deletes.clear()
	var broken := fake.delete_run("k1-patched", "Nowhere")
	_say("runs_delete_refused_world", "%s %s" % [broken, fake.last])
	# Deleting a save that was the last of its run goes back to the run list.
	fake.rows.append(_run_row("t", "Third", 100))
	_row_button(menu._list_box, "Renamed").emit_signal("pressed")
	await _frames(2)
	_say("runs_in_dantooine", _row_names(menu._list_box))
	_manage_buttons(_row_button(menu._list_box, "alpha"))[1].emit_signal("pressed")
	await _frames(2)
	(_modal(menu).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("runs_last_save_deleted_goes_up_to_list", "titles=%s" % [_list_titles(menu._list_box)])
	menu.close()
	menu.queue_free()
	# One run only: straight to its saves, Back leaves the page.
	var single := RunWorld.new()
	single.rows = [_run_row("a", "Only", 2000), _run_row("b", "Only", 1000)]
	single.current = ""
	var one := PAUSE_MENU.new()
	one.setup(single, "k1-patched")
	add_child(one)
	await _frames(1)
	one.open()
	one.show_page("load")
	await _frames(2)
	_say("runs_single_straight_to_saves", "rows=%s all_runs=%s" % [_row_names(one._list_box), one.find_child("AllRuns", true, false) != null])
	one._unhandled_key_input(_esc())
	_say("runs_single_back_leaves", one.page())
	one.close()
	one.queue_free()
	# Death screen: opens on the current run; Load last save is the current run's newest.
	var dead := _run_world()
	dead.dead = true
	dead.current = "Hero"
	var death := DEATH_SCREEN.new()
	death.setup(dead, "k1-patched")
	add_child(death)
	await _frames(20)
	var last := _button_named(death._body, "Load last save")
	last.emit_signal("pressed")
	_say("runs_death_last_save_of_run", dead.loads)
	dead.loads.clear()
	# An older save that was loaded comes before the newest; one that is refused does not.
	dead.rows[3]["current"] = true
	death._shown = true
	death.show_page("main")
	await _frames(1)
	_button_named(death._body, "Load last save").emit_signal("pressed")
	_say("runs_death_last_loaded", dead.loads)
	dead.loads.clear()
	dead.rows[3]["loadable"] = false
	death._shown = true
	death.show_page("main")
	await _frames(1)
	_button_named(death._body, "Load last save").emit_signal("pressed")
	_say("runs_death_last_loaded_refused", dead.loads)
	dead.loads.clear()
	dead.rows[3]["loadable"] = true
	dead.rows[3]["current"] = false
	death._shown = true
	death.show_page("load")
	await _frames(2)
	_say("runs_death_opens_on_current", "rows=%s all_runs=%s" % [_list_titles(death._body), death.find_child("AllRuns", true, false) != null])
	(death.find_child("AllRuns", true, false) as Button).emit_signal("pressed")
	await _frames(2)
	_say("runs_death_run_list", _list_titles(death._body))
	death._unhandled_key_input(_esc())
	await _frames(1)
	_say("runs_death_back_from_list", death.page())
	death.show_page("load")
	death._unhandled_key_input(_esc())
	await _frames(1)
	_say("runs_death_direct_back_main", death.page())
	death._shown = true
	dead.current = ""
	death.show_page("main")
	await _frames(1)
	_button_named(death._body, "Load last save").emit_signal("pressed")
	_say("runs_death_no_run_newest_overall", dead.loads)
	death.queue_free()
	await _frames(1)


func _pause() -> void:
	var fake := FakeWorld.new()
	fake.rows = [_row("newest"), _row("old-protocol", false), _row("broken", false, true)]
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	menu.loaded.connect(func(): _loaded_count += 1)
	var quits := [0]
	menu.quit_requested.connect(func(): quits[0] += 1)
	var menus := [0]
	menu.menu_requested.connect(func(): menus[0] += 1)
	await _frames(2)
	_say("pause_closed_at_start", not menu.is_open())
	menu.open()
	_say("pause_opens", menu.is_open() and menu.page() == "main")
	_say("pause_holds_and_releases", "holds=%s releases=%d" % [fake.holds, fake.releases])
	menu._unhandled_key_input(_esc())
	_say("pause_esc_closes", (not menu.is_open()) and fake.holds == [true, false])
	menu.open()
	# Esc steps back one page before it closes the menu.
	menu.show_page("load")
	menu._unhandled_key_input(_esc())
	_say("pause_esc_steps_back", menu.is_open() and menu.page() == "main")
	menu.show_page("save")
	_say("pause_save_refuses_a_path", menu.try_save("a/b", false))
	_say("pause_save_ok", "'%s' saved=%s" % [menu.try_save("slot one", false), fake.saved])
	_say("pause_save_asks_to_overwrite", menu.try_save("slot one", false))
	_say("pause_save_overwrite", "'%s'" % menu.try_save("slot one", true))
	fake.save_ok = false
	_say("pause_save_core_refusal", menu.try_save("other", false))
	fake.save_ok = true
	# The page's own buttons: an existing name asks, then overwrites.
	menu.show_page("save")
	menu._name_edit.text = "slot one"
	menu._on_save_pressed()
	var asked: bool = menu.page() == "overwrite"
	menu._unhandled_key_input(_esc())
	var back: bool = menu.page() == "save"
	menu._name_edit.text = "slot one"
	menu._on_save_pressed()
	menu._on_overwrite_pressed()
	_say("pause_save_buttons", "asked=%s esc_back=%s page=%s" % [asked, back, menu.page()])
	menu._name_edit = null
	menu.show_page("save")
	menu._name_edit.text = "bad/name"
	menu._on_save_pressed()
	_say("pause_bad_name_stays", "page=%s" % menu.page())
	# The load list: newest first, a refused save and an unreadable one greyed.
	menu.show_page("load")
	var buttons := _buttons(menu._list_box)
	var disabled: Array = []
	for b in buttons:
		disabled.append(b.disabled)
	_say("pause_load_rows", "buttons=%d disabled=%s load_disabled=%s" % [buttons.size(), disabled, menu._load_button.disabled])
	_say("pause_load_first_row_text", str(buttons[0].get_meta("save_name")).begins_with("newest"))
	_say("pause_load_refusal_shown", menu._list_box.get_child_count() == 5)
	menu._on_pick("newest.cotsav")
	_say("pause_load_selects", "load_disabled=%s" % menu._load_button.disabled)
	fake.load_ok = false
	menu._on_load_pressed()
	_say("pause_failed_load", "open=%s page=%s loads=%s loaded=%d" % [menu.is_open(), menu.page(), fake.loads, _loaded_count])
	fake.load_ok = true
	menu._on_load_pressed()
	_say("pause_load", "open=%s loads=%s loaded=%d" % [menu.is_open(), fake.loads, _loaded_count])
	menu.open()
	menu.show_page("quit")
	# The Quit page asks "Return to the main menu?": Main menu, Quit to desktop, Cancel.
	var names: Array = []
	for b in _buttons(menu._body):
		names.append(b.text)
	_say("pause_quit_buttons", names)
	_button_named(menu._body, "Main menu").emit_signal("pressed")
	_say("pause_menu_requested", "menus=%d quits=%d" % [menus[0], quits[0]])
	_button_named(menu._body, "Cancel").emit_signal("pressed")
	_say("pause_quit_cancel", menu.page())
	menu.show_page("quit")
	_button_named(menu._body, "Quit to desktop").emit_signal("pressed")
	_say("pause_quit", "quits=%d" % quits[0])
	menu.close()
	fake.rows = []
	menu.open()
	menu.show_page("load")
	_say("pause_load_empty", menu._list_box.get_child_count())
	menu.close()
	menu.queue_free()


func _picker(menu: Node, key: String) -> OptionButton:
	return menu.find_child(key.replace("/", "_"), true, false) as OptionButton


func _chosen(menu: Node, key: String) -> String:
	var picker := _picker(menu, key)
	return picker.get_item_text(picker.selected) if picker != null else "(none)"


# The Graphics page (63b): reached from Settings, one drop-down per choice row and a
# checkbox per bool row, a preset fills the others, a change by hand names Custom, Esc steps back.
func _graphics_page() -> void:
	var fake := FakeWorld.new()
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(2)
	menu.open()
	menu.show_page("settings")
	var graphics_button := menu.find_child("graphics_button", true, false) as Button
	_say("graphics_button", graphics_button != null)
	# The Settings page keeps its own two checkboxes: the graphics rows live on their page.
	_say("settings_checkboxes", menu._body.find_children("*", "CheckBox", true, false).size())
	graphics_button.pressed.emit()
	await _frames(2)
	_say("graphics_page", menu.page())
	var pickers := menu._body.find_children("*", "OptionButton", true, false)
	var boxes := menu._body.find_children("*", "CheckBox", true, false)
	_say("graphics_controls", "pickers=%d checkboxes=%d" % [pickers.size(), boxes.size()])
	_say("graphics_defaults", "preset=%s effects=%s aa=%s scale=%s" % [
		_chosen(menu, GRAPHICS.PRESET), _chosen(menu, GRAPHICS.EFFECTS), _chosen(menu, GRAPHICS.AA), _chosen(menu, GRAPHICS.RENDER_SCALE)])
	# Choose Low from the preset drop-down: the other drop-downs follow.
	var preset := _picker(menu, GRAPHICS.PRESET)
	preset.select(0)
	preset.item_selected.emit(0)
	_say("graphics_low", "preset=%s effects=%s aa=%s scale=%s upscaler=%s atlas=%s probes=%s" % [
		_chosen(menu, GRAPHICS.PRESET), _chosen(menu, GRAPHICS.EFFECTS), _chosen(menu, GRAPHICS.AA), _chosen(menu, GRAPHICS.RENDER_SCALE),
		_chosen(menu, GRAPHICS.UPSCALER), _chosen(menu, GRAPHICS.SHADOW_ATLAS),
		(menu.find_child("graphics_probes", true, false) as CheckBox).button_pressed])
	_say("graphics_value_stored", "%s/%s" % [SETTINGS.get_value(GRAPHICS.PRESET), SETTINGS.get_value(GRAPHICS.EFFECTS)])
	# A row that is not part of a preset leaves the preset alone.
	var fps := menu.find_child("graphics_show_fps", true, false) as CheckBox
	fps.button_pressed = true
	_say("graphics_fps_row", "preset=%s show_fps=%s" % [_chosen(menu, GRAPHICS.PRESET), SETTINGS.get_value(GRAPHICS.SHOW_FPS)])
	# A change by hand makes it Custom.
	var aa := _picker(menu, GRAPHICS.AA)
	aa.select(3)
	aa.item_selected.emit(3)
	_say("graphics_custom", "preset=%s aa=%s" % [_chosen(menu, GRAPHICS.PRESET), _chosen(menu, GRAPHICS.AA)])
	# Esc steps back to Settings, then to the main page.
	menu._unhandled_key_input(_esc())
	var back_to_settings: bool = menu.page() == "settings"
	menu._unhandled_key_input(_esc())
	_say("graphics_esc", "settings=%s then=%s" % [back_to_settings, menu.page()])
	# Back to High and off, so nothing leaks into the other checks.
	SETTINGS.set_value(GRAPHICS.SHOW_FPS, false)
	SETTINGS.set_value(GRAPHICS.PRESET, "high")
	SETTINGS.apply(fake)
	menu.close()
	menu.queue_free()
	await _frames(2)


func _death() -> void:
	var fake := FakeWorld.new()
	fake.rows = [_row("refused", false), _row("good"), _row("older")]
	var screen := DEATH_SCREEN.new()
	screen.setup(fake, "k1-patched")
	add_child(screen)
	var loads := [0]
	var quits := [0]
	screen.loaded.connect(func(): loads[0] += 1)
	screen.quit_requested.connect(func(): quits[0] += 1)
	var menus := [0]
	screen.menu_requested.connect(func(): menus[0] += 1)
	await _frames(20)
	_say("death_hidden_while_alive", not screen.is_shown())
	fake.dead = true
	await _frames(20)
	_say("death_shown", "%s holds=%s releases=%d" % [screen.is_shown(), fake.holds, fake.releases])
	var buttons := _buttons(screen._body)
	_say("death_buttons", "%d first=%s" % [buttons.size(), buttons[0].text])
	screen._unhandled_key_input(_esc())
	_say("death_esc_keeps_it", screen.is_shown() and screen.page() == "main")
	# "Load last save" is the newest save the build would load: skips the refused one.
	buttons[0].emit_signal("pressed")
	_say("death_load_last", "loads=%s loaded=%d" % [fake.loads, loads[0]])
	# The list page, and a failed load: nothing changes, the reason is shown.
	screen._shown = true
	fake.load_ok = false
	screen.show_page("load")
	_say("death_list_rows", _buttons(screen._body).size())
	var failed: bool = screen.load_file("good.cotsav")
	_say("death_failed_load", "ok=%s page=%s shown=%s loaded=%d" % [failed, screen.page(), screen.is_shown(), loads[0]])
	screen._unhandled_key_input(_esc())
	_say("death_esc_from_list", screen.page())
	buttons = _buttons(screen._body)
	buttons[buttons.size() - 1].emit_signal("pressed")
	_say("death_quit_page", screen.page())
	_button_named(screen._body, "Main menu").emit_signal("pressed")
	_say("death_menu_requested", "menus=%d quits=%d" % [menus[0], quits[0]])
	screen._unhandled_key_input(_esc())
	_say("death_quit_esc", screen.page())
	buttons = _buttons(screen._body)
	buttons[buttons.size() - 1].emit_signal("pressed")
	_button_named(screen._body, "Quit to desktop").emit_signal("pressed")
	_say("death_quit", "quits=%d" % quits[0])
	# Revived: the screen goes and the hold is released.
	fake.dead = false
	await _frames(20)
	_say("death_hides_again", "%s holds=%s" % [not screen.is_shown(), fake.holds])
	screen.queue_free()
	# Nothing to load: the button is greyed.
	var none := FakeWorld.new()
	none.dead = true
	none.rows = [_row("refused", false)]
	var other := DEATH_SCREEN.new()
	other.setup(none, "k1-patched")
	add_child(other)
	await _frames(2)
	var first: Button = _buttons(other._body)[0]
	_say("death_no_save_greyed", "%s %s" % [first.disabled, first.text])
	other.queue_free()


# The end of the game, by kind (ADR-0050): a loss shows the death screen and not the ending
# screen; the campaign's end shows the ending screen and not the death screen.
func _ending() -> void:
	var fake := FakeWorld.new()
	fake.rows = [_row("good")]
	fake.credits = PackedStringArray(["Line one", "Line two"])
	var death := DEATH_SCREEN.new()
	death.setup(fake, "k1-patched")
	add_child(death)
	var ending := ENDING_SCREEN.new()
	ending.setup(fake)
	add_child(ending)
	var menus := [0]
	var quits := [0]
	ending.menu_requested.connect(func(): menus[0] += 1)
	ending.quit_requested.connect(func(): quits[0] += 1)
	await _frames(20)
	_say("ending_hidden_while_going_on", "death=%s ending=%s" % [death.is_shown(), ending.is_shown()])
	# A loss: the death screen, never the ending screen.
	fake.ended = true
	fake.kind = "over"
	await _frames(20)
	_say("ending_loss", "death=%s ending=%s holds=%s" % [death.is_shown(), ending.is_shown(), fake.holds])
	fake.ended = false
	fake.kind = ""
	await _frames(20)
	fake.holds.clear()
	# The campaign's end: the credits roll, the death screen stays away.
	fake.ended = true
	fake.kind = "credits"
	await _frames(20)
	_say("ending_shown", "death=%s ending=%s page=%s holds=%s" % [death.is_shown(), ending.is_shown(), ending.page(), fake.holds])
	_say("ending_lines", "%d %s" % [ending.lines().size(), ending.lines()[0]])
	await _frames(30)
	_say("ending_rolls_up", "page=%s moved=%s" % [ending.page(), ending._offset < ending._root.get_viewport_rect().size.y])
	ending._unhandled_key_input(_esc())
	_say("ending_esc_skips", "page=%s" % ending.page())
	_say("ending_buttons", "%s" % [_buttons(ending._body).map(func(b): return b.text)])
	ending._unhandled_key_input(_esc())
	_say("ending_esc_swallowed", "page=%s shown=%s" % [ending.page(), ending.is_shown()])
	_button_named(ending._body, "Main menu").emit_signal("pressed")
	_button_named(ending._body, "Quit to desktop").emit_signal("pressed")
	_say("ending_actions", "menus=%d quits=%d" % [menus[0], quits[0]])
	death.queue_free()
	ending.queue_free()
	# A table with no text: straight to the closing page.
	var bare := FakeWorld.new()
	bare.ended = true
	bare.kind = "credits"
	var other := ENDING_SCREEN.new()
	other.setup(bare)
	add_child(other)
	await _frames(2)
	_say("ending_without_credits", "page=%s lines=%d" % [other.page(), other.lines().size()])
	other.queue_free()
	await _frames(2)

func _message_log() -> void:
	var fake := FakeWorld.new()
	var panel := MESSAGE_LOG.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	panel.open()
	_say("log_empty", "'%s' holds=%s" % [panel._text.text, fake.holds])
	fake.lines = PackedStringArray(["t1 refused: unreachable", "t2 credits +5 (now 9)"])
	fake.serial = 2
	await _frames(3)
	_say("log_follows", panel._text.text.split("\n").size())
	panel._unhandled_key_input(_key(KEY_L))
	_say("log_key_closes", "%s holds=%s" % [not panel.is_open(), fake.holds])
	panel.open()
	panel._unhandled_key_input(_esc())
	_say("log_esc_closes", not panel.is_open())
	panel.queue_free()


# A world that can make a report (CotoroidWorld.prepare_report), recorded.
class ReportWorld:
	extends FakeWorld
	var reports: Array = []
	var fail := ""

	func report_kinds() -> PackedStringArray:
		return PackedStringArray(["Something is wrong", "Looks wrong"])

	func prepare_report(_profile: String, words: Dictionary, system: Dictionary, with_save: bool, png: PackedByteArray, files: bool) -> Dictionary:
		reports.append({"words": words, "save": with_save, "png": png.size() > 0, "files": files, "os": system.has("OS")})
		if fail != "":
			return {"error": fail}
		var out := {"id": "2026-12-17_000000", "url": "https://example.invalid/new", "cut": false, "body": "BODY", "details": "DETAILS"}
		if files:
			out["folder"] = "F"
			out["zip"] = "F/r.zip"
			out["screenshot"] = "F/s.png" if png.size() > 0 else ""
		return out


# Report a problem (ADR-0069): the button only for a world that can make one, the boxes off until
# ticked, export only with a box ticked, what goes to the browser, the folder and the clipboard,
# and the marks baked into the picture.
func _report() -> void:
	var plain := PAUSE_MENU.new()
	plain.setup(FakeWorld.new(), "k1-patched")
	add_child(plain)
	await _frames(1)
	plain.open()
	await _frames(1)
	_say("report_hidden_without_support", plain._body.find_child("ReportProblem", true, false) == null)
	plain.close()
	plain.queue_free()
	var fake := ReportWorld.new()
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	await _frames(1)
	menu.open()
	await _frames(1)
	var opened: Array = []
	var shown: Array = []
	var copied: Array = []
	menu.report.open_url = func(u: String) -> void: opened.append(u)
	menu.report.show_file = func(p: String) -> void: shown.append(p)
	menu.report.copy_text = func(t: String) -> void: copied.append(t)
	var button: Button = menu._body.find_child("ReportProblem", true, false)
	_say("report_button", button != null)
	button.pressed.emit()
	await _frames(2)
	var save_box: CheckBox = menu._body.find_child("ReportSave", true, false)
	var shot_box: CheckBox = menu._body.find_child("ReportShot", true, false)
	var export: Button = menu._body.find_child("ReportExport", true, false)
	_say("report_defaults", "page=%s save=%s shot=%s shot_disabled=%s export_disabled=%s" % [menu.page(), save_box.button_pressed, shot_box.button_pressed, shot_box.disabled, export.disabled])
	var title: LineEdit = menu._body.find_child("ReportTitle", true, false)
	title.text = "Door stuck"
	title.text_changed.emit(title.text)
	(menu._body.find_child("ReportKind", true, false) as OptionButton).item_selected.emit(1)
	menu.report.what = "It will not open."
	(menu._body.find_child("ReportSend", true, false) as Button).pressed.emit()
	await _frames(1)
	var r: Dictionary = fake.reports.back()
	_say("report_send_plain", "page=%s words=%s save=%s files=%s os=%s opened=%d shown=%d" % [menu.page(), [r["words"]["title"], r["words"]["kind"], r["words"]["what"]], r["save"], r["files"], r["os"], opened.size(), shown.size()])
	_say("report_done_plain", menu._body.find_child("ReportShowFiles", true, false) == null)
	# Esc from Done goes back to the first page; the words are kept for the next try.
	await _press(KEY_ESCAPE)
	menu.show_page("report")
	await _frames(1)
	save_box = menu._body.find_child("ReportSave", true, false)
	_say("report_words_kept", (menu._body.find_child("ReportTitle", true, false) as LineEdit).text)
	save_box.button_pressed = true
	await _frames(1)
	export = menu._body.find_child("ReportExport", true, false)
	_say("report_export_enabled_with_save", not export.disabled)
	export.pressed.emit()
	await _frames(1)
	r = fake.reports.back()
	_say("report_export", "page=%s save=%s files=%s opened=%d shown=%s copied=%s" % [menu.page(), r["save"], r["files"], opened.size(), shown, copied])
	_say("report_done_files", menu._body.find_child("ReportShowFiles", true, false) != null)
	menu.show_page("report")
	await _frames(1)
	fake.fail = "disk full"
	(menu._body.find_child("ReportSend", true, false) as Button).pressed.emit()
	await _frames(1)
	_say("report_error_stays", "page=%s line=%s" % [menu.page(), menu._message.text])
	menu.close()
	menu.queue_free()
	# Marks are baked at the frame's size, the frame itself unchanged.
	var img := Image.create(100, 60, false, Image.FORMAT_RGB8)
	img.fill(Color.BLACK)
	var baked: Image = MARKUP.bake(img, [{"ring": Rect2(20, 10, 40, 40)}])
	var red := baked.get_pixel(40, 10)
	_say("report_bake", "size=%dx%d edge_red=%s centre_black=%s source_black=%s" % [baked.get_width(), baked.get_height(), red.r > 0.9 and red.g < 0.3, baked.get_pixel(40, 30) == Color.BLACK, img.get_pixel(40, 10) == Color.BLACK])
	await _frames(1)
