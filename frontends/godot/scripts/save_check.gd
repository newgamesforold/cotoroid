# SPDX-License-Identifier: GPL-3.0-or-later
#
# The check of a save made with other content (save_forward.gd, ADR-0031 amendment 26), with
# something to look at. The check restores the save to see how it fits, which takes seconds and on a
# late save a minute or more. It ran on the main thread, so the game looked frozen before the
# question came. Windowed it now runs on a worker (CotoroidWorld.check_saved_start / _done / _finish):
#
# * `run` puts up a small notice with a bar and Cancel while it lasts;
# * `under` does the same below the loading screen, which says what it waits for (start_veil.gd
#   `note`).
#
# Headless (the tests), or with an adapter that lacks it, the check stays synchronous and nothing
# is shown. Presentation only.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const UI := preload("res://scripts/ui_kit.gd")
const WIDTH := 30.0
const NOTE_WIDTH := 14.0
const TITLE := "Checking this save"
const TEXT := "This save may need to be brought forward to your current content. Checking, which can take a minute."
## The bar's share of a load that failed and is then checked, in milliseconds (load_progress.gd).
const CHECK_MS := 10000.0

## A headless smoke sets this to see the notice.
static var force := false

var _world
var _done := Callable()
var _meter: Control
var _previous: Control
var _cancellable := true
var _finished := false


static func usable(w) -> bool:
	return w != null and w.has_method("check_saved_start") and (force or DisplayServer.get_name() != "headless")


## Checks the listed save `file` against `profile`'s content and calls `done` with
## CotoroidWorld.check_saved's dictionary. Returns the notice, or null when the check was
## synchronous and `done` was called already. Cancel calls nothing.
static func run(host: Node, w, profile: String, file: String, done: Callable, cancellable := true) -> Node:
	if not usable(w) or not w.check_saved_start(profile, file):
		done.call(w.check_saved(profile, file))
		return null
	var notice = new()
	notice._world = w
	notice._done = done
	notice._cancellable = cancellable
	notice.name = "SaveCheck"
	host.add_child(notice)
	notice._build()
	return notice


## The same under the loading screen `veil` (start_veil.gd, null for none): returns the dictionary.
static func under(veil: Node, tree: SceneTree, w, profile: String, file: String) -> Dictionary:
	if not usable(w) or not w.check_saved_start(profile, file):
		return w.check_saved(profile, file)
	if veil != null:
		veil.note(TEXT)
		veil.progress.plan([["check", CHECK_MS]])
	while not w.check_saved_done():
		if veil != null:
			veil.progress.part(w.check_saved_progress())
		await tree.process_frame
	return w.check_saved_finish()


func _build() -> void:
	# Where the question comes (save_forward.gd), which takes its place; it goes on in a paused tree.
	layer = 100
	process_mode = Node.PROCESS_MODE_ALWAYS
	_previous = get_viewport().gui_get_focus_owner()
	var made: Array = UI.modal(1.0)
	var root: Control = made[0]
	var body: VBoxContainer = made[1]
	UI.min_size(body.get_parent(), WIDTH)
	add_child(root)
	body.add_child(UI.text(TITLE, "title"))
	body.add_child(UI.rule())
	var words := UI.text(TEXT, "body", Color(0, 0, 0, 0), true)
	words.name = "Words"
	UI.min_size(words, NOTE_WIDTH)
	body.add_child(words)
	_meter = UI.meter(0.0, UI.CYAN)
	_meter.name = "Progress"
	body.add_child(_meter)
	if _cancellable:
		var b := UI.button("Cancel", cancel)
		b.name = "Cancel"
		b.alignment = HORIZONTAL_ALIGNMENT_CENTER
		body.add_child(b)
		Callable(UI, "focus").bind(b).call_deferred()
	elif _previous != null:
		_previous.release_focus()


func _process(_delta: float) -> void:
	if _finished:
		return
	UI.set_meter(_meter, _world.check_saved_progress())
	if not _world.check_saved_done():
		return
	_close()
	_done.call(_world.check_saved_finish())


## The player no longer wants the save: nothing is loaded or asked.
func cancel() -> void:
	if _finished:
		return
	_world.check_saved_cancel()
	_close()


func _close() -> void:
	_finished = true
	# What the question gives the focus back to when it is cancelled.
	if is_instance_valid(_previous) and _previous.is_inside_tree():
		UI.focus(_previous)
	queue_free()


# Esc is this notice's alone, as it is the question's. One that cannot be cancelled takes every key.
func _input(event: InputEvent) -> void:
	if _finished:
		return
	var back: bool = KEYMAP.pressed(event, KEYMAP.CLOSE_PANEL) or (event is InputEventJoypadButton and event.is_action_pressed(&"ui_cancel"))
	if back and _cancellable:
		get_viewport().set_input_as_handled()
		cancel()
	elif not _cancellable and (event is InputEventKey or event is InputEventJoypadButton):
		get_viewport().set_input_as_handled()
