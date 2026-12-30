# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the Force wheel (scripts/force_wheel.gd, opened and fed by gamepad.gd): LT held and the
# right stick pushed opens it (and takes the WHEEL context and the pause), the stick's direction picks a
# segment, LB/RB step the picked line's tier, D-pad left/right turn pages, releasing LT casts a help power
# or arms a hostile one, nothing picked or B cancels, and the pause setting restores the previous clock
# state. Uses the HUD smoke's stand-in world. Prints FORCE_WHEEL_OK.
extends Node

const HUD_SMOKE := preload("res://smoke/combat_hud.gd")
const HUD := preload("res://scripts/combat_hud.gd")
const GAMEPAD := preload("res://scripts/gamepad.gd")
const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const SETTINGS := preload("res://scripts/settings.gd")

const TEMP_BARS := "user://force_wheel_smoke_bars.cfg"

var _failures := 0


class PadWorld extends HUD_SMOKE.StubWorld:
	func input_action(_action: StringName, _down: bool) -> bool:
		return true

	func set_tactical_pause(on: bool) -> void:
		paused = on


class CtlStub extends RefCounted:
	func look(v: Vector2, _flag: bool) -> Vector2:
		return v


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("force_wheel FAIL: %s" % what)


func _power(spell: int, label: String, hostile: bool, line := -1, tier := 0) -> Dictionary:
	var p := {"spell": spell, "label": label, "cost": 5, "range_mm": 10000, "hostile": hostile, "affordable": true, "tier": tier}
	if line >= 0:
		p["line"] = line
	return p


func _ready() -> void:
	KEYMAP.install()
	DirAccess.remove_absolute(ProjectSettings.globalize_path(TEMP_BARS))
	var world := PadWorld.new()
	add_child(world)
	world.rows = [{"entity": 0, "leader": true, "player": true, "alive": true, "tag": "", "hp": 30, "max_hp": 40, "fp": 12, "max_fp": 20,
		"in_combat": false, "current": {}, "has_round": false, "round_start": 0, "round_hit": 0, "round_visual_end": -1, "round_end": 0,
		"orders": [], "next_free_item": -1, "tick": 100}]
	world.powers = [_power(20, "Stun", true), _power(11, "Heal", false), _power(30, "Push", true, 30, 0), _power(31, "Whirlwind", true, 30, 1)]
	for n in 7:
		world.powers.append(_power(40 + n, "Aid %d" % n, false))
	# A conversation power is not on the wheel (ADR-0047 amendment 8): the counts below leave it out.
	var trick := _power(6, "Trick", false)
	trick["conversation"] = true
	world.powers.push_front(trick)
	var camera := Camera3D.new()
	add_child(camera)
	camera.current = true
	var actions: Node = ACTIONS_PANEL.new()
	add_child(actions)
	actions.setup(world)
	var hud: CanvasLayer = HUD.new()
	add_child(hud)
	hud.setup(world)
	hud.bar.path = TEMP_BARS
	hud.camera = camera
	hud.actions = actions
	hud.node_of = func(_i: int) -> Node3D: return null
	hud.hovered_of = func() -> int: return -1
	hud.blocked_of = func() -> bool: return false
	actions.commands.notice = Callable(hud, "show_notice")
	hud.update(0.1)

	var axes := {JOY_AXIS_RIGHT_X: 0.0, JOY_AXIS_RIGHT_Y: 0.0}
	var turned: Array = []
	var pad: Node = GAMEPAD.new()
	pad.world = world
	pad.control = CtlStub.new()
	pad.hud = hud
	pad.actions = actions
	pad.act = func() -> void: pass
	pad.turn = func(v: Vector2) -> void: turned.append(v)
	pad.may_move = func() -> bool: return true
	pad.in_dialogue = func() -> bool: return false
	pad.cancel_wanted = func() -> bool: return false
	pad.axis_source = func(a: int) -> float: return float(axes.get(a, 0.0))
	pad.pad_connected = func() -> bool: return true
	pad.key_sink = func(_action: StringName) -> void: pass
	add_child(pad)
	var pad_input := get_node("/root/PadInput")
	pad._process(0.016)

	_check(bool(SETTINGS.defaults()[SETTINGS.COMBAT_PAUSE_WHEEL]), "the wheel pauses by default")
	SETTINGS.set_value(SETTINGS.COMBAT_PAUSE_WHEEL, true)

	# LT alone, or a stick with no LT, opens nothing.
	axes[JOY_AXIS_RIGHT_Y] = -1.0
	pad._process(0.016)
	_check(pad._wheel == null and not turned.is_empty(), "the right stick alone turns the camera and opens no wheel")
	axes[JOY_AXIS_RIGHT_Y] = 0.0
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 1.0)
	pad._process(0.016)
	_check(pad._wheel == null, "LT alone opens nothing")
	turned.clear()

	# LT + the stick opens it; the pause is taken, the camera does not turn.
	axes[JOY_AXIS_RIGHT_Y] = -1.0
	pad._process(0.016)
	var wheel: Node = pad._wheel
	_check(wheel != null and wheel.is_open(), "LT held and the stick pushed opens the wheel")
	_check(pad_input.context() == pad_input.WHEEL, "it takes the pad (WHEEL context)")
	_check(world.paused, "it holds the clock")
	pad._process(0.016)
	_check(turned.is_empty(), "the camera stays put")
	_check(wheel.page_lines().size() == 8 and wheel.page_count() == 2, "ten lines: eight on a page, two pages (%d)" % wheel.page_lines().size())
	_check(wheel.selected() == 0 and wheel.selected_line() == 20, "the stick pointing up picks the first line")

	# Direction picks a segment; tiers step with the bumpers.
	_stick(axes, pad, 1.0, 0.0)
	_check(wheel.selected() == 2 and wheel.selected_line() == 30, "right picks the third of eight, the two-tier line")
	_check(wheel.default_index(wheel.page_lines()[2]) == 1, "its default is the highest tier")
	_btn(pad, JOY_BUTTON_LEFT_SHOULDER)
	_check(hud.bar.power_default("player", 30) == 30, "LB steps the tier down and stores it on the bar: %d" % hud.bar.power_default("player", 30))
	_btn(pad, JOY_BUTTON_LEFT_SHOULDER)
	_check(hud.bar.power_default("player", 30) == 30, "and stops at the lowest")
	_btn(pad, JOY_BUTTON_RIGHT_SHOULDER)
	_check(hud.bar.power_default("player", 30) == 31, "RB steps it back up")
	_btn(pad, JOY_BUTTON_LEFT_SHOULDER)
	_stick(axes, pad, 0.0, 1.0)
	_check(wheel.selected() == 4, "down picks the fifth")
	_stick(axes, pad, 0.2, 0.0)
	_check(wheel.selected() == -1, "a centred stick picks none")
	_stick(axes, pad, 1.0, 0.0)

	# Releasing LT casts: a hostile line arms its aim at the default tier.
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(not wheel.is_open() and pad_input.context() == pad_input.WORLD, "LT let go closes the wheel and gives the pad back")
	_check(not world.paused, "and puts the clock back")
	_check(actions.armed() and actions.armed_use()["kind"] == "power" and int(actions.armed_use()["id"]) == 30, "a hostile power arms its aim at the chosen tier: %s" % [actions.armed_use()])
	actions.disarm()

	# A help power casts at once, on the leader.
	world.calls.clear()
	_open(pad, axes, 0.7071, -0.7071)
	_check(wheel.selected_line() == 11, "up and right picks the second line")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.calls.back() == ["cast_power", 11, -1], "a help power is cast on the leader: %s" % [world.calls.back() if not world.calls.is_empty() else null])
	_check(not actions.armed(), "and arms nothing")

	# Nothing picked: cancel.
	world.calls.clear()
	_open(pad, axes, 0.0, -1.0)
	_stick(axes, pad, 0.0, 0.0)
	_check(wheel.selected() == -1, "the stick let go picks none")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(not wheel.is_open() and world.calls.is_empty() and not actions.armed(), "released with nothing picked: cancelled")

	# B cancels, and a held LT does not cast afterwards.
	_open(pad, axes, 0.7071, -0.7071)
	_btn(pad, JOY_BUTTON_B)
	_check(not wheel.is_open() and pad_input.context() == pad_input.WORLD and not world.paused, "B closes the wheel")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.calls.is_empty(), "and letting go of LT afterwards casts nothing")

	# Pages.
	_open(pad, axes, 0.0, -1.0)
	_btn(pad, JOY_BUTTON_DPAD_RIGHT)
	_check(wheel.page() == 1 and wheel.page_lines().size() == 2 and wheel.selected() == -1, "D-pad right: the second page, two lines")
	_stick(axes, pad, 0.0, -1.0)
	_check(wheel.selected_line() == 45, "a page-two line: %d" % wheel.selected_line())
	_btn(pad, JOY_BUTTON_DPAD_RIGHT)
	_check(wheel.page() == 0, "D-pad right again wraps to page one")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)

	# The pause: a clock already held stays held; the setting off leaves it alone.
	world.paused = true
	_open(pad, axes, 0.0, -1.0)
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.paused, "a clock that was already held is still held")
	world.paused = false
	SETTINGS.set_value(SETTINGS.COMBAT_PAUSE_WHEEL, false)
	_open(pad, axes, 0.0, -1.0)
	_check(wheel.is_open() and not world.paused, "with the setting off the wheel does not pause")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(not world.paused, "and does not unpause")
	world.paused = true
	_open(pad, axes, 0.0, -1.0)
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.paused, "with the setting off a held clock stays held")
	world.paused = false
	SETTINGS.set_value(SETTINGS.COMBAT_PAUSE_WHEEL, true)

	# No powers: no wheel, the stick turns the camera.
	world.powers = []
	turned.clear()
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 1.0)
	axes[JOY_AXIS_RIGHT_X] = 1.0
	axes[JOY_AXIS_RIGHT_Y] = 0.0
	pad._process(0.016)
	_check(not wheel.is_open() and not turned.is_empty(), "with no powers known LT + stick turns the camera")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)

	# Stealth, for a leader who knows no power: the wheel opens for it alone, and LT let go uses the skill.
	axes[JOY_AXIS_RIGHT_X] = 0.0
	world.stealth = {"stealthed": false, "generator": true, "refusal": ""}
	world.calls.clear()
	_open(pad, axes, 0.0, -1.0)
	_check(wheel.is_open() and wheel.page_lines().size() == 1 and wheel.selected() == 0, "a stealth field generator alone opens the wheel")
	_btn(pad, JOY_BUTTON_RIGHT_SHOULDER)
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.calls == [["use_skill", 2, -1]], "it goes into stealth: %s" % [world.calls])
	world.stealth = {"stealthed": true, "generator": true, "refusal": ""}
	world.calls.clear()
	_open(pad, axes, 0.0, -1.0)
	_check(str(wheel.page_lines()[0]["members"][0]["label"]) == "Leave stealth", "and says that it leads out again")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.calls == [["use_skill", 2, -1]], "it leaves stealth: %s" % [world.calls])
	# Refused: the reason is said and nothing is sent. Beside powers it is the last one.
	world.stealth = {"stealthed": false, "generator": true, "refusal": "in_combat"}
	world.powers = [_power(11, "Heal", false)]
	world.calls.clear()
	_open(pad, axes, 0.0, 1.0)
	_check(wheel.page_lines().size() == 2 and wheel.selected_line() == wheel.STEALTH_LINE, "after the powers")
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 0.0)
	_check(world.calls.is_empty() and not wheel.is_open(), "refused in combat: %s" % [world.calls])

	pad.queue_free()
	hud.queue_free()
	DirAccess.remove_absolute(ProjectSettings.globalize_path(TEMP_BARS))
	if _failures == 0:
		print("FORCE_WHEEL_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _btn(pad: Node, button: int) -> void:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button as JoyButton
	ev.pressed = true
	pad._unhandled_input(ev)


func _axis(pad: Node, axis: int, value: float) -> void:
	var ev := InputEventJoypadMotion.new()
	ev.axis = axis as JoyAxis
	ev.axis_value = value
	pad._unhandled_input(ev)


# The right stick to (x, y), two frames so the wheel (opened or open) reads it.
func _stick(axes: Dictionary, pad: Node, x: float, y: float) -> void:
	axes[JOY_AXIS_RIGHT_X] = x
	axes[JOY_AXIS_RIGHT_Y] = y
	pad._process(0.016)
	pad._process(0.016)


# LT down and the stick pushed to (x, y): the wheel opens and picks.
func _open(pad: Node, axes: Dictionary, x: float, y: float) -> void:
	axes[JOY_AXIS_RIGHT_X] = 0.0
	axes[JOY_AXIS_RIGHT_Y] = 0.0
	pad._process(0.016)
	_axis(pad, JOY_AXIS_TRIGGER_LEFT, 1.0)
	_stick(axes, pad, x, y)
