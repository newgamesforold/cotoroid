# SPDX-License-Identifier: GPL-3.0-or-later
#
# The pause menu's Save and Load pages in the interface gallery (smoke/ui_gallery.gd), with invented saves.
extends RefCounted

const PAUSE := preload("res://scripts/pause_menu.gd")
const FAKE := preload("res://smoke/gallery/pause.gd")


# A world that knows runs (current_run, rename_run, delete_run), for the run views.
class RunWorld:
	extends FAKE.FakeWorld
	var current := ""

	func current_run() -> String:
		return current

	func rename_run(_profile, _run, _new_name) -> bool:
		return true

	func delete_run(_profile, _run) -> bool:
		return true


static func views() -> Array:
	return ["save", "save-refused", "load", "load-chosen", "load-refused-only", "load-empty", "load-failed", "load-runs", "load-run", "save-run"]


static func open(view: String, host: Node) -> Node:
	var world := FAKE.FakeWorld.new()
	world.rows = FAKE.saves()
	if view.ends_with("runs") or view.ends_with("-run"):
		# The run list (the main menu's way in), the current run's saves, the Save page of a run.
		var runs := RunWorld.new()
		runs.rows = FAKE.run_saves()
		runs.current = "Hero's first run"
		world = runs
	match view:
		"load-refused-only":
			world.rows = FAKE.saves(0)
		"load-empty":
			world.rows = []
	var menu := PAUSE.new()
	menu.setup(world, "k1-patched")
	host.add_child(menu)
	menu.open()
	if view == "load-runs":
		# Opened on the current run; All runs shows the list.
		menu.show_page("load")
		menu._on_all_runs()
		return menu
	if view.begins_with("save"):
		menu._last_name = "slot one"
		menu.show_page("save", "save refused: the core cannot save in the middle of a conversation" if view == "save-refused" else "", view == "save-refused")
	else:
		menu.show_page("load", "Load failed: the save is not for this build" if view == "load-failed" else "", view == "load-failed")
		if view == "load-chosen" or view == "load-failed":
			menu._on_pick("Market square.cotsav")
	return menu
