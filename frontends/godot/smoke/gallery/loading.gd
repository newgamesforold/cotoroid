# SPDX-License-Identifier: GPL-3.0-or-later
#
# The loading screen in the interface gallery (smoke/ui_gallery.gd).
extends RefCounted

const VEIL := preload("res://scripts/start_veil.gd")


static func views() -> Array:
	return ["loading", "loading_part"]


static func open(view: String, host: Node) -> Node:
	var veil := VEIL.new()
	host.add_child(veil)
	veil.cover()
	veil.progress.plan([["load", 1.0]])
	veil.progress.part(0.0 if view == "loading" else 0.6)
	return veil
