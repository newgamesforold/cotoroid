# SPDX-License-Identifier: GPL-3.0-or-later
# Native saves are core state. This adapter only chooses paths and keys.
extends RefCounted

## Keys: the key map's quick_save and quick_load (F5, F9).
const KEYMAP := preload("res://scripts/keymap.gd")

var load_path := ""
var original_id := ""
## Set by --quicksave=: the tools' own loose file. Without it F5 and F9 use the current run's
## save named "quicksave" (save_named / restore_named), so each run keeps its own.
var quicksave_path := ""
var error := ""


func parse_args() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--load="):
			load_path = arg.substr(7)
		elif arg.begins_with("--from-save="):
			original_id = arg.substr(12)
		elif arg.begins_with("--quicksave="):
			quicksave_path = arg.substr(12)
	if load_path != "" and original_id != "":
		error = "--load and --from-save cannot be combined"


func has_start() -> bool:
	return load_path != "" or original_id != "" or error != ""


func start(world: CotoroidWorld, profile: String) -> bool:
	if error != "":
		return false
	if original_id != "":
		return world.load_original_save(profile, original_id)
	return world.restore_world_from(profile, load_path)


func handle(event: InputEvent, scene: Node3D, world: CotoroidWorld, profile: String) -> bool:
	if not (event is InputEventKey and event.pressed and not event.echo):
		return false
	if KEYMAP.matches(event, KEYMAP.QUICK_SAVE):
		var saved: bool = world.save_world_to(quicksave_path) if quicksave_path != "" else world.save_named("quicksave")
		if saved:
			scene._status = "quicksaved at tick %d" % world.tick()
		else:
			scene._status = "save failed: %s" % world.last_error()
		return true
	if KEYMAP.matches(event, KEYMAP.QUICK_LOAD):
		scene._begin_load()
		var restored: bool = world.restore_world_from(profile, quicksave_path) if quicksave_path != "" else world.restore_named(profile, "quicksave")
		if restored:
			_finish_quickload(scene, world)
		else:
			scene._drop_loading_cover()
			scene._status = "load failed: %s" % world.last_error()
		return true
	return false


# The rebuild after a restore can run over several frames under the loading screen (a windowed
# load takes the sliced path): the status line is set once it is done.
func _finish_quickload(scene: Node3D, world: CotoroidWorld) -> void:
	await scene._after_restore()
	scene._status = "quickloaded at tick %d" % world.tick()


# ---- the save lists of the pause menu, the death screen and the main menu ----
# `rows` are the dictionaries of CotoroidWorld.list_saves(profile): newest
# first, read from the save headers alone. Nothing here decides whether a save
# can be loaded: `loadable` and `reason` come from the adapter, which follows
# the core's own checks (protocol and profile); content that changed since the
# save was made shows only when the core loads it.
#
# With a `manage` callable (called with "rename" or "delete" and the row) each row also has a small
# Rename and a small Delete button at its right (meta "save_manage"), and F2 and Delete on a focused
# row do the same (save_manage.gd asks; the screen rebuilds the list afterwards).
#
# A save is one row of a list, on two lines: its name across the whole row, and under it the area
# it was made in and when. Rename and Delete show only on the chosen, focused or hovered row, so
# they never take room from the names. The chosen row is in the chosen state; a save the build
# would refuse is dimmed with the core's reason under it.
const UI := preload("res://scripts/ui_kit.gd")

## A row's height, and the side of its Rename and Delete buttons, in units.
const ROW_HEIGHT := 3.4
const MANAGE_SIDE := 2.2
## Rows built at a time: a folder can hold thousands of saves and a row is a dozen controls, so the
## rest of a list is built as it is scrolled to (`_add_rows`).
const BATCH := 60
## The gap between a row's name and its area and date, in units (negative: see `_row`).
const LINE_GAP := -0.4


# The local time of a file's modification time (seconds since the epoch).
static func when(modified: int) -> String:
	if modified <= 0:
		return "time unknown"
	var bias := int(Time.get_time_zone_from_system().get("bias", 0)) * 60
	return Time.get_datetime_string_from_unix_time(modified + bias, true)


# The play time of a save as a row shows it ("2 h 05 min"; empty when the save has none).
static func played(seconds: int) -> String:
	if seconds < 0:
		return ""
	return "%d h %02d min" % [int(seconds / 3600.0), int((seconds % 3600) / 60.0)]


# "  ·  <play time>" for a row whose save says one, else nothing.
static func _played_suffix(row: Dictionary) -> String:
	var text := played(int(row.get("play_seconds", -1)))
	return "" if text == "" else "  ·  " + text


# The date as a row shows it: to the minute.
static func when_short(modified: int) -> String:
	var full := when(modified)
	return full.substr(0, 16) if modified > 0 else full


# One line of a text list: name, run (when it has one), area, time (the main menu's Continue item).
static func describe(row: Dictionary) -> String:
	if row.get("unreadable", false):
		return "%s  (unreadable)" % row["name"]
	var run := str(row.get("run", ""))
	if run != "":
		return "%s  |  %s  |  %s  |  %s" % [row["name"], run, area_text(row), when(row["modified"])]
	return "%s  |  %s  |  %s" % [row["name"], area_text(row), when(row["modified"])]


# The area a save was made in, in the player's words: never a resref.
static func area_text(row: Dictionary) -> String:
	var area := str(row.get("area_name", ""))
	return area if area != "" else "Unknown area"


# The newest save this build would try to load, or {} when there is none.
static func newest_loadable(rows: Array) -> Dictionary:
	for row in rows:
		if row["loadable"]:
			return row
	return {}


# ---- runs (one playthrough's saves in a folder of their own) ----
# A row's "run" is the folder it is in; "" is a save straight in the saves folder, which belongs to no
# run and is shown to the player as "Unsorted". The folder's path is never shown, only its name.
# `file` (run/name.cotsav) is the row's unique key: `name` can repeat between runs.

const UNSORTED := "Unsorted"


# The runs of `rows` (newest first, as list_saves gives them): one dictionary per run with its
# title (the folder name, "Unsorted" for none), the character, class and level of its newest save,
# the number of saves, the newest one's time and area, and its `rows`. Newest run first, Unsorted
# always last.
static func runs(rows: Array) -> Array:
	var made: Array = []
	var at := {}
	var unsorted := {}
	for row in rows:
		var run := str(row.get("run", ""))
		if run == "":
			if unsorted.is_empty():
				unsorted = _new_run(row)
			unsorted["count"] = int(unsorted["count"]) + 1
			(unsorted["rows"] as Array).append(row)
			continue
		if not at.has(run):
			at[run] = made.size()
			made.append(_new_run(row))
		var entry: Dictionary = made[at[run]]
		entry["count"] = int(entry["count"]) + 1
		(entry["rows"] as Array).append(row)
	if not unsorted.is_empty():
		made.append(unsorted)
	return made


# A run made from its first (newest) row, which names its character, class, level and area.
static func _new_run(newest: Dictionary) -> Dictionary:
	var run := str(newest.get("run", ""))
	return {
		"run": run, "title": run if run != "" else UNSORTED,
		"character": str(newest.get("character", "")), "class_name": str(newest.get("class_name", "")),
		"level": int(newest.get("level", 0)), "count": 0, "modified": int(newest.get("modified", 0)),
		"area_name": str(newest.get("area_name", "")), "rows": [],
	}


# The rows of `rows` that are in `run` ("" for the unsorted ones), in their order.
static func in_run(rows: Array, run: String) -> Array:
	return rows.filter(func(row: Dictionary) -> bool: return str(row.get("run", "")) == run)


# The second line of a run: the character when it is not the run's name, the class and level, the
# last area, when it was last played and how many saves it has. Unknown parts are left out.
static func run_detail(entry: Dictionary) -> String:
	var parts: PackedStringArray = []
	var who := str(entry.get("character", ""))
	if who != "" and who != str(entry["title"]):
		parts.append(who)
	var cls := str(entry.get("class_name", ""))
	var level := int(entry.get("level", 0))
	if cls != "" and level > 0:
		parts.append("%s, level %d" % [cls, level])
	elif cls != "":
		parts.append(cls)
	elif level > 0:
		parts.append("Level %d" % level)
	var area := str(entry.get("area_name", ""))
	if area != "":
		parts.append(area)
	if int(entry.get("modified", 0)) > 0:
		parts.append(when_short(int(entry["modified"])))
	var count := int(entry["count"])
	parts.append("1 save" if count == 1 else "%d saves" % count)
	return "  ·  ".join(parts)


# The list of runs as rows `fill_list` can build (a run's key is its folder; "" is Unsorted). Unsorted
# has no Rename and Delete (`no_manage`).
static func run_rows(entries: Array) -> Array:
	var made: Array = []
	for entry in entries:
		made.append({
			"is_run": true, "run": entry["run"], "name": entry["title"], "file": entry["run"],
			"count": entry["count"], "modified": entry["modified"], "loadable": true, "reason": "",
			"detail": run_detail(entry), "no_manage": str(entry["run"]) == "",
		})
	return made


# Fills `box` with the runs, newest first; `pick` is called with a run's folder ("" for Unsorted).
# `manage` is called with "rename" or "delete" and the run's row (a run-shaped row: see run_rows).
static func fill_runs(box: VBoxContainer, entries: Array, pick: Callable, manage := Callable()) -> Button:
	return fill_list(box, run_rows(entries), pick, "", false, manage, "No saves in the folder.")


# Which level a Load page is on: {"in": a run's saves are shown, "run": that run, "up": Back goes
# to the run list}. With one run only (or none) its saves are shown at once and nothing steps up.
# `current` is the run the running game saves into: with `direct` the page opens on it when it has
# saves; otherwise (the main menu) it starts at the run list.
static func start_view(rows: Array, current := "", direct := false) -> Dictionary:
	var entries := runs(rows)
	if entries.size() <= 1:
		return {"in": true, "run": str(entries[0]["run"]) if not entries.is_empty() else "", "up": false}
	if direct and current != "" and not in_run(rows, current).is_empty():
		return {"in": true, "run": current, "up": false}
	return {"in": false, "run": "", "up": false}


# `view` after the saves changed: a run left empty (or only one run left) goes up a level.
static func settle_view(view: Dictionary, rows: Array) -> Dictionary:
	var entries := runs(rows)
	if entries.size() <= 1:
		return start_view(rows)
	if view["in"] and in_run(rows, str(view["run"])).is_empty():
		return {"in": false, "run": "", "up": false}
	return view


# The rows the Load page shows at `view` (the run's saves; all of them with one run).
static func view_rows(rows: Array, view: Dictionary) -> Array:
	return in_run(rows, str(view["run"])) if view["in"] else []


# The newest save the build would try to load in `run` ("" = all runs).
static func newest_loadable_in(rows: Array, run: String) -> Dictionary:
	return newest_loadable(rows if run == "" else in_run(rows, run))


# The save to go back to after a death: the one the running game last loaded or wrote ("current"), so
# an older save that was loaded comes before a newer one. When it is gone or refused, the newest.
static func last_used_in(rows: Array, run: String) -> Dictionary:
	for row in (rows if run == "" else in_run(rows, run)):
		if row.get("current", false) and row["loadable"]:
			return row
	return newest_loadable_in(rows, run)


# The word for a run's saves in a heading: "Run 'X'", or "Unsorted saves".
static func run_heading(run: String) -> String:
	return "Run '%s'" % run if run != "" else "Unsorted saves"


# Fills `box` with a row per save (newest first), each a toggle Button (the row's name is in its
# "save_name" meta; its words are labels laid over it). `pick` is called with the file name of a
# loadable one, or with the save's name when `reuse` is on (the Save page: any save's name can be
# taken again, loadable or not). The row whose file (or name) is `selected` is chosen. A refused
# save is dimmed with the reason under it. Returns the first row that can be picked, or null.
#
# Only the first rows are built here, always with the first that can be picked and the selected
# one among them; scrolling near the end, or moving the focus there, builds the next.
static func fill_list(box: VBoxContainer, rows: Array, pick: Callable, selected := "", reuse := false, manage := Callable(), empty_text := "No saves in the folder.") -> Button:
	UI.clear(box)
	box.set_meta("save_rest", {})
	if rows.is_empty():
		box.add_child(UI.empty(empty_text))
		return null
	var first_usable := -1
	var chosen := -1
	for i in rows.size():
		if first_usable < 0 and (reuse or bool(rows[i]["loadable"])):
			first_usable = i
		if chosen < 0 and selected != "" and _key(rows[i], reuse) == selected:
			chosen = i
	box.set_meta("save_rest", {"rows": rows, "next": 0, "pick": pick, "selected": selected, "reuse": reuse, "manage": manage})
	_add_rows(box, maxi(BATCH, maxi(first_usable, chosen) + 1))
	_watch_scroll(box)
	if manage.is_valid():
		_manage_hints(box)
	for child in box.get_children():
		if child is Button and not child.disabled:
			return child
	return null


static func _key(row: Dictionary, reuse: bool) -> String:
	return row["name"] if reuse else row["file"]


# Builds the next `count` rows of the list `fill_list` began in `box`.
static func _add_rows(box: Control, count: int) -> void:
	var rest: Dictionary = box.get_meta("save_rest", {})
	if rest.is_empty():
		return
	var rows: Array = rest["rows"]
	var from: int = rest["next"]
	var to := mini(from + count, rows.size())
	rest["next"] = to
	for i in range(from, to):
		var row: Dictionary = rows[i]
		var key := _key(row, rest["reuse"])
		var usable: bool = rest["reuse"] or bool(row["loadable"])
		box.add_child(_row(row, (rest["pick"] as Callable).bind(key), rest["selected"] != "" and key == rest["selected"], usable, rest["manage"]))
		if not usable:
			var why := UI.text(String(row["reason"]), "small", UI.ERROR, true)
			UI.min_size(why, 10.0)
			box.add_child(why)


# Builds more rows when the list is scrolled to within two pages of its end (the focus scrolls it
# too). Once per list: it is filled again on every search.
static func _watch_scroll(box: Control) -> void:
	var scroll := box.get_parent() as ScrollContainer
	if scroll == null or box.has_meta("save_watched"):
		return
	box.set_meta("save_watched", true)
	var bar := scroll.get_v_scroll_bar()
	bar.value_changed.connect(func(value: float) -> void:
		if is_instance_valid(box) and value + bar.page * 3.0 >= bar.max_value:
			_add_rows(box, BATCH)
	)


# The keys of a row's Rename and Delete, under the list's ScrollContainer (once: a list is filled
# again on every search). Nothing when `box` is not in a ScrollContainer in a page yet.
static func _manage_hints(box: VBoxContainer) -> void:
	var scroll := box.get_parent() as ScrollContainer
	if scroll == null or scroll.get_parent() == null:
		return
	var page := scroll.get_parent()
	if page.has_node("SaveHints"):
		return
	var hints := HBoxContainer.new()
	hints.name = "SaveHints"
	hints.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var pad := UI._pad_now()
	UI.key_hints(hints, [["X" if pad else "F2", "Rename"], ["Y" if pad else "Del", "Delete"]])
	page.add_child(hints)
	page.move_child(hints, scroll.get_index() + 1)


# Chooses the row whose save name or file is `key` in a list made by `fill_list` (the rest are not
# chosen). True when a row has it.
static func mark(box: Control, key: String) -> bool:
	var found := false
	# The row may not be built yet: build the list as far as it.
	var rest: Dictionary = box.get_meta("save_rest", {})
	if not rest.is_empty():
		rest["selected"] = key
		var rows: Array = rest["rows"] if key != "" else []
		for i in range(int(rest["next"]), rows.size()):
			if str(rows[i]["name"]) == key or str(rows[i]["file"]) == key:
				_add_rows(box, i + 1 - int(rest["next"]))
				break
	for child in box.get_children():
		if child is Button and child.has_meta("save_name"):
			var here := str(child.get_meta("save_name")) == key or str(child.get_meta("save_file")) == key
			(child as Button).set_pressed_no_signal(here)
			_refresh(child as Button)
			found = found or here
	return found


# True when every word of `query` is somewhere in the row's name, area or date, whatever the case.
static func matches(row: Dictionary, query: String) -> bool:
	var words := "%s %s %s" % [row["name"], area_text(row), when_short(int(row["modified"]))]
	words = words.to_lower()
	for word in query.to_lower().split(" ", false):
		if not words.contains(word):
			return false
	return true


# The search box of a Load page: typing keeps only the rows of `box` that match. It goes above the
# list, so `box` must already be in its ScrollContainer in the page. Enter or Down moves to the
# first row that can be picked; Esc empties the box, and steps back (`back`) when it is empty.
# `on_filter` is called after the rows change. Returns null, and adds nothing, when there are no saves.
static func search_box(box: VBoxContainer, rows: Array, pick: Callable, back: Callable, on_filter := Callable(), manage := Callable()) -> LineEdit:
	if rows.is_empty():
		return null
	var scroll := box.get_parent() as ScrollContainer
	var field := LineEdit.new()
	field.name = "SaveSearch"
	field.placeholder_text = "Type to search by name, area or date"
	field.clear_button_enabled = true
	scroll.get_parent().add_child(field)
	scroll.get_parent().move_child(field, scroll.get_index())
	field.text_changed.connect(func(query: String) -> void:
		var shown := rows.filter(func(row: Dictionary) -> bool: return matches(row, query))
		if shown.is_empty():
			UI.clear(box)
			box.set_meta("save_rest", {})
			box.add_child(UI.empty("No saves match."))
		else:
			fill_list(box, shown, pick, "", false, manage)
		scroll.scroll_vertical = 0
		if on_filter.is_valid():
			on_filter.call()
	)
	field.text_submitted.connect(func(_query: String) -> void: _focus_first(box))
	field.gui_input.connect(func(event: InputEvent) -> void:
		if KEYMAP.pressed(event, KEYMAP.CLOSE_PANEL):
			field.accept_event()
			if field.text != "":
				field.text = ""
				field.text_changed.emit("")
			else:
				back.call()
		elif event is InputEventKey and event.pressed and event.keycode == KEY_DOWN:
			field.accept_event()
			_focus_first(box)
		elif event.is_action_pressed(&"ui_down") and not event is InputEventKey:
			field.accept_event()
			_focus_first(box)
	)
	return field


static func _focus_first(box: Control) -> void:
	for child in box.get_children():
		if child is Button and not child.disabled:
			child.grab_focus()
			return


## Whether a save name is one of the rotating autosaves (`autosave 1`..`autosave 3`, session_save.rs).
static func is_autosave(save_name: String) -> bool:
	return save_name in ["autosave 1", "autosave 2", "autosave 3"]


static func _row(row: Dictionary, on_pick: Callable, chosen: bool, usable: bool, manage := Callable()) -> Button:
	var button := UI.tab("", on_pick, chosen)
	button.disabled = not usable
	button.set_meta("save_name", str(row["name"]))
	button.set_meta("save_file", str(row["file"]))
	UI.min_size(button, 0.0, ROW_HEIGHT)
	var line := HBoxContainer.new()
	line.set_anchors_preset(Control.PRESET_FULL_RECT)
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(line, 0.6)
	button.add_child(line)
	line.add_child(UI.spacer(0.6))
	# The words: the name on its own line, the area and date under it.
	var words := VBoxContainer.new()
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.alignment = BoxContainer.ALIGNMENT_CENTER
	words.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# A negative gap: the labels carry the font's own line space above and below, so without it the
	# two lines sit far apart and low in the row. This pulls them into one block, centred.
	UI.gap(words, LINE_GAP)
	line.add_child(words)
	var top := HBoxContainer.new()
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(top, 0.6)
	words.add_child(top)
	var name_label := UI.text(str(row["name"]), "body")
	name_label.name = "Name"
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	name_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_cell(name_label)
	top.add_child(name_label)
	if not row.get("is_run", false) and is_autosave(str(row["name"])):
		# The game's own rotating autosaves (autosave.gd, ADR-0057), marked apart from the player's.
		var auto_label := UI.text("Auto", "small")
		auto_label.name = "Auto"
		auto_label.add_theme_color_override("font_color", UI.GOLD)
		_cell(auto_label)
		top.add_child(auto_label)
	var place: String = "(unreadable)" if row.get("unreadable", false) else area_text(row)
	var detail := UI.text(str(row["detail"]) if row.get("is_run", false) else "%s  ·  %s%s" % [place, when_short(int(row["modified"])), _played_suffix(row)], "small")
	detail.name = "Detail"
	detail.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_cell(detail)
	words.add_child(detail)
	if manage.is_valid() and not row.get("no_manage", false):
		# Rename and Delete at the row's right, shown on the chosen, focused or hovered row only.
		# They take the mouse themselves (STOP), so a click on one does not pick the row, and they
		# work on a row that is dimmed: deleting a save the build refuses or cannot read is the main
		# use (hover shows them there). The keys do the same on a focused row.
		for action in ["rename", "delete"]:
			var b := _manage_button(action, row, manage)
			line.add_child(b)
		button.gui_input.connect(func(event: InputEvent) -> void:
			if event is InputEventJoypadButton and event.pressed:
				# The pad: X renames, Y deletes (the keys' F2 and Delete).
				if event.button_index == JOY_BUTTON_X:
					button.accept_event()
					manage.call("rename", row)
				elif event.button_index == JOY_BUTTON_Y:
					button.accept_event()
					manage.call("delete", row)
				return
			if not (event is InputEventKey and event.pressed and not event.echo):
				return
			if event.keycode == KEY_F2:
				button.accept_event()
				manage.call("rename", row)
			elif event.keycode == KEY_DELETE:
				button.accept_event()
				manage.call("delete", row)
		)
		# Deferred: the button's own hover state changes after its signals go out, and a list being
		# laid out or rebuilt under a still cursor sends them too (the row may be gone by then).
		for sig in [button.mouse_entered, button.mouse_exited, button.focus_entered, button.focus_exited]:
			sig.connect(_refresh_later.bind(weakref(button)), CONNECT_DEFERRED)
	line.add_child(UI.spacer(0.6))
	_refresh(button)
	button.toggled.connect(func(_on: bool) -> void: _refresh(button))
	return button


# A row's Rename or Delete: a square button with a drawn glyph, named "Rename" or "Delete" with the
# "save_manage" meta (the row's action), so the lists' own buttons can be told from them.
static func _manage_button(action: String, row: Dictionary, manage: Callable) -> Button:
	var text := "Rename" if action == "rename" else "Delete"
	var b := UI.button("", func() -> void: manage.call(action, row))
	b.name = text
	b.set_meta("save_manage", action)
	b.mouse_filter = Control.MOUSE_FILTER_STOP
	b.focus_mode = Control.FOCUS_NONE
	b.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	b.tooltip_text = "%s (%s)" % [text, "F2" if action == "rename" else "Del"]
	UI.min_size(b, MANAGE_SIDE, MANAGE_SIDE)
	var glyph := Control.new()
	glyph.set_anchors_preset(Control.PRESET_FULL_RECT)
	glyph.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var colour := UI.TEXT if action == "rename" else UI.ERROR
	glyph.draw.connect(func() -> void:
		var side := minf(glyph.size.x, glyph.size.y)
		UI.draw_glyph(glyph, action, Rect2(glyph.size * 0.5 - Vector2(side, side) * 0.3, Vector2(side, side) * 0.6), colour, 1.6)
	)
	b.add_child(glyph)
	return b


# _refresh for a row that may be gone by the time the deferred call comes (a lambda holding the row
# would log an error then).
static func _refresh_later(row: WeakRef) -> void:
	var button := row.get_ref() as Button
	if button != null:
		_refresh(button)


# A row's looks after a change: the name's colour, and whether Rename and Delete show.
static func _refresh(button: Button) -> void:
	_colour_name(button)
	# is_hovered() stays on while the cursor is on Rename or Delete: they are the row's children.
	var shown := button.button_pressed or (button.is_inside_tree() and (button.has_focus() or button.is_hovered()))
	for child in button.find_children("*", "Button", true, false):
		if child.has_meta("save_manage"):
			child.visible = shown


# The name: gold when chosen, dimmed when the save cannot be loaded.
static func _colour_name(button: Button) -> void:
	var label := button.find_child("Name", true, false) as Label
	if label == null:
		return
	var colour := UI.TEXT
	if button.disabled:
		colour = Color(UI.DIM, 0.6)
	elif button.button_pressed:
		colour = UI.GOLD
	label.add_theme_color_override("font_color", colour)


static func _cell(label: Label) -> void:
	label.clip_text = true
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
