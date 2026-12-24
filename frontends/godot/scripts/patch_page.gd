# SPDX-License-Identifier: GPL-3.0-or-later
#
# The main menu's page about the community patches (ADR-0064 amendment 9, ADR-0061 amendment 8):
# one notice at a time (CotoroidSetup `patch_status().notice`) with what to do about it. Cotoroid
# never goes online for a patch: the page opens the mod's own page in the browser and the player
# downloads it themselves.
#
# * Every patch (K1CP, TSLRCM, K2CP) is installed with its own installer into the game folder
#   (shown here, with a button that copies the path); then "I have installed it": the title reloads
#   and looks again.
# * Where the installers do not run (Linux, ADR-0061 amendments 11 and 12) the notice of K1CP or K2CP
#   says `add`: the player picks the download and Cotoroid applies it itself (job `patch`), then
#   builds. TSLRCM's installer runs under Wine there; Copy gives the folder as Wine names it.
# * After the game folder changed, the converted files are built again (`rebuild`).
# * Without any converted files (`unbuilt`) the page says they have to be built first.
# Presentation only; the setup object does the work.
extends VBoxContainer

const UI := preload("res://scripts/ui_kit.gd")
const FIRST_RUN := preload("res://scripts/first_run.gd")

signal closed
## Look at everything again (the title scene reloads).
signal reload
signal dismissed
## Open the Mods page, and apply there when `apply_now`.
signal mods_wanted(apply_now: bool)

## Opens an address in the browser; the smokes replace it.
var open_url: Callable = func(url: String) -> void: OS.shell_open(url)
## Copies text to the clipboard; the smokes replace it.
var copy_text: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)

var _setup: Object
var _status := {}
var _notice := {}
var _mods_in_use := Callable()
var _mods_scanning := Callable()
var _job := ""
var _note := ""
var _note_colour := UI.DIM
var _step: Label
var _detail: Label
var _meter: Control
var _sweep := 0.0
var _dialog: FileDialog


## `mods_in_use` says whether a game would play the applied mod set, `mods_scanning` whether the
## start-up scan of the mods folder still runs.
func setup(setup_object: Object, status: Dictionary, mods_in_use: Callable, mods_scanning: Callable) -> void:
	name = "PatchPage"
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(self, 0.5)
	_setup = setup_object
	_status = status
	_mods_in_use = mods_in_use
	_mods_scanning = mods_scanning
	var n: Variant = status.get("notice")
	_notice = n if n is Dictionary else {}
	_render()


## A build is running: the page stays open.
func is_busy() -> bool:
	return _job != ""


## "" | "build" | "patch" (the smokes).
func job() -> String:
	return _job


func note() -> String:
	return _note


func _fresh() -> void:
	for c in get_children():
		remove_child(c)
		c.queue_free()


func _line(text: String, role := "body", colour := Color(0, 0, 0, 0)) -> void:
	var l := UI.text(text, role, colour, true)
	UI.min_size(l, 10.0)
	add_child(l)


func _render() -> void:
	_fresh()
	if _unbuilt():
		_render_unbuilt()
	elif bool(_status.get("rebuild", false)):
		_render_rebuild()
	elif _notice.is_empty():
		_line("The community patches", "title")
		_line("Nothing to do.")
		_buttons([], _close_button("Close"))
	else:
		_render_notice()


func _unbuilt() -> bool:
	return bool(_status.get("rebuild", false)) and bool(_status.get("unbuilt", false))


func _render_unbuilt() -> void:
	add_child(UI.text("Build the game data", "title"))
	add_child(UI.rule())
	_line("Cotoroid's game data is not built yet, and it has to be before you can play.")
	_line("Cotoroid converts the game's models, textures and sounds once, into its own folder. This is the long step. You can cancel; building again continues where it stopped.", "small", UI.DIM)
	_say_note()
	var go := UI.primary("Build now", start_build)
	go.name = "update_now"
	_buttons([_close_button("Later")], go)


func _render_rebuild() -> void:
	add_child(UI.text("Update game data", "title"))
	add_child(UI.rule())
	_line("The patches changed since Cotoroid last prepared its data. Found now:")
	for p in _status.get("patches", []):
		var version: Variant = p.get("version")
		var found := "Not installed"
		if bool(p["in_folder"]) or bool(p["in_mod_list"]):
			found = String(version) if version != null else "Installed, version unknown"
		add_child(UI.list_row(String(p["title"]), "", found))
	_line("Cotoroid prepares the changed files before you play. Your saves are kept, but a game begun before the change may not load with it: start a new one.", "small", UI.DIM)
	_say_note()
	var go := UI.primary("Update now", start_build)
	go.name = "update_now"
	_buttons([_close_button("Later")], go)


func _render_notice() -> void:
	var kind := String(_notice["kind"])
	add_child(UI.text(String(_notice["heading"]), "title"))
	add_child(UI.rule())
	_line(String(_notice["text"]))
	if kind == "double":
		_say_note()
		var open := UI.primary("Open Mods", func() -> void: mods_wanted.emit(false))
		open.name = "open_mods"
		_buttons(_later_and_dismiss(), open)
		return
	if bool(_notice.get("add", false)):
		_line("If its page lists a hotfix, pick both files together.", "small", UI.DIM)
		_say_note()
		var others := _later_and_dismiss()
		others.append(_button("Get %s" % String(_notice["title"]), func() -> void: open_url.call(String(_notice["url"])), "open_page"))
		var add := UI.primary("Add the download", _open_dialog)
		add.name = "add_download"
		_buttons(others, add)
		return
	var game := "KotOR II" if String(_status.get("game", "k1")) == "k2" else "KotOR I"
	_line("Run its installer on your %s folder:" % game, "small", UI.DIM)
	var folder := UI.text(String(_status.get("installer_root", _status.get("root", ""))), "small", UI.CYAN, true)
	folder.name = "Folder"
	UI.min_size(folder, 10.0)
	add_child(folder)
	if bool(_status.get("wine", false)):
		_line("That is how Windows programs write your folder. A copy from the Steam Workshop is not used.", "small", UI.DIM)
	_line("When it has finished, choose I have installed it.", "small", UI.DIM)
	_say_note()
	var rest := _later_and_dismiss()
	rest.append(_button("Copy KotOR path", copy_folder, "copy_folder"))
	rest.append(_button("I have installed it", func() -> void: reload.emit(), "installed"))
	var go := UI.primary("Get %s" % String(_notice["title"]), func() -> void: open_url.call(String(_notice["url"])))
	go.name = "open_page"
	_buttons(rest, go)


func _later_and_dismiss() -> Array:
	var rest: Array = [_close_button("Later")]
	if String(_notice["key"]) != "":
		rest.append(_button("Don't show again", _dismiss, "dismiss"))
	return rest


func _button(text: String, on_press: Callable, node_name: String) -> Button:
	var b := UI.button(text, on_press)
	b.name = node_name
	return b


func _close_button(text: String) -> Button:
	return _button(text, func() -> void: closed.emit(), "later")


func _buttons(others: Array, primary: Button) -> void:
	var row := HFlowContainer.new()
	row.name = "Buttons"
	row.alignment = FlowContainer.ALIGNMENT_END
	row.add_theme_constant_override("h_separation", int(UI.u * 0.5))
	row.add_theme_constant_override("v_separation", int(UI.u * 0.4))
	for b in others:
		row.add_child(b)
	if primary != null:
		row.add_child(primary)
	add_child(row)
	Callable(UI, "focus").bind(primary if primary != null else others[0]).call_deferred()


func _say_note() -> void:
	if _note != "":
		_line(_note, "small", _note_colour)


func _tell(text: String, colour: Color) -> void:
	_note = text
	_note_colour = colour


func _dismiss() -> void:
	var made: Dictionary = _setup.dismiss_patch_notice(String(_notice["key"]))
	if made.has("error"):
		_tell(String(made["error"]), UI.ERROR)
		_render()
		return
	dismissed.emit()




# ---- the jobs ----

func _begin(job_name: String, heading: String) -> void:
	_job = job_name
	_note = ""
	_fresh()
	add_child(UI.text(heading, "title"))
	add_child(UI.rule())
	_step = UI.text("", "body", UI.CYAN, true)
	_step.name = "Step"
	UI.min_size(_step, 10.0)
	add_child(_step)
	_detail = UI.text("", "small", UI.DIM, true)
	_detail.name = "Detail"
	add_child(_detail)
	_meter = UI.meter(0.0, UI.CYAN)
	UI.min_size(_meter, 4.0, 0.45)
	add_child(_meter)
	_buttons([], _button("Cancel", cancel, "cancel"))


func cancel() -> void:
	if _job != "":
		_setup.cancel()


func copy_folder() -> void:
	copy_text.call(String(_status.get("installer_root", _status.get("root", ""))))
	_tell("The KotOR path is copied.", UI.OK)
	_render()


func _open_dialog() -> void:
	if _dialog == null:
		_dialog = FIRST_RUN.download_dialog()
		_dialog.files_selected.connect(add_download)
	# Every redraw empties the page, so the dialog goes back in when it opens.
	_dialog.title = "Choose the %s download" % String(_notice.get("title", ""))
	if _dialog.get_parent() == null:
		add_child(_dialog, false, Node.INTERNAL_MODE_BACK)
	_dialog.use_native_dialog = not PadInput.is_pad()
	_dialog.popup_centered_ratio(0.6)
	if PadInput.is_pad():
		PadKeyboard.focus_dialog.call_deferred(_dialog)


## Applies the notice's patch from the files the player picked; the title then asks for the build.
func add_download(files: PackedStringArray) -> void:
	if _job != "":
		return
	var title := String(_notice.get("title", ""))
	_begin("patch", "Applying %s" % title)
	if not _setup.add_patch(String(_notice.get("patch", "")), files):
		_job = ""
		_tell("%s was not added: %s." % [title, _setup.last_error()], UI.ERROR)
		_render()


func start_build() -> void:
	if _job != "":
		return
	_begin("build", "Building the game data" if _unbuilt() else "Updating game data")
	if not _setup.start_rebuild():
		_job = ""
		_tell("The build could not start: %s" % _setup.last_error(), UI.ERROR)
		_render()


func _process(delta: float) -> void:
	if _job == "":
		return
	_sweep = fposmod(_sweep + delta * 0.35, 1.0)
	var p: Dictionary = _setup.poll()
	var state := String(p.get("state", ""))
	if state == "idle" or state == "":
		return
	if state == "running":
		_step.text = String(p.get("step", ""))
		_detail.text = String(p.get("detail", ""))
		var fraction := float(p.get("fraction", -1.0))
		UI.set_meter(_meter, fraction if fraction >= 0.0 else _sweep)
		return
	var ended := _job
	_job = ""
	if state != "done":
		_tell(String(p.get("message", "")) if state == "failed" else "Cancelled.", UI.ERROR if state == "failed" else UI.DIM)
		_render()
	elif ended == "patch":
		reload.emit()
	elif bool(_mods_in_use.call()):
		# The Mods page applies the mod set over the changed files (the title records the update
		# after that).
		mods_wanted.emit(true)
	else:
		var made: Dictionary = _setup.rebuild_done()
		if made.has("error"):
			_tell(String(made["error"]), UI.ERROR)
			_render()
			return
		reload.emit()
