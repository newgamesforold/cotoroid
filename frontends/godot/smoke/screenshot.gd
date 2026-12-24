# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed smoke test: runs the main scene, issues one move command, lets the
# entity travel, then saves a viewport screenshot and quits. User args (after
# `--`): --out=<png path>. Synthetic data only.
extends Node

const MOVE_AFTER_FRAMES := 30
const CAPTURE_AFTER_FRAMES := 150

var _out := ""
var _main: Node3D
var _frames := 0
var _captured := false


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
	_main = load("res://scenes/main.tscn").instantiate()
	add_child(_main)


func _physics_process(_delta: float) -> void:
	_frames += 1
	if _frames == MOVE_AFTER_FRAMES:
		var queued: bool = _main.command_move(Vector3(5.0, 0.0, -3.0))
		print("screenshot: move_to queued=%s" % queued)
	elif _frames >= CAPTURE_AFTER_FRAMES and not _captured:
		_captured = true
		_capture()


func _capture() -> void:
	await RenderingServer.frame_post_draw
	var world: CotoroidWorld = _main.get_node("World")
	var image := get_viewport().get_texture().get_image()
	var err := image.save_png(_out)
	print("screenshot: tick=%d entity0=%s size=%s err=%d out=%s" % [
		world.tick(), world.interpolated_position(0), image.get_size(), err, _out
	])
	get_tree().quit(0 if err == OK and not _out.is_empty() else 1)
