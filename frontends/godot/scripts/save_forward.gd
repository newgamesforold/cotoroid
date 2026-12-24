# SPDX-License-Identifier: GPL-3.0-or-later
#
# Loading a save made with other content (ADR-0031 amendment 26): an unmodded save while "Play with
# mods" is on, a modded save on another mod set. Presentation only: the adapter decides
# (CotoroidWorld.check_saved, a trial restore that is dropped) and loads
# (CotoroidWorld.load_saved_mode); this asks the player, never silently.
#
# * The exact restore is the first try. A save whose header names the content in use loads at once;
#   only when that load fails is it checked (`after_failure`). One made on another profile or mod
#   set is checked before it loads (`check_then`). A save that fits, or that is refused for
#   another reason, goes on (`proceed` with "exact"; a refusal comes back from the load with the
#   core's words).
# * One whose content differs and that can be brought forward asks "This save was made with other
#   content (...). Bring it forward onto your current content (...)? N items changed: talk table,
#   12 conversations, 3 scripts." with [Bring forward] [Load without mods] [Cancel]. "Load without
#   mods" (or "Load with its mods" for a modded save) is there only when the save's own content can
#   be opened: it loads the save on that content for this game only.
# * One that cannot be brought forward (saved state points into what changed) says why ("You saved
#   during a conversation that the current content changes.") and offers only the save's own
#   content, when it can be opened, and Cancel.
# * Esc cancels the modal and nothing under it.
#
# The check takes as long as a load, so windowed it runs on a worker under a notice (save_check.gd).
#
# `proceed` is called with "exact", "forward" or "own"; Cancel calls nothing.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const SAVE_CHECK := preload("res://scripts/save_check.gd")
const UI := preload("res://scripts/ui_kit.gd")
const WIDTH := 34.0
const NOTE_WIDTH := 14.0

var check: Dictionary = {}
var _proceed := Callable()
# The world that was checked: it keeps what it brought forward until the choice (null for none).
var _world
var _body: VBoxContainer
var _previous: Control
var _finished := false


## Before a load: a save whose header names the content in use loads exactly at once (the exact
## restore is always the first try); one made on another profile or mod set is checked
## (save_check.gd). Returns what is on screen: the modal when the player has to choose, the notice
## while the check runs on its worker, else null after calling `proceed` with "exact".
static func check_then(host: Node, w, active_profile: String, file: String, proceed: Callable) -> Node:
	if w == null or not w.has_method("check_saved"):
		proceed.call("exact")
		return null
	if w.has_method("save_from_other_content") and not w.save_from_other_content(active_profile, file):
		proceed.call("exact")
		return null
	var modal := [null]
	var notice := SAVE_CHECK.run(host, w, active_profile, file, func(c: Dictionary) -> void: modal[0] = open_for(host, c, proceed, w))
	return notice if notice != null else modal[0]


## After an exact load failed: when the save's content differs, the modal asks (and the failure is
## not shown); else `failed` is called and the load's own reason stands. Returns the modal, the
## notice of a check on its worker, or null.
static func after_failure(host: Node, w, active_profile: String, file: String, proceed: Callable, failed: Callable) -> Node:
	if w == null or not w.has_method("check_saved"):
		failed.call()
		return null
	var modal := [null]
	var answer := func(c: Dictionary) -> void:
		if needs_choice(c):
			modal[0] = open_for(host, c, proceed, w)
		else:
			failed.call()
	var notice := SAVE_CHECK.run(host, w, active_profile, file, answer)
	return notice if notice != null else modal[0]


## (ADR-0031 amendment 34) The kept modules an exact load left for later could not be built after
## it (`CotoroidWorld.kept_failure`, `{reason, file}`; the content of a module visited earlier no
## longer reads as the save's). The run can neither save nor enter such a module, so it ends as an
## exact load that failed up front does: the title gets the load's words and, when the save can be
## brought forward or loaded on its own content, the choice (launch.gd); then `back` leaves the
## run. The game is paused while a check runs on its worker (it cannot be cancelled: the run is
## over). Returns the notice.
static func after_kept_failure(host: Node, w, active_profile: String, failure: Dictionary, back: Callable) -> String:
	var file := String(failure.get("file", ""))
	var notice := "Load failed: %s" % String(failure.get("reason", ""))
	if file != "" and w != null and w.has_method("check_saved"):
		var tree := host.get_tree()
		var was_paused := tree.paused
		var answer := func(c: Dictionary) -> void:
			tree.paused = was_paused
			if needs_choice(c):
				LAUNCH.set_choice(file, c)
			LAUNCH.set_notice(notice)
			back.call()
		if SAVE_CHECK.run(host, w, active_profile, file, answer, false) != null:
			tree.paused = true
		return notice
	LAUNCH.set_notice(notice)
	back.call()
	return notice


## Whether a `check_saved` dictionary asks the player (its content differs).
static func needs_choice(c: Dictionary) -> bool:
	var fit := String(c.get("fit", ""))
	return fit == "forward" or fit == "unsafe"


## Opens the modal for a `check_saved` dictionary; a save that needs no choice goes on at once
## (`proceed` with "exact") and null is returned. The load of "forward" takes the world `w`'s check
## already restored; Cancel lets it go.
static func open_for(host: Node, c: Dictionary, proceed: Callable, w = null) -> Node:
	if not needs_choice(c):
		proceed.call("exact")
		return null
	var modal = new()
	modal.check = c
	modal._proceed = proceed
	modal._world = w
	modal.name = "SaveForward"
	host.add_child(modal)
	modal._build()
	return modal


## The words and the buttons of the modal for a `check_saved` dictionary (the smokes read it):
## `title`, `text` and `buttons`, each [label, mode] in order, the first the primary one.
static func words(c: Dictionary) -> Dictionary:
	var saved_with := String(c.get("saved_with", ""))
	var current := String(c.get("current", ""))
	var own_label := "Load with its mods" if saved_with.split(",")[0].ends_with("-modded") else "Load without mods"
	var buttons: Array = []
	var text := ""
	if String(c.get("fit", "")) == "forward":
		var count := int(c.get("count", 0))
		text = "This save was made with other content (%s). Bring it forward onto your current content (%s)? %d item%s changed: %s." % [
			saved_with, current, count, "" if count == 1 else "s", String(c.get("summary", ""))]
		buttons.append(["Bring forward", "forward"])
	else:
		text = "This save was made with other content (%s) and cannot be brought forward onto your current content (%s). %s" % [
			saved_with, current, String(c.get("why", ""))]
	if bool(c.get("own", false)):
		buttons.append([own_label, "own"])
	elif String(c.get("fit", "")) == "unsafe":
		text += " It cannot be loaded on its own content either: %s" % String(c.get("own_reason", ""))
	buttons.append(["Cancel", ""])
	return {"title": "Other content", "text": text, "buttons": buttons}


func _build() -> void:
	# Above the pause menu (20) and the death screen (30), like save_manage.gd.
	layer = 100
	_previous = get_viewport().gui_get_focus_owner()
	var made: Array = UI.modal(1.0)
	var root: Control = made[0]
	_body = made[1]
	UI.min_size(_body.get_parent(), WIDTH)
	add_child(root)
	var w := words(check)
	_body.add_child(UI.text(String(w["title"]), "title"))
	_body.add_child(UI.rule())
	var ask := UI.text(String(w["text"]), "body", Color(0, 0, 0, 0), true)
	ask.name = "Ask"
	UI.min_size(ask, NOTE_WIDTH)
	_body.add_child(ask)
	var line := HBoxContainer.new()
	var first: Control = null
	for pair in w["buttons"]:
		var label := String(pair[0])
		var mode := String(pair[1])
		var on_press := cancel_modal if mode == "" else choose.bind(mode)
		var b: Button = UI.primary(label, on_press) if first == null else UI.button(label, on_press)
		b.name = "Cancel" if mode == "" else ("Forward" if mode == "forward" else "Own")
		b.alignment = HORIZONTAL_ALIGNMENT_CENTER
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line.add_child(b)
		if first == null:
			first = b
	_body.add_child(line)
	Callable(UI, "focus").bind(first).call_deferred()


## The player chose "forward" or "own": the modal closes and the load goes on.
func choose(mode: String) -> void:
	if _finished:
		return
	_finished = true
	queue_free()
	if _proceed.is_valid():
		_proceed.call(mode)


func cancel_modal() -> void:
	if _finished:
		return
	_finished = true
	if is_instance_valid(_previous) and _previous.is_inside_tree():
		UI.focus(_previous)
	if _world != null and _world.has_method("check_saved_forget"):
		_world.check_saved_forget()
	queue_free()


# Esc is this modal's alone: it is taken here, before the screen below sees it.
func _input(event: InputEvent) -> void:
	if _finished:
		return
	if KEYMAP.pressed(event, KEYMAP.CLOSE_PANEL) or (event is InputEventJoypadButton and event.is_action_pressed(&"ui_cancel")):
		get_viewport().set_input_as_handled()
		cancel_modal()
