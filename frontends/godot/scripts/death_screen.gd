# SPDX-License-Identifier: GPL-3.0-or-later
#
# The death screen: shown while the player character is dead
# (CotoroidWorld.player_dead, the core's Query::CharacterStatus) or once a
# script has ended the game in a loss (CotoroidWorld.game_ended, EndGame: the turret
# game lost, ADR-0041 amendment 1). The campaign's end, an EndGame after the
# credit sequence was started (game_end_kind() == "credits", ADR-0050), is not a loss: the
# ending screen (scripts/ending_screen.gd) shows it, and this one stays away. A modal (specs/ui-design-language.md section 6)
# framed in ERROR, its title in ERROR too, with "Load last save" as its primary action.
#
# It only offers actions and never changes the core's state: "Load last save"
# (the save last loaded or written, else the newest the build would try to load), "Load..." (the same list as the
# pause menu, newest first, refused saves dimmed with the reason) and "Quit".
# A load is the core's restore; a failed one leaves the world as it is and says
# why. The original revives fallen members after a won fight; that is not built
# (docs/COMPATIBILITY.md), so this screen appears when the player falls even if
# a companion still fights.
#
# While it is shown the core's clock is held (CotoroidWorld.set_inventory_open,
# the hold of every panel) and it takes Esc, so the pause menu does not open
# over it. The scene connects `loaded` (rebuild, as after a quick-load) and
# `quit_requested`; after `loaded` this node is freed by the scene.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

signal loaded
## A load of a save is about to block, and it failed: the scene covers and uncovers the screen.
signal load_begun
signal load_failed
signal quit_requested
## "Main menu" was chosen on the Quit page (launch.gd takes the scene back to the title).
signal menu_requested

const UI := preload("res://scripts/ui_kit.gd")
const SAVE_LOAD := preload("res://scripts/save_load.gd")
const SAVE_MANAGE := preload("res://scripts/save_manage.gd")
const SAVE_FORWARD := preload("res://scripts/save_forward.gd")
const THREADED_LOAD := preload("res://scripts/threaded_load.gd")
# The modal's width in units: for a few buttons, and for a list of saves; the list's least height.
const NARROW := 28.0
const WIDE := 44.0
const LIST_HEIGHT := 15.0
const NOTE_WIDTH := 10.0
# Frames between two looks at the core's character status.
const POLL_FRAMES := 15

# A CotoroidWorld (untyped so that smoke/menus_smoke.gd can pass a stand-in).
var world
var profile := ""

var _shown := false
# The Load page's level (save_load.gd start_view); empty = not decided, dropped when the page is left.
var _load_view: Dictionary = {}
var _page := ""
var _root: Control
var _panel: Control
var _body: VBoxContainer
var _frames := 0
var _seen_log := -1
var _ended := false


func setup(w, active_profile: String) -> void:
	world = w
	profile = active_profile
	name = "DeathScreen"
	# Above every panel and the pause menu.
	layer = 30
	var made: Array = UI.modal(1.0, UI.ERROR)
	_root = made[0]
	_body = made[1]
	_panel = _body.get_parent()
	_root.visible = false
	add_child(_root)
	# A world restored from a save made while the player was dead shows it at once.
	_refresh()


func is_shown() -> bool:
	return _shown


func page() -> String:
	return _page


func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	# The core's log gains a line when anyone dies; otherwise look now and then
	# (a revival hides the screen again).
	var serial: int = world.message_log_serial()
	_frames += 1
	if serial != _seen_log or _frames >= POLL_FRAMES:
		_seen_log = serial
		_frames = 0
		_refresh()


# The campaign's end (ADR-0050): the ending screen's, not a loss.
func _campaign_ended() -> bool:
	return world.has_method("game_end_kind") and world.game_end_kind() == "credits"


func _refresh() -> void:
	_ended = world.has_module() and world.has_method("game_ended") and world.game_ended() and not _campaign_ended()
	var dead: bool = _ended or (world.has_module() and world.player_dead())
	if dead and not _shown:
		_shown = true
		world.input_release_all()
		world.set_inventory_open(true)
		PAD_HUB.hold(self, true)
		_root.visible = true
		show_page("main")
	elif not dead and _shown:
		_shown = false
		world.set_inventory_open(false)
		_root.visible = false
		PAD_HUB.hold(self, false)


# ---- pages: layout only ----

func show_page(page_name: String, message := "", good := false) -> void:
	_page = page_name
	if page_name != "load":
		_load_view = {}
	UI.clear(_body)
	if page_name == "load":
		_page_load()
	elif page_name == "quit":
		_page_quit()
	else:
		_page_main()
	if message != "":
		var why := UI.text(message, "small", UI.OK if good else UI.ERROR, true)
		UI.min_size(why, NOTE_WIDTH)
		_body.add_child(why)


# The title, in ERROR, over a rule, and the modal's width.
func _modal(title: String, units: float) -> void:
	UI.min_size(_panel, units)
	_body.add_child(UI.text(title, "title", UI.ERROR))
	_body.add_child(UI.rule())


func _page_main() -> void:
	_modal("The game is over." if _ended else "You have fallen.", NARROW)
	# The save last loaded or written, else the newest of the current run; with no run yet, of all of them.
	var last: Dictionary = SAVE_LOAD.last_used_in(world.list_saves(profile), _current_run())
	var last_button: Button = UI.primary(
		"Load last save" if not last.is_empty() else "Load last save (no save to load)",
		_on_last_pressed.bind(last.get("file", "")),
		last.is_empty()
	)
	last_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_body.add_child(last_button)
	if not last.is_empty():
		var which := UI.text("%s  |  %s  |  %s" % [last["name"], SAVE_LOAD.area_text(last), SAVE_LOAD.when_short(int(last["modified"]))], "small", Color(0, 0, 0, 0), true)
		UI.min_size(which, NOTE_WIDTH)
		_body.add_child(which)
	var more: Button = UI.button("Load...", show_page.bind("load"))
	_body.add_child(more)
	_body.add_child(UI.button("Quit", show_page.bind("quit")))
	Callable(UI, "focus").bind(more if last.is_empty() else last_button).call_deferred()


# "Return to the main menu?" with Main menu, Quit to desktop and Back (the first page).
func _page_quit() -> void:
	_modal("Quit", NARROW)
	var ask := UI.text("Return to the main menu? Progress since the last save is lost.", "body", Color(0, 0, 0, 0), true)
	UI.min_size(ask, NOTE_WIDTH)
	_body.add_child(ask)
	var first: Button = UI.primary("Main menu", menu_requested.emit)
	first.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_body.add_child(first)
	_body.add_child(UI.button("Quit to desktop", quit_requested.emit))
	_body.add_child(UI.button("Back", show_page.bind("main")))
	Callable(UI, "focus").bind(first).call_deferred()


func _page_load() -> void:
	_modal("Load", WIDE)
	var all: Array = world.list_saves(profile)
	_load_view = SAVE_LOAD.settle_view(_load_view, all) if not _load_view.is_empty() else SAVE_LOAD.start_view(all, _current_run(), true)
	var in_run: bool = _load_view["in"]
	var rows: Array = SAVE_LOAD.view_rows(all, _load_view)
	var many: bool = SAVE_LOAD.runs(all).size() > 1
	var words := "Newest first. A save this build cannot load is dimmed, with the reason."
	if not in_run:
		words = "Your runs, newest first. Choose one to see its saves."
	elif many:
		words = "%s. %s" % [SAVE_LOAD.run_heading(str(_load_view["run"])), words]
	var note := UI.text(words, "small", Color(0, 0, 0, 0), true)
	UI.min_size(note, NOTE_WIDTH)
	_body.add_child(note)
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(scroll, 0.0, LIST_HEIGHT)
	var list := VBoxContainer.new()
	list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(list, 0.25)
	scroll.add_child(list)
	_body.add_child(scroll)
	var back := UI.button("Back", _load_back)
	back.alignment = HORIZONTAL_ALIGNMENT_CENTER
	if in_run and many:
		var every := UI.button("All runs", _on_all_runs)
		every.name = "AllRuns"
		every.alignment = HORIZONTAL_ALIGNMENT_CENTER
		var line := HBoxContainer.new()
		for b in [every, back]:
			(b as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
			line.add_child(b)
		_body.add_child(line)
	else:
		_body.add_child(back)
	var search: LineEdit = null
	if in_run:
		SAVE_LOAD.fill_list(list, rows, load_file, "", false, _manager())
		search = SAVE_LOAD.search_box(list, rows, load_file, _load_back, Callable(), _manager())
	else:
		SAVE_LOAD.fill_runs(list, SAVE_LOAD.runs(all), _on_pick_run, _run_manager())
	var start: Control = back
	if search != null and not PAD_HUB.using_pad():
		start = search
	elif not in_run or PAD_HUB.using_pad():
		for child in list.get_children():
			if child is Button and not (child as Button).disabled:
				start = child
				break
	Callable(UI, "focus").bind(start).call_deferred()


# The run the running game saves into ("" when it has none yet, or the world has no runs).
func _current_run() -> String:
	return str(world.current_run()) if world != null and world.has_method("current_run") else ""


func _on_pick_run(run: String) -> void:
	_load_view = {"in": true, "run": run, "up": true}
	show_page("load")


func _on_all_runs() -> void:
	_load_view = {"in": false, "run": "", "up": false}
	show_page("load")


# Back: a run's saves step up to the run list (when entered from it), anything else to the first page.
func _load_back() -> void:
	if not _load_view.is_empty() and _load_view["in"] and _load_view["up"]:
		_on_all_runs()
	else:
		show_page("main")


# ---- wiring ----

# The list's Rename and Delete (save_manage.gd); none when the world cannot do it.
func _manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available(world) else Callable()


# The run list's Rename and Delete: only when the world can do them to runs too.
func _run_manager() -> Callable:
	return _on_manage if SAVE_MANAGE.available_runs(world) else Callable()


func _on_manage(action: String, row: Dictionary) -> void:
	SAVE_MANAGE.open(self, world, profile, action, row, _after_manage)


# A save was deleted or renamed: the list is built again from a fresh listing.
func _after_manage(message: String) -> void:
	show_page("load", message, true)


func _on_last_pressed(file: String) -> void:
	load_file(file)


# Restores the save listed under `file`; on failure the core's reason is shown
# and nothing changed.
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
		# A save whose content differs asks first (save_forward.gd, ADR-0031 amendment 26).
		if mode == "exact":
			SAVE_FORWARD.after_failure(self, world, profile, file, func(m: String) -> void: load_file(file, m), func() -> void: show_page(_page, reason))
		else:
			show_page(_page, reason)
		return false
	PAD_HUB.hold(self, false)
	_shown = false
	_root.visible = false
	loaded.emit()
	return true


# Esc takes the list back to the first page and does nothing else: the screen
# only offers its actions.
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _shown:
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		if _page == "load":
			_load_back()
		elif _page == "quit":
			show_page("main")
		get_viewport().set_input_as_handled()
