# SPDX-License-Identifier: GPL-3.0-or-later
#
# The control style of the world view (Settings "Controls"; a trial on branch
# action-camera):
#   * Mouse look (default): the cursor is hidden and captured, the mouse turns the camera, the camera sits
#     over the leader's shoulder and a reticle marks the screen centre. The soft target
#     (soft_target.gd) is the hover: it gets the halo and the name, the HUD's keys act on it, and the
#     left button acts on it as the Cursor click would. Caps Lock shows the cursor while it is wanted
#     (portraits, the action bar); tactical pause and screens show it automatically.
#   * Cursor: the free cursor, the right button held turns the camera (module.gd).
# A gamepad (gamepad.gd) always uses the soft target; the cursor hides while it plays.
# Presentation only: the clicks end in the same Interact and Attack commands as before.
extends Node

const SETTINGS := preload("res://scripts/settings.gd")
const POINTER := preload("res://scripts/pointer.gd")
const SOFT_TARGET := preload("res://scripts/soft_target.gd")
const UI := preload("res://scripts/ui_kit.gd")

## Radians the camera turns for each pixel the mouse moves, at Normal sensitivity.
const MOUSE_RADIANS := 0.0035
## A lock (next/previous target) ends once the camera has turned this far (radians) since.
const LOCK_TURN := 0.6
## How fast the camera moves between the Cursor framing and the shoulder framing (per second).
const SHOULDER_RATE := 4.0

## The last input came from a gamepad: the PadInput autoload tracks it (pad_input.gd); this is a view of it,
## kept so callers and tests that set it still work (setting it pins the device).
var pad_active: bool:
	get:
		return _pad_input() != null and _pad_input().is_pad()
	set(value):
		if _pad_input() != null:
			_pad_input().force_pad(value)
## The player showed the cursor in Mouse look (Caps Lock); cleared when a screen takes the world.
var cursor_freed := false
## Whether the mouse is captured this frame (Mouse look over the world).
var captured := false
## Tactical pause has released the mouse to the HUD.
var planning := false
## Tests: soft targeting on without a window (a headless run cannot capture the mouse).
var force_soft := false
## The current soft target (-1: none) and the target the player cycled to.
var target := -1
var locked := -1
## 0 = the Cursor framing, 1 = over the shoulder; eased.
var shoulder := 0.0
## Whether the soft target is a hostile (the reticle turns red).
var target_hostile := false

var _allowed := false
var _lock_turn := 0.0
var _layer: CanvasLayer
var _reticle: Control


func _ready() -> void:
	_layer = CanvasLayer.new()
	_layer.layer = 4
	add_child(_layer)
	_reticle = Control.new()
	_reticle.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_reticle.set_anchors_preset(Control.PRESET_FULL_RECT)
	_reticle.draw.connect(_draw_reticle)
	_reticle.visible = false
	_layer.add_child(_reticle)


## Whether the saved style is Mouse look.
static func mouse_look_style() -> bool:
	return String(SETTINGS.get_value(SETTINGS.CONTROL_STYLE)) == "mouse_look"


## Whether the screen centre is the pointer: Mouse look with the cursor hidden, or a gamepad.
func soft_targeting() -> bool:
	return _allowed and not planning and (captured or pad_active or force_soft)


## Once a frame. `world_allowed`: the world view has the screen (no menu, panel, conversation,
## cutscene or minigame) and the module is loaded.
func update(world_allowed: bool, delta: float, tactical_pause := false) -> void:
	_allowed = world_allowed
	if not world_allowed:
		cursor_freed = false
	var mouse_look := mouse_look_style()
	planning = mouse_look and world_allowed and tactical_pause and not pad_active
	var headless := DisplayServer.get_name() == "headless"
	var focused := not headless and get_window() != null and get_window().has_focus()
	captured = mouse_look and world_allowed and not planning and not cursor_freed and focused
	if not headless:
		var mode := Input.MOUSE_MODE_VISIBLE
		if captured:
			mode = Input.MOUSE_MODE_CAPTURED
		elif pad_active and world_allowed and focused:
			mode = Input.MOUSE_MODE_HIDDEN
		if Input.mouse_mode != mode:
			Input.mouse_mode = mode
	var soft := soft_targeting()
	POINTER.centre = soft
	if not soft:
		target = -1
		locked = -1
	if not planning:
		shoulder = move_toward(shoulder, 1.0 if soft else 0.0, SHOULDER_RATE * delta)
	_reticle.visible = soft and bool(SETTINGS.get_value(SETTINGS.SHOW_RETICLE))
	_reticle.queue_redraw()


## The speed factor of a 0..100 sensitivity setting: 1 at 50, doubled or halved every 25 points
## (0 = a quarter, 100 = four times).
static func sensitivity_scale(setting: int) -> float:
	return pow(2.0, (float(clampi(setting, 0, 100)) - 50.0) / 25.0)


## The camera turn (yaw, pitch) for a mouse move of `relative` pixels, or (`from_stick`) a stick's
## push already scaled to pixels a frame. Counts toward ending a lock.
func look(relative: Vector2, from_stick := false) -> Vector2:
	var key := SETTINGS.STICK_SENSITIVITY if from_stick else SETTINGS.MOUSE_SENSITIVITY
	var sens := sensitivity_scale(int(SETTINGS.get_value(key))) * MOUSE_RADIANS
	var invert := bool(SETTINGS.get_value(SETTINGS.INVERT_LOOK))
	var turn := Vector2(-relative.x * sens, (relative.y if invert else -relative.y) * sens)
	if locked >= 0:
		_lock_turn += absf(turn.x) + absf(turn.y)
		if _lock_turn > LOCK_TURN:
			locked = -1
	return turn


## The player cycled to `index` (next/previous target): it stays the target until the camera turns
## away or it is no longer offered.
func lock(index: int) -> void:
	locked = index
	_lock_turn = 0.0
	target = index


## Picks this frame's soft target from the candidate rows (soft_target.gd).
func choose(rows: Array, centre_hit: int) -> int:
	target = SOFT_TARGET.choose(rows, target, locked, centre_hit)
	if locked >= 0 and target != locked:
		locked = -1
	return target


## Caps Lock: show the cursor, or hide it and look again (Mouse look only).
func toggle_cursor() -> void:
	if mouse_look_style() and not planning:
		cursor_freed = not cursor_freed


## F11: the other style, saved. Returns its name for a notice.
func switch_style() -> String:
	var next := "cursor" if mouse_look_style() else "mouse_look"
	SETTINGS.set_value(SETTINGS.CONTROL_STYLE, next)
	cursor_freed = false
	return "Mouse look controls" if next == "mouse_look" else "Cursor controls"


## The reticle is a small dot with a faint dark edge (replacing the ring): dim white
## at rest; on a soft target it turns gold (red for a hostile) and grows by half.
func _draw_reticle() -> void:
	var size := _reticle.get_viewport_rect().size
	var c := size * 0.5
	var r := maxf(1.5, float(UI.u) * 0.11)
	var colour := Color(1, 1, 1, 0.7)
	if target >= 0:
		r *= 1.5
		colour = Color(1.0, 0.45, 0.4, 0.95) if target_hostile else Color(UI.GOLD, 0.95)
	_reticle.draw_circle(c, r + 1.0, Color(0, 0, 0, 0.45), true, -1.0, true)
	_reticle.draw_circle(c, r, colour, true, -1.0, true)


func _pad_input() -> Node:
	return (Engine.get_main_loop() as SceneTree).root.get_node_or_null("PadInput")
