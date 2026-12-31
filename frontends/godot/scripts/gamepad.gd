# SPDX-License-Identifier: GPL-3.0-or-later
#
# The gamepad in the world view (controller interface, piece 2, layout).
# In-world play only: every screen owns the pad through Godot's ui_* actions (pad_input.gd), so in
# any other context this node does nothing, and the sticks never move the leader. It routes by
# `PadInput.context()`:
#
#   WORLD      the table below
#   WHEEL      the Force wheel (force_wheel.gd, a child made here) owns the buttons; this node only
#              keeps the trigger state, feeds the wheel the right stick and tells it LT came up
#   DIALOGUE   (or `in_dialogue` true)  A continue, B / Start skip
#   MINIGAME   Start opens the pause menu, nothing else (minigame_view.gd reads the sticks, A, X and RT itself)
#   SCREEN / HUB / TEXT   nothing
#
#   Left stick      move (camera-relative, like WASD; a light push walks)
#   Right stick     turn the camera; with LT held and powers known or Stealth at hand, opens the Force wheel
#   A               act on the soft target (talk, open, use, attack); confirm an aimed power or throw; in a conversation, continue
#   B               cancel: close the open panel or the aim, else remove the last queued order
#   X               attack the target / confirm an aimed use (Enter)
#   Y               next party member
#   LB / RB         previous / next enemy (locks the soft target); in a friendly-item aim the previous / next
#                   party member takes the item; in a thrown-item aim they snap the throw to the enemy
#   Hold RT + A B X Y   weapon slots 1-4 (the first four attack/mode slots of the bar, queued)
#   Hold LT + A B X Y   Force slots 1-4 (the first four power slots of the bar, queued)
#   Hold RT + D-pad right   quick shield
#   Hold LT + D-pad up      the leader's Force forms (KotOR II; quick item 1 while the leader has none)
#   D-pad           up quick item 1, right quick item 2, left quick throw (aims first),
#                   down: tap removes the last queued order, hold 0.4 s clears them all
#   L3              click walk on/off; hold 0.25 s shows the hovered character's hit-chance reasons while held
#   R3              recentre the camera behind the leader (`recentre`)
#   View (Back)     tactical pause
#   Start           open the hub (`open_hub`)
#   A bare trigger tap does nothing.
#
# Hooks the module scene gives (module.gd `_build_controls`): the callables `act`, `turn`, `may_move`,
# `in_dialogue`, `cancel_wanted` and the objects `world`, `control` as before, and NEW:
#   `hud`         the CombatHud (chords, party/aim stepping, the wheel's power defaults)
#   `actions`     the ActionsPanel (armed use); defaults to `hud.actions`
#   `open_hub`    Callable, Start (called only if valid)
#   `recentre`    Callable, R3 (called only if valid)
# Test hooks: `key_sink` (Callable(action) taking the place of the key press), `axis_source` (Callable(axis: int) -> float, default Input.get_joy_axis on the first pad)
# and `pad_connected` (Callable() -> bool).
#
# The table is the default layout. The player can move the actions of keymap.gd PAD_REBINDABLE
# (Controls page), and a press does the action on that button now; a tap or hold goes with its
# action. The rest of the table is fixed. A button with no action does what is its own: A acts, B
# removes the last order, L3 clicks walk, R3 recentres. An action put there takes its place; closing
# the panel (B), confirming an aim (A) and choosing while one is armed (LB / RB) still come first.
#
# Buttons other than the chords press the bound key of a key-map action (keymap.gd `key_event`)
# through the normal input path, so a rebind moves the pad with it and every panel sees a key.
# The sticks hold the movement actions in the Rust adapter (CotoroidWorld.input_action), the same
# names the keys hold. Presentation and input only.
extends Node

const KEYMAP := preload("res://scripts/keymap.gd")
const FORCE_WHEEL := preload("res://scripts/force_wheel.gd")

const DEADZONE := 0.25
## A stick direction holds its movement action beyond this.
const PUSH := 0.35
## Below this push the leader walks.
const WALK_BELOW := 0.7
## The right stick at full tilt, in mouse pixels a second (control_style.gd `look` scales them).
const LOOK_PIXELS := 700.0
## A trigger counts as held beyond this and as let go below TRIGGER_RELEASE (a little hysteresis).
const TRIGGER_PRESS := 0.5
const TRIGGER_RELEASE := 0.3
## The right stick past this, with LT held, opens the wheel.
const WHEEL_PUSH := 0.5
const L3_HOLD_SECONDS := 0.25
const CLEAR_HOLD_SECONDS := 0.4

var act: Callable
var turn: Callable
var may_move: Callable
var in_dialogue: Callable
var cancel_wanted: Callable
var open_hub: Callable
var recentre: Callable
var axis_source: Callable
var key_sink: Callable
var pad_connected: Callable
var world
var control
var hud
var actions

var _held := {}
var _walk_latched := false
var _lt := false
var _rt := false
var _chord: StringName = &""
var _release_next: Array = []
var _route_was: StringName = &""
# L3 is down and its release may toggle walking.
var _l3_down := false
# The button holding the hit-chance reasons (-1: none), and whether they show yet.
var _terms_button := -1
var _terms_time := 0.0
var _terms_held := false
# The button that removes the last order on a tap and clears them all on a hold (-1: not down).
var _clear_button := -1
var _clear_time := 0.0
var _clear_fired := false
var _wheel: Node = null


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventJoypadMotion:
		_on_axis(event.axis, event.axis_value)
		return
	if not (event is InputEventJoypadButton):
		return
	var button: int = event.button_index
	var route := _route()
	if route == &"wheel":
		if event.pressed and _wheel != null:
			_wheel.press(button)
		return
	if route == &"dialogue":
		if event.pressed:
			if button == JOY_BUTTON_A:
				_press(KEYMAP.DIALOGUE_CONTINUE)
			elif button == JOY_BUTTON_B or button == JOY_BUTTON_START:
				_press(KEYMAP.SKIP_CUTSCENE)
		return
	if route == &"minigame":
		if event.pressed and button == JOY_BUTTON_START:
			_press(KEYMAP.CLOSE_PANEL)
		return
	if route != &"world":
		return
	# Releases that matter: a click or hold, and a tap or hold.
	if not event.pressed:
		_released(button)
		return
	_on_button(button)


func _on_button(button: int) -> void:
	# A trigger held: the face buttons are the chord's slots.
	var face := _face_index(button)
	if face >= 0 and (_rt or _lt):
		if hud != null:
			hud.press_chord(&"weapon" if _chord == &"weapon" else &"force", face)
		return
	if button == JOY_BUTTON_DPAD_RIGHT and _rt:
		_press(KEYMAP.QUICK_SHIELD)
		return
	if button == JOY_BUTTON_DPAD_UP and _lt and hud != null and hud.has_forms():
		_press(KEYMAP.OPEN_FORMS)
		return
	match button:
		JOY_BUTTON_START:
			if open_hub.is_valid():
				open_hub.call()
			return
		JOY_BUTTON_A:
			if _aim_armed() and hud != null and hud.confirm_aim():
				return
		JOY_BUTTON_B:
			if cancel_wanted.is_valid() and bool(cancel_wanted.call()):
				_press(KEYMAP.CLOSE_PANEL)
				return
		JOY_BUTTON_LEFT_SHOULDER:
			if _choose_armed(-1):
				return
		JOY_BUTTON_RIGHT_SHOULDER:
			if _choose_armed(1):
				return
	var action := _action_on(button)
	if button == JOY_BUTTON_LEFT_STICK:
		_l3_down = action == &"" or action == KEYMAP.SHOW_HIT_TERMS
	match action:
		&"":
			_on_free_button(button)
		KEYMAP.CLEAR_LAST_ORDER:
			_clear_button = button
			_clear_time = 0.0
			_clear_fired = false
		KEYMAP.SHOW_HIT_TERMS:
			_end_terms()
			_terms_button = button
			_terms_time = 0.0
			# L3 waits, to tell a hold from the click that toggles walking.
			if button != JOY_BUTTON_LEFT_STICK:
				_show_terms()
		_:
			_press(action)


# What a button does when the player has no action on it.
func _on_free_button(button: int) -> void:
	match button:
		JOY_BUTTON_A:
			if act.is_valid():
				act.call()
		JOY_BUTTON_B:
			_press(KEYMAP.CLEAR_LAST_ORDER)
		JOY_BUTTON_RIGHT_STICK:
			if recentre.is_valid():
				recentre.call()


# The rebindable action on a pad button now, or "".
static func _action_on(button: int) -> StringName:
	for action in KEYMAP.PAD_REBINDABLE:
		if KEYMAP.pad_button(action) == button:
			return action
	return &""


# A=0 B=1 X=2 Y=3 for the chords, else -1.
static func _face_index(button: int) -> int:
	match button:
		JOY_BUTTON_A:
			return 0
		JOY_BUTTON_B:
			return 1
		JOY_BUTTON_X:
			return 2
		JOY_BUTTON_Y:
			return 3
	return -1


func _actions_node() -> Node:
	if actions != null:
		return actions
	return hud.actions if hud != null else null


# The kind of the armed use ("friend_item", "item", "power", ...), or "".
func _armed_kind() -> String:
	var a := _actions_node()
	if a == null or not a.armed():
		return ""
	return str(a.armed_use().get("kind", ""))


func _aim_armed() -> bool:
	return _armed_kind() != ""


# While a use that a bumper chooses for is armed, chooses and returns true.
func _choose_armed(direction: int) -> bool:
	var kind := _armed_kind()
	if kind == "friend_item" and hud != null:
		hud.step_party_target(direction)
	elif kind == "item" and hud != null:
		hud.snap_aim(direction)
	else:
		return false
	return true


# Ends what the button held, by what it started when pressed.
func _released(button: int) -> void:
	var held_terms := false
	if button == _terms_button:
		held_terms = _terms_held
		_end_terms()
	if button == JOY_BUTTON_LEFT_STICK and _l3_down:
		_l3_down = false
		if not held_terms:
			_walk_latched = not _walk_latched
	if button == _clear_button:
		_clear_button = -1
		if not _clear_fired:
			_press(KEYMAP.CLEAR_LAST_ORDER)


func _show_terms() -> void:
	_terms_held = true
	Input.action_press(KEYMAP.SHOW_HIT_TERMS)


func _end_terms() -> void:
	if _terms_held:
		Input.action_release(KEYMAP.SHOW_HIT_TERMS)
	_terms_held = false
	_terms_button = -1


func _on_axis(axis: int, value: float) -> void:
	if axis != JOY_AXIS_TRIGGER_LEFT and axis != JOY_AXIS_TRIGGER_RIGHT:
		return
	var left := axis == JOY_AXIS_TRIGGER_LEFT
	var was: bool = _lt if left else _rt
	var now := was
	if value > TRIGGER_PRESS:
		now = true
	elif value < TRIGGER_RELEASE:
		now = false
	if now == was:
		return
	if left:
		_lt = now
	else:
		_rt = now
	if now:
		_chord = &"force" if left else &"weapon"
	elif _lt:
		_chord = &"force"
	elif _rt:
		_chord = &"weapon"
	else:
		_chord = &""
	if left and not now and _wheel != null and _wheel.is_open():
		_wheel.release_trigger()
	_show_chord()


func _show_chord() -> void:
	if hud != null:
		hud.set_chord(_chord if _route() == &"world" else &"")


# What owns the pad now: "world", "wheel", "dialogue" or "other" things that leave it alone.
func _route() -> StringName:
	var pad := get_node_or_null("/root/PadInput")
	var ctx: StringName = pad.context() if pad != null else &"world"
	if ctx == &"world" and in_dialogue.is_valid() and bool(in_dialogue.call()):
		return &"dialogue"
	return ctx


func _process(delta: float) -> void:
	for ev in _release_next:
		Input.parse_input_event(ev)
	_release_next.clear()
	if world == null:
		return
	var route := _route()
	if route != _route_was:
		_route_changed(_route_was, route)
		_route_was = route
	var moving: bool = route == &"world" and _connected() and may_move.is_valid() and bool(may_move.call())
	var stick := Vector2.ZERO
	var look := Vector2.ZERO
	if _connected():
		stick = Vector2(_axis(JOY_AXIS_LEFT_X), _axis(JOY_AXIS_LEFT_Y))
		look = Vector2(_axis(JOY_AXIS_RIGHT_X), _axis(JOY_AXIS_RIGHT_Y))
	if stick.length() < DEADZONE or not moving:
		stick = Vector2.ZERO
	var push := clampf((stick.length() - DEADZONE) / (1.0 - DEADZONE), 0.0, 1.0)
	_hold(KEYMAP.MOVE_FORWARD, stick.y < -PUSH)
	_hold(KEYMAP.MOVE_BACK, stick.y > PUSH)
	_hold(KEYMAP.STRAFE_LEFT, stick.x < -PUSH)
	_hold(KEYMAP.STRAFE_RIGHT, stick.x > PUSH)
	_hold(KEYMAP.WALK, stick != Vector2.ZERO and (_walk_latched or push < WALK_BELOW))
	if route == &"wheel":
		if _wheel != null:
			_wheel.feed_stick(look)
		return
	if route != &"world":
		return
	_tick_holds(delta)
	# LT held with something on the wheel: the right stick opens the wheel instead of turning the camera.
	if _lt and _can_wheel():
		if look.length() > WHEEL_PUSH:
			_open_wheel()
		return
	if look.length() > DEADZONE and moving:
		# Squared response: fine aim near the centre, a quick turn at full tilt.
		var scaled := look * look.length() * LOOK_PIXELS * delta
		turn.call(control.look(scaled, true))


# The pad's context changed: entering the world lets go of any GUI focus (A is also ui_accept, so it
# must never press a leftover button); leaving it lets go of everything held.
func _route_changed(_from: StringName, to: StringName) -> void:
	if to == &"world":
		var vp := get_viewport()
		if vp != null:
			vp.gui_release_focus()
	if to != &"world" and to != &"wheel":
		_chord = &""
		_drop_holds()
	_show_chord()


# Ends every tap or hold under way without doing what it was for: whoever has the pad now sees the release.
func _drop_holds() -> void:
	_l3_down = false
	_clear_button = -1
	_end_terms()


func _tick_holds(delta: float) -> void:
	if _terms_button >= 0 and not _terms_held:
		_terms_time += delta
		if _terms_time >= L3_HOLD_SECONDS:
			_show_terms()
	if _clear_button >= 0 and not _clear_fired:
		_clear_time += delta
		if _clear_time >= CLEAR_HOLD_SECONDS:
			_clear_fired = true
			_press(KEYMAP.CLEAR_ALL_ORDERS)


# Whether the wheel has something to show: a power the leader knows, or Stealth.
func _can_wheel() -> bool:
	return world != null and hud != null and not FORCE_WHEEL.offered(world, hud).is_empty()


func _open_wheel() -> void:
	if _wheel == null:
		_wheel = FORCE_WHEEL.new()
		_wheel.name = "ForceWheel"
		add_child(_wheel)
	_wheel.world = world
	_wheel.hud = hud
	_wheel.actions = _actions_node()
	if _wheel.open():
		_drop_holds()
	_chord = &"force"
	_show_chord()


## Forgets what the sticks held (the adapter let go of every key: the window lost focus).
func forget() -> void:
	_held.clear()


func _connected() -> bool:
	if pad_connected.is_valid():
		return bool(pad_connected.call())
	return not Input.get_connected_joypads().is_empty()


func _axis(axis: int) -> float:
	if axis_source.is_valid():
		return float(axis_source.call(axis))
	var pads := Input.get_connected_joypads()
	return Input.get_joy_axis(int(pads[0]), axis) if not pads.is_empty() else 0.0


# Holds or lets go of a movement action in the Rust adapter, only on a change (a key held on the
# keyboard at the same time is let go with the stick: one adapter, one held set).
func _hold(action: StringName, down: bool) -> void:
	if bool(_held.get(action, false)) == down:
		return
	_held[action] = down
	world.input_action(action, down)


# Presses an action's bound key now and lets it go on the next frame.
func _press(action: StringName) -> void:
	if key_sink.is_valid():
		key_sink.call(action)
		return
	var down := KEYMAP.key_event(action, true)
	if down == null:
		return
	down.set_meta(PadInput.GAMEPAD_KEY, true)
	Input.parse_input_event(down)
	_release_next.append(KEYMAP.key_event(action, false))
