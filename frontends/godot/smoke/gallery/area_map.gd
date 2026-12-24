# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Map screen in the interface gallery (smoke/ui_gallery.gd), with an invented map.
extends RefCounted

const PANEL := preload("res://scripts/map_panel.gd")
const SMOKE := preload("res://smoke/area_map.gd")


static func views() -> Array:
	return ["notes", "none"]


static func open(view: String, host: Node) -> Node:
	var world := SMOKE.StubWorld.new()
	world.map = SMOKE.sample() if view == "notes" else {"ok": false}
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	panel.open()
	return panel
