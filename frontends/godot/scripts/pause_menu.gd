# SPDX-License-Identifier: GPL-3.0-or-later
#
# The pause menu: Resume, Save, Load, Settings (58d; with Controls 58e and
# Graphics 63b pages), Quit. The main page, Save, Load and Quit are modals (specs/ui-design-language.md
# section 6): a dimmed world and one framed panel, with a title and the choices full width under it, the
# main action of the view in the primary style and the core's words under the buttons. Settings, with
# its pages (General, Graphics, Audio, Combat, Controls), is a workspace: the pages down the left and
# the chosen page's rows on the right (settings_screen.gd).
# Presentation only: a save is the core's (CotoroidWorld.save_named writes it
# between ticks; the core refuses one it cannot make, and the refusal is shown
# here in the core's words), and a load is the core's restore (a failed load
# leaves the running world intact).
#
# * Opening it holds the core's clock (CotoroidWorld.set_inventory_open, the
#   same hold the inventory and store panels use) and releases every held key,
#   so the world is still while the menu is open and nothing keeps steering
#   when it closes. A headless run does not hold (--hold-clock=1 turns it on).
# * Save asks for a name. The name is bare ("named, not placed"): the adapter
#   validates it (letters, digits, spaces, - and _) and the tooling puts the
#   file in the configured saves folder; this script never builds a path. An
#   existing name asks before it is overwritten, in the same modal.
# * Load lists the saves of the folder newest first (name, area and date per row; save_load.gd)
#   read from each save's header (CotoroidWorld.list_saves); a save the build
#   would refuse (another protocol or profile) or that is not a readable save is
#   dimmed with the reason. Content that changed since the save shows only when
#   it is loaded, as the core's own message. A search box over the list has the
#   focus, so typing filters the rows at once (SAVE_LOAD.search_box).
# * Every row of the Load list and of the Save page's list has Rename and Delete (F2 and Delete on a
#   focused row), unreadable and refused saves too (save_manage.gd asks first, then the page is built
#   again from a fresh listing). Neither touches the running game.
# * Report a problem (report_page.gd, ADR-0069): a form that opens the project's issue page in the
#   browser, filled in, and can attach a save and a marked screenshot (both off until ticked),
#   or export them only, for an issue already open. Shown when the world can make a report.
# * Esc steps back one page, and closes the menu from the first one. The scene
#   (module.gd) opens the menu on Esc when no other panel took the key.
#
# The scene connects `loaded` (a save was restored: rebuild the scene, as after a quick-load) and
# `quit_requested` (quit to the desktop) and `menu_requested` (back to the title scene). The
# Quit page asks "Return to the main menu?" with Main menu, Quit to desktop and Cancel.
# After `loaded` this node is freed by the scene.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

signal loaded
## A load of a save is about to block, and it failed: the scene covers and uncovers the screen.
signal load_begun
signal load_failed
signal quit_requested
## "Main menu" was chosen on the Quit page: the scene returns to the title (launch.gd).
signal menu_requested

const UI := preload("res://scripts/ui_kit.gd")
const SAVE_LOAD := preload("res://scripts/save_load.gd")
const SAVE_MANAGE := preload("res://scripts/save_manage.gd")
const SAVE_FORWARD := preload("res://scripts/save_forward.gd")
const THREADED_LOAD := preload("res://scripts/threaded_load.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const SETTINGS_SCREEN := preload("res://scripts/settings_screen.gd")
const CONTROLS_PAGE := preload("res://scripts/controls_page.gd")
const REPORT_PAGE := preload("res://scripts/report_page.gd")
# What try_save returns when the name is taken and overwrite was not confirmed.
const EXISTS := "exists"
# The pages that are the Settings workspace's; the rest are modals.
const WORKSPACE_PAGES := ["settings", "controls", "graphics", "audio", "combat"]
# The modal's width in units: for a few buttons, and for a list of saves.
const NARROW := 28.0
const WIDE := 44.0
# A list of saves' least height in units.
const LIST_HEIGHT := 15.0
const NOTE_WIDTH := 10.0

# A CotoroidWorld (untyped so that smoke/menus_smoke.gd can pass a stand-in).
var world
var profile := ""

var _open := false
var _page := ""
# The modal (main, save, overwrite, load, quit) and the Settings workspace.
var _root: Control
var _panel: Control
var _modal_body: VBoxContainer
var _work: Dictionary
# The body of the page being shown, and the line under it (the workspace's footer for Settings).
var _body: VBoxContainer
var _message: Label
var _name_edit: LineEdit
var _last_name := ""
var _pending_name := ""
var _selected := ""
var _list_box: VBoxContainer
var _names_box: VBoxContainer
var _load_button: Button
# The Load page's level (save_load.gd start_view): opened on the current run's saves when it has
# some, else at the run list (several runs) or on the only run's saves. Empty = not decided yet;
# it is dropped when the page is left, and kept over a rebuild of the page (a failed load, a delete).
var _load_view: Dictionary = {}
var _controls: CONTROLS_PAGE
# Re-reads the Graphics page's controls after a preset changed other rows (invalid off that page).
var _graphics_refresh := Callable()
# The report being written (report_page.gd); null when the world cannot make one.
var report: REPORT_PAGE


func setup(w, active_profile: String) -> void:
	world = w
	profile = active_profile
	name = "PauseMenu"
	if REPORT_PAGE.available(w):
		report = REPORT_PAGE.new(w, active_profile)
	# Above the panels (store 8, party 10), under the death screen.
	layer = 20
	var made: Array = UI.modal(1.0)
	_root = made[0]
	_modal_body = made[1]
	_panel = _modal_body.get_parent()
	_root.visible = false
	add_child(_root)
	_work = UI.workspace("Settings", show_page.bind("main"))
	_work["root"].visible = false
	add_child(_work["root"])
	UI.key_hints(_work["hints"], [[&"ui_updown", "Move"], [&"ui_accept", "Select"], [KEYMAP.CLOSE_PANEL, "Back"]])
	_body = _modal_body


func is_open() -> bool:
	return _open


func page() -> String:
	return _page


func open() -> void:
	if _open or world == null:
		return
	# The picture a save made from this menu carries: the frame before the menu draws over it.
	if world.has_method("capture_save_thumbnail"):
		world.capture_save_thumbnail()
	# The frame a report can attach, from the same moment.
	if report != null:
		report.capture(get_viewport())
	_open = true
	# Nothing keeps steering while the menu is up; the core's clock stands still.
	world.input_release_all()
	world.set_inventory_open(true)
	PAD_HUB.hold(self, true)
	_message = null
	show_page("main")


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	PAD_HUB.hold(self, false)
	_hide()


func toggle() -> void:
	if _open:
		close()
	else:
		open()


func _hide() -> void:
	_root.visible = false
	_work["root"].visible = false


# ---- pages: layout only ----

func show_page(page_name: String, message := "", is_error := false) -> void:
	_page = page_name
	if page_name != "load":
		_selected = ""
		_load_view = {}
	UI.clear(_modal_body)
	UI.clear(_work["body"])
	_list_box = null
	_names_box = null
	_load_button = null
	_name_edit = null
	if page_name != "controls":
		_controls = null
	if page_name != "graphics":
		_graphics_refresh = Callable()
	var in_workspace := WORKSPACE_PAGES.has(page_name)
	_body = _work["body"] if in_workspace else _modal_body
	if _open:
		_root.visible = not in_workspace
		_work["root"].visible = in_workspace
	match page_name:
		"main":
			_page_main()
		"save":
			_page_save()
		"overwrite":
			_page_overwrite()
		"load":
			_page_load()
		"settings":
			_page_settings()
		"controls":
			_page_controls()
		"graphics":
			_page_graphics()
		"audio":
			_page_audio()
		"combat":
			_page_combat()
		"quit":
			_page_quit()
		"report":
			_page_report()
		"report_mark":
			_page_report_mark()
		"report_done":
			_page_report_done()
	if in_workspace:
		_message = _work["message"]
		_message.text = message
	else:
		_message = UI.text(message, "small", Color(0, 0, 0, 0), true)
		UI.min_size(_message, NOTE_WIDTH)
		_message.visible = message != ""
		_body.add_child(_message)
	_message.add_theme_color_override("font_color", UI.ERROR if is_error else UI.OK)


# A modal's title, in the title role, and its width.
func _modal(title: String, units: float) -> void:
	UI.min_size(_panel, units)
	_body.add_child(UI.text(title, "title"))
	_body.add_child(UI.rule())


# A line of small text.
func _note(text: String) -> Label:
	var note := UI.text(text, "small", Color(0, 0, 0, 0), true)
	UI.min_size(note, NOTE_WIDTH)
	_body.add_child(note)
	return note


# Buttons side by side, sharing the modal's width.
func _row(buttons: Array) -> void:
	var row := HBoxContainer.new()
	for b in buttons:
		(b as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(b)
	_body.add_child(row)


# A scroll for a list of saves, returned with the box the rows go in.
func _list() -> VBoxContainer:
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(scroll, 0.0, LIST_HEIGHT)
	var box := VBoxContainer.new()
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(box, 0.25)
	scroll.add_child(box)
	_body.add_child(scroll)
	return box


func _page_main() -> void:
	_modal("Paused", NARROW)
	var first: Button = UI.primary("Resume", close)
	first.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_body.add_child(first)
	_body.add_child(UI.button("Save", show_page.bind("save"), world != null and world.has_method("minigame_open") and world.minigame_open()))
	_body.add_child(UI.button("Load", show_page.bind("load")))
	if report != null:
		var report_button := UI.button("Report a problem", show_page.bind("report"))
		report_button.name = "ReportProblem"
		_body.add_child(report_button)
	_body.add_child(UI.button("Settings", show_page.bind("settings")))
	_body.add_child(UI.button("Quit", show_page.bind("quit")))
	Callable(UI, "focus").bind(first).call_deferred()


func _page_save() -> void:
	_modal("Save", WIDE)
	_note("Letters, digits, spaces, - and _. The game chooses where saves go.")
	_name_edit = LineEdit.new()
	_name_edit.placeholder_text = "save name"
	_name_edit.max_length = 64
	_name_edit.text = _last_name
	_name_edit.text_submitted.connect(_on_name_submitted)
	_name_edit.text_changed.connect(_on_name_changed)
	_body.add_child(_name_edit)
	# Only the current run's saves: names can repeat between runs, and a save goes into this run.
	var run := _current_run()
	var rows: Array = world.list_saves(profile)
	var empty := "No saves in the folder."
	if _knows_runs():
		rows = SAVE_LOAD.in_run(rows, run) if run != "" else []
		empty = "Your first save starts a new run." if run == "" else "No saves in this run yet."
	_body.add_child(UI.section("Saves in this run (choose one to use its name again)" if _knows_runs() else "Existing saves (choose one to use its name again)"))
	_names_box = _list()
	SAVE_LOAD.fill_list(_names_box, rows, _on_existing_pressed, _last_name.strip_edges(), true, _manager(), empty)
	_row([UI.primary("Save", _on_save_pressed), UI.button("Back", show_page.bind("main"))])
	Callable(UI, "focus").bind(_name_edit).call_deferred()


func _page_overwrite() -> void:
	_modal("Overwrite save?", NARROW)
	var ask := UI.text("A save named '%s' already exists." % _pending_name, "body", Color(0, 0, 0, 0), true)
	UI.min_size(ask, NOTE_WIDTH)
	_body.add_child(ask)
	var cancel := UI.button("Cancel", show_page.bind("save"))
	cancel.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_row([UI.primary("Overwrite", _on_overwrite_pressed), cancel])
	Callable(UI, "focus").bind(cancel).call_deferred()


func _page_load() -> void:
	_modal("Load", WIDE)
	var all: Array = world.list_saves(profile)
	_load_view = SAVE_LOAD.settle_view(_load_view, all) if not _load_view.is_empty() else SAVE_LOAD.start_view(all, _current_run(), true)
	var in_run: bool = _load_view["in"]
	var rows: Array = SAVE_LOAD.view_rows(all, _load_view)
	var words := "Newest first. A save this build cannot load is dimmed, with the reason."
	if not in_run:
		words = "Your runs, newest first. Choose one to see its saves."
	elif SAVE_LOAD.runs(all).size() > 1:
		words = "%s. %s" % [SAVE_LOAD.run_heading(str(_load_view["run"])), words]
	_note(words)
	_list_box = _list()
	var back := UI.button("Back", _load_back)
	back.alignment = HORIZONTAL_ALIGNMENT_CENTER
	if in_run:
		_load_button = UI.primary("Load", _on_load_pressed, true)
		_load_button.disabled = _selected == ""
		var buttons: Array = [_load_button]
		if SAVE_LOAD.runs(all).size() > 1:
			var every := UI.button("All runs", _on_all_runs)
			every.name = "AllRuns"
			every.alignment = HORIZONTAL_ALIGNMENT_CENTER
			buttons.append(every)
		buttons.append(back)
		_row(buttons)
	else:
		_row([back])
	var search: LineEdit = null
	if in_run:
		SAVE_LOAD.fill_list(_list_box, rows, _on_pick, _selected, false, _manager())
		search = SAVE_LOAD.search_box(_list_box, rows, _on_pick, _load_back, _on_load_filtered, _manager())
	else:
		SAVE_LOAD.fill_runs(_list_box, SAVE_LOAD.runs(all), _on_pick_run, _run_manager())
	var chosen: Control = null
	for row in _list_box.get_children():
		if row is Button and row.has_meta("save_file") and str(row.get_meta("save_file")) == _selected:
			chosen = row
	var first_row: Control = null
	for row in _list_box.get_children():
		if row is Button and row.has_meta("save_file"):
			first_row = row
			break
	# After a failed load the row that failed, else the search box: the player can just type.
	var fallback: Control = search
	if PAD_HUB.using_pad() or not in_run:
		# A pad does not type: the list, else Back (the search box would open the pad keyboard).
		# The run list has no search box either.
		fallback = first_row if first_row != null else back
	Callable(UI, "focus").bind(chosen if chosen != null and in_run else fallback).call_deferred()


# The run the running game saves into ("" when it has none yet); "" too for a world that has no runs.
func _current_run() -> String:
	return str(world.current_run()) if _knows_runs() else ""


func _knows_runs() -> bool:
	return world != null and world.has_method("current_run")


# A run was picked on the run list: its saves, and Back returns to the list.
func _on_pick_run(run: String) -> void:
	_selected = ""
	_load_view = {"in": true, "run": run, "up": true}
	show_page("load")


func _on_all_runs() -> void:
	_selected = ""
	_load_view = {"in": false, "run": "", "up": false}
	show_page("load")


# Back on the Load page: a run's saves step up to the run list (when it was entered from there),
# anything else leaves for the first page.
func _load_back() -> void:
	if not _load_view.is_empty() and _load_view["in"] and _load_view["up"]:
		_on_all_runs()
	else:
		show_page("main")


# The pages of the Settings workspace, as the page list needs them.
func _settings_pages() -> Dictionary:
	return {
		"general": show_page.bind("settings"), "graphics": show_page.bind("graphics"),
		"audio": show_page.bind("audio"), "combat": show_page.bind("combat"),
		"controls": show_page.bind("controls"),
	}


func _page_settings() -> void:
	var first := SETTINGS_SCREEN.fill(
		_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed,
		show_page.bind("controls"), show_page.bind("main"), show_page.bind("graphics"), show_page.bind("audio"), show_page.bind("combat")
	)
	Callable(UI, "focus").bind(first).call_deferred()


func _page_combat() -> void:
	var first: Control = SETTINGS_SCREEN.fill_combat(
		_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, show_page.bind("settings"), _settings_pages()
	)
	Callable(UI, "focus").bind(first).call_deferred()


func _page_graphics() -> void:
	var made: Dictionary = SETTINGS_SCREEN.fill_graphics(
		_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, show_page.bind("settings"), _settings_pages()
	)
	_graphics_refresh = made["refresh"]
	Callable(UI, "focus").bind(made["first"]).call_deferred()


func _page_audio() -> void:
	var first: Control = SETTINGS_SCREEN.fill_audio(
		_body, SETTINGS.table(), Callable(SETTINGS, "get_value"), _on_setting_changed, show_page.bind("settings"), _settings_pages()
	)
	Callable(UI, "focus").bind(first).call_deferred()


func _page_controls() -> void:
	_controls = CONTROLS_PAGE.new()
	var first: Control = _controls.build(_body, show_page.bind("settings"), _settings_pages())
	Callable(UI, "focus").bind(first).call_deferred()


func _page_quit() -> void:
	_modal("Quit", NARROW)
	var ask := UI.text("Return to the main menu? Progress since the last save is lost.", "body", Color(0, 0, 0, 0), true)
	UI.min_size(ask, NOTE_WIDTH)
	_body.add_child(ask)
	var first: Button = UI.primary("Main menu", menu_requested.emit)
	first.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_body.add_child(first)
	_body.add_child(UI.button("Quit to desktop", quit_requested.emit))
	_body.add_child(UI.button("Cancel", show_page.bind("main")))
	Callable(UI, "focus").bind(first).call_deferred()


func _page_report() -> void:
	_modal("Report a problem", WIDE)
	var first: Control = report.build_form(
		_body, show_page.bind("report_mark"), show_page.bind("main"), show_page.bind("report_done"), _say)
	Callable(UI, "focus").bind(first).call_deferred()


func _page_report_mark() -> void:
	_modal("Mark up screenshot", REPORT_PAGE.mark_size(get_viewport()).x + 2.0)
	var first: Control = report.build_markup(_body, show_page.bind("report"))
	Callable(UI, "focus").bind(first).call_deferred()


func _page_report_done() -> void:
	_modal("Issue page opened" if report.sent else "Files exported", WIDE)
	var first: Control = report.build_done(_body, show_page.bind("main"))
	Callable(UI, "focus").bind(first).call_deferred()


# A line under the page being shown, without building it again (the report form keeps its words).
func _say(text: String, is_error := false) -> void:
	if _message == null:
		return
	_message.text = text
	_message.visible = text != ""
	_message.add_theme_color_override("font_color", UI.ERROR if is_error else UI.OK)


# ---- wiring: what the buttons do ----

# Saves under a bare name. Returns "" when the core wrote it, EXISTS when the
# name is taken and `overwrite` is false, else why not (the adapter's name check
# or the core's refusal, in words).
func try_save(save_name: String, overwrite: bool) -> String:
	var problem: String = world.save_name_problem(save_name)
	if problem != "":
		return problem
	if not overwrite and world.save_named_exists(profile, save_name):
		return EXISTS
	if not world.save_named(save_name):
		return "save refused: %s" % world.last_error()
	_last_name = save_name.strip_edges()
	return ""


# A setting was changed on the Settings page: write the file, tell the adapter.
func _on_setting_changed(key: String, value: Variant) -> void:
	var problem: String = SETTINGS.set_value(key, value)
	SETTINGS.apply(world)
	# A preset fills other rows, and a hand change may rename the preset: show them.
	if _graphics_refresh.is_valid():
		_graphics_refresh.call()
	if _message != null:
		_message.text = problem if problem != "" else "Saved."
		_message.visible = true
		_message.add_theme_color_override("font_color", UI.ERROR if problem != "" else UI.OK)


func _on_name_submitted(_text: String) -> void:
	_on_save_pressed()


# Typing a name chooses the row that has it.
func _on_name_changed(text: String) -> void:
	if _names_box != null:
		SAVE_LOAD.mark(_names_box, text.strip_edges())


func _on_save_pressed() -> void:
	_attempt_save(_name_edit.text if _name_edit != null else _last_name, false)


func _on_overwrite_pressed() -> void:
	_attempt_save(_pending_name, true)


func _attempt_save(save_name: String, overwrite: bool) -> void:
	var result := try_save(save_name, overwrite)
	if result == EXISTS:
		_pending_name = save_name.strip_edges()
		show_page("overwrite")
	elif result == "":
		show_page("main", "Saved as '%s' at tick %d." % [_last_name, world.tick()])
	else:
		show_page("save", result, true)
		if _name_edit != null:
			_name_edit.text = save_name


func _on_existing_pressed(existing: String) -> void:
	if _name_edit != null:
		_name_edit.text = existing
		_name_edit.caret_column = existing.length()
	if _names_box != null:
		SAVE_LOAD.mark(_names_box, existing)


func _on_pick(file: String) -> void:
	_selected = file
	if _load_button != null:
		_load_button.disabled = false
	if _list_box != null:
		SAVE_LOAD.mark(_list_box, file)


# The search changed the rows: the chosen one stays chosen, or Load has nothing to load.
func _on_load_filtered() -> void:
	if _selected != "" and not SAVE_LOAD.mark(_list_box, _selected):
		_selected = ""
		_load_button.disabled = true


func _on_load_pressed() -> void:
	if _selected != "":
		load_file(_selected)


# Restores the save listed under `file`. On success the menu closes and
# `loaded` tells the scene to rebuild; on failure the running world is intact
# and the core's reason is shown here. The exact restore is the first try; a
# save whose content differs then asks (save_forward.gd, ADR-0031 amendment 26):
# bring it forward, load it on its own content, or cancel.
func load_file(file: String, mode := "exact") -> bool:
	load_begun.emit()
	# Windowed, the load runs on a worker under the loading screen and ends in `_after_load`;
	# true here means it started.
	if THREADED_LOAD.usable(world):
		THREADED_LOAD.run(self, world, profile, file, mode, func(done: bool) -> void: _after_load(file, mode, done))
		return true
	var ok: bool = world.load_saved(profile, file) if mode == "exact" else world.load_saved_mode(profile, file, mode)
	return _after_load(file, mode, ok)


# What follows a load: the menu closes and `loaded` is sent, or the failure is shown.
func _after_load(file: String, mode: String, ok: bool) -> bool:
	if not ok:
		load_failed.emit()
		var reason := "Load failed: %s" % world.last_error()
		if mode == "exact":
			SAVE_FORWARD.after_failure(self, world, profile, file, func(m: String) -> void: load_file(file, m), func() -> void: show_page("load", reason, true))
		else:
			show_page("load", reason, true)
		return false
	_open = false
	_hide()
	loaded.emit()
	return true


# The lists' Rename and Delete (save_manage.gd); none when the world cannot do it.
func _manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available(world) else Callable()


# The run list's Rename and Delete: only when the world can do them to runs too.
func _run_manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available_runs(world) else Callable()


func _on_manage(action: String, row: Dictionary) -> void:
	SAVE_MANAGE.open(self, world, profile, action, row, _after_manage)


# A save was deleted or renamed: the page is built again from a fresh listing. A chosen save that is
# gone is no longer chosen (Load has nothing to load); the typed name on the Save page stays.
func _after_manage(message: String) -> void:
	if _page == "save":
		var typed: String = _name_edit.text if _name_edit != null else _last_name
		show_page("save", message)
		if _name_edit != null:
			_name_edit.text = typed
			_name_edit.caret_column = typed.length()
			_on_name_changed(typed)
		return
	if _selected != "":
		var still := false
		for row in world.list_saves(profile):
			still = still or str(row["file"]) == _selected
		if not still:
			_selected = ""
	show_page("load", message)


# While the Controls page waits for a key, that page takes every key before the focused
# button does (Esc cancels the capture).
func _input(event: InputEvent) -> void:
	if _open and _controls != null and _controls.handle_input(event):
		get_viewport().set_input_as_handled()


# Esc steps back, and closes the menu from its first page. On the Controls page it first
# drops a clash that waits for a choice.
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		if _page == "main":
			close()
		elif _page == "overwrite":
			show_page("save")
		elif _page == "controls":
			if not _controls.cancel():
				show_page("settings")
		elif _page == "graphics" or _page == "audio" or _page == "combat":
			show_page("settings")
		elif _page == "load":
			_load_back()
		elif _page == "report_mark":
			report.leave_markup(show_page.bind("report"))
		else:
			show_page("main")
		get_viewport().set_input_as_handled()
