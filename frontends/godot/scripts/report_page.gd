# SPDX-License-Identifier: GPL-3.0-or-later
#
# "Report a problem" in the pause menu (ADR-0069). Three pages, built into the pause menu's modal:
#
# * The form: a title, a kind, what happened, and two boxes, Attach a save and Attach a screenshot,
#   both off until the player ticks them. "Open the issue page" opens the project's issue form in
#   the browser, filled in with the words and the details the game adds (build, game, area,
#   system). Files cannot travel in a link: when a box is ticked the files are written to a report
#   folder, which is shown, for the player to drag into the issue. "Export files only" writes the
#   ticked files without opening an issue, to add them to one already open, and copies the details.
# * Mark: the screenshot, to ring or draw on (report_markup.gd).
# * Done: what was written and what to do next, with the folder and the text to hand again.
#
# The frame is the one taken when the pause menu opened, before it drew (`capture`). The save is
# the world's (CotoroidWorld.prepare_report): every diagnostic and the last commands; it is not one
# of the player's saves and changes nothing in the run. The words stay while the menu is open, so
# leaving for Mark or Back and returning keeps them; a new pause starts a new report.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const MARKUP := preload("res://scripts/report_markup.gd")

const NOTE_WIDTH := 10.0
const WHAT_HEIGHT := 7.0
## The markup page's picture at most, in units, and at most this share of the window's height.
const MARK_WIDTH := 56.0
const MARK_HEIGHT := 31.5
const MARK_HEIGHT_SHARE := 0.55

## Test hooks (smoke/menus_smoke.gd): the browser, the file manager and the clipboard.
var open_url: Callable = func(url: String) -> void: OS.shell_open(url)
var show_file: Callable = func(path: String) -> void: OS.shell_show_in_file_manager(path)
var copy_text: Callable = func(text: String) -> void: DisplayServer.clipboard_set(text)

var world
var profile := ""
## The frame under the menu; null when there is none (a headless run).
var shot: Image
var marks: Array = []
var title := ""
var kind := ""
var what := ""
var with_save := false
var with_shot := false
## The last prepared report (CotoroidWorld.prepare_report) and whether it opened an issue.
var last: Dictionary = {}
var sent := false

var _export_button: Button
var _mark_button: Button
var _markup: MARKUP


func _init(w, active_profile: String) -> void:
	world = w
	profile = active_profile


static func available(w) -> bool:
	return w != null and w.has_method("prepare_report")


## Takes the frame now, before the menu draws over it, and starts a new report.
func capture(viewport: Viewport) -> void:
	shot = null
	marks = []
	title = ""
	kind = ""
	what = ""
	with_save = false
	with_shot = false
	last = {}
	if DisplayServer.get_name() == "headless" or viewport == null or viewport.get_texture() == null:
		return
	shot = viewport.get_texture().get_image()


# ---- the form ----

## Builds the form into `body` and returns the control to focus. `to_mark`, `back` and `done`
## change page; `say` shows a line under the page (text, is_error).
func build_form(body: VBoxContainer, to_mark: Callable, back: Callable, done: Callable, say: Callable) -> Control:
	_note(body, "Opens an issue on the project's GitHub page in your browser, filled in with what you write here and details of your game and computer. You need a GitHub account to send it.")
	var title_edit := LineEdit.new()
	title_edit.name = "ReportTitle"
	title_edit.placeholder_text = "In a few words"
	title_edit.max_length = 120
	title_edit.text = title
	title_edit.text_changed.connect(func(t: String) -> void: title = t)
	body.add_child(title_edit)
	var kinds: PackedStringArray = world.report_kinds()
	var picker := OptionButton.new()
	picker.name = "ReportKind"
	for k in kinds:
		picker.add_item(k)
	if kind == "" and kinds.size() > 0:
		kind = kinds[0]
	picker.select(max(0, Array(kinds).find(kind)))
	picker.item_selected.connect(func(i: int) -> void: kind = kinds[i])
	body.add_child(picker)
	var what_edit := TextEdit.new()
	what_edit.name = "ReportWhat"
	what_edit.placeholder_text = "What happened, and what you expected to happen"
	what_edit.wrap_mode = TextEdit.LINE_WRAPPING_BOUNDARY
	what_edit.text = what
	what_edit.text_changed.connect(func() -> void: what = what_edit.text)
	UI.min_size(what_edit, 0.0, WHAT_HEIGHT)
	body.add_child(what_edit)
	body.add_child(UI.section("Files to attach (optional)"))
	var save_box := CheckBox.new()
	save_box.name = "ReportSave"
	save_box.text = "Attach a save of this moment"
	save_box.button_pressed = with_save
	save_box.toggled.connect(func(on: bool) -> void:
		with_save = on
		_refresh())
	body.add_child(save_box)
	_note(body, "The developers can load the game where you are. It holds your character, party and progress.")
	var shot_row := HBoxContainer.new()
	var shot_box := CheckBox.new()
	shot_box.name = "ReportShot"
	shot_box.text = "Attach a screenshot"
	shot_box.button_pressed = with_shot
	shot_box.disabled = shot == null
	shot_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	shot_box.toggled.connect(func(on: bool) -> void:
		with_shot = on
		_refresh())
	shot_row.add_child(shot_box)
	_mark_button = UI.button(_mark_words(), to_mark, shot == null)
	_mark_button.name = "ReportMark"
	shot_row.add_child(_mark_button)
	body.add_child(shot_row)
	var row := HBoxContainer.new()
	var send := UI.primary("Open the issue page", func() -> void: _prepare(true, done, say))
	send.name = "ReportSend"
	_export_button = UI.button("Export files only", func() -> void: _prepare(false, done, say))
	_export_button.name = "ReportExport"
	var back_button := UI.button("Back", back)
	for b in [send, _export_button, back_button]:
		(b as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(b)
	body.add_child(row)
	_refresh()
	return title_edit


func _mark_words() -> String:
	return "Mark up screenshot (%d)" % marks.size() if marks.size() > 0 else "Mark up screenshot"


func _refresh() -> void:
	if _export_button != null and is_instance_valid(_export_button):
		_export_button.disabled = not (with_save or (with_shot and shot != null))


## The lines the game adds about the computer, in order.
static func system_lines(viewport: Viewport) -> Dictionary:
	var info := Engine.get_version_info()
	var lines := {
		"OS": "%s %s" % [OS.get_name(), OS.get_version()],
		"CPU": OS.get_processor_name(),
		"GPU": String(RenderingServer.get_video_adapter_name()),
		"Graphics API": String(RenderingServer.get_video_adapter_api_version()),
		"Renderer": String(RenderingServer.get_current_rendering_method()),
		"Godot": String(info.get("string", "")),
	}
	if viewport != null:
		var s := viewport.get_visible_rect().size
		lines["Window"] = "%dx%d" % [int(s.x), int(s.y)]
	return lines


## Prepares the report: with `send`, opens the issue (and writes files when a box is ticked);
## without, writes the ticked files only.
func _prepare(send: bool, done: Callable, say: Callable) -> void:
	var files := with_save or (with_shot and shot != null)
	if not send and not files:
		say.call("Tick a save or a screenshot to export.", true)
		return
	var png := PackedByteArray()
	if with_shot and shot != null:
		png = MARKUP.bake(shot, marks).save_png_to_buffer()
	var vp: Viewport = Engine.get_main_loop().root if Engine.get_main_loop() is SceneTree else null
	var words := {"title": title, "kind": kind, "what": what}
	var result: Dictionary = world.prepare_report(profile, words, system_lines(vp), with_save, png, files)
	if result.has("error"):
		say.call("The report could not be made: %s" % result["error"], true)
		return
	last = result
	sent = send
	if send:
		open_url.call(str(result["url"]))
		if bool(result.get("cut", false)):
			copy_text.call(str(result["body"]))
	else:
		copy_text.call(str(result["details"]))
	if files:
		show_file.call(str(result["zip"]))
	done.call()


# ---- marking the screenshot ----

func build_markup(body: VBoxContainer, back: Callable) -> Control:
	_note(body, "Drag to ring what is wrong, or turn on Pen to draw. With a controller, move the cross and press the accept button to ring it.")
	_markup = MARKUP.new()
	_markup.name = "ReportMarkup"
	_markup.setup(shot, marks)
	var fit := mark_size(body.get_viewport())
	UI.min_size(_markup, fit.x, fit.y)
	_markup.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_markup.changed = func(_n: int) -> void: marks = _markup.marks()
	body.add_child(_markup)
	var row := HBoxContainer.new()
	var pen := CheckBox.new()
	pen.name = "ReportPen"
	pen.text = "Pen"
	pen.toggled.connect(func(on: bool) -> void: _markup.pen = on)
	var buttons: Array = [
		pen,
		UI.button("Undo", func() -> void: _markup.undo()),
		UI.button("Clear", func() -> void: _markup.clear()),
		UI.primary("Done", func() -> void: leave_markup(back)),
	]
	for b in buttons:
		(b as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(b)
	body.add_child(row)
	return _markup


## The markup picture's size in units: 16:9, as large as MARK_WIDTH x MARK_HEIGHT, and no taller
## than MARK_HEIGHT_SHARE of the window, so the page fits at every size and interface scale.
static func mark_size(vp: Viewport) -> Vector2:
	var h := MARK_HEIGHT
	if vp != null:
		var unit := float(UI.current_unit(vp))
		if unit > 0.0:
			h = min(h, vp.get_visible_rect().size.y * MARK_HEIGHT_SHARE / unit)
	return Vector2(h * MARK_WIDTH / MARK_HEIGHT, h)


## Leaves the markup page: the marks are kept, and marking ticks the screenshot.
func leave_markup(back: Callable) -> void:
	if _markup != null and is_instance_valid(_markup):
		marks = _markup.marks()
	if not marks.is_empty():
		with_shot = true
	_markup = null
	back.call()


# ---- done ----

func build_done(body: VBoxContainer, finish: Callable) -> Control:
	var has_files := last.has("zip")
	var words := ""
	if sent:
		words = "The issue page opened in your browser. "
		if has_files:
			words += "Drag the files from the folder that opened into the issue's box, then press Submit."
		else:
			words += "Check it, then press Submit."
		if bool(last.get("cut", false)):
			words += " Your description was too long for the link: the whole text is on the clipboard, paste it in."
	else:
		words = "The files are in the folder that opened. To add them to an issue you already sent, drag them into a comment on it. The report's details are on the clipboard: paste them in the same comment."
	_note(body, words)
	_note(body, "Report %s." % str(last.get("id", "")))
	var first: Button = null
	if has_files:
		first = UI.button("Show the files", func() -> void: show_file.call(str(last["zip"])))
		first.name = "ReportShowFiles"
		body.add_child(first)
	if sent:
		var again := UI.button("Open the issue page again", func() -> void: open_url.call(str(last["url"])))
		body.add_child(again)
		body.add_child(UI.button("Copy the issue text", func() -> void: copy_text.call(str(last["body"]))))
		if first == null:
			first = again
	else:
		body.add_child(UI.button("Copy the details", func() -> void: copy_text.call(str(last["details"]))))
	var close := UI.primary("Done", finish)
	body.add_child(close)
	return close if first == null else first


static func _note(body: VBoxContainer, words: String) -> Label:
	var note := UI.text(words, "small", Color(0, 0, 0, 0), true)
	UI.min_size(note, NOTE_WIDTH)
	body.add_child(note)
	return note
