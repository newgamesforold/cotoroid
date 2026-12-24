# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed look at the conversation panel: check tags as badges and a spent reply. Loads
# scenes/module.tscn on a synthetic module (user args as the other module smokes) and takes
# the first reply, whose answer is a tagged line, then "Back" to the menu. Saves two pictures,
# `--shot=<base>` + `_tagged_line.png` and `_spent_reply.png` (Windows paths outside the
# repository). Prints `dialogue_shot: <name>=<result>`.
extends Node


var _main: Node3D
var _world: CotoroidWorld
var _base := ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shot="):
			_base = arg.substr(7)
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


# Answers reply `i`, then waits for the replies of the next node.
func _answer(i: int) -> void:
	var node: int = _world.dialogue_node()
	_world.select_reply(i)
	while _world.dialogue_node() == node:
		await get_tree().physics_frame
	await _awaiting()


func _awaiting() -> void:
	while not _world.dialogue_awaiting_reply():
		await get_tree().physics_frame


func _shot(name: String) -> void:
	# Past the panel's open animation, which runs on the wall clock.
	var end := Time.get_ticks_msec() + 700
	while Time.get_ticks_msec() < end:
		await get_tree().physics_frame
	await RenderingServer.frame_post_draw
	var err := get_viewport().get_texture().get_image().save_png("%s_%s.png" % [_base, name])
	print("dialogue_shot: %s=%d" % [name, err])


func _run() -> void:
	await get_tree().physics_frame
	if not _main.get("loaded"):
		printerr("dialogue_shot: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	await _awaiting()
	await _answer(0)
	await _shot("tagged_line")
	await _answer(0)
	await _shot("spent_reply")
	get_tree().quit(0)
