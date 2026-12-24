# SPDX-License-Identifier: GPL-3.0-or-later
#
# Deleting and renaming a save (or a whole run: rows from save_load.gd run_rows, `is_run`) from the lists of the pause menu, the main menu and the death
# screen: a small modal over whatever screen is up (a layer above them all). Presentation only: the
# adapter does the work (CotoroidWorld.delete_saved / rename_saved by the file name the list gave,
# never a path) and refuses in words; the reason is shown in the modal. Neither touches a running
# game: only the files in the saves folder change.
#
# * Delete asks "Delete save 'X'? This cannot be undone." with Delete and Cancel; Cancel has the focus.
# * Rename has the name in a field, selected; Enter or Rename confirms; a name the adapter refuses (a
#   bad name, or one that is taken) stays open with the reason.
# * Esc cancels the modal and nothing under it: the key is taken before the screen below sees it.
#
# `done` is called with a one-line message ("Deleted 'X'.") after the files changed; the screen
# rebuilds its list from a fresh listing.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const UI := preload("res://scripts/ui_kit.gd")
const WIDTH := 30.0
const NOTE_WIDTH := 10.0

var world
var profile := ""
var action := ""
var row: Dictionary = {}
var _done := Callable()
var _body: VBoxContainer
var _edit: LineEdit
var _message: Label
var _previous: Control
var _finished := false


## Opens the modal on `host` for `kind` ("rename" or "delete") of the listed `saved_row`.
static func open(host: Node, w, active_profile: String, kind: String, saved_row: Dictionary, done: Callable) -> Node:
	var modal := new()
	modal.world = w
	modal.profile = active_profile
	modal.action = kind
	modal.row = saved_row
	modal._done = done
	modal.name = "SaveManage"
	host.add_child(modal)
	modal._build()
	return modal


## Whether `w` can delete and rename saves (a stand-in world may not).
static func available(w) -> bool:
	return w != null and w.has_method("delete_saved") and w.has_method("rename_saved")


## Whether `w` can also rename and delete a run (rows with `is_run`, save_load.gd run_rows).
static func available_runs(w) -> bool:
	return available(w) and w.has_method("rename_run") and w.has_method("delete_run")


func _is_run() -> bool:
	return bool(row.get("is_run", false))


func _build() -> void:
	# Above the pause menu (20) and the death screen (30).
	layer = 100
	_previous = get_viewport().gui_get_focus_owner()
	var made: Array = UI.modal(1.0)
	var root: Control = made[0]
	_body = made[1]
	UI.min_size(_body.get_parent(), WIDTH)
	add_child(root)
	var what := "run" if _is_run() else "save"
	var title := "Delete %s?" % what if action == "delete" else "Rename %s" % what
	_body.add_child(UI.text(title, "title"))
	_body.add_child(UI.rule())
	var focus: Control
	if action == "delete":
		var question := "Delete save '%s'? This cannot be undone." % str(row["name"])
		if _is_run():
			var n := int(row.get("count", 0))
			question = "Delete run '%s' and its %s? This cannot be undone." % [str(row["name"]), "1 save" if n == 1 else "%d saves" % n]
		var ask := UI.text(question, "body", Color(0, 0, 0, 0), true)
		UI.min_size(ask, NOTE_WIDTH)
		_body.add_child(ask)
		_add_message()
		var cancel := UI.primary("Cancel", cancel_modal)
		var delete := UI.button("Delete", confirm)
		delete.name = "Delete"
		delete.alignment = HORIZONTAL_ALIGNMENT_CENTER
		cancel.name = "Cancel"
		_buttons([delete, cancel])
		focus = cancel
	else:
		var note := UI.text("Letters, digits, spaces, - and _.", "small", Color(0, 0, 0, 0), true)
		UI.min_size(note, NOTE_WIDTH)
		_body.add_child(note)
		_edit = LineEdit.new()
		_edit.name = "NewName"
		_edit.max_length = 64
		_edit.text = str(row["name"])
		_edit.text_submitted.connect(func(_text: String) -> void: confirm())
		_edit.text_changed.connect(func(_text: String) -> void: _message.visible = false)
		_body.add_child(_edit)
		_add_message()
		var cancel := UI.button("Cancel", cancel_modal)
		cancel.name = "Cancel"
		cancel.alignment = HORIZONTAL_ALIGNMENT_CENTER
		var rename := UI.primary("Rename", confirm)
		rename.name = "Rename"
		_buttons([rename, cancel])
		focus = _edit
	Callable(self, "_take_focus").bind(focus).call_deferred()


func _add_message() -> void:
	_message = UI.text("", "small", UI.ERROR, true)
	UI.min_size(_message, NOTE_WIDTH)
	_message.visible = false
	_body.add_child(_message)


func _buttons(buttons: Array) -> void:
	var line := HBoxContainer.new()
	for b in buttons:
		(b as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line.add_child(b)
	_body.add_child(line)


func _take_focus(control: Control) -> void:
	UI.focus(control)
	if control is LineEdit:
		(control as LineEdit).select_all()


func _show_problem(text: String) -> void:
	_message.text = text
	_message.visible = true


## Does it: asks the adapter, and either closes (calling `done`) or shows why not.
func confirm() -> void:
	if _finished:
		return
	var file := str(row["file"])
	if action == "delete":
		var deleted: bool = world.delete_run(profile, str(row["run"])) if _is_run() else world.delete_saved(profile, file)
		if not deleted:
			_show_problem(str(world.last_error()))
			return
		_close("Deleted %s'%s'." % ["run " if _is_run() else "", str(row["name"])])
		return
	var new_name := _edit.text.strip_edges()
	if new_name == str(row["name"]):
		cancel_modal()
		return
	var problem := ""
	if world.has_method("save_name_problem"):
		problem = str(world.save_name_problem(new_name))
	if problem != "":
		_show_problem(problem)
		return
	var renamed: bool = world.rename_run(profile, str(row["run"]), new_name) if _is_run() else world.rename_saved(profile, file, new_name)
	if not renamed:
		_show_problem(str(world.last_error()))
		return
	_close("Renamed %s'%s' to '%s'." % ["run " if _is_run() else "", str(row["name"]), new_name])


func cancel_modal() -> void:
	if _finished:
		return
	_finished = true
	if is_instance_valid(_previous) and _previous.is_inside_tree():
		UI.focus(_previous)
	queue_free()


func _close(message: String) -> void:
	_finished = true
	queue_free()
	if _done.is_valid():
		_done.call(message)


# Esc is this modal's alone: it is taken here, before the screen below sees it.
func _input(event: InputEvent) -> void:
	if _finished:
		return
	if KEYMAP.pressed(event, KEYMAP.CLOSE_PANEL) or (event is InputEventJoypadButton and event.is_action_pressed(&"ui_cancel") and PadInput.context() != PadInput.TEXT):
		get_viewport().set_input_as_handled()
		cancel_modal()
