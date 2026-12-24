# SPDX-License-Identifier: GPL-3.0-or-later
#
# The message log in the interface gallery (smoke/ui_gallery.gd), with invented lines.
extends RefCounted

const LOG := preload("res://scripts/message_log.gd")
const FAKE := preload("res://smoke/gallery/pause.gd")


static func views() -> Array:
	return ["busy", "empty"]


static func open(view: String, host: Node) -> Node:
	var world := FAKE.FakeWorld.new()
	if view == "busy":
		var lines := PackedStringArray()
		for i in 60:
			match i % 5:
				0:
					lines.append("t%d refused: target unreachable" % (i * 40))
				1:
					lines.append("t%d credits +%d (now %d)" % [i * 40, 5 + i, 100 + i * 5])
				2:
					lines.append("t%d the party hits the sentry for %d" % [i * 40, 3 + i % 7])
				3:
					lines.append("t%d journal: the first errand was updated" % (i * 40))
				_:
					lines.append("t%d experience +%d" % [i * 40, 20 + i])
		world.lines = lines
	var panel := LOG.new()
	panel.setup(world)
	host.add_child(panel)
	panel.open()
	return panel
