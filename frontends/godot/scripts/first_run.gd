# SPDX-License-Identifier: GPL-3.0-or-later
#
# The first-run setup screen (ADR-0061, specs/installer.md section 4): finds the player's games,
# waits while the player installs the community patches into them (amendment 8) and then builds
# the caches once. Presentation only: every call goes to a CotoroidSetup (discovery, checks, the
# stored install, the patches in each folder and the cache build jobs). A stand-in with the same
# calls works for smokes. title.gd opens it before anything else, and only
# when `CotoroidSetup.needs_setup()` is true: never in a developer checkout with its own
# config/local.paths.toml; a fresh clone without one is set up like an installed copy.
#
# Steps, in order (each a page of one workspace; `step` names the current one):
#   welcome  what Cotoroid needs, the requirements, where files go
#   find     the installs found (edition, language, K1CP; the suggested one marked) or a folder
#   k2       (KotOR II, experimental) a tick turns it on (`set_k2_enabled()`, ADR-0064 amendment 13);
#            then it finds and stores a KotOR II install; a partly patched install is refused, not
#            stored; the space step builds its cache after KotOR I's. Off, it goes on without it
#   patches  each chosen game's community patches (K1CP; TSLRCM, then K2CP) installed or not, the
#            mod's page, the game folder with Copy, "I have installed it"; the folders are looked at
#            again every few seconds and on focus; "Continue without" is allowed
#   mods     the community patches and mods in the override folder: how many files are in use (named
#            as the installed patches' and the player's own mods) and how many skipped, the skipped
#            ones broken down on request (no option to ignore them); left out when the folder is empty
#   saves    the original game's saves (name, area, time played; unreadable ones with the reason),
#            all or the ticked ones imported as Cotoroid saves on a job; the originals are only
#            read; left out when no save was found
#   space    the cache estimate against the free space, then the build with progress and Cancel
#   graphics the preset picked from the graphics card (gpu_preset.gd), changeable, stored in Settings
#   done     a summary, the "Keep Cotoroid up to date automatically" tick (on by default; the `updates/auto`
#            setting) and the way on to the main menu (signal `finished`)
# The game folder is never written (ADR-0061 amendment 3).
#
# Adding KotOR II later (ADR-0064 amendment 12): `add_k2_with(setup)` opens the same screen on
# KotOR II alone, from the Game files page or the title's "KotOR II found" card. Its steps are
# k2 (Cancel leaves, nothing stored), patches (KotOR II's only), space (KotOR II's estimate and
# build) and added (how to play it: Switch game on the main menu); KotOR I is not touched.
#
# Test hooks (smoke/first_run.gd): `open_url` replaces OS.shell_open, `copy_text` the clipboard,
# `store_preset` replaces the settings write, `store_updates` replaces the `updates/auto` write,
# `updates_auto()`, `set_updates_auto(on)`, `gpu_info` replaces the detected card, `current_step()`,
# `set_k2(on)`, `candidate_count()`, `choose_candidate(i)`, `advance()`, `refresh_patches()`, `busy()`, `save_count()`,
# `select_save(path, on)`, `selected_saves()`, `import_selected()`, `importable_saves()`,
# `import_all()`, `show_mods_detail()`, `chosen_preset()`, `set_preset(p)`.
extends Control

const UI := preload("res://scripts/ui_kit.gd")
const GPU_PRESET := preload("res://scripts/gpu_preset.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
## The preset names shown, in order.
const PRESET_NAMES := [["low", "Low"], ["medium", "Medium"], ["high", "High"], ["ultra", "Ultra"]]
## Most failed-import lines shown.
const IMPORT_LINES := 8

## The game folders are looked at again this often (seconds) while the Patches page shows.
const PATCH_LOOK := 3.0
## The card's width in units.
const CARD_WIDTH := 38.0
## The list of installs is this tall in units, then scrolls.
const LIST_HEIGHT := 9.0
## The list of original saves is this tall in units, then scrolls.
const SAVES_HEIGHT := 16.0

## The setup is finished (or the player left it): the title goes on to the menu.
signal finished

var setup: Object = null
var mods: Object = null
var step := ""
## Opens a mod's page; the smokes replace it.
var open_url: Callable = func(url: String) -> void: OS.shell_open(url)
## Copies text to the clipboard; the smokes replace it.
var copy_text: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)

## Ends Cotoroid (the Quit button, once confirmed); the smokes replace it. A job that still runs is
## stopped and waited for when the setup object goes away.
var quit_app: Callable = func() -> void: get_tree().quit()

## The "Quit Cotoroid?" question while it shows, and what had the focus or asked for it last.
var _quit_modal: Control = null
var _focus_back: Control = null
var _work: Dictionary = {}
var _body: VBoxContainer
var _card_body: VBoxContainer
var _scroll_list: VBoxContainer
var _message: Label
var _job := ""
var _job_label := ""
var _strip: VBoxContainer
var _step_label: Label
var _detail_label: Label
var _meter: Control
var _cancel_button: Button
var _folder_dialog: FileDialog
var _download_dialog: FileDialog
var _candidates: Array = []
var _suggested := -1
var _note := ""
var _note_colour := UI.DIM
## The Patches page's model (`setup_patches()`), its text to see a change, and the time since the
## folders were last looked at.
var _patches: Dictionary = {}
var _patches_key := ""
var _patch_clock := 0.0
## KotOR I's game data was built in this run of the screen.
var _k1_built := false
var _build_failed := ""
var _space: Dictionary = {}
var _clock := 0.0
## Writes the chosen graphics preset (Settings, then put to work); the smokes replace it.
var store_preset: Callable = func(preset: String) -> void:
	SETTINGS.set_value(GRAPHICS.PRESET, preset)
	SETTINGS.apply(null)
## The graphics card as gpu_preset.gd `detect()` reports it; empty = detect. The smokes set it.
var gpu_info: Dictionary = {}
## Writes the "keep Cotoroid up to date" choice (the `updates/auto` setting); the smokes replace it.
var store_updates: Callable = func(on: bool) -> void:
	SETTINGS.set_value(SETTINGS.UPDATES_AUTO, on)
var _updates_auto := true
var _updates_read := false
var _saves: Dictionary = {}
var _save_picks: Dictionary = {}
var _import_lines: Array = []
var _preset := ""
var _gpu_choice: Dictionary = {}
## The mods page shows the breakdown of the skipped files (the player asked for it).
var _mods_detail := false
## The override summary the mods page read (the Ready page repeats it).
var _override: Dictionary = {}
## The step on show was opened from the Ready page: its Continue goes back there.
var _return_to_done := false
## KotOR II (ADR-0064; searched for only while it is switched on): the scan's rows, the suggested one, a note,
## and whether the cache build of the chosen install has been started in this pass.
var _k2_candidates: Array = []
var _k2_suggested := -1
var _k2_note := ""
var _k2_note_colour := UI.DIM
var _k2_built := false
## The patch the download dialog is open for: its id and title.
var _download_patch: Array = ["k1cp", "K1CP"]
## True when the screen only adds KotOR II after the first run (`add_k2_with`).
var _adding_k2 := false
## Whether that pass built KotOR II's game data (the last page says what is left).
var _added_built := false


## Builds the screen for `setup_object` (a CotoroidSetup or a stand-in) and shows the welcome page.
## `mods_object` is kept for the callers; the first run no longer applies mods (ADR-0061 am. 8).
func setup_with(setup_object: Object, mods_object: Object = null) -> void:
	_build_screen(setup_object, mods_object, "Set up Cotoroid")
	_show_step("welcome")


## Builds the screen to add KotOR II after the first run (ADR-0064 amendment 12) and shows its step.
func add_k2_with(setup_object: Object) -> void:
	_adding_k2 = true
	_build_screen(setup_object, null, "Add KotOR II")
	_show_step("k2")


## Whether the screen only adds KotOR II.
func adding_k2() -> bool:
	return _adding_k2


func _build_screen(setup_object: Object, mods_object: Object, heading: String) -> void:
	setup = setup_object
	mods = mods_object
	name = "FirstRun"
	# It is in the tree already: the anchors alone would keep the empty size it has now.
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_STOP
	_work = UI.workspace(heading, Callable())
	_work["root"].name = "Workspace"
	add_child(_work["root"])
	_body = _work["body"]
	_message = _work["message"]
	# Adding KotOR II has its own ways back to the menu.
	if not _adding_k2:
		var quit := UI.button("Quit", ask_quit)
		quit.name = "quit_button"
		_work["top"].add_child(quit)


# Escape (B on a controller) asks to quit, and takes the question back.
func _unhandled_input(event: InputEvent) -> void:
	if _adding_k2 or _work.is_empty() or not event.is_action_pressed("ui_cancel"):
		return
	get_viewport().set_input_as_handled()
	if quitting():
		stay()
	else:
		ask_quit()


## Whether the question is on show.
func quitting() -> bool:
	return _quit_modal != null


## Asks before Cotoroid is closed; a running build or import goes on until the answer.
func ask_quit() -> void:
	if quitting():
		return
	var held := get_viewport().gui_get_focus_owner()
	if held != null and is_ancestor_of(held) and held.name != &"quit_button":
		_focus_back = held
	var made: Array = UI.modal(520.0)
	_quit_modal = made[0]
	_quit_modal.name = "QuitQuestion"
	var body: VBoxContainer = made[1]
	body.add_child(UI.text("Quit Cotoroid?", "title"))
	body.add_child(UI.rule())
	var words := UI.text(quit_text(_job, bool(setup.install().get("chosen", false)), _k1_built), "body", Color(0, 0, 0, 0), true)
	words.name = "Words"
	UI.min_size(words, 10.0)
	body.add_child(words)
	var row := HBoxContainer.new()
	UI.gap(row, 0.6)
	row.alignment = BoxContainer.ALIGNMENT_END
	var leave := UI.button("Quit", _quit)
	leave.name = "quit_confirm"
	row.add_child(leave)
	var on := UI.primary("Continue setup", stay)
	on.name = "quit_stay"
	row.add_child(on)
	body.add_child(row)
	add_child(_quit_modal)
	Callable(UI, "focus").bind(on).call_deferred()


## Takes the question back: the page under it as it is now.
func stay() -> void:
	if not quitting():
		return
	remove_child(_quit_modal)
	_quit_modal.queue_free()
	_quit_modal = null
	if is_instance_valid(_focus_back):
		_focus(_focus_back)


func _quit() -> void:
	if _job != "":
		setup.cancel()
	quit_app.call()


## What quitting now means: the running job, or how far the setup is.
static func quit_text(job: String, chosen: bool, built: bool) -> String:
	if job == "build":
		return "The build stops. Next time, the main menu offers to build the game data and continues where it stopped."
	if job == "import":
		return "The import stops. Saves already imported are kept."
	if built:
		return "Your game is ready to play the next time you open Cotoroid."
	if chosen:
		return "Your game folder is remembered. Next time, the main menu offers to build the game data. Your saved games and graphics are under Settings."
	return "Setup is not finished. It starts again the next time you open Cotoroid."


func current_step() -> String:
	return step


func candidate_count() -> int:
	return _candidates.size()


func busy() -> bool:
	return _job != ""


# ---- pages ----

# A fresh page: the workspace body cleared, one centred card with `heading` and `intro`. Returns the
# card's body.
func _page(heading: String, intro: String) -> VBoxContainer:
	UI.clear(_body)
	_strip = null
	_scroll_list = null
	var centre := CenterContainer.new()
	centre.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_body.add_child(centre)
	var made: Array = UI.card()
	UI.min_size(made[0], CARD_WIDTH)
	centre.add_child(made[0])
	_card_body = made[1]
	_card_body.add_child(UI.section(heading))
	if intro != "":
		_card_body.add_child(UI.text(intro, "body", Color(0, 0, 0, 0), true))
	_card_body.add_child(UI.rule())
	_message.text = ""
	return _card_body


func _show_step(next: String) -> void:
	step = next
	_note = ""
	match next:
		"welcome":
			_show_welcome()
		"find":
			_show_find()
		"patches":
			_show_patches()
		"k2":
			_show_k2()
		"mods":
			_show_mods()
		"saves":
			_show_saves()
		"space":
			_show_space()
		"graphics":
			_show_graphics()
		"done":
			_show_done()
		"added":
			_show_added()
	UI.key_hints(_work["hints"], [] if _adding_k2 else [[&"ui_cancel", "Quit"]])


func _buttons(primary_button: Button, others: Array = []) -> HBoxContainer:
	var row := HBoxContainer.new()
	UI.gap(row, 0.6)
	row.alignment = BoxContainer.ALIGNMENT_END
	for b in others:
		row.add_child(b)
	if primary_button != null:
		row.add_child(primary_button)
	_card_body.add_child(row)
	return row


func _focus(control: Control) -> void:
	_focus_back = control
	if quitting():
		return
	Callable(UI, "focus").bind(control).call_deferred()


func _say(text: String, colour := UI.DIM) -> void:
	var l := UI.text(text, "small", colour, true)
	UI.min_size(l, 10.0)
	_card_body.add_child(l)


# -- welcome --

func _show_welcome() -> void:
	_page("Welcome", "Cotoroid plays Star Wars: Knights of the Old Republic from your own copy. It reads your game and never changes it. First it needs to find that copy.")
	var req: Dictionary = setup.requirements()
	var ok := true
	var os_name := String(req.get("os", "windows" if bool(req.get("windows", true)) else "other"))
	var supported_os: bool = bool(req.get("supported_os", req.get("windows", true)))
	var bits64: bool = bool(req.get("bits64", true))
	var os_label := "Windows, 64-bit"
	if os_name == "linux":
		os_label = "Linux, 64-bit"
	elif os_name != "windows":
		os_label = "%s, 64-bit" % os_name.capitalize()
	_card_body.add_child(UI.text("This computer", "caption"))
	_card_body.add_child(_check_line(os_label, supported_os and bits64))
	var gpu := String(RenderingServer.get_video_adapter_name())
	if gpu == "":
		gpu = "no graphics adapter reported"
	_card_body.add_child(_check_line("Graphics: %s" % gpu, gpu != "no graphics adapter reported"))
	_card_body.add_child(UI.text("Where things go", "caption"))
	_say("Settings, caches, mods and logs: %s" % String(req.get("data_root", "")))
	_say("Your saves: %s" % String(req.get("saves_dir", "")))
	var note := String(req.get("identities_note", ""))
	if note != "":
		_say(note, UI.WARN)
	var go := UI.primary("Find my game", _show_step.bind("find"), not ok)
	go.name = "find_button"
	_buttons(go)
	_focus(go)


func _check_line(text: String, good: bool) -> Control:
	return UI.text(("OK   " if good else "!    ") + text, "body", UI.OK if good else UI.WARN, true)


# -- find --

func _show_find() -> void:
	_page("Find the game", "Looking for Knights of the Old Republic on Steam, GOG, the retail install and the usual folders.")
	var wait := UI.text("Looking...", "small", UI.CYAN)
	wait.name = "looking"
	_card_body.add_child(wait)
	# Draw one frame before the scan blocks.
	_scan_after_frame.call_deferred()


func _scan_after_frame() -> void:
	await get_tree().process_frame
	if step != "find" or not is_inside_tree():
		return
	var found: Dictionary = setup.scan()
	_candidates = found.get("candidates", [])
	_suggested = int(found.get("suggested", -1))
	_render_find()


func _render_find() -> void:
	_page("Find the game", "Pick the copy you want to play. Cotoroid reads it and never changes it.")
	if _candidates.is_empty():
		_say("No copy was found automatically. Choose the folder that holds chitin.key (or swkotor.exe).", UI.WARN)
	else:
		var scroll := ScrollContainer.new()
		scroll.name = "candidates"
		scroll.follow_focus = true
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		UI.min_size(scroll, 0.0, LIST_HEIGHT)
		_card_body.add_child(scroll)
		_scroll_list = VBoxContainer.new()
		_scroll_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.gap(_scroll_list, 0.4)
		scroll.add_child(_scroll_list)
		for i in _candidates.size():
			_scroll_list.add_child(_candidate_row(i))
	if _note != "":
		_say(_note, _note_colour)
	var back := UI.button("Back", _show_step.bind("welcome"))
	var rescan := UI.button("Search again", _show_step.bind("find"))
	var pick := UI.button("Choose folder...", _open_folder_dialog)
	pick.name = "choose_folder"
	_buttons(null, [back, rescan, pick])
	if not _candidates.is_empty():
		var at := maxi(_suggested, 0)
		_focus(_scroll_list.get_child(at).find_child("use_%d" % at, true, false))


func _candidate_row(i: int) -> Control:
	var c: Dictionary = _candidates[i]
	var row := UI.row_frame(i == _suggested)
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	row.add_child(line)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(words)
	var title := UI.text(String(c.get("path", "")), "body", Color(0, 0, 0, 0), true)
	words.add_child(title)
	words.add_child(UI.text(candidate_summary(c), "small", Color(0, 0, 0, 0), true))
	if i == _suggested:
		words.add_child(UI.text("Suggested", "caption", UI.GOLD))
	var check: Dictionary = c.get("check", {})
	var usable := bool(check.get("ok", false))
	var use := UI.primary("Use this" if usable else "Unusable", _use_candidate.bind(i), not usable)
	use.name = "use_%d" % i
	line.add_child(use)
	return row


## One line about a candidate: edition, language, K1CP, how it was found (the smokes read it).
static func candidate_summary(c: Dictionary) -> String:
	var parts: Array = []
	var id: Variant = c.get("identity")
	if id is Dictionary:
		var edition: Variant = id.get("edition")
		parts.append(String(edition) if edition != null else "Unknown edition")
		var lang: Variant = id.get("language")
		if lang != null:
			parts.append(String(lang))
		parts.append(k1cp_text(id.get("k1cp", {})))
	else:
		parts.append(String((c.get("check", {}) as Dictionary).get("error", "Not a usable install")))
	parts.append(String(c.get("found_by_text", "")))
	return " | ".join(parts)


static func k1cp_text(k: Dictionary) -> String:
	match String(k.get("state", "missing")):
		"found":
			var text := "K1CP %s" % String(k.get("version", ""))
			if k.get("hotfix") != null:
				text += " + hotfix %s" % String(k["hotfix"])
			return text
		"unknown_version":
			return "K1CP (unknown version)"
	return "no K1CP"


func choose_candidate(i: int) -> void:
	_use_candidate(i)


func _use_candidate(i: int) -> void:
	var c: Dictionary = _candidates[i]
	_k1_built = false
	var made: Dictionary = setup.choose(String(c["path"]))
	if made.has("error"):
		_note = String(made["error"])
		_note_colour = UI.ERROR
		_render_find()
		return
	_return_to_done = false
	_show_step("k2")


func _open_folder_dialog() -> void:
	if _folder_dialog == null:
		_folder_dialog = FileDialog.new()
		_folder_dialog.name = "FolderDialog"
		_folder_dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
		_folder_dialog.access = FileDialog.ACCESS_FILESYSTEM
		_folder_dialog.use_native_dialog = true
		_folder_dialog.title = "Choose the Knights of the Old Republic folder"
		_folder_dialog.dir_selected.connect(_folder_picked)
		add_child(_folder_dialog)
	_folder_dialog.title = "Choose the Knights of the Old Republic II folder" if step == "k2" else "Choose the Knights of the Old Republic folder"
	# A pad cannot use the system dialog: the in-game one is a list and buttons the D-pad moves through.
	_folder_dialog.use_native_dialog = not PadInput.is_pad()
	_folder_dialog.popup_centered_ratio(0.6)
	if PadInput.is_pad():
		PadKeyboard.focus_dialog.call_deferred(_folder_dialog)


func _folder_picked(path: String) -> void:
	if step == "k2":
		pick_folder_k2(path)
	else:
		pick_folder(path)


## A folder the player picked (the game folder or any folder inside it).
func pick_folder(path: String) -> void:
	var row: Dictionary = setup.pick_folder(path)
	if row.has("error"):
		_note = String(row["error"])
		_note_colour = UI.ERROR
		_render_find()
		return
	var found := false
	var case_insensitive := OS.get_name() == "Windows"
	for i in _candidates.size():
		var a := String(_candidates[i].get("path", ""))
		var b := String(row.get("path", ""))
		if (a.to_lower() == b.to_lower()) if case_insensitive else (a == b):
			_suggested = i
			found = true
	if not found:
		_candidates.append(row)
		_suggested = _candidates.size() - 1
	_note = "Using %s." % String(row.get("path", path))
	_note_colour = UI.OK
	_render_find()


# -- KotOR II (ADR-0064; experimental, so off until the player turns it on, here or in Settings) --

func _k2_on() -> bool:
	return setup != null and setup.has_method("k2_enabled") and bool(setup.k2_enabled())


# The KotOR II switch as CotoroidSetup `k2_setting()` answers it ({} from a stand-in without one).
func _k2_setting() -> Dictionary:
	return setup.k2_setting() if setup != null and setup.has_method("k2_setting") else {}


# Whether the step has something to offer: KotOR II is on, or can be turned on.
func _k2_offered() -> bool:
	return _k2_on() or bool(_k2_setting().get("can_change", false))


## Turns KotOR II on or off and shows the step again: on, it searches at once.
func set_k2(on: bool) -> void:
	var made: Dictionary = setup.set_k2_enabled(on)
	_k2_note = String(made.get("error", ""))
	_k2_note_colour = UI.ERROR
	# Not while the tick box is still handling the click that got here.
	_show_step.bind("k2").call_deferred()


# The tick that turns KotOR II on (not while adding it: it is on then).
func _add_k2_tick() -> CheckBox:
	var state := _k2_setting()
	if _adding_k2 or state.is_empty():
		return null
	var tick := CheckBox.new()
	tick.name = "k2_enabled"
	tick.text = "Turn on KotOR II"
	tick.button_pressed = bool(state.get("on", false))
	tick.disabled = not bool(state.get("can_change", false))
	tick.toggled.connect(set_k2)
	_card_body.add_child(tick)
	if tick.disabled:
		_say(String(state.get("why", "")))
	return tick


# The step while KotOR II is off: what it is, the tick, and on without it.
func _render_k2_off() -> void:
	_page("KotOR II (experimental)", "Optional. Cotoroid can also play Knights of the Old Republic II - The Sith Lords, if you own it. It is less tested than KotOR I: expect bugs.")
	var tick := _add_k2_tick()
	_say("You can change this later in Settings, under Game files.")
	if _k2_note != "":
		_say(_k2_note, _k2_note_colour)
	var back := UI.button("Back", _show_step.bind("find"))
	back.name = "k2_back"
	var go := UI.primary("Continue", _leave_k2)
	go.name = "k2_continue"
	_buttons(go, [back])
	_focus(tick if tick != null and _k2_note != "" else go)


# On from the step; opened from the Ready page with nothing to set up, back there.
func _leave_k2() -> void:
	if _return_to_done and not _k2_chosen():
		_show_step("done")
	else:
		_show_step("patches")


func _k2_chosen() -> bool:
	return _k2_on() and bool(setup.install_k2().get("chosen", false))


# Optional: find KotOR II beside KotOR I. Off, the page only offers to turn it on; it is left out
# when it is off and cannot be turned on here.
func _show_k2() -> void:
	step = "k2"
	if not _k2_offered():
		_show_patches()
		return
	if not _k2_on():
		_render_k2_off()
		return
	_page("KotOR II", "Looking for Knights of the Old Republic II - The Sith Lords on Steam, GOG, the retail install and the usual folders.")
	var wait := UI.text("Looking...", "small", UI.CYAN)
	wait.name = "looking"
	_card_body.add_child(wait)
	_scan_k2_after_frame.call_deferred()


func _scan_k2_after_frame() -> void:
	await get_tree().process_frame
	if step != "k2" or not is_inside_tree():
		return
	var found: Dictionary = setup.scan_k2()
	if found.has("error"):
		_k2_candidates = []
		_k2_suggested = -1
		_k2_note = String(found["error"])
		_k2_note_colour = UI.ERROR
	else:
		_k2_candidates = found.get("candidates", [])
		_k2_suggested = int(found.get("suggested", -1))
	_render_k2()


func _render_k2() -> void:
	var intro := "Pick the copy you want to play. Cotoroid reads it and never changes it; the next page helps you install TSLRCM and K2CP. KotOR I stays as it is." if _adding_k2 else "Optional. Pick the copy you want to play. Cotoroid reads it and never changes it; the next page helps you install TSLRCM and K2CP."
	_page("KotOR II" if _adding_k2 else "KotOR II (experimental)", intro)
	var tick := _add_k2_tick()
	var stored: Dictionary = setup.install_k2()
	if bool(stored.get("chosen", false)):
		_card_body.add_child(UI.list_row("Chosen", String(stored.get("root", "")), String(stored.get("profile", ""))))
	if _k2_candidates.is_empty():
		_say("No copy was found automatically. Choose the folder that holds swkotor2.exe%s." % ("" if _adding_k2 else ", or skip KotOR II"), UI.WARN)
	else:
		var scroll := ScrollContainer.new()
		scroll.name = "k2_candidates"
		scroll.follow_focus = true
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		UI.min_size(scroll, 0.0, LIST_HEIGHT)
		_card_body.add_child(scroll)
		_scroll_list = VBoxContainer.new()
		_scroll_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.gap(_scroll_list, 0.4)
		scroll.add_child(_scroll_list)
		for i in _k2_candidates.size():
			_scroll_list.add_child(_k2_row(i))
	if _k2_note != "":
		_say(_k2_note, _k2_note_colour)
	# Adding it later, Cancel leaves the screen; nothing is stored until a copy is chosen.
	var back := UI.button("Cancel", _finish) if _adding_k2 else UI.button("Back", _show_step.bind("find"))
	back.name = "k2_back"
	var rescan := UI.button("Search again", _show_step.bind("k2"))
	var pick := UI.button("Choose folder...", _open_folder_dialog)
	pick.name = "choose_folder"
	var chosen := bool(stored.get("chosen", false))
	var go_label := "Continue" if chosen or _adding_k2 else "Skip KotOR II"
	var go := UI.primary(go_label, _leave_k2, _adding_k2 and not chosen)
	go.name = "k2_continue"
	_buttons(go, [back, rescan, pick])
	var use: Control = null
	if _k2_suggested >= 0 and _k2_suggested < _k2_candidates.size():
		use = _scroll_list.get_child(_k2_suggested).find_child("use_k2_%d" % _k2_suggested, true, false)
	_focus(use if use != null and not (use as Button).disabled else (pick if tick == null else tick))


func _k2_row(i: int) -> Control:
	var c: Dictionary = _k2_candidates[i]
	var row := UI.row_frame(i == _k2_suggested)
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	row.add_child(line)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(words)
	words.add_child(UI.text(String(c.get("path", "")), "body", Color(0, 0, 0, 0), true))
	words.add_child(UI.text(k2_summary(c), "small", Color(0, 0, 0, 0), true))
	var problem: Variant = c.get("patch_problem")
	if problem != null:
		words.add_child(UI.text(String(problem), "small", UI.WARN, true))
	elif i == _k2_suggested:
		words.add_child(UI.text("Suggested", "caption", UI.GOLD))
	var usable := bool((c.get("check", {}) as Dictionary).get("ok", false)) and problem == null
	var use := UI.primary("Use this" if usable else "Unusable", choose_k2_candidate.bind(i), not usable)
	use.name = "use_k2_%d" % i
	line.add_child(use)
	return row


## One line about a KotOR II candidate: edition, language, patches, how it was found.
static func k2_summary(c: Dictionary) -> String:
	var parts: Array = []
	var id: Variant = c.get("identity")
	if id is Dictionary:
		var edition: Variant = id.get("edition")
		parts.append(String(edition) if edition != null else "Unknown edition")
		var lang: Variant = id.get("language")
		if lang != null:
			parts.append(String(lang))
		if c.get("patches") != null:
			parts.append(String(c["patches"]))
	else:
		parts.append(String((c.get("check", {}) as Dictionary).get("error", "Not a usable install")))
	parts.append(String(c.get("found_by_text", "")))
	return " | ".join(parts)


## Chooses the KotOR II candidate `i` (the smokes call it too). A partly patched install is refused
## with the patch problem; nothing is stored then.
func choose_k2_candidate(i: int) -> void:
	var made: Dictionary = setup.choose_k2(String(_k2_candidates[i]["path"]))
	if made.has("error"):
		_k2_note = String(made["error"])
		_k2_note_colour = UI.ERROR
		_render_k2()
		return
	_k2_note = ""
	_k2_built = false
	_show_step("patches")


## A folder picked for KotOR II.
func pick_folder_k2(path: String) -> void:
	var row: Dictionary = setup.pick_folder_k2(path)
	if row.has("error"):
		_k2_note = String(row["error"])
		_k2_note_colour = UI.ERROR
		_render_k2()
		return
	var at := -1
	for i in _k2_candidates.size():
		if String(_k2_candidates[i].get("path", "")).to_lower() == String(row.get("path", "")).to_lower():
			at = i
	if at < 0:
		_k2_candidates.append(row)
		at = _k2_candidates.size() - 1
	_k2_suggested = at
	_k2_note = "Using %s." % String(row.get("path", path))
	_k2_note_colour = UI.OK
	_render_k2()


func k2_candidate_count() -> int:
	return _k2_candidates.size()


func _start_k2_build() -> void:
	if not setup.start_build_k2():
		_build_failed = "Cannot start the KotOR II build: %s" % String(setup.last_error())
		_show_space()
		return
	_start_job("build", "Building the KotOR II game data", "The same conversion for KotOR II. You can cancel; building again continues where it stopped.", true)


# -- the community patches (ADR-0061 amendment 8) --

# One page for both games, before anything is read from their folders: each recommended patch as
# installed or missing, the mod's page, the game folder to give its installer, and "I have installed
# it". The folders are looked at again every PATCH_LOOK seconds and when the window gets the focus
# back, so a finished installer is noticed without a click. Where a row says `add` (K1CP and K2CP
# on Linux, whose installers are Windows programs; ADR-0061 amendments 11 and 12) the player picks the
# download instead and Cotoroid applies it to its own copy, before the one build. TSLRCM's installer
# runs under Wine there (`wine`): the page says so, and Copy gives the folder as Wine names it.
func _show_patches() -> void:
	step = "patches"
	_note = ""
	_patch_clock = 0.0
	_patches = _read_patches()
	_patches_key = JSON.stringify(_patches)
	_render_patches()


# The Patches model: every chosen game's, or KotOR II's alone while adding it.
func _read_patches() -> Dictionary:
	if _adding_k2:
		return setup.setup_patches_for("k2")
	return setup.setup_patches()


## Looks at the game folders again; the page is drawn again only when something changed.
func refresh_patches() -> void:
	if step != "patches" or _job != "":
		return
	_patch_clock = 0.0
	var now: Dictionary = _read_patches()
	var key := JSON.stringify(now)
	if key == _patches_key:
		return
	_patches = now
	_patches_key = key
	_render_patches()


func _render_patches() -> void:
	var ready := patches_ready_text(_patches)
	_page("Community patches", patches_intro(_patches))
	if ready != "":
		var all_in := UI.text(ready, "value", UI.OK, true)
		all_in.name = "patches_ready"
		_card_body.add_child(all_in)
	var back := UI.button("Back", _show_step.bind("k2" if _k2_offered() else "find"))
	if _patches.has("error"):
		_say(String(_patches["error"]), UI.ERROR)
		var on := UI.primary("Continue", _leave_patches)
		on.name = "continue_button"
		_buttons(on, [back])
		_focus(on)
		return
	for g in _patches.get("games", []):
		_card_body.add_child(UI.text(String(g.get("title", "")), "caption"))
		_card_body.add_child(_patch_folder_row(g))
		if g.get("problem") != null:
			_say(String(g["problem"]), UI.ERROR)
		for p in g.get("patches", []):
			_card_body.add_child(_patch_row(p))
	var missing := int(_patches.get("missing", 0))
	var blocked := bool(_patches.get("blocked", false))
	var by_hand := patches_by_hand(_patches)
	if _note != "":
		_say(_note, _note_colour)
	if missing > 0:
		if missing > by_hand:
			_say(downloads_text(_patches))
		if by_hand > 0 and patches_under_wine(_patches):
			_say("TSLRCM: choose \"Get TSLRCM\" and download its installer from the page that opens. It is a Windows program: run it with Wine or Protontricks. When it asks where to install, paste the KotOR II folder shown; \"Copy KotOR path\" copies it the way Windows programs write it. Cotoroid notices it by itself; \"I have installed it\" looks at once. A copy from the Steam Workshop is not used.")
		elif by_hand > 0:
			_say("%s, download it and run its installer on the folder shown. Cotoroid notices it by itself; \"I have installed it\" looks at once." % ("For the others, choose \"Get\" beside the patch" if missing > by_hand else "Choose \"Get\" beside a patch"))
		_say("You can go on without %s. Installing %s later means preparing the game data again." % (["it", "it"] if missing == 1 else ["them", "one"]), UI.WARN)
	if blocked:
		_say("Run the patch's installer again on that folder to fix it, then Cotoroid goes on.", UI.WARN)
	var others: Array = [back]
	if by_hand > 0 or blocked:
		var look := UI.button("I have installed it", refresh_patches_now)
		look.name = "installed_button"
		others.append(look)
	var label := "Continue" if missing == 0 else ("Continue without it" if missing == 1 else "Continue without them")
	var go := UI.primary(label, _leave_patches, blocked)
	go.name = "continue_button"
	_buttons(go, others)
	_focus(go if not blocked else others.back())


## "I have installed it": looks again at once and always draws the page, so the press shows.
func refresh_patches_now() -> void:
	_note = ""
	_patches_key = ""
	refresh_patches()


## The page's big line when every patch is in and no folder has a problem: "K1CP is installed" or
## "K1CP, TSLRCM and K2CP are installed"; "" while something is left to do.
static func patches_ready_text(patches: Dictionary) -> String:
	if patches.has("error") or int(patches.get("missing", 0)) > 0 or bool(patches.get("blocked", false)):
		return ""
	var titles := PackedStringArray()
	for g in patches.get("games", []):
		for p in g.get("patches", []):
			titles.append(String(p.get("title", "")))
	if titles.is_empty():
		return ""
	if titles.size() == 1:
		return "%s is installed" % titles[0]
	return "%s and %s are installed" % [", ".join(titles.slice(0, -1)), titles[-1]]


## The page's introduction: nothing to do, a folder to repair, or the missing patches to install.
static func patches_intro(patches: Dictionary) -> String:
	if patches_ready_text(patches) != "":
		if patches_by_cotoroid(patches):
			return "Cotoroid is made to be played with the community patches, and they are in. There is nothing left to do: choose Continue."
		return "Cotoroid is made to be played with the community patches, and your game already has them. You have nothing to install: choose Continue."
	var about := "Cotoroid is made to be played with the community patches. Each one is installed with its own installer into your game folder, so the original game gets it too."
	var missing := int(patches.get("missing", 0))
	if missing > patches_by_hand(patches):
		about = "Cotoroid is made to be played with the community patches."
	if missing == 0:
		return about
	var which := "the missing one" if missing == 1 else "the missing ones"
	return "%s Install %s now, before Cotoroid prepares its game data: installing one later means preparing that again." % [about, which]


## How to add the missing patches Cotoroid applies itself: "K1CP: choose "Get K1CP" ...".
static func downloads_text(patches: Dictionary) -> String:
	var titles := PackedStringArray()
	var waiting := false
	for g in patches.get("games", []):
		for p in g.get("patches", []):
			if bool(p.get("by_download", p.get("add", false))) and not patch_is_in(p):
				titles.append(String(p.get("title", "")))
				waiting = waiting or String(p.get("state", "")) == "waiting"
	var one := titles.size() == 1
	var text := "%s: choose %s and download it from the page that opens, then choose \"Add the download\" and pick the file. If its page lists a hotfix, pick both files together. Cotoroid applies it to its own copy and leaves your game folder as it is." % [" and ".join(titles), "\"Get %s\"" % titles[0] if one else "\"Get\" beside each"]
	return text + (" K2CP can be added once TSLRCM is in." if waiting else "")


## Whether the patches' own installers run under Wine here (Linux).
static func patches_under_wine(patches: Dictionary) -> bool:
	return patches.get("games", []).any(func(g: Dictionary) -> bool: return bool(g.get("wine", false)))


## How many missing patches the player installs with the patch's own installer (the others Cotoroid
## applies from their download, ADR-0061 amendments 11 and 12).
static func patches_by_hand(patches: Dictionary) -> int:
	var n := 0
	for g in patches.get("games", []):
		for p in g.get("patches", []):
			if not patch_is_in(p) and not bool(p.get("by_download", p.get("add", false))):
				n += 1
	return n


## Whether Cotoroid applied one of the patches itself.
static func patches_by_cotoroid(patches: Dictionary) -> bool:
	for g in patches.get("games", []):
		for p in g.get("patches", []):
			if bool(p.get("by_cotoroid", false)):
				return true
	return false


# The folder with its Copy button; the button only where a patch installer still needs the folder.
func _patch_folder_row(g: Dictionary) -> Control:
	var row := UI.row_frame(false)
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	row.add_child(line)
	var words := UI.text(String(g.get("root", "")), "small", Color(0, 0, 0, 0), true)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(words)
	var to_do: bool = g.get("problem") != null
	for p in g.get("patches", []):
		to_do = to_do or not (patch_is_in(p) or bool(p.get("by_download", p.get("add", false))))
	if not to_do:
		return row
	var copy := UI.button("Copy KotOR path", _copy_folder.bind(String(g.get("installer_root", g.get("root", "")))))
	copy.name = "copy_folder_%s" % String(g.get("game", ""))
	line.add_child(copy)
	return row


func _copy_folder(root: String) -> void:
	copy_text.call(root)
	_message.text = "KotOR path copied. Paste it into the patch's installer."
	_message.add_theme_color_override("font_color", UI.OK)


func _patch_row(p: Dictionary) -> Control:
	var row := UI.row_frame(false)
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	row.add_child(line)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(words)
	var state := String(p.get("state", "missing"))
	words.add_child(UI.text("%s: %s" % [String(p.get("title", "")), patch_state_text(p)], "body", UI.OK if patch_is_in(p) else UI.WARN, true))
	words.add_child(UI.text(String(p.get("why", "")), "small", Color(0, 0, 0, 0), true))
	if state == "missing":
		var open := UI.button("Get %s" % String(p.get("title", "")), _open_patch_page.bind(String(p.get("url", ""))))
		open.name = "open_%s" % String(p.get("patch", ""))
		line.add_child(open)
		if bool(p.get("add", false)):
			var add := UI.button("Add the download", _open_download_dialog.bind(String(p.get("patch", "")), String(p.get("title", ""))))
			add.name = "add_%s" % String(p.get("patch", ""))
			line.add_child(add)
	return row


# Picks the download of `patch` (called `title`); a hotfix can be picked with it.
func _open_download_dialog(patch: String, title: String) -> void:
	_download_patch = [patch, title]
	if _download_dialog == null:
		_download_dialog = download_dialog()
		_download_dialog.files_selected.connect(add_download)
		add_child(_download_dialog)
	_download_dialog.title = "Choose the %s download" % title
	# A pad cannot use the system dialog (see _open_folder_dialog).
	_download_dialog.use_native_dialog = not PadInput.is_pad()
	_download_dialog.popup_centered_ratio(0.6)
	if PadInput.is_pad():
		PadKeyboard.focus_dialog.call_deferred(_download_dialog)


## The dialog that picks a patch's download (the main menu's patch page uses it too); the caller
## titles it.
static func download_dialog() -> FileDialog:
	var d := FileDialog.new()
	d.name = "DownloadDialog"
	d.file_mode = FileDialog.FILE_MODE_OPEN_FILES
	d.access = FileDialog.ACCESS_FILESYSTEM
	d.filters = PackedStringArray(["*.zip, *.7z, *.rar ; Archives"])
	var downloads := OS.get_system_dir(OS.SYSTEM_DIR_DOWNLOADS)
	if downloads != "":
		d.current_dir = downloads
	return d


## Applies the patch whose dialog was opened (K1CP before any was) from the files the player picked;
## the build that follows is for the patched game.
func add_download(files: PackedStringArray) -> void:
	if step != "patches" or _job != "":
		return
	_note = ""
	if not setup.add_patch(_download_patch[0], files):
		_note = "%s was not added: %s." % [_download_patch[1], String(setup.last_error())]
		_note_colour = UI.ERROR
		_render_patches()
		return
	_start_job("patch", "Applying %s" % _download_patch[1], "Cotoroid applies it to its own copy. Your game folder stays as it is.", true)


func _download_done(p: Dictionary) -> void:
	var state := String(p.get("state", ""))
	_show_patches()
	if state != "done":
		_note = String(p.get("message", "%s was not applied." % _download_patch[1]))
		_note_colour = UI.DIM if state == "cancelled" else UI.ERROR
		_render_patches()


## Whether a patch is in, at a version Cotoroid knows or not.
static func patch_is_in(p: Dictionary) -> bool:
	return String(p.get("state", "missing")) in ["installed", "unknown_version"]


## A patch row's state: "installed (1.8.6)", "applied by Cotoroid (1.10.0)", "not installed", "not installed (install TSLRCM first)".
static func patch_state_text(p: Dictionary) -> String:
	match String(p.get("state", "missing")):
		"installed":
			if bool(p.get("by_cotoroid", false)):
				return "applied by Cotoroid" if p.get("version") == null else "applied by Cotoroid (%s)" % String(p["version"])
			return "installed" if p.get("version") == null else "installed (%s)" % String(p["version"])
		"unknown_version":
			return "installed (a version Cotoroid does not know)"
		"waiting":
			return "not installed (install TSLRCM first)"
	return "not installed"


func _open_patch_page(url: String) -> void:
	if url != "":
		open_url.call(url)


func _leave_patches() -> void:
	if bool(_patches.get("blocked", false)):
		return
	# Adding KotOR II: its override files and saves are the Game files page's, once it is played.
	if _adding_k2:
		_show_step("space")
		return
	_go("mods")


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_FOCUS_IN and step == "patches":
		refresh_patches()


# -- mods already in the game folder --

# Skipped when the game folder holds no override files at all. Otherwise one line of what is in use,
# one of what is skipped, and the breakdown of the skipped files only when the player asks.
func _show_mods() -> void:
	step = "mods"
	var s: Dictionary = setup.override_summary()
	_override = s
	if s.has("error") or not bool(s.get("present", false)) or int(s.get("total", 0)) == 0:
		_go("saves")
		return
	_page("Patches and mods in your game folder", "Everything already in your game folder comes with you: Cotoroid uses it as the original game does. You have nothing to do here.")
	var used := int(s.get("used", 0))
	var read := UI.text(mods_in_use_text(used), "value", Color(0, 0, 0, 0), true)
	read.name = "read_count"
	_card_body.add_child(read)
	var source := UI.text(override_source_text(installed_patch_titles(_patches)), "small", UI.DIM, true)
	source.name = "read_source"
	_card_body.add_child(source)
	var unsupported := int(s.get("unsupported", 0))
	var nested := int(s.get("in_subfolders", 0))
	var skipped := unsupported + nested
	var others: Array = []
	if skipped > 0:
		_say("%d %s skipped." % [skipped, "file is" if skipped == 1 else "files are"], UI.WARN)
		if _mods_detail:
			if unsupported > 0:
				_card_body.add_child(UI.list_row("Types Cotoroid does not read", "", str(unsupported)))
			if nested > 0:
				_card_body.add_child(UI.list_row("In subfolders (not read)", "", str(nested)))
			_say("Settings, then Game files, lists each skipped file, with a report you can copy.")
		else:
			var why := UI.button("Show what was skipped", show_mods_detail)
			why.name = "skipped_detail"
			others.append(why)
	var go := UI.primary("Continue", _go.bind("saves"))
	go.name = "continue_button"
	_buttons(go, others)
	_focus(go)


## Opens the breakdown of the skipped override files.
func show_mods_detail() -> void:
	_mods_detail = true
	if step == "mods":
		_show_mods()


# -- the original game's saves --

# Skipped when no saved game was found (and nothing failed while looking).
func _show_saves() -> void:
	if _saves.is_empty():
		_saves = setup.original_saves()
	if not _saves.has("error") and (_saves.get("saves", []) as Array).is_empty():
		_go("space")
		return
	_page("Your saved games", "Cotoroid can bring over your saves from the original game. It only reads them: they stay where they are, and the copies go into Cotoroid's own saves.")
	var list: Array = _saves.get("saves", [])
	if _saves.has("error"):
		_say(String(_saves["error"]), UI.WARN)
	else:
		_card_body.add_child(UI.text(saves_summary(list), "small", UI.DIM, true))
		var scroll := ScrollContainer.new()
		scroll.name = "saves"
		scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
		scroll.follow_focus = true
		UI.min_size(scroll, 0.0, SAVES_HEIGHT)
		_card_body.add_child(scroll)
		_scroll_list = VBoxContainer.new()
		_scroll_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		UI.gap(_scroll_list, 0.3)
		scroll.add_child(_scroll_list)
		for s in list:
			_scroll_list.add_child(_save_row(s))
	for n in _saves.get("notes", []):
		_say(String(n))
	for line in _import_lines:
		_say(String(line[0]), line[1])
	if _note != "":
		_say(_note, _note_colour)
	# Nothing ticked: the main button imports every save that can be; ticked ones: just those.
	var count := selected_saves().size()
	var all := importable_saves().size()
	var go: Button
	var others: Array = []
	if count > 0:
		go = UI.primary("Import %d %s" % [count, "save" if count == 1 else "saves"], import_selected)
		go.name = "import_button"
		if all > count:
			var every := UI.button("Import all %d" % all, import_all)
			every.name = "import_all"
			others.append(every)
	elif all > 0:
		go = UI.primary("Import all %d %s" % [all, "save" if all == 1 else "saves"], import_all)
		go.name = "import_all"
	else:
		go = UI.primary("Continue", _leave_saves)
		go.name = "continue_button"
	if go.name != "continue_button":
		var skip := UI.button("Skip", _leave_saves)
		skip.name = "skip_saves"
		others.append(skip)
	_buttons(go, others)
	_focus(go)


func _leave_saves() -> void:
	_import_lines = []
	_go("space")


static func _importable(s: Dictionary) -> bool:
	return bool(s.get("readable", false)) and not bool(s.get("imported", false))


## "7 saves found: 5 can be imported, 1 already imported, 1 cannot be read." (the smokes read it)
static func saves_summary(list: Array) -> String:
	var ok := 0
	var done := 0
	var bad := 0
	for s in list:
		if not bool(s.get("readable", false)):
			bad += 1
		elif bool(s.get("imported", false)):
			done += 1
		else:
			ok += 1
	var parts: Array = ["%d can be imported" % ok]
	if done > 0:
		parts.append("%d already imported" % done)
	if bad > 0:
		parts.append("%d cannot be read" % bad)
	return "%d %s found: %s." % [list.size(), "save" if list.size() == 1 else "saves", ", ".join(parts)]


## "12 h 05 min", "40 min".
static func format_played(seconds: int) -> String:
	var minutes := seconds / 60
	if minutes < 60:
		return "%d min" % minutes
	return "%d h %02d min" % [minutes / 60, minutes % 60]


func _save_row(s: Dictionary) -> Control:
	var path := String(s.get("path", ""))
	var readable := bool(s.get("readable", false))
	var imported := bool(s.get("imported", false))
	var row := UI.row_frame(bool(_save_picks.get(path, false)))
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	row.add_child(line)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(words)
	words.add_child(UI.text(String(s.get("name", s.get("folder_name", ""))), "body", Color(0, 0, 0, 0), true))
	if readable:
		var area := String(s.get("area", ""))
		var detail := "%s | %s played" % [area if area != "" else String(s.get("module", "")), format_played(int(s.get("time_played_seconds", 0)))]
		words.add_child(UI.text(detail, "small", Color(0, 0, 0, 0), true))
		if imported:
			words.add_child(UI.text("Already imported as \"%s\"" % String(s.get("import_name", "")), "caption", UI.OK))
	else:
		words.add_child(UI.text("Cannot be read: %s" % String(s.get("reason", "")), "small", UI.WARN, true))
	if readable and not imported:
		var tick := CheckBox.new()
		tick.name = "pick_%s" % path.get_file().validate_node_name()
		tick.text = "Import"
		tick.button_pressed = bool(_save_picks.get(path, false))
		tick.toggled.connect(func(on: bool) -> void: select_save(path, on))
		line.add_child(tick)
	return row


func save_count() -> int:
	return (_saves.get("saves", []) as Array).size()


## Ticks or unticks the save at `path` (only one that can be imported) and redraws.
func select_save(path: String, on: bool) -> void:
	for s in _saves.get("saves", []):
		if String(s.get("path", "")) == path and _importable(s):
			_save_picks[path] = on
	if step == "saves" and _job == "":
		_show_saves()


func selected_saves() -> PackedStringArray:
	var out := PackedStringArray()
	for s in _saves.get("saves", []):
		var path := String(s.get("path", ""))
		if bool(_save_picks.get(path, false)) and _importable(s):
			out.append(path)
	return out


## Every listed save that can be imported (readable, not imported yet).
func importable_saves() -> PackedStringArray:
	var out := PackedStringArray()
	for s in _saves.get("saves", []):
		if _importable(s):
			out.append(String(s.get("path", "")))
	return out


## Imports every save that can be imported, on a job.
func import_all() -> void:
	_import(importable_saves())


## Imports the ticked saves on a job.
func import_selected() -> void:
	_import(selected_saves())


func _import(paths: PackedStringArray) -> void:
	if paths.is_empty() or _job != "":
		return
	_import_lines = []
	if not setup.start_import(paths):
		_note = "Cannot import: %s" % String(setup.last_error())
		_note_colour = UI.ERROR
		_show_saves()
		return
	_start_job("import", "Importing saves", "Reading each save and writing it as a Cotoroid save. The originals are not changed.", true)


func _import_done(p: Dictionary) -> void:
	var state := String(p.get("state", ""))
	var r: Variant = p.get("result")
	_import_lines = import_lines(state, String(p.get("message", "")), r if r is Dictionary else {})
	_save_picks = {}
	_saves = setup.original_saves()
	_show_saves()


## The lines shown after an import: a count, then each failure with its reason (capped).
static func import_lines(state: String, message: String, r: Dictionary) -> Array:
	var lines: Array = []
	var imported: Array = r.get("imported", [])
	var failed: Array = r.get("failed", [])
	if state == "failed":
		lines.append([message if message != "" else "The import failed.", UI.ERROR])
	elif state == "cancelled":
		lines.append(["Cancelled after %d imported." % imported.size(), UI.DIM])
	elif not imported.is_empty():
		lines.append(["Imported %d %s into Load Game." % [imported.size(), "save" if imported.size() == 1 else "saves"], UI.OK])
	var shown := 0
	for f in failed:
		if shown >= IMPORT_LINES:
			lines.append(["...and %d more could not be imported." % (failed.size() - shown), UI.WARN])
			break
		lines.append(["%s: %s" % [String(f.get("name", "")), String(f.get("reason", ""))], UI.WARN])
		shown += 1
	return lines


# -- space and the build --

func _show_space() -> void:
	_space = setup.space_k2() if _adding_k2 else setup.space()
	var heading := "Prepare KotOR II's game data" if _adding_k2 else "Prepare the game data"
	_page(heading, "Cotoroid converts the game's models, textures and sounds once, into its own folder. It can be stopped and resumed.")
	if _space.has("error"):
		_say(String(_space["error"]), UI.ERROR)
	else:
		var estimate := int(_space.get("estimate_bytes", 0))
		_card_body.add_child(UI.list_row("Needed (an estimate)", "", format_bytes(estimate)))
		if bool(_space.get("known", false)):
			var enough := bool(_space.get("enough", true))
			_card_body.add_child(UI.list_row("Free on that drive", "", format_bytes(int(_space.get("free_bytes", 0)))))
			if not enough:
				_say("There may not be enough room. Free some space, or go on and risk the build stopping.", UI.WARN)
		_say("Folder: %s" % String(_space.get("cache_root", "")))
	if _build_failed != "":
		_say(_build_failed, UI.ERROR)
	var build := UI.primary("Build now", _start_build)
	build.name = "build_button"
	var others: Array = []
	if _adding_k2 or _k1_built:
		# KotOR I can be played: KotOR II may wait, and the title asks for its build on the switch.
		var later := UI.button("Build later" if _adding_k2 else "Build KotOR II later", _show_step.bind("added" if _adding_k2 else "graphics"))
		later.name = "skip_build"
		others.append(later)
	else:
		# Without KotOR I's data nothing can be played, so there is no way past this page.
		_say("This has to be done once before you can play.")
		var back := UI.button("Back", _show_step.bind("patches"))
		back.name = "build_back"
		others.append(back)
	_buttons(build, others)
	_focus(build)


func _start_build() -> void:
	_build_failed = ""
	if _adding_k2:
		_k2_built = true
		_start_k2_build()
		return
	_k2_built = false
	if not setup.start_build():
		_build_failed = "Cannot start the build: %s" % String(setup.last_error())
		_show_space()
		return
	_start_job("build", "Building the game data", "This is the long step. You can cancel; building again continues where it stopped.", true)


## "1.5 GB", "320 MB".
static func format_bytes(n: int) -> String:
	if n >= 1 << 30:
		return "%.1f GB" % (float(n) / float(1 << 30))
	if n >= 1 << 20:
		return "%d MB" % int(round(float(n) / float(1 << 20)))
	return "%d KB" % maxi(1, int(round(float(n) / 1024.0)))


# -- graphics --

func _show_graphics() -> void:
	var info: Dictionary = gpu_info if not gpu_info.is_empty() else GPU_PRESET.detect()
	_gpu_choice = GPU_PRESET.choose(info)
	if _preset == "":
		_preset = String(_gpu_choice.get("preset", "high"))
	_page("Graphics", "A starting point picked from your graphics card. Settings, then Graphics, changes it or any single option later.")
	var adapter := String(info.get("adapter", ""))
	_card_body.add_child(UI.list_row("Graphics card", gpu_kind_text(String(info.get("type_name", "other"))), adapter if adapter != "" else "Not reported"))
	_say(String(_gpu_choice.get("why", "")))
	var row := HBoxContainer.new()
	row.name = "presets"
	UI.gap(row, 0.4)
	for p in PRESET_NAMES:
		var b := UI.tab(p[1], set_preset.bind(p[0]), p[0] == _preset)
		b.name = "preset_%s" % p[0]
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(b)
	_card_body.add_child(row)
	var recommended := String(_gpu_choice.get("preset", ""))
	var label := _preset_label(_preset)
	if _preset == recommended:
		_say("%s is recommended for this card." % label, UI.OK)
	else:
		_say("Recommended for this card: %s. %s may run slower or look plainer than it could." % [_preset_label(recommended), label], UI.WARN)
	var go := UI.primary("Use %s" % label, _use_preset)
	go.name = "use_preset"
	_buttons(go)
	_focus(go)


static func gpu_kind_text(type_name: String) -> String:
	match type_name:
		"integrated":
			return "built into the processor"
		"discrete":
			return "graphics card"
		"virtual":
			return "virtual adapter"
		"cpu":
			return "drawn by the processor"
	return ""


static func _preset_label(preset: String) -> String:
	for p in PRESET_NAMES:
		if p[0] == preset:
			return p[1]
	return preset


func chosen_preset() -> String:
	return _preset


func set_preset(preset: String) -> void:
	_preset = preset
	if step == "graphics":
		_show_graphics()


func _use_preset() -> void:
	store_preset.call(_preset)
	_show_step("done")


# -- done --

func _show_done() -> void:
	_return_to_done = false
	_page("Ready", "Cotoroid is set up. Select a line to go back to that step.")
	var i: Dictionary = setup.install()
	_card_body.add_child(_summary_row("Game", String(i.get("found_by_text", "")), String(i.get("edition", "")) if i.get("edition") != null else "Unknown edition", "find"))
	_card_body.add_child(_summary_row("Folder", "", String(i.get("root", "")), "find"))
	_card_body.add_child(_summary_row("Content", "", String(i.get("profile", "")), "patches"))
	if _k2_offered():
		var k2: Dictionary = setup.install_k2()
		var k2_line := "Not set up" if _k2_on() else "Off"
		if bool(k2.get("chosen", false)):
			k2_line = "%s (%s)" % [String(k2.get("root", "")), String(k2.get("profile", ""))]
		_card_body.add_child(_summary_row("KotOR II", "", k2_line, "k2"))
	if _override.is_empty():
		_override = setup.override_summary()
	var mods_line := mods_text(_override)
	_card_body.add_child(_summary_row("Patches and mods in your game folder", "", mods_line, "" if mods_line == "None" else "mods"))
	if _saves.is_empty():
		_saves = setup.original_saves()
	var saves_line := saves_text(_saves)
	_card_body.add_child(_summary_row("Saved games", "", saves_line, "" if saves_line == "None found" else "saves"))
	if _preset != "":
		_card_body.add_child(_summary_row("Graphics", "", _preset_label(_preset), "graphics"))
	if String(i.get("profile", "")) == "k1-vanilla":
		_say("K1CP is not installed. The main menu helps you install it later; the game data is prepared again then.", UI.WARN)
	if _k2_chosen() and not _k2_built:
		_say("KotOR II's game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you play.", UI.WARN)
	if not _updates_read:
		_updates_read = true
		_updates_auto = bool(SETTINGS.get_value(SETTINGS.UPDATES_AUTO))
	var keep := CheckBox.new()
	keep.name = "updates_auto"
	keep.text = "Keep Cotoroid up to date automatically"
	keep.tooltip_text = "Checks GitHub once a day at launch and downloads new versions in the background. Installing is always your choice from the main menu. You can change this in Settings."
	keep.button_pressed = _updates_auto
	keep.toggled.connect(set_updates_auto)
	_card_body.add_child(keep)
	_card_body.add_child(UI.text("Cotoroid goes online only for this, once a day, and never during play.", "small", UI.DIM, true))
	_say("Settings, then Game files, shows all of this again and can search again if the game moves.")
	var go := UI.primary("Go to the main menu", _finish)
	go.name = "finish_button"
	_buttons(go)
	_focus(go)


# A summary line; with a `target` step it is also a flat button over the whole line that opens
# that step (named "revisit_<step>"; the Game and Folder lines share "find", the first wins).
func _summary_row(title: String, small: String, value: String, target: String) -> Control:
	var row := UI.list_row(title, small, value)
	if target == "":
		return row
	var hit := UI.button("", revisit.bind(target))
	hit.name = "revisit_%s" % target
	hit.flat = true
	hit.tooltip_text = "Go back to this step"
	hit.add_theme_stylebox_override("normal", StyleBoxEmpty.new())
	var hover := StyleBoxFlat.new()
	hover.bg_color = Color(UI.CYAN, 0.08)
	hit.add_theme_stylebox_override("hover", hover)
	hit.add_theme_stylebox_override("pressed", hover)
	var ring := StyleBoxFlat.new()
	ring.draw_center = false
	ring.set_border_width_all(1)
	ring.border_color = UI.CYAN
	hit.add_theme_stylebox_override("focus", ring)
	row.add_child(hit)
	return row


## Opens `target` from the Ready page; its Continue comes back to the Ready page (choosing another
## game runs the steps after it again).
func revisit(target: String) -> void:
	if _job != "":
		return
	_return_to_done = true
	_show_step(target)


# The step after the current one: `next`, or the Ready page when the player came from it.
func _go(next: String) -> void:
	_show_step("done" if _return_to_done else next)


## The titles of the patches the Patches page found installed in KotOR I's folder, the folder whose
## override files the mods page counts: ["K1CP"], or [] when none is (or the page was not read).
static func installed_patch_titles(patches: Dictionary) -> Array:
	var titles: Array = []
	for g in patches.get("games", []):
		if String(g.get("game", "")) != "k1":
			continue
		for p in g.get("patches", []):
			if patch_is_in(p) and not bool(p.get("by_cotoroid", false)):
				titles.append(String(p.get("title", "")))
	return titles


## The mods page's big line: "561 files from your patches and mods are in use in Cotoroid".
static func mods_in_use_text(used: int) -> String:
	return "%d %s from your patches and mods %s in use in Cotoroid" % [used, "file" if used == 1 else "files", "is" if used == 1 else "are"]


## Where the override files come from, under the mods page's count: "From K1CP and any mods you
## have added." or "From the mods you have added."
static func override_source_text(titles: Array) -> String:
	if titles.is_empty():
		return "From the mods you have added."
	return "From %s and any mods you have added." % " and ".join(PackedStringArray(titles))


## The Ready page's mods row: "None", "12 files in use", "12 files in use, 3 skipped".
static func mods_text(s: Dictionary) -> String:
	if s.has("error") or not bool(s.get("present", false)) or int(s.get("total", 0)) == 0:
		return "None"
	var used := int(s.get("used", 0))
	var text := "%d %s in use" % [used, "file" if used == 1 else "files"]
	var skipped := int(s.get("unsupported", 0)) + int(s.get("in_subfolders", 0))
	if skipped > 0:
		text += ", %d skipped" % skipped
	return text


## The Ready page's saves row: "None found", "2 of 3 imported", or why they could not be listed.
static func saves_text(saves: Dictionary) -> String:
	if saves.has("error"):
		return "Could not be listed"
	var list: Array = saves.get("saves", [])
	if list.is_empty():
		return "None found"
	var imported := 0
	for s in list:
		if bool(s.get("imported", false)):
			imported += 1
	return "%d of %d imported" % [imported, list.size()]


## Whether the "keep up to date" tick is on.
func updates_auto() -> bool:
	return _updates_auto


## Sets the "keep up to date" tick and stores it (the Ready page shows it).
func set_updates_auto(on: bool) -> void:
	_updates_auto = on
	_updates_read = true
	store_updates.call(on)
	if step == "done":
		var tick := _card_body.find_child("updates_auto", true, false) as CheckBox
		if tick != null and tick.button_pressed != on:
			tick.set_pressed_no_signal(on)


func _finish() -> void:
	finished.emit()


# -- added (adding KotOR II after the first run) --

# The last page of adding KotOR II: where it is and how to play it. Without its build the title asks
# for one before KotOR II is played (the stored install's rebuild mark).
func _show_added() -> void:
	_page("KotOR II is set up", "Choose Switch game on the main menu to play it. KotOR I is as it was.")
	var k2: Dictionary = setup.install_k2()
	_card_body.add_child(UI.list_row("Folder", "", String(k2.get("root", ""))))
	_card_body.add_child(UI.list_row("Content", "", String(k2.get("profile", ""))))
	if not _added_built:
		_say("Its game data is not prepared yet. Once you switch to KotOR II, the main menu offers to prepare it before you play.", UI.WARN)
	var go := UI.primary("Back to the main menu", _finish)
	go.name = "finish_button"
	_buttons(go)
	_focus(go)


## Moves on from the current page (smokes; the same as pressing its main button).
func advance() -> void:
	match step:
		"welcome":
			_show_step("find")
		"k2":
			if not _adding_k2 or bool(setup.install_k2().get("chosen", false)):
				_leave_k2()
		"patches":
			_leave_patches()
		"mods":
			_go("saves")
		"saves":
			_leave_saves()
		"space":
			_start_build()
		"added":
			_finish()
		"graphics":
			_use_preset()
		"done":
			_finish()


# ---- jobs ----

# A page that shows one running job: a step line, a detail line, a bar and Cancel.
func _start_job(kind: String, heading: String, intro: String, can_cancel: bool) -> void:
	_job = kind
	_job_label = heading
	_page(heading, intro)
	_strip = VBoxContainer.new()
	_strip.name = "ProgressStrip"
	UI.gap(_strip, 0.2)
	_card_body.add_child(_strip)
	_step_label = UI.text("", "body", UI.CYAN, true)
	_step_label.name = "Step"
	_strip.add_child(_step_label)
	_detail_label = UI.text("", "small", UI.DIM, true)
	_detail_label.name = "Detail"
	_strip.add_child(_detail_label)
	_meter = UI.meter(0.0, UI.CYAN)
	UI.min_size(_meter, 4.0, 0.45)
	_meter.name = "Progress"
	_meter.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_strip.add_child(_meter)
	_cancel_button = UI.button("Cancel", cancel)
	_cancel_button.name = "cancel"
	_cancel_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_cancel_button.visible = can_cancel
	_card_body.add_child(_cancel_button)


func cancel() -> void:
	if _job == "":
		return
	_cancel_button.disabled = true
	setup.cancel()


func _process(delta: float) -> void:
	if _job == "":
		if step == "patches":
			_patch_clock += delta
			if _patch_clock >= PATCH_LOOK:
				refresh_patches()
		return
	_clock += delta
	var p: Dictionary = setup.poll()
	if String(p.get("state", "")) == "running":
		_show_progress(p)
		return
	var kind := _job
	_job = ""
	match kind:
		"build":
			_build_done(p)
		"import":
			_import_done(p)
		"patch":
			_download_done(p)


func _show_progress(p: Dictionary) -> void:
	_step_label.text = String(p.get("step", ""))
	_detail_label.text = String(p.get("detail", ""))
	var fraction := float(p.get("fraction", -1.0))
	if fraction < 0.0:
		# Nothing to count yet: a bar that sweeps.
		fraction = fposmod(_clock * 0.35, 1.0)
	UI.set_meter(_meter, fraction)


func _build_done(p: Dictionary) -> void:
	var state := String(p.get("state", ""))
	if state == "done":
		# Which BC7 encoder the build chose (ADR-0004 section 39), for the log.
		var r: Variant = p.get("result")
		if r is Dictionary and r.get("encoder") != null:
			print("first run: ", r["encoder"])
		# The title must not ask for the same build again (ADR-0061 amendment 8 point 4).
		setup.built("k2" if _k2_built else "k1")
		if not _k2_built:
			_k1_built = true
		if _adding_k2:
			_added_built = true
			_show_step("added")
			return
		# KotOR II, when chosen, builds after KotOR I (one job at a time).
		if not _k2_built and _k2_chosen():
			_k2_built = true
			_start_k2_build()
			return
		_show_step("graphics")
		return
	_k2_built = false
	_build_failed = "Cancelled. Building again continues where this stopped." if state == "cancelled" else String(p.get("message", "The build failed."))
	_show_space()
