# SPDX-License-Identifier: GPL-3.0-or-later
#
# PadInput: the autoload (project.godot [autoload]) that knows which device the player last used and
# which input context owns the pad. Presentation only. API for every other script:
#
#   PadInput.is_pad() -> bool            the last input came from a gamepad (not keyboard / mouse)
#   PadInput.device_changed(pad: bool)   emitted when that flips
#   PadInput.force_pad(on: bool)         tests and screenshots: pin the device (and emit on change)
#   PadInput.push_context(ctx, holder)   a screen/mode takes the pad (WORLD is the default beneath)
#   PadInput.pop_context(owner)          removes that owner's entry wherever it sits in the stack
#   PadInput.context() -> StringName     the top context (&"world" when the stack is empty)
#   PadInput.has_context(name) -> bool   whether any live owner holds `name`
#
# Contexts (constants WORLD, WHEEL, HUB, SCREEN, DIALOGUE, TEXT, MINIGAME) are what gamepad.gd routes
# by. Entries whose owner was freed are dropped whenever the stack is read.
#
# Device rule (was in gamepad.gd and control_style.gd): a pad button, or a stick/trigger beyond 0.25,
# makes it a pad; a key press, a mouse button, or mouse motion over 3 px does not -- except motion
# while the mouse is captured (Mouse look generates it constantly). It listens in `_input`, before
# the GUI, and never marks an event handled.
#
# At start-up it also gives Godot's built-in ui_* actions the pad events they lack (A accept, B
# cancel, D-pad and left stick for navigation, LB/RB for page up/down), so every Control screen can
# be driven from a pad. These are not in keymap.gd's tables, so the Controls page does not list them.
extends Node

signal device_changed(pad: bool)

const WORLD := &"world"
const WHEEL := &"wheel"
const HUB := &"hub"
const SCREEN := &"screen"
const DIALOGUE := &"dialogue"
const TEXT := &"text"
const MINIGAME := &"minigame"
## Metadata on key events translated from a gamepad action.
const GAMEPAD_KEY := &"gamepad_key"

## A stick or trigger counts as the pad beyond this.
const DEADZONE := 0.25
## Mouse motion counts as the mouse beyond this many pixels in one event.
const MOUSE_PIXELS := 3.0

var _pad := false

## Tests: treat the mouse as captured.
var force_captured := false
## [{name: StringName, owner: WeakRef}], oldest first.
var _stack: Array = []


func _ready() -> void:
	add_ui_pad_events()


## Whether the last input came from a gamepad.
func is_pad() -> bool:
	return _pad


## Pins the device (tests, screenshots); emits `device_changed` when it flips.
func force_pad(on: bool) -> void:
	_set_pad(on)


func _input(event: InputEvent) -> void:
	if event is InputEventJoypadButton:
		_set_pad(true)
	elif event is InputEventJoypadMotion:
		if absf((event as InputEventJoypadMotion).axis_value) > DEADZONE:
			_set_pad(true)
	elif event is InputEventKey:
		# Gamepad actions routed through the keymap still came from the pad.
		if event.pressed and not event.has_meta(GAMEPAD_KEY):
			_set_pad(false)
	elif event is InputEventMouseButton:
		if (event as InputEventMouseButton).pressed:
			_set_pad(false)
	elif event is InputEventMouseMotion:
		if not mouse_captured() and (event as InputEventMouseMotion).relative.length() > MOUSE_PIXELS:
			_set_pad(false)


## Whether the mouse is captured (Mouse look). `force_captured` pins it for tests, since a headless run cannot capture.
func mouse_captured() -> bool:
	return force_captured or Input.mouse_mode == Input.MOUSE_MODE_CAPTURED


func _set_pad(on: bool) -> void:
	if on == _pad:
		return
	_pad = on
	device_changed.emit(on)


# --------------------------------------------------------------- contexts ----

## `holder` takes the pad for context `ctx`. Pushing the same holder again moves it to the top.
func push_context(ctx: StringName, holder: Object) -> void:
	pop_context(holder)
	_stack.append({"name": ctx, "owner": weakref(holder)})


## Removes `holder`'s entry wherever it is in the stack.
func pop_context(holder: Object) -> void:
	_prune()
	for i in range(_stack.size() - 1, -1, -1):
		if _stack[i]["owner"].get_ref() == holder:
			_stack.remove_at(i)


## The top context, &"world" when nothing holds the pad.
func context() -> StringName:
	_prune()
	return _stack[-1]["name"] if not _stack.is_empty() else WORLD


## Whether any live owner holds `name`.
func has_context(ctx: StringName) -> bool:
	_prune()
	for e in _stack:
		if e["name"] == ctx:
			return true
	return false


func _prune() -> void:
	var i := _stack.size() - 1
	while i >= 0:
		if _stack[i]["owner"].get_ref() == null:
			_stack.remove_at(i)
		i -= 1


# ------------------------------------------------------------ ui_* actions ----

## Adds the pad events the built-in ui_* actions lack. Idempotent.
func add_ui_pad_events() -> void:
	_ensure_button(&"ui_accept", JOY_BUTTON_A)
	_ensure_button(&"ui_cancel", JOY_BUTTON_B)
	_ensure_button(&"ui_up", JOY_BUTTON_DPAD_UP)
	_ensure_button(&"ui_down", JOY_BUTTON_DPAD_DOWN)
	_ensure_button(&"ui_left", JOY_BUTTON_DPAD_LEFT)
	_ensure_button(&"ui_right", JOY_BUTTON_DPAD_RIGHT)
	_ensure_axis(&"ui_up", JOY_AXIS_LEFT_Y, -1.0)
	_ensure_axis(&"ui_down", JOY_AXIS_LEFT_Y, 1.0)
	_ensure_axis(&"ui_left", JOY_AXIS_LEFT_X, -1.0)
	_ensure_axis(&"ui_right", JOY_AXIS_LEFT_X, 1.0)
	_ensure_button(&"ui_page_up", JOY_BUTTON_LEFT_SHOULDER)
	_ensure_button(&"ui_page_down", JOY_BUTTON_RIGHT_SHOULDER)


func _ensure_button(action: StringName, button: int) -> void:
	if not InputMap.has_action(action):
		return
	for e in InputMap.action_get_events(action):
		if e is InputEventJoypadButton and (e as InputEventJoypadButton).button_index == button:
			return
	var ev := InputEventJoypadButton.new()
	ev.button_index = button as JoyButton
	InputMap.action_add_event(action, ev)


func _ensure_axis(action: StringName, axis: int, direction: float) -> void:
	if not InputMap.has_action(action):
		return
	for e in InputMap.action_get_events(action):
		if e is InputEventJoypadMotion and (e as InputEventJoypadMotion).axis == axis \
				and signf((e as InputEventJoypadMotion).axis_value) == direction:
			return
	var ev := InputEventJoypadMotion.new()
	ev.axis = axis as JoyAxis
	ev.axis_value = direction
	InputMap.action_add_event(action, ev)
