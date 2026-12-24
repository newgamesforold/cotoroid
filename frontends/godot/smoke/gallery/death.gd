# SPDX-License-Identifier: GPL-3.0-or-later
#
# The death screen in the interface gallery (smoke/ui_gallery.gd), with invented saves.
extends RefCounted

const DEATH := preload("res://scripts/death_screen.gd")
const FAKE := preload("res://smoke/gallery/pause.gd")


static func views() -> Array:
	return ["main", "load", "no-save", "quit"]


static func open(view: String, host: Node) -> Node:
	var world := FAKE.FakeWorld.new()
	world.rows = FAKE.saves(5)
	if view == "no-save":
		world.rows = FAKE.saves(0)
	var screen := DEATH.new()
	screen.setup(world, "k1-patched")
	host.add_child(screen)
	if view == "load":
		screen.show_page("load")
	elif view == "quit":
		screen.show_page("quit")
	return screen
