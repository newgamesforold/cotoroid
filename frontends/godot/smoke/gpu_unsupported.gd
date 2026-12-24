# SPDX-License-Identifier: GPL-3.0-or-later
#
# Check of the unsupported-graphics screen on the OpenGL fallback. NOT headless: run with
# --rendering-driver opengl3 and a tiny off-screen window; it quits after a few frames.
#   godot --path frontends/godot --rendering-driver opengl3 --resolution 320x180 --position -4000,-4000 res://smoke/gpu_unsupported.tscn
extends Node

const GPU_PRESET := preload("res://scripts/gpu_preset.gd")
const GPU_UNSUPPORTED := preload("res://scripts/gpu_unsupported.gd")

var _frames := 0
var _screen: Control
var _fail := 0
var _done := false


func _expect(label: String, actual: Variant, wanted: Variant) -> void:
	var ok: bool = actual == wanted
	print("gpu_unsupported: %s=%s%s" % [label, actual, "" if ok else " (WANTED %s)" % wanted])
	if not ok:
		_fail += 1


func _ready() -> void:
	var info: Dictionary = GPU_PRESET.detect()
	_expect("method", info["method"], "gl_compatibility")
	_expect("driver", info["driver"], "opengl3")
	_expect("headless", info["headless"], false)
	_expect("supported", GPU_PRESET.supported(info), false)
	_screen = GPU_UNSUPPORTED.new()
	_screen.quit_on_press = false
	add_child(_screen)
	_screen.setup_with(info)


func _process(_delta: float) -> void:
	_frames += 1
	if _frames < 5 or _done:
		return
	_done = true
	# With `-- --shots=<folder>`, the screen as <folder>/gpu-unsupported.png (for review).
	for a in OS.get_cmdline_user_args():
		if a.begins_with("--shots="):
			get_viewport().get_texture().get_image().save_png(a.trim_prefix("--shots=").path_join("gpu-unsupported.png"))
	var button: Button = _screen.quit_button
	_expect("quit_button", button != null and button.text == "Quit", true)
	var text: String = _screen.body_text()
	_expect("text_forward_plus", text.contains("Forward+"), true)
	_expect("text_found_opengl", text.contains("OpenGL 3"), true)
	var pressed := [false]
	_screen.quit_requested.connect(func() -> void: pressed[0] = true)
	button.pressed.emit()
	_expect("quit_requested", pressed[0], true)
	print("gpu_unsupported: failures=%d" % _fail)
	if _fail == 0:
		print("GPU_UNSUPPORTED_OK")
	get_tree().quit(0 if _fail == 0 else 1)
