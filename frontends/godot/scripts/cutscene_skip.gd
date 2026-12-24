# SPDX-License-Identifier: GPL-3.0-or-later
#
# Skip a whole cutscene. Esc while a conversation line can be skipped
# shows "Press Esc again to skip" for about two seconds; a second Esc inside that
# window skips: the script sends the core's own SkipNode for each line in turn (one a
# tick) until a reply menu is shown, the conversation ends, or the core refuses (the
# conversation is paused, the node did not change). Every node's scripts still run in
# the core, so the world ends as it would after watching. Presentation only: the core
# accepts or refuses every SkipNode, and CotoroidWorld.dialogue_can_skip says what the
# core would accept (the content's Skippable flag, or any spoken line when the player
# allows skipping every cutscene; settings.gd).
#
# * A conversation that cannot be skipped now (not skippable under the content rule, a
#   reply menu, a script's pause) shows no prompt and Esc is left alone: it keeps its
#   other meanings (module.gd opens the pause menu).
# * While a skip is under way `is_skipping()` is true; module.gd ignores every input
#   other than Esc, and Esc is swallowed. The camera follows as usual.
# * Movies (PlayMovie, QueueMovie, PlayMovieQueue, a module change's movies) are not part of this skip:
#   scripts/movie_screen.gd shows them over everything and skips them itself (Esc, Space, Enter or a
#   click, when skippable). The core blocks nothing on a movie; the stepper holds the world while one
#   is pending.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

## The seconds the "press again" window lasts.
const WINDOW_SECONDS := 2.0
## Frames a queued skip may wait for the node to change before the core is taken to have
## refused it (3 s at 60 Hz).
const STALL_FRAMES := 180

var world
## Lines whose skip was sent since the last skip began (tests read it).
var lines_skipped := 0
## Why the last skip stopped: "menu", "ended", "refused" or "".
var stopped_because := ""

var _layer: CanvasLayer
var _label: Label
var _chip: PanelContainer
var _window := 0.0
var _skipping := false
var _queued_node := -2
var _idle_frames := 0


func setup(w, parent: Node) -> void:
	world = w
	_layer = CanvasLayer.new()
	_layer.name = "CutsceneSkip"
	_layer.layer = 12
	var root := Control.new()
	root.set_anchors_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_layer.add_child(root)
	# A framed line at the top centre, below the module's "Paused" chip.
	var margin := UI.margin(0.6)
	margin.set_anchors_preset(Control.PRESET_FULL_RECT)
	margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(margin)
	var column := VBoxContainer.new()
	column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(column, 0.0)
	margin.add_child(column)
	var spacer := Control.new()
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.min_size(spacer, 0.0, 3.0)
	column.add_child(spacer)
	_chip = PanelContainer.new()
	_chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	UI.frame(_chip, UI.DEEP, UI.LINE, 1.0, 0.45, 0.6)
	column.add_child(_chip)
	_label = UI.as_role(Label.new(), "", "body")
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chip.add_child(_label)
	_show(false)
	parent.add_child(_layer)
	UI.adopt(root)


func free_layer() -> void:
	if _layer != null and is_instance_valid(_layer):
		_layer.queue_free()


func is_skipping() -> bool:
	return _skipping


func prompt_visible() -> bool:
	return _label != null and _label.visible


func prompt_text() -> String:
	return _label.text if _label != null else ""


## Seconds left of the "press again" window (0 when none).
func window_left() -> float:
	return _window


## Esc was pressed and no panel took it. Returns true when this script used the key
## (the prompt, the skip, or a skip under way swallowing it); false leaves it to the
## scene's other meanings.
func handle_escape() -> bool:
	if _skipping:
		return true
	if not world.dialogue_can_skip():
		_disarm()
		return false
	if _window > 0.0:
		_disarm()
		_skipping = true
		_queued_node = -2
		_idle_frames = 0
		lines_skipped = 0
		stopped_because = ""
		_step()
		return true
	_window = WINDOW_SECONDS
	_label.text = "Press %s again to skip" % KEYMAP.hint(KEYMAP.SKIP_CUTSCENE).replace("Escape", "Esc")
	_show(true)
	return true


## Once a frame (module.gd's _process).
func update(delta: float) -> void:
	if _skipping:
		_step()
	elif _window > 0.0:
		_window -= delta
		if _window <= 0.0 or not world.dialogue_can_skip():
			_disarm()


func reset() -> void:
	_skipping = false
	_disarm()


# The chip and its label show together; the label's own flag is what the checks read.
func _show(on: bool) -> void:
	_chip.visible = on
	_label.visible = on


func _disarm() -> void:
	_window = 0.0
	if _label != null:
		_show(false)


# One frame of a skip: send SkipNode for the current line, once per node, and stop when
# nothing more can be skipped.
func _step() -> void:
	if not world.dialogue_active():
		_stop("ended")
		return
	if world.dialogue_awaiting_reply():
		_stop("menu")
		return
	if not world.dialogue_can_skip():
		_stop("refused")
		return
	var node: int = world.dialogue_node()
	if node != _queued_node:
		_queued_node = node
		_idle_frames = 0
		if world.skip_node() >= 0:
			lines_skipped += 1
		else:
			_stop("refused")
	else:
		_idle_frames += 1
		if _idle_frames > STALL_FRAMES:
			_stop("refused")


func _stop(why: String) -> void:
	_skipping = false
	stopped_because = why
