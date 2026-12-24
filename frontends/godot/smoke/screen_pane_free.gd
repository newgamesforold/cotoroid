# SPDX-License-Identifier: GPL-3.0-or-later
#
# The character sheet and the level-up screen keep their model pane out of the tree while closed:
# freeing a screen must free the pane too, or its SubViewport and lights leak until the renderer
# complains at exit. Run as a script, headless. Prints SCREEN_PANE_FREE_OK.
extends SceneTree

const SCREENS := [preload("res://scripts/character_sheet.gd"), preload("res://scripts/level_up_screen.gd")]


func _initialize() -> void:
	var failures := 0
	for script in SCREENS:
		var screen: Node = script.new()
		var pane := Control.new()
		screen.set("_model_pane", pane)
		screen.free()
		if is_instance_valid(pane):
			failures += 1
			print("FAILED: a detached model pane outlived ", script.resource_path)
			pane.free()
	print("SCREEN_PANE_FREE_OK" if failures == 0 else "SCREEN_PANE_FREE_FAILED")
	quit(0 if failures == 0 else 1)
