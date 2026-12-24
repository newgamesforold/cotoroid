# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the interface unit (specs/ui-design-language.md section 3, ui_kit.gd
# `unit_for` and `set_player_scale`): the unit at each reference height, scale and desktop
# scaling, and that a new Interface scale reaches an open screen without a restart. No
# module, no content, no game files.
# One `ui_unit: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/ui_unit.tscn
extends Node

const UI := preload("res://scripts/ui_kit.gd")


func _say(name: String, value: Variant) -> void:
	print("ui_unit: %s=%s" % [name, value])


func _ready() -> void:
	var heights := [480, 540, 720, 1080, 1200, 1440, 2160, 4320]
	var out := []
	for h in heights:
		out.append("%d:%d" % [h, UI.unit_for(h)])
	_say("heights", " ".join(out))
	for h in [720, 1080, 1440, 2160]:
		out = []
		for s in UI.SCALES:
			out.append("%d:%d" % [s, UI.unit_for(h, s / 100.0)])
		_say("scales_%d" % h, " ".join(out))
	_say("os_scale", "720x1.5=%d 2160x1.5=%d 480x2=%d 720x3=%d" % [
		UI.unit_for(720, 1.0, 1.5), UI.unit_for(2160, 1.0, 1.5), UI.unit_for(480, 1.0, 2.0), UI.unit_for(720, 1.0, 3.0)])
	_say("headless_os_scale", UI.os_scale_for(get_viewport()))
	await _live()
	get_tree().quit(0)


# A workspace screen in a 1280x720 SubViewport: its title and body text follow the player scale
# at once, and back.
func _live() -> void:
	var vp := SubViewport.new()
	vp.size = Vector2i(1280, 720)
	add_child(vp)
	var host := Control.new()
	host.set_anchors_preset(Control.PRESET_FULL_RECT)
	vp.add_child(host)
	var made := UI.workspace("Test", Callable())
	var body := UI.text("Body line", "body")
	(made["body"] as Control).add_child(body)
	host.add_child(made["root"])
	await _frames(3)
	var before := "u=%d body=%d" % [UI.u, body.get_theme_font_size("font_size")]
	UI.set_player_scale(150)
	await _frames(3)
	var after := "u=%d body=%d" % [UI.u, body.get_theme_font_size("font_size")]
	UI.set_player_scale(100)
	await _frames(3)
	var back := "u=%d body=%d" % [UI.u, body.get_theme_font_size("font_size")]
	_say("live", "%s | %s | %s" % [before, after, back])
	vp.queue_free()


func _frames(n: int) -> void:
	for _i in n:
		await get_tree().process_frame
