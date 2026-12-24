# SPDX-License-Identifier: GPL-3.0-or-later
#
# The inventory in the interface gallery (smoke/ui_gallery.gd), on the stand-in world of
# smoke/inventory_smoke.gd with invented items, some with long names and descriptions. No
# model is shown (the stand-in has no bodies), so the 3D views are empty frames.
extends RefCounted

const PANEL := preload("res://scripts/inventory_panel.gd")
const SMOKE := preload("res://smoke/inventory_smoke.gd")


static func views() -> Array:
	return ["pack", "full"]


static func _item(h: int, name_: String, base: int, mask: int, usable := false, stack := 1, text := "") -> Dictionary:
	return {"item": h, "base_item": base, "stack": stack, "tag": "", "equip_slots": mask, "usable": usable,
			"identified": true, "name": name_, "description": text if text != "" else "About " + name_,
			"name_ref": -1, "description_ref": -1, "holder": 11}


static func open(view: String, host: Node) -> Node:
	var world = SMOKE.FakeWorld.new()
	var weapon := (1 << 4) | (1 << 5)
	var long_text := "A long description that has to wrap across the card at every window size and scale. " \
			+ "It goes on for a while so that the card's text area fills and must scroll or wrap rather than run off."
	world.pack = [
		_item(101, "Medpac", 5, 0, true, 7),
		_item(102, "An improbably long weapon name that must shorten or wrap in the list", 1, weapon, false, 1, long_text),
		_item(103, "Robe", 2, 1 << 1),
		_item(104, "Mask", 4, 1 << 0),
	]
	if view == "full":
		for i in 30:
			world.pack.append(_item(200 + i, "Spare part number %d with a longer name" % i, 6, 0))
	var panel = PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	panel.open_inventory()
	return panel
