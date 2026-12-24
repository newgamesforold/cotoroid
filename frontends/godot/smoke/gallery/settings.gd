# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Settings workspace and its pages in the interface gallery (smoke/ui_gallery.gd). It shows the
# player's real settings (nothing is changed by looking).
extends RefCounted

const PAUSE := preload("res://scripts/pause_menu.gd")
const FAKE := preload("res://smoke/gallery/pause.gd")


static func views() -> Array:
	return ["general", "graphics", "audio", "combat", "controls", "controls-capturing"]


static func open(view: String, host: Node) -> Node:
	var world := FAKE.FakeWorld.new()
	var menu := PAUSE.new()
	menu.setup(world, "k1-patched")
	host.add_child(menu)
	menu.open()
	menu.show_page("settings" if view == "general" else view.get_slice("-", 0))
	if view == "controls-capturing":
		menu._controls.choose_slot(&"move_forward", 0)
	return menu
