# SPDX-License-Identifier: GPL-3.0-or-later
#
# The FPS counter: a small label in the top-right corner, apart from the
# F1 debug text. Created and freed by settings_graphics.gd (the "Show FPS" setting); it
# never takes input and never blocks the mouse.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")

const REFRESH_SECONDS := 0.25

var _label: Label
var _timer := 0.0
var _seen_u := -1


func _init() -> void:
	name = "CotoroidFpsOverlay"
	# Above the menus (pause menu 20), so it can be read while changing a setting.
	layer = 100
	process_mode = Node.PROCESS_MODE_ALWAYS
	_label = Label.new()
	_label.name = "FpsLabel"
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_label.set_anchors_preset(Control.PRESET_TOP_RIGHT)
	_label.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	_label.add_theme_color_override("font_color", Color(0.75, 1.0, 0.75))
	_label.add_theme_color_override("font_outline_color", Color(0.0, 0.0, 0.0))
	add_child(_label)
	_restyle()
	_refresh()


# Size and place follow the kit's unit (this overlay is under no adopted screen).
func _restyle() -> void:
	_seen_u = UI.u
	var u := float(UI.u)
	_label.offset_left = -u * 6.5
	_label.offset_right = -u * 0.4
	_label.offset_top = u * 0.25
	_label.add_theme_font_size_override("font_size", maxi(int(u * 0.55), UI.MIN_TEXT))
	_label.add_theme_constant_override("outline_size", maxi(int(u * 0.2), 2))


func _process(delta: float) -> void:
	_timer -= delta
	if _timer <= 0.0:
		_timer = REFRESH_SECONDS
		_refresh()


func _refresh() -> void:
	if UI.u != _seen_u:
		_restyle()
	var fps := Engine.get_frames_per_second()
	_label.text = "%d FPS  %.1f ms" % [fps, 1000.0 / maxf(1.0, float(fps))]


func text() -> String:
	return _label.text
