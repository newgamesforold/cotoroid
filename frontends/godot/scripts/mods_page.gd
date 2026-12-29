# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Mods page of the main menu (ADR-0054 phase M4):
# the body of a workspace (title.gd opens it beside Settings). Presentation only: every call goes
# to a CotoroidMods (the adapter over cotoroid-mods; a stand-in with the same calls works), and
# jobs that can take a while (a rescan, choosing the folder, the conflict check, Apply) run on
# the adapter's worker thread and are polled here each frame, so the page stays responsive.
#
# * With no mods folder the page explains what the folder is first, suggests one per game ("mods/k1" or
#   "mods/k2" next to the game in a release build, under <lab> in a development checkout) and creates it only
#   when the player confirms; "Choose another folder" opens the native folder dialog (FileDialog,
#   FILE_MODE_OPEN_DIR, ACCESS_FILESYSTEM, native) already pointing there. "Change folder" stays.
# * "Open folder" shows the mods folder in the system's file manager.
# * A collapsible "How mods work" panel (open until the player closes it; setting
#   content/mods_howto_open) says where mods go, how the order works and what Apply does.
# * Every job shows a progress strip: a plain-words step ("Unpacking 004 Pack.7z (3 of 9)"), a
#   detail line (bytes, or an archive's size and the time spent), a bar and Cancel. The numbers
#   come from the engine, polled each frame. The start-up scan of title.gd is adopted when the
#   page opens while it still runs.
# * The list is in application order (default: by file name). A row is dragged by its name or
#   its grip and dropped above or below another (a gold line shows where); Up and Down do the
#   same one step at a time, for the keyboard and for precision. The enable box is off and
#   greyed for a mod that needs a choice, is missing or was refused.
# * The mod you select shows on the right: its options (a radio for each exclusive group, a box
#   for each independent option or patcher namespace, in the order the mod lists them) and its
#   readmes (plain text; an .rtf has its control words stripped). A second tab lists the
#   conflicts the last check found (the later mod wins) and why a mod would be refused.
# * Badges: New, Updated, Missing, Needs choice, Refused (with the reason in its tooltip).
# * When .7z or .rar mods wait for the tool that opens them (bsdtar, on Linux), a notice above the
#   list says how to install it, with the command and a button that copies it.
# * The folder is rescanned when the page opens (and at the game's start, title.gd) and on
#   Refresh. "Apply needed" shows when the enabled mods, their order, their options or the folder
#   differ from the set last applied, or that set's assets are not built.
# * Apply resolves the mods (strictly: a refusal is shown, nothing is half applied) and then
#   builds the assets of the k1-modded profile, with a bar and the current step; Cancel stops it
#   between assets and the previous set stays in force. While it runs the page is locked and
#   `busy_changed` tells the title to grey New game and Load.
# * "Play with mods" is the setting content/use_mods; the title uses the applied set only when
#   it is on and the set's assets are built.
#
# Test hooks (smoke/mods_page.gd): `show_folder` replaces the file manager; `release_dir` pretends to be a release build; `build_assets` false makes
# Apply resolve only; `settled()`, `names()`, `row_text(name)`, `choose_folder(path)`, `toggle(name)`,
# `move_up(name)`, `drop_mod(name, target, after)`, `choose_option(name, id, on)`, `apply()`.
extends VBoxContainer

const UI := preload("res://scripts/ui_kit.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

## One of the list's badges changed what the title shows (folder, list, options or the applied set).
signal state_changed
## True while an apply runs (the title greys New game, Load and Continue).
signal busy_changed(busy: bool)
## The switch "Play with mods" was changed.
signal play_with_mods_changed

## Puts text on the clipboard; a test can replace it.
var copy_text: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)
## Shows a folder in the system's file manager; a test can replace it.
var show_folder: Callable = func(path: String) -> void: OS.shell_show_in_file_manager(path, true)

## The detail pane's width and the list's least height, in units.
const DETAIL_WIDTH := 19.0
const LIST_HEIGHT := 14.0
## Most conflict lines shown.
const CONFLICT_LINES := 250
## Most characters of a readme shown.
const README_CHARS := 60000

var mods: Object = null
var model: Dictionary = {}
var plan: Dictionary = {}
var selected := ""
## The label that shows a line of feedback (the workspace's footer message), when given.
var message_label: Label = null
## Seconds after a change before the conflict check starts (a burst of edits runs it once).
var plan_delay := 0.7
## Apply builds the assets after resolving (the smokes turn it off).
var build_assets := true
## Where a release build keeps its mods folder: the folder of the executable (the smokes set it).
var release_dir := ""

var _tab := "mod"
var _readme_name := ""
var _readme_text := ""
var _job := ""
var _plan_state := "none"
var _plan_wait := 0.0
var _apply_waits := false
var _last_apply_ok := false
var _refresh_waits := false
var _busy := false
var _last_poll: Dictionary = {}
var _drop_hint: Array = []
var _drag_name := ""
var _rows := {}
var _focusables := {}
var _dialog: FileDialog = null
var _howto_open := true
var _howto_box: VBoxContainer
var _howto_toggle: Button
var _strip: VBoxContainer
var _detail_label: Label
var _job_started_ms := 0
var _plan_cancelled := false
var _picker_suggest: Label
var _picker_use: Button

var _folder_label: Label
var _status_chip: Label
var _open_button: Button
var _change_button: Button
var _refresh_button: Button
var _body: Control
var _list_box: VBoxContainer
var _list_scroll: ScrollContainer
var _detail_box: VBoxContainer
var _tab_mod: Button
var _tab_conflicts: Button
var _footer: HBoxContainer
var _play_check: CheckBox
var _explain: Label
var _meter: Control
var _step_label: Label
var _cancel_button: Button
var _marquee := 0.0
var _cancelling := false
var _apply_button: Button
var _picker_step: Control


## Builds the page into the already-parented node, for `mods_object` (a CotoroidMods or a stand-in)
## and the last model the title read, if any. Then rescans.
func setup(mods_object: Object, last_model: Dictionary = {}, feedback: Label = null) -> void:
	mods = mods_object
	model = last_model
	message_label = feedback
	name = "ModsPage"
	size_flags_vertical = Control.SIZE_EXPAND_FILL
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(self, 0.5)
	_build()
	_render()
	refresh()


# ---- building ----

func _build() -> void:
	var toolbar := HBoxContainer.new()
	toolbar.name = "Toolbar"
	UI.gap(toolbar, 0.6)
	add_child(toolbar)
	toolbar.add_child(UI.text("Folder", "caption"))
	_folder_label = UI.text("", "body")
	_folder_label.name = "Folder"
	_folder_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_folder_label.clip_text = true
	_folder_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	toolbar.add_child(_folder_label)
	_status_chip = UI.text("", "small", UI.WARN)
	_status_chip.name = "Status"
	toolbar.add_child(_status_chip)
	_open_button = UI.button("Open folder", open_folder)
	_open_button.name = "open_folder"
	_open_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	toolbar.add_child(_open_button)
	_change_button = UI.button("Change folder", pick_folder)
	_change_button.name = "change_folder"
	_change_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	toolbar.add_child(_change_button)
	_refresh_button = UI.button("Refresh", refresh)
	_refresh_button.name = "refresh"
	_refresh_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	toolbar.add_child(_refresh_button)
	toolbar.add_child(UI.rule())

	_build_howto()

	# The step shown when no folder is chosen.
	_picker_step = _build_picker_step()
	add_child(_picker_step)

	_body = HBoxContainer.new()
	_body.name = "Panes"
	_body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_body, 1.0)
	add_child(_body)
	_list_scroll = ScrollContainer.new()
	_list_scroll.name = "ListScroll"
	_list_scroll.follow_focus = true
	_list_scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_list_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_list_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(_list_scroll, 0.0, LIST_HEIGHT)
	_body.add_child(_list_scroll)
	_list_box = VBoxContainer.new()
	_list_box.name = "List"
	_list_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_list_box, 0.25)
	_list_scroll.add_child(_list_box)

	var made: Array = UI.card()
	var card: Control = made[0]
	card.name = "Detail"
	UI.min_size(card, DETAIL_WIDTH)
	card.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_body.add_child(card)
	var tabs := HBoxContainer.new()
	UI.gap(tabs, 0.0)
	made[1].add_child(tabs)
	_tab_mod = UI.tab("Mod", _set_tab.bind("mod"), true)
	_tab_mod.name = "tab_mod"
	_tab_mod.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tabs.add_child(_tab_mod)
	_tab_conflicts = UI.tab("Conflicts", _set_tab.bind("conflicts"), false)
	_tab_conflicts.name = "tab_conflicts"
	_tab_conflicts.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tabs.add_child(_tab_conflicts)
	var detail_scroll := ScrollContainer.new()
	detail_scroll.name = "DetailScroll"
	detail_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	detail_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	made[1].add_child(detail_scroll)
	_detail_box = VBoxContainer.new()
	_detail_box.name = "DetailBox"
	_detail_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_detail_box, 0.4)
	detail_scroll.add_child(_detail_box)

	_strip = VBoxContainer.new()
	_strip.name = "ProgressStrip"
	UI.gap(_strip, 0.2)
	_strip.visible = false
	add_child(_strip)
	var strip_row := HBoxContainer.new()
	UI.gap(strip_row, 0.8)
	_strip.add_child(strip_row)
	_step_label = UI.text("", "small", UI.CYAN)
	_step_label.name = "Step"
	_step_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_step_label.clip_text = true
	_step_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	strip_row.add_child(_step_label)
	_detail_label = UI.text("", "small", UI.DIM)
	_detail_label.name = "Detail"
	strip_row.add_child(_detail_label)
	_cancel_button = UI.button("Cancel", cancel)
	_cancel_button.name = "cancel"
	_cancel_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	strip_row.add_child(_cancel_button)
	_meter = UI.meter(0.0, UI.CYAN)
	UI.min_size(_meter, 4.0, 0.3)
	_meter.name = "Progress"
	_meter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_strip.add_child(_meter)

	_footer = HBoxContainer.new()
	_footer.name = "Footer"
	UI.gap(_footer, 0.8)
	add_child(_footer)
	_play_check = CheckBox.new()
	_play_check.name = "play_with_mods"
	_play_check.text = "Play with mods"
	_play_check.button_pressed = bool(SETTINGS.get_value(SETTINGS.USE_MODS))
	_play_check.toggled.connect(_on_play_toggled)
	_footer.add_child(_play_check)
	_explain = UI.text("", "small", Color(0, 0, 0, 0), true)
	_explain.name = "Explain"
	_explain.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(_explain, 8.0)
	_footer.add_child(_explain)
	_apply_button = UI.primary("Apply", apply)
	_apply_button.name = "apply"
	_footer.add_child(_apply_button)


## The lines of the "How mods work" panel.
const HOWTO_LINES := [
	"Put each mod's downloaded archive (.zip, .7z or .rar), whole and not unpacked, in your mods folder. A folder that holds an already unpacked mod works too.",
	"Mods install in list order, top first. When two mods change the same thing, the lower one wins. The list starts in file-name order, so number prefixes (001, 002...) set it; drag a row to change it.",
	"Installers are not run. Cotoroid reads what they would do and applies it to its own copy; your game files are never changed.",
	"Some mods ask you to choose (pick one, or pick any). A mod that needs a choice stays off until you choose.",
	"After any change press Apply. The first Apply of big texture packs can take minutes; later ones reuse the work.",
	"Turn on Play with mods to use them for New Game and Load. Saves remember which mods they were made with.",
]


func _build_howto() -> void:
	var made: Array = UI.card()
	var card: Control = made[0]
	card.name = "HowTo"
	var body: VBoxContainer = made[1]
	_howto_open = bool(SETTINGS.get_value(SETTINGS.MODS_HOWTO))
	_howto_toggle = UI.button("", toggle_howto)
	_howto_toggle.name = "howto_toggle"
	_howto_toggle.flat = true
	_howto_toggle.alignment = HORIZONTAL_ALIGNMENT_LEFT
	body.add_child(_howto_toggle)
	_howto_box = VBoxContainer.new()
	_howto_box.name = "HowToLines"
	UI.gap(_howto_box, 0.3)
	body.add_child(_howto_box)
	for line in HOWTO_LINES:
		var words := UI.text("- " + String(line), "small", UI.TEXT, true)
		UI.min_size(words, 20.0)
		_howto_box.add_child(words)
	add_child(card)
	_render_howto()


func _render_howto() -> void:
	_howto_box.visible = _howto_open
	_howto_toggle.text = ("v  How mods work" if _howto_open else ">  How mods work")
	_howto_toggle.tooltip_text = "Show or hide these notes"


## Opens or closes the "How mods work" panel and remembers it (setting content/mods_howto_open).
func toggle_howto() -> void:
	_howto_open = not _howto_open
	SETTINGS.set_value(SETTINGS.MODS_HOWTO, _howto_open)
	_render_howto()


func howto_open() -> bool:
	return _howto_box != null and _howto_box.visible


func howto_line_count() -> int:
	return _howto_box.get_child_count() if _howto_box != null else 0


func _build_picker_step() -> Control:
	var made: Array = UI.card()
	var card: Control = made[0]
	card.name = "PickerStep"
	card.size_flags_vertical = Control.SIZE_EXPAND_FILL
	made[1].add_child(UI.section("Choose your mods folder"))
	var words := UI.text("Mods are kept in one folder that you choose. Put each mod there as the archive you downloaded (.zip, .7z or .rar), or as a folder. Cotoroid only reads that folder and never changes it; the order and options you set here are kept in Cotoroid's own list.", "body", Color(0, 0, 0, 0), true)
	UI.min_size(words, 20.0)
	made[1].add_child(words)
	_picker_suggest = UI.text("", "small", UI.GOLD, true)
	_picker_suggest.name = "Suggestion"
	UI.min_size(_picker_suggest, 20.0)
	made[1].add_child(_picker_suggest)
	_picker_use = UI.primary("Use this folder", use_suggested_folder)
	_picker_use.name = "use_suggested"
	made[1].add_child(_picker_use)
	var pick := UI.button("Choose another folder...", pick_folder)
	pick.name = "choose_folder"
	made[1].add_child(pick)
	return card


# ---- the suggested folder ----

## The folder offered when none is chosen, one per game (`k1`, `k2`): `mods/<game>` next to the game
## in a release build (the folder of the executable), else `<lab root>/mods/<game>` in a development
## checkout. Nothing is created until the
## player confirms (`use_suggested_folder`).
func suggested_folder() -> String:
	var dir := release_dir
	if dir == "" and OS.has_feature("template"):
		if OS.get_name() != "Windows":
			var shipped := String(model.get("suggested_shipped", ""))
			if shipped != "":
				return shipped
		dir = OS.get_executable_path().get_base_dir()
	if dir != "":
		return dir.path_join("mods").path_join(String(model.get("game", "k1")))
	return String(model.get("suggested_dev", ""))


func _fill_suggestion() -> void:
	if _picker_suggest == null:
		return
	var path := suggested_folder()
	_picker_use.visible = path != ""
	_picker_suggest.visible = path != ""
	if path == "":
		return
	var exists := DirAccess.dir_exists_absolute(path)
	_picker_suggest.text = "Suggested: %s%s" % [path, "" if exists else "  (it does not exist yet; it is created only when you confirm)"]
	_picker_use.text = ("Use this folder" if exists else "Create it and use it")


## Confirms the suggested folder: creates it if it is missing, then uses it.
func use_suggested_folder() -> void:
	var path := suggested_folder()
	if path == "" or _job != "":
		return
	if not DirAccess.dir_exists_absolute(path):
		var err := DirAccess.make_dir_recursive_absolute(path)
		if err != OK:
			_say("Cannot create %s (error %d). Choose another folder." % [path, err], true)
			return
	choose_folder(path)


func suggestion_text() -> String:
	return _picker_suggest.text if _picker_suggest != null and _picker_suggest.visible else ""


# ---- the model and the screen ----

## Rescans the folder in the background (also what opening the page does).
func refresh() -> void:
	if mods == null or _job != "":
		_refresh_waits = mods != null
		return
	var running: Dictionary = mods.poll()
	if String(running["state"]) == "running" and String(running["kind"]) == "refresh":
		# The start-up scan (title.gd) is still going: show its progress instead of waiting.
		_refresh_waits = false
		_begin_job("refresh")
		return
	if not mods.start_refresh():
		# The adapter is still busy with a job of an earlier page (a conflict check): try again.
		_refresh_waits = true
		return
	_refresh_waits = false
	_begin_job("refresh")


func _begin_job(kind: String) -> void:
	_job = kind
	_cancelling = false
	_job_started_ms = Time.get_ticks_msec()
	_clear_progress()
	_render()


# The strip shows from the moment a job starts, before its first reading: it must not show where the
# last job ended.
func _clear_progress() -> void:
	_step_label.text = "Working"
	_detail_label.text = ""
	UI.set_meter(_meter, 0.0)


func _need_folder() -> bool:
	# Before the first scan there is no model yet: that is "looking", not "no folder".
	if model.is_empty():
		return false
	return bool(model.get("need_folder", false))


func _mod_rows() -> Array:
	var rows: Array = []
	for m in model.get("mods", []):
		rows.append(m)
	return rows


func _row_of(mod_name: String) -> Dictionary:
	for m in _mod_rows():
		if String(m["name"]) == mod_name:
			return m
	return {}


func _enabled_count() -> int:
	var n := 0
	for m in _mod_rows():
		if bool(m["enabled"]) and not bool(m["missing"]):
			n += 1
	return n


func _say(text: String, is_error := false) -> void:
	if message_label == null:
		return
	message_label.text = text
	message_label.add_theme_color_override("font_color", UI.ERROR if is_error else UI.OK)


# Puts the model on the screen: the toolbar, the list, the detail and the footer.
func _render(focus_key := "") -> void:
	if _folder_label == null:
		return
	var no_folder := _need_folder()
	_picker_step.visible = no_folder
	if no_folder:
		_fill_suggestion()
	_body.visible = not no_folder
	var folder = model.get("folder", null)
	_folder_label.text = "not chosen" if no_folder or folder == null else String(folder)
	_folder_label.tooltip_text = _folder_label.text
	var locked := _job == "apply" or _job == "folder" or _job == "refresh"
	_open_button.disabled = no_folder or folder == null
	_change_button.disabled = locked
	_refresh_button.disabled = locked or no_folder
	_refresh_button.text = "Looking..." if _job == "refresh" else "Refresh"
	_status_chip.text = _status_text()
	_status_chip.add_theme_color_override("font_color", UI.WARN if bool(model.get("stale", false)) else UI.OK)
	if not no_folder:
		_rebuild_list(focus_key)
		_rebuild_detail()
	_tab_conflicts.text = "Conflicts (%d)" % int(plan.get("conflict_count", 0)) if not plan.is_empty() else "Conflicts"
	_render_footer()


func _status_text() -> String:
	if _need_folder():
		return ""
	if _job == "refresh" or _job == "folder":
		return "Looking at the folder"
	if bool(model.get("stale", false)):
		return "Apply needed"
	if model.get("applied", null) != null:
		return "Applied"
	return "Nothing to apply"


func _render_footer() -> void:
	var applying := _job == "apply"
	# The strip shows for a rescan, a folder choice and an apply; a conflict check only when it runs long.
	_strip.visible = _job == "apply" or _job == "refresh" or _job == "folder" or (_job == "plan" and Time.get_ticks_msec() - _job_started_ms > 800)
	var ready := _applied_ready()
	var use := bool(SETTINGS.get_value(SETTINGS.USE_MODS))
	if _play_check.button_pressed != use:
		_play_check.set_pressed_no_signal(use)
	_play_check.disabled = applying
	var words := ""
	if use and not ready:
		words = "Play with mods is on, but no applied set has its assets built: the game uses the configured content until you apply."
	elif use:
		words = "New games and loads use the applied set."
	if not applying and _job == "plan" and not _need_folder():
		words = "Checking the mods against each other. " + words
	_explain.text = words
	_explain.add_theme_color_override("font_color", UI.WARN if use and not ready else UI.DIM)
	var no_work := _need_folder() or (_enabled_count() == 0 and model.get("applied", null) == null)
	_apply_button.disabled = applying or _job == "plan" or _job == "refresh" or _job == "folder" or no_work
	_apply_button.text = "Apply"


func _applied_ready() -> bool:
	if mods == null:
		return false
	var r: Dictionary = mods.modded_ready()
	return bool(r.get("ready", false))


func _rebuild_list(focus_key: String) -> void:
	var keep := _list_scroll.scroll_vertical
	UI.clear(_list_box)
	_rows = {}
	_focusables = {}
	var rows := _mod_rows()
	if rows.is_empty():
		var empty_words := "Your mods folder is empty - put mod archives (.zip, .7z, .rar) in %s, then press Refresh." % String(model.get("folder", ""))
		if model.is_empty() or _job == "refresh" or _job == "folder":
			empty_words = "Looking at your mods..."
		var empty_label := UI.text(empty_words, "body", UI.DIM, true)
		empty_label.name = "EmptyFolder"
		UI.min_size(empty_label, 10.0)
		_list_box.add_child(empty_label)
	_add_unpacker_notice()
	var locked := _job == "apply" or _job == "folder" or _job == "refresh"
	for i in rows.size():
		_list_box.add_child(_make_row(rows[i], i, rows.size(), locked))
	var ignored: Array = model.get("ignored", [])
	if not ignored.is_empty():
		var note := UI.text("Not mods, left alone: %s" % ", ".join(PackedStringArray(ignored)), "small", Color(0, 0, 0, 0), true)
		UI.min_size(note, 10.0)
		_list_box.add_child(note)
	var changes: Array = model.get("changes", [])
	if not changes.is_empty():
		var found := UI.text("Since last time: %s" % "  ".join(PackedStringArray(changes)), "small", UI.GOLD, true)
		UI.min_size(found, 10.0)
		_list_box.add_child(found)
	var problem := String(model.get("problem", ""))
	if problem != "":
		var warn := UI.text(problem, "small", UI.WARN, true)
		UI.min_size(warn, 10.0)
		_list_box.add_child(warn)
	_list_scroll.set_deferred("scroll_vertical", keep)
	if focus_key != "" and _focusables.has(focus_key):
		Callable(UI, "focus").bind(_focusables[focus_key]).call_deferred()


## Above the list: mods that only wait for the .7z/.rar tool, and the command that installs it.
func _add_unpacker_notice() -> void:
	if not (model.get("unpacker", null) is Dictionary):
		return
	var advice: Dictionary = model["unpacker"]
	var made: Array = UI.card()
	var card: Control = made[0]
	card.name = "UnpackerNotice"
	var body: VBoxContainer = made[1]
	var words := UI.text(String(advice["text"]), "small", UI.WARN, true)
	UI.min_size(words, 10.0)
	body.add_child(words)
	if advice.get("command", null) != null:
		var command := String(advice["command"])
		var line := HBoxContainer.new()
		UI.gap(line, 0.5)
		var shown := UI.text(command, "body", UI.TEXT, true)
		shown.name = "UnpackerCommand"
		shown.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line.add_child(shown)
		var copy := UI.button("Copy command", _copy_unpacker_command.bind(command))
		copy.name = "copy_unpacker"
		line.add_child(copy)
		_focusables["copy_unpacker"] = copy
		body.add_child(line)
	_list_box.add_child(card)


func _copy_unpacker_command(command: String) -> void:
	copy_text.call(command)
	_say("Copied.")


func _badge_colour(badge: String) -> Color:
	match badge:
		"New":
			return UI.OK
		"Updated":
			return UI.GOLD
		"Needs choice", "Other game?":
			return UI.WARN
		_:
			return UI.ERROR


func _make_row(m: Dictionary, index: int, count: int, locked: bool) -> Control:
	var mod_name := String(m["name"])
	var panel := UI.row_frame(mod_name == selected)
	panel.name = "Row_%d" % index
	panel.set_meta("mod", mod_name)
	var line := HBoxContainer.new()
	UI.gap(line, 0.5)
	panel.add_child(line)
	var grip := UI.text("::", "body", UI.DIM)
	grip.mouse_filter = Control.MOUSE_FILTER_STOP
	grip.mouse_default_cursor_shape = Control.CURSOR_DRAG
	grip.tooltip_text = "Drag to change the order"
	line.add_child(grip)
	var check := CheckBox.new()
	check.name = "enable"
	var badges: Array = m["badges"]
	var refused := false
	for b in badges:
		if String(b["badge"]) == "Refused":
			refused = true
	check.button_pressed = bool(m["enabled"])
	check.disabled = locked or bool(m["needs_choice"]) or bool(m["missing"]) or refused
	check.tooltip_text = "Use this mod when applying"
	check.toggled.connect(_on_enable_toggled.bind(mod_name))
	line.add_child(check)
	var pick := Button.new()
	pick.name = "name"
	pick.flat = true
	pick.text = mod_name
	pick.alignment = HORIZONTAL_ALIGNMENT_LEFT
	pick.clip_text = true
	pick.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	pick.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pick.tooltip_text = mod_name
	pick.pressed.connect(select.bind(mod_name))
	line.add_child(pick)
	var kind := UI.text(String(m["kind"]), "small", UI.DIM)
	line.add_child(kind)
	for b in badges:
		var chip := UI.text(String(b["badge"]), "caption", _badge_colour(String(b["badge"])))
		if String(b["detail"]) != "":
			chip.mouse_filter = Control.MOUSE_FILTER_STOP
			chip.tooltip_text = String(b["detail"])
		line.add_child(chip)
	var up := UI.button("Up", move_up.bind(mod_name), locked or index == 0)
	up.name = "up"
	up.alignment = HORIZONTAL_ALIGNMENT_CENTER
	line.add_child(up)
	var down := UI.button("Down", move_down.bind(mod_name), locked or index == count - 1)
	down.name = "down"
	down.alignment = HORIZONTAL_ALIGNMENT_CENTER
	line.add_child(down)
	# Drag and drop: the row, the name and the grip start a drag; any part of a row takes a drop.
	for c in [panel, pick, grip, kind]:
		(c as Control).set_drag_forwarding(_get_drag.bind(mod_name), _can_drop.bind(mod_name, panel), _do_drop.bind(mod_name, panel))
	for c in [check, up, down]:
		(c as Control).set_drag_forwarding(Callable(), _can_drop.bind(mod_name, panel), _do_drop.bind(mod_name, panel))
	panel.draw.connect(_draw_drop_hint.bind(panel, mod_name))
	_rows[mod_name] = panel
	_focusables["check:%s" % mod_name] = check
	_focusables["name:%s" % mod_name] = pick
	_focusables["up:%s" % mod_name] = up
	_focusables["down:%s" % mod_name] = down
	return panel


# ---- drag and drop ----

func _get_drag(_at: Vector2, mod_name: String) -> Variant:
	if _job == "apply" or _job == "folder" or _job == "refresh":
		return null
	_drag_name = mod_name
	var preview := UI.text(mod_name, "body", UI.GOLD)
	if get_viewport() != null and get_viewport().gui_is_dragging():
		set_drag_preview(preview)
	else:
		preview.free()
	return {"mod": mod_name}


func _after_half(panel: Control) -> bool:
	var mouse := panel.get_global_mouse_position()
	return mouse.y > panel.global_position.y + panel.size.y * 0.5


func _can_drop(_at: Vector2, data: Variant, target: String, panel: Control) -> bool:
	if not (data is Dictionary) or not data.has("mod") or String(data["mod"]) == target:
		return false
	var after := _after_half(panel)
	var hint: Array = [target, after]
	if hint != _drop_hint:
		var old := _drop_hint
		_drop_hint = hint
		for entry in [old, hint]:
			if not entry.is_empty() and _rows.has(entry[0]):
				(_rows[entry[0]] as Control).queue_redraw()
	return true


func _do_drop(_at: Vector2, data: Variant, target: String, panel: Control) -> void:
	var after := _after_half(panel)
	_clear_drop_hint()
	if data is Dictionary and data.has("mod"):
		drop_mod(String(data["mod"]), target, after)


func _clear_drop_hint() -> void:
	var old := _drop_hint
	_drop_hint = []
	if not old.is_empty() and _rows.has(old[0]) and is_instance_valid(_rows[old[0]]):
		(_rows[old[0]] as Control).queue_redraw()


func _notification(what: int) -> void:
	if what == NOTIFICATION_DRAG_END:
		_drag_name = ""
		_clear_drop_hint()


func _draw_drop_hint(panel: Control, mod_name: String) -> void:
	if _drop_hint.size() != 2 or String(_drop_hint[0]) != mod_name:
		return
	var y := panel.size.y - 1.0 if bool(_drop_hint[1]) else 1.0
	panel.draw_line(Vector2(0.0, y), Vector2(panel.size.x, y), UI.GOLD, 3.0)


## Moves `mod_name` above (or, with `after`, below) `target`: what a drop does.
func drop_mod(mod_name: String, target: String, after: bool) -> void:
	if mods == null or mod_name == target or _job == "apply" or _job == "folder" or _job == "refresh":
		return
	_apply_edit(mods.move_mod(mod_name, target, after), "name:%s" % mod_name)


## One step towards the top.
func move_up(mod_name: String) -> void:
	var rows := _mod_rows()
	for i in rows.size():
		if String(rows[i]["name"]) == mod_name and i > 0:
			drop_mod(mod_name, String(rows[i - 1]["name"]), false)
			return


## One step towards the bottom.
func move_down(mod_name: String) -> void:
	var rows := _mod_rows()
	for i in rows.size():
		if String(rows[i]["name"]) == mod_name and i < rows.size() - 1:
			drop_mod(mod_name, String(rows[i + 1]["name"]), true)
			return


# ---- editing ----

# A reply of an edit call: a new model, or {"error"}. Puts it on the screen.
func _apply_edit(reply: Dictionary, focus_key := "") -> void:
	if reply.has("error"):
		_say(String(reply["error"]), true)
		_render(focus_key)
		return
	model = reply
	_changed()
	_say("Saved.")
	_render(focus_key)


# The list changed: the conflict check is stale, and the title may need to say so.
func _changed() -> void:
	_plan_cancelled = false
	_plan_state = "none"
	_plan_wait = plan_delay
	state_changed.emit()


func _on_enable_toggled(on: bool, mod_name: String) -> void:
	toggle(mod_name, on)


## Enables or disables a mod (the box). Without `on` it flips the current state.
func toggle(mod_name: String, on = null) -> void:
	if mods == null:
		return
	var row := _row_of(mod_name)
	if row.is_empty():
		return
	var want: bool = (not bool(row["enabled"])) if on == null else bool(on)
	if want == bool(row["enabled"]):
		return
	_apply_edit(mods.set_enabled(mod_name, want), "check:%s" % mod_name)


## Selects a mod for the detail pane.
func select(mod_name: String) -> void:
	selected = mod_name
	_readme_name = ""
	_readme_text = ""
	_tab = "mod"
	_tab_mod.set_pressed_no_signal(true)
	_tab_conflicts.set_pressed_no_signal(false)
	_render("name:%s" % mod_name)


func _set_tab(tab: String) -> void:
	_tab = tab
	_tab_mod.set_pressed_no_signal(tab == "mod")
	_tab_conflicts.set_pressed_no_signal(tab == "conflicts")
	_rebuild_detail()


## Chooses or clears an option of a mod. A radio choice replaces the others of its group.
func choose_option(mod_name: String, option_id: String, on := true) -> void:
	if mods == null:
		return
	var row := _row_of(mod_name)
	if row.is_empty():
		return
	var chosen: Array = []
	var group := ""
	for o in row["options"]:
		if String(o["id"]) == option_id and o["exclusive_group"] != null:
			group = String(o["exclusive_group"])
	for o in row["options"]:
		var id := String(o["id"])
		var in_group: bool = group != "" and o["exclusive_group"] != null and String(o["exclusive_group"]) == group
		if id == option_id:
			if on:
				chosen.append(id)
		elif bool(o["chosen"]) and not in_group:
			chosen.append(id)
	_apply_edit(mods.set_options(mod_name, PackedStringArray(chosen)), "")


func _on_option_toggled(on: bool, mod_name: String, option_id: String) -> void:
	# Choosing another radio switches the old one off by itself: only the new choice is an edit.
	if not on:
		for o in _row_of(mod_name).get("options", []):
			if String(o["id"]) == option_id and o["exclusive_group"] != null:
				return
	choose_option(mod_name, option_id, on)


# ---- the detail pane ----

func _rebuild_detail() -> void:
	if _detail_box == null:
		return
	UI.clear(_detail_box)
	if _tab == "conflicts":
		_fill_conflicts()
	else:
		_fill_mod()


func _fill_mod() -> void:
	var row := _row_of(selected)
	if row.is_empty():
		_detail_box.add_child(UI.empty("Select a mod to see its options and readme."))
		return
	var head := UI.text(String(row["name"]), "name", Color(0, 0, 0, 0), true)
	UI.min_size(head, 10.0)
	_detail_box.add_child(head)
	var kind := String(row["kind"])
	var badges: Array = []
	for b in row["badges"]:
		var text := String(b["badge"])
		if String(b["detail"]) != "":
			text += ": " + String(b["detail"])
		badges.append(text)
	var sub := kind if badges.is_empty() else "%s  |  %s" % [kind, "  ".join(PackedStringArray(badges))]
	var sub_label := UI.text(sub, "small", UI.DIM, true)
	UI.min_size(sub_label, 10.0)
	_detail_box.add_child(sub_label)
	if bool(row["needs_choice"]):
		var need := UI.text("Choose one of the exclusive options below, then enable the mod.", "small", UI.WARN, true)
		UI.min_size(need, 10.0)
		_detail_box.add_child(need)
	var locked := _job == "apply" or _job == "folder" or _job == "refresh"
	var options: Array = row["options"]
	if not options.is_empty():
		_detail_box.add_child(UI.section("Options"))
		var groups := {}
		for o in options:
			if o["exclusive_group"] != null:
				var g := String(o["exclusive_group"])
				if not groups.has(g):
					groups[g] = ButtonGroup.new()
		for o in options:
			_detail_box.add_child(_option_row(String(row["name"]), o, groups, locked))
	var readmes: Array = row["readmes"]
	if not readmes.is_empty():
		_detail_box.add_child(UI.section("Readme"))
		for path in readmes:
			var button := UI.button(String(path), _show_readme.bind(String(row["name"]), String(path)))
			button.name = "readme_%s" % String(path).get_file().replace(".", "_")
			button.clip_text = true
			button.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			button.tooltip_text = String(path)
			_detail_box.add_child(button)
	if _readme_name == String(row["name"]) and _readme_text != "":
		_detail_box.add_child(UI.rule())
		var body := UI.text(_readme_text, "small", UI.TEXT, true)
		body.name = "ReadmeText"
		UI.min_size(body, 10.0)
		_detail_box.add_child(body)


func _option_row(mod_name: String, o: Dictionary, groups: Dictionary, locked: bool) -> Control:
	var holder := VBoxContainer.new()
	UI.gap(holder, 0.0)
	var box := CheckBox.new()
	box.name = "option_%s" % String(o["id"])
	box.text = String(o["label"])
	box.clip_text = true
	box.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	box.tooltip_text = String(o["label"])
	box.disabled = locked
	if o["exclusive_group"] != null:
		box.button_group = groups[String(o["exclusive_group"])]
	box.set_pressed_no_signal(bool(o["chosen"]))
	# A radio cannot be switched off by pressing it again; only a toggle on matters.
	box.toggled.connect(_on_option_toggled.bind(mod_name, String(o["id"])))
	holder.add_child(box)
	var words := String(o["description"])
	if words != "":
		var small := UI.text(words, "small", UI.DIM, true)
		UI.min_size(small, 10.0)
		holder.add_child(small)
	return holder


func _show_readme(mod_name: String, path: String) -> void:
	if mods == null:
		return
	var r: Dictionary = mods.read_readme(mod_name, path)
	_readme_name = mod_name
	if r.has("error"):
		_readme_text = "The readme could not be read: %s" % String(r["error"])
	else:
		var text := String(r["text"])
		if text.length() > README_CHARS:
			text = text.substr(0, README_CHARS) + "\n[cut here]"
		elif bool(r.get("truncated", false)):
			text += "\n[cut here]"
		_readme_text = text if text.strip_edges() != "" else "(The readme is empty.)"
	_rebuild_detail()


func _fill_conflicts() -> void:
	if _enabled_count() == 0:
		_detail_box.add_child(UI.empty("No mods are enabled."))
		return
	if plan.is_empty() or _plan_state != "fresh":
		var pending_words := "Checking the mods against each other..."
		if _plan_cancelled:
			pending_words = "The check was cancelled. Change anything, or press Refresh, to check again."
		var pending := UI.text(pending_words, "small", UI.DIM, true)
		UI.min_size(pending, 10.0)
		_detail_box.add_child(pending)
		if plan.is_empty():
			return
	var refused: Array = plan.get("mods", [])
	for m in refused:
		if bool(m["blocks_apply"]):
			var why := String(m["status"])
			if why == "Applies":
				why = "%d errors" % int(m["errors"])
			var line := UI.text("%s: %s" % [m["name"], why], "small", UI.ERROR, true)
			UI.min_size(line, 10.0)
			_detail_box.add_child(line)
	var n := int(plan.get("conflict_count", 0))
	var summary := "No conflicts." if n == 0 else "%d conflicts. The later mod wins; reorder to change that." % n
	var head := UI.text(summary, "body", UI.TEXT, true)
	UI.min_size(head, 10.0)
	_detail_box.add_child(head)
	var shown := 0
	for c in plan.get("conflicts", []):
		if shown >= CONFLICT_LINES:
			break
		shown += 1
		var text := UI.text(String(c["text"]), "small", UI.DIM, true)
		UI.min_size(text, 10.0)
		_detail_box.add_child(text)
	if n > shown:
		_detail_box.add_child(UI.text("... and %d more." % (n - shown), "small"))


# ---- the folder ----

## Shows the mods folder in the system's file manager, to put mods in it.
func open_folder() -> void:
	if _need_folder() or model.get("folder", null) == null:
		return
	var path := String(model["folder"])
	if not DirAccess.dir_exists_absolute(path):
		_say("The mods folder is not there: %s" % path, true)
		return
	show_folder.call(path)


## The native folder dialog (a plain one where the platform has none).
func pick_folder() -> void:
	if _job == "apply" or _job == "folder" or _job == "refresh":
		return
	if _dialog == null:
		_dialog = FileDialog.new()
		_dialog.name = "FolderDialog"
		_dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
		_dialog.access = FileDialog.ACCESS_FILESYSTEM
		_dialog.use_native_dialog = true
		_dialog.title = "Choose the mods folder"
		_dialog.dir_selected.connect(choose_folder)
		add_child(_dialog)
	# Start where the player is likely to want it: the chosen folder, else the suggestion (or, when it
	# does not exist yet, the nearest existing folder above it).
	var start := String(model.get("folder", "")) if model.get("folder", null) != null else suggested_folder()
	while start != "" and not DirAccess.dir_exists_absolute(start) and start.get_base_dir() != start:
		start = start.get_base_dir()
	if start != "" and DirAccess.dir_exists_absolute(start):
		_dialog.current_dir = start
	if DisplayServer.get_name() == "headless":
		return
	_dialog.use_native_dialog = not PadInput.is_pad()
	_dialog.popup_centered_ratio(0.6)
	if PadInput.is_pad():
		PadKeyboard.focus_dialog.call_deferred(_dialog)


## Uses `path` as the mods folder (what the dialog's choice does): scanned on the worker thread.
func choose_folder(path: String) -> void:
	if mods == null or _job != "":
		return
	if not mods.start_set_folder(path):
		_say(String(mods.last_error()), true)
		return
	_begin_job("folder")


# ---- the Play with mods switch ----

func _on_play_toggled(on: bool) -> void:
	var problem: String = SETTINGS.set_value(SETTINGS.USE_MODS, on)
	SETTINGS.apply(null)
	_say(problem if problem != "" else "Saved.", problem != "")
	_render_footer()
	play_with_mods_changed.emit()


# ---- apply ----

## Resolves the mods and builds the k1-modded profile's assets, on the worker thread.
func apply() -> void:
	if mods == null or _job != "":
		return
	if not mods.start_apply(build_assets):
		_say(String(mods.last_error()), true)
		return
	_last_poll = {}
	_busy_changed(true)
	_say("")
	_begin_job("apply")


## Applies as soon as the rescan that opening the page starts is done (the title, after it put a
## downloaded patch into the list).
func apply_when_ready() -> void:
	_apply_waits = true


## Whether the last apply ended well.
func last_apply_ok() -> bool:
	return _last_apply_ok


## Stops the running job: a rescan or an apply stops at the next mod (an extraction in progress is
## abandoned and its partial files removed), the asset build between assets. The set applied before
## stays in force.
func cancel() -> void:
	if _job != "" and mods != null:
		mods.cancel()
		_cancelling = true
		_step_label.text = "Cancelling..."


func is_busy() -> bool:
	return _job == "apply"


## True when nothing is running and no conflict check is waiting to start.
func settled() -> bool:
	return _job == "" and (_plan_state == "fresh" or _plan_state == "idle")


func _busy_changed(on: bool) -> void:
	if on != _busy:
		_busy = on
		busy_changed.emit(on)


func _process(delta: float) -> void:
	if mods == null:
		return
	if _job != "":
		var p: Dictionary = mods.poll()
		if String(p["state"]) == "running":
			_show_progress(p)
			return
		_finish_job(p)
		return
	if _apply_waits and not _refresh_waits:
		_apply_waits = false
		apply()
		return
	if _refresh_waits:
		var q: Dictionary = mods.poll()
		if String(q["state"]) != "running":
			refresh()
		return
	if _plan_state == "none":
		if _need_folder() or _enabled_count() == 0:
			plan = {}
			_plan_state = "idle"
			_rebuild_detail()
			return
		_plan_wait -= delta
		if _plan_wait <= 0.0 and mods.start_plan():
			_job = "plan"
			_job_started_ms = Time.get_ticks_msec()
			_plan_cancelled = false
			_cancelling = false
			_plan_state = "running"
			_clear_progress()
			_render_footer()


func _show_progress(p: Dictionary) -> void:
	if _job == "plan":
		_strip.visible = Time.get_ticks_msec() - _job_started_ms > 800
	else:
		_strip.visible = true
	if not _strip.visible:
		return
	var step := String(p["step"])
	if step == "":
		step = "Working"
	if not _cancelling:
		_step_label.text = step
	# The second line: what the engine says about bytes or time, and how long the job has run.
	var detail := String(p.get("detail", ""))
	var elapsed := int(p.get("elapsed_ms", 0))
	if elapsed >= 3000:
		var secs := elapsed / 1000
		var clock := "%d:%02d" % [secs / 60, secs % 60]
		detail = ("%s  |  %s elapsed" % [detail, clock]) if detail != "" else ("%s elapsed" % clock)
	_detail_label.text = detail
	var fraction := float(p.get("fraction", -1.0))
	if fraction < 0.0:
		_marquee = fmod(_marquee + 0.02, 1.0)
		_set_marquee(_marquee)
	else:
		UI.set_meter(_meter, fraction)


## The bar for a job that cannot count yet: a block that sweeps along it.
func _set_marquee(at: float) -> void:
	var fill := _meter.get_node("Fill") as ColorRect
	var left := at * 0.8
	fill.anchor_left = left
	fill.anchor_right = left + 0.2


# A job ended: take its result.
func _finish_job(p: Dictionary) -> void:
	var kind := _job
	_job = ""
	var state := String(p["state"])
	var result: Dictionary = p["result"] if p["result"] is Dictionary else {}
	match kind:
		"refresh", "folder":
			if state == "done":
				model = result
				_plan_state = "none"
				_plan_wait = 0.0
				_say("")
			elif state == "cancelled":
				_say(String(p["message"]))
			else:
				_say(String(p["message"]), true)
			state_changed.emit()
		"plan":
			if state == "done" and _plan_state == "running":
				plan = result
				_plan_state = "fresh"
			elif _plan_state == "running":
				plan = {}
				_plan_state = "fresh"
				_plan_cancelled = state == "cancelled"
				_say(String(p["message"]), state != "cancelled")
			# Only the conflicts and the footer change: the list keeps its keyboard focus.
			_tab_conflicts.text = "Conflicts (%d)" % int(plan.get("conflict_count", 0)) if not plan.is_empty() else "Conflicts"
			_rebuild_detail()
			_render_footer()
			return
		"apply":
			_finish_apply(state, p, result)
	_busy_changed(false)
	_render()


func _finish_apply(state: String, p: Dictionary, result: Dictionary) -> void:
	_last_apply_ok = state == "done"
	match state:
		"done":
			plan = result
			_plan_state = "fresh"
			# Which BC7 encoder the build chose (ADR-0004 section 39), for the log.
			if result.get("encoder") != null:
				print("mods: ", result["encoder"])
			var notes: Array = p["notes"]
			var line := "Applied."
			if int(result.get("conflict_count", 0)) > 0:
				line += " %d conflicts." % int(result["conflict_count"])
			if not notes.is_empty():
				line += " " + " ".join(PackedStringArray(notes))
			model = mods.status()
			_say(line)
		"cancelled":
			_say(String(p["message"]))
			model = mods.status()
		_:
			if not result.is_empty():
				plan = result
				_plan_state = "fresh"
				_tab = "conflicts"
				_tab_mod.set_pressed_no_signal(false)
				_tab_conflicts.set_pressed_no_signal(true)
			_say(String(p["message"]), true)
			model = mods.status()
	state_changed.emit()


# ---- what the smoke looks at ----

func names() -> PackedStringArray:
	var out := PackedStringArray()
	for m in _mod_rows():
		out.append(String(m["name"]))
	return out


func is_enabled(mod_name: String) -> bool:
	return bool(_row_of(mod_name).get("enabled", false))


func badges_of(mod_name: String) -> PackedStringArray:
	var out := PackedStringArray()
	for b in _row_of(mod_name).get("badges", []):
		out.append(String(b["badge"]))
	return out


func options_of(mod_name: String) -> Array:
	return _row_of(mod_name).get("options", [])


func picker_step_visible() -> bool:
	return _picker_step != null and _picker_step.visible


func folder_text() -> String:
	return _folder_label.text if _folder_label != null else ""


func status_text() -> String:
	return _status_chip.text if _status_chip != null else ""


func apply_needed() -> bool:
	return bool(model.get("stale", false))


func conflict_count() -> int:
	return int(plan.get("conflict_count", 0))


func progress_text() -> String:
	return _step_label.text if _step_label != null else ""


## Switches "Play with mods" as a click on its box would.
func set_play_with_mods(on: bool) -> void:
	_play_check.button_pressed = on


## What the folder dialog was made with (empty before it was first needed).
func folder_dialog_info() -> Dictionary:
	if _dialog == null:
		return {}
	return {"dir_mode": _dialog.file_mode == FileDialog.FILE_MODE_OPEN_DIR, "filesystem": _dialog.access == FileDialog.ACCESS_FILESYSTEM, "native": _dialog.use_native_dialog}


func apply_enabled() -> bool:
	return _apply_button != null and not _apply_button.disabled


func message_text() -> String:
	return message_label.text if message_label != null else ""


## The row of `mod_name`, for the smoke to press its parts.
func row_node(mod_name: String) -> Control:
	return _rows.get(mod_name, null)


## True while the progress strip (step line, bar, Cancel) is showing.
func strip_visible() -> bool:
	return _strip != null and _strip.visible


func detail_text() -> String:
	return _detail_label.text if _detail_label != null else ""


## The bar's fill, 0 to 1 (a sweeping block reads as its width, 0.2).
func meter_fill() -> float:
	var fill := _meter.get_node("Fill") as ColorRect
	return fill.anchor_right - fill.anchor_left


## The text shown in place of an empty list ("" when there are rows).
func empty_text() -> String:
	var label := find_child("EmptyFolder", true, false) as Label
	return label.text if label != null else ""


func cancel_visible() -> bool:
	return _strip != null and _strip.visible and _cancel_button.visible


## The job the page is running or waiting on ("refresh", "folder", "apply", "plan" or "").
func job() -> String:
	return _job
