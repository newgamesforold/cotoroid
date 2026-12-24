# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Mouse look pieces (control_style.gd, soft_target.gd, pointer.gd, the
# Settings rows and the new keys): the soft target's choice (centre hit, cone, reach, stickiness,
# lock), the mouse-look turn and its inversion, the lock ending after a turn, the pointer at the
# screen centre, tactical pause, and the defaults. No module, no content, no game files.
# One `soft_target_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/soft_target_smoke.tscn
extends Node

const SOFT := preload("res://scripts/soft_target.gd")
const CONTROL_STYLE := preload("res://scripts/control_style.gd")
const POINTER := preload("res://scripts/pointer.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const KEYMAP := preload("res://scripts/keymap.gd")


func _say(name: String, value: Variant) -> void:
	print("soft_target_smoke: %s=%s" % [name, value])


func _row(index: int, off: float, dist: float, hostile := false) -> Dictionary:
	return {"index": index, "off": off, "dist": dist, "hostile": hostile}


func _ready() -> void:
	# A headless run reads no settings file: the defaults.
	_say("defaults", "%s %s %s %s" % [SETTINGS.get_value(SETTINGS.CONTROL_STYLE), SETTINGS.get_value(SETTINGS.MOUSE_SENSITIVITY), SETTINGS.get_value(SETTINGS.STICK_SENSITIVITY), SETTINGS.get_value(SETTINGS.INVERT_LOOK)])
	_say("scale", "%.2f %.2f %.2f %.2f" % [CONTROL_STYLE.sensitivity_scale(0), CONTROL_STYLE.sensitivity_scale(25), CONTROL_STYLE.sensitivity_scale(50), CONTROL_STYLE.sensitivity_scale(100)])
	KEYMAP.ensure()
	_say("keys", "%s %s" % [KEYMAP.label(KEYMAP.FREE_CURSOR), KEYMAP.label(KEYMAP.SWITCH_CONTROL_STYLE)])
	var ev := KEYMAP.key_event(KEYMAP.PREV_TARGET, true)
	_say("key_event", "%s %s %s" % [ev.pressed, ev.shift_pressed, KEYMAP.pressed(ev, KEYMAP.PREV_TARGET)])

	# The choice.
	var rows := [_row(3, 0.05, 6.0), _row(5, 0.10, 4.0, true), _row(7, 0.25, 2.0)]
	_say("nothing", SOFT.choose([], -1, -1, -1))
	_say("centre_hit", SOFT.choose(rows, -1, -1, 7))
	_say("centre_hit_outside_rows", SOFT.choose(rows, -1, -1, 9))
	# 3: 0.2+0.24=0.44; 5: 0.4+0.16-0.15=0.41 -> 5. 7 is outside the narrow cone of a non-hostile.
	_say("best", SOFT.choose(rows, -1, -1, -1))
	_say("sticky", SOFT.choose(rows, 3, -1, -1))
	_say("sticky_lost", SOFT.choose([_row(3, 0.17, 9.0), _row(5, 0.01, 2.0, true)], 3, -1, -1))
	_say("lock", SOFT.choose(rows, -1, 7, 3))
	_say("lock_too_far_out", SOFT.choose([_row(7, 0.7, 2.0, true), _row(3, 0.05, 6.0)], -1, 7, -1))
	_say("reach", "%s %s" % [SOFT.choose([_row(1, 0.01, 11.0)], -1, -1, -1), SOFT.choose([_row(1, 0.01, 29.0, true)], -1, -1, -1)])
	_say("cone", "%s %s" % [SOFT.choose([_row(1, 0.2, 2.0)], -1, -1, -1), SOFT.choose([_row(1, 0.2, 2.0, true)], -1, -1, -1)])
	_say("tie", SOFT.choose([_row(8, 0.1, 5.0), _row(2, 0.1, 5.0)], -1, -1, -1))

	# The control style without a window: no capture, no soft target unless forced.
	var control: Node = CONTROL_STYLE.new()
	add_child(control)
	control.update(true, 0.016)
	_say("headless", "%s %s %s" % [control.captured, control.soft_targeting(), POINTER.centre])
	control.force_soft = true
	control.update(true, 0.5)
	var size := get_viewport().get_visible_rect().size
	_say("pointer_centre", "%s %s" % [POINTER.centre, POINTER.position(get_viewport()) == size * 0.5])
	_say("shoulder", "%.2f" % control.shoulder)
	control.update(false, 0.016)
	_say("blocked", "%s %s" % [control.soft_targeting(), POINTER.centre])
	control.update(true, 0.016)
	var turn: Vector2 = control.look(Vector2(100, 50))
	_say("look", "%.3f %.3f" % [turn.x, turn.y])
	SETTINGS._values[SETTINGS.INVERT_LOOK] = true
	turn = control.look(Vector2(100, 50))
	_say("look_inverted", "%.3f %.3f" % [turn.x, turn.y])
	SETTINGS._values[SETTINGS.INVERT_LOOK] = false
	control.lock(7)
	control.choose(rows, -1)
	_say("locked", "%d %d" % [control.target, control.locked])
	for i in 2:
		control.look(Vector2(40, 0))
	_say("lock_kept_small_turn", control.locked)
	control.look(Vector2(400, 0))
	_say("lock_ended", control.locked)
	_say("after_lock", control.choose(rows, -1))
	control.update(true, 0.016)
	_say("cursor_toggle", "%s" % control.cursor_freed)
	control.toggle_cursor()
	_say("cursor_freed", "%s" % control.cursor_freed)
	control.update(false, 0.016)
	_say("cursor_reset", "%s" % control.cursor_freed)

	# Force the reticle on for a headless stand-in for captured mouse look.
	control.update(true, 0.5)
	control.update(true, 0.5, true)
	_say("planning", "%s %s %s %.2f %s" % [
		control.planning, control.soft_targeting(), POINTER.centre, control.shoulder, control.cursor_freed])
	control.update(true, 0.016, false)
	_say("resume_look", "%s %s %s %.2f %s" % [
		control.planning, control.soft_targeting(), POINTER.centre, control.shoulder, control.cursor_freed])
	# Show reticle (on by default): off hides the dot but keeps soft targeting.
	var reticle_on: bool = control._reticle.visible
	SETTINGS._values[SETTINGS.SHOW_RETICLE] = false
	control.update(true, 0.016, false)
	_say("reticle_setting", "%s %s %s" % [reticle_on, control._reticle.visible, control.soft_targeting()])
	SETTINGS._values[SETTINGS.SHOW_RETICLE] = true
	control.update(true, 0.016, false)

	# An already free cursor stays free through tactical pause and resume.
	control.force_soft = false
	control.toggle_cursor()
	control.update(true, 0.5)
	control.update(true, 0.5, true)
	_say("planning_cursor_free", "%s %s %s %.2f %s" % [
		control.planning, control.soft_targeting(), POINTER.centre, control.shoulder, control.cursor_freed])
	control.update(true, 0.016, false)
	_say("resume_cursor_free", "%s %s %s" % [control.planning, POINTER.centre, control.cursor_freed])
	control.update(false, 0.016, true)
	_say("planning_blocked", "%s %s %s" % [control.planning, POINTER.centre, control.cursor_freed])

	control.pad_active = true
	control.update(true, 0.5, true)
	_say("paused_gamepad", "%s %s %s" % [control.planning, control.soft_targeting(), POINTER.centre])
	control.pad_active = false
	SETTINGS._values[SETTINGS.CONTROL_STYLE] = "cursor"
	control.update(true, 0.5, true)
	_say("paused_cursor_style", "%s %s %s" % [control.planning, control.soft_targeting(), POINTER.centre])
	control.toggle_cursor()
	_say("cursor_no_free", "%s" % control.cursor_freed)
	get_tree().quit(0)
