# SPDX-License-Identifier: GPL-3.0-or-later
#
# Alt+Enter: full screen on and off. An autoload, so it works on every screen. It changes the player's
# own setting (graphics/window_mode: kept, and shown on an open Graphics page), which Godot 4.8's
# built-in shortcut does not, so that one is off in project.godot. From a full screen mode it goes to
# the window, and back to the full screen mode it came from (borderless at first).
#
# It listens to the root window's `window_input`, which comes before any scene sees the event: the
# menus read `ui_accept` without its modifiers and would take Alt+Enter for Enter. The event cannot be
# marked handled there, so its key is blanked. Presentation only.
extends Node

## The setting was changed here.
signal changed

const SETTINGS := preload("res://scripts/settings.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const WINDOWED := "windowed"

var _full := "borderless"


func _ready() -> void:
	get_tree().root.window_input.connect(handle)


static func is_toggle(event: InputEvent) -> bool:
	var key := event as InputEventKey
	return key != null and key.pressed and key.alt_pressed and not key.ctrl_pressed and not key.meta_pressed \
			and (key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER)


func handle(event: InputEvent) -> void:
	if not is_toggle(event):
		return
	var key := event as InputEventKey
	if not key.echo:
		toggle()
	key.keycode = KEY_NONE
	key.physical_keycode = KEY_NONE
	key.key_label = KEY_NONE
	key.unicode = 0


func toggle() -> void:
	var now := String(SETTINGS.get_value(GRAPHICS.WINDOW_MODE))
	if now != WINDOWED:
		_full = now
	var problem := SETTINGS.set_value(GRAPHICS.WINDOW_MODE, _full if now == WINDOWED else WINDOWED)
	if problem != "":
		push_warning("window_keys: %s" % problem)
	SETTINGS.apply_graphics()
	changed.emit()
