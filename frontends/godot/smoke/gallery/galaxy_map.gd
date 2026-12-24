# SPDX-License-Identifier: GPL-3.0-or-later
#
# The galaxy map screen in the interface gallery (smoke/ui_gallery.gd), with invented planets
# and chart positions; without a model loader each planet is a sphere wearing its icon.
# View `station`: one place is the station the panel builds in code, highlighted, and locked in
# `station_locked`.
# View `away`: the party is at an unavailable, unplaced planet, which the map still charts.
extends RefCounted

const PANEL := preload("res://scripts/galaxy_map_panel.gd")


class FakeWorld:
	extends RefCounted
	var view := {}
	var refuse := false
	var icon_path := ""
	var station_row := -1

	func has_module() -> bool:
		return true

	func planet_icon(row: int) -> String:
		return icon_path if row != 3 else ""

	func galaxy_map_open() -> bool:
		return true

	func galaxy_map_serial() -> int:
		return 1

	func galaxy_map_view() -> Dictionary:
		return view

	# Invented chart positions (the original layout's box, 0 to 1); row 4 is left unplaced.
	func galaxy_map_layout() -> Dictionary:
		var at := [[0.1, 0.35], [0.45, 0.0], [0.8, 0.6], [0.55, 1.0]]
		var planets := {}
		for row in 5:
			var placed := row < at.size()
			planets[row] = {"model": "", "icon": "lbl_strforge" if row == station_row else "", "placed": placed, "x": at[row][0] if placed else 0.5, "y": at[row][1] if placed else 0.5}
		return {"aspect": 2.4, "planets": planets}

	func choose_planet(_row: int) -> int:
		return 1

	func cancel_galaxy_map() -> int:
		return 2

	func galaxy_map_result(_id: int) -> Dictionary:
		if refuse:
			return {"state": "refused", "reason": "same_planet", "text": "The party is already on this planet."}
		return {"state": "pending"}


static func views() -> Array:
	return ["map", "away", "station", "station_locked", "refused", "empty"]


static func _planet(row: int, shown: String, selectable: bool, text: String) -> Dictionary:
	return {"row": row, "name": shown, "available": true, "selectable": selectable, "description": text}


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	if view == "map":
		# An invented planet icon: a disc and a ring on transparent.
		var img := Image.create(128, 128, false, Image.FORMAT_RGBA8)
		for y in 128:
			for x in 128:
				var d := Vector2(x - 64, y - 64).length()
				if d < 44.0:
					img.set_pixel(x, y, Color(0.3, 0.55, 0.8).lerp(Color(0.1, 0.2, 0.4), d / 44.0))
				elif absf(d - 58.0) < 2.0:
					img.set_pixel(x, y, Color(0.6, 0.8, 1.0, 0.7))
		world.icon_path = ProjectSettings.globalize_path("user://gallery_planet.png")
		img.save_png(world.icon_path)
	if view != "empty":
		world.view = {"here": 0, "selected": 0, "planets": [
			_planet(0, "Veyra", true, "A dry world of salt flats and wind farms. The party has stopped here to resupply."),
			_planet(1, "Ostrel Minor", true, "A mining moon with one settlement, kept alive by an ore elevator and a stubborn council. This line runs on so the text wraps across the card."),
			_planet(2, "Karthen", true, "Rain, rail yards and a harbour that never sleeps."),
			_planet(3, "The Drift", false, "Not yet charted."),
			_planet(4, "Halcyon Reach", false, ""),
		]}
	else:
		world.view = {"here": -1, "selected": -1, "planets": []}
	if view == "away":
		# The party is at a planet the content left unavailable and the layout does not place
		# (row 4): the map still charts it, and the course starts there.
		world.view["here"] = 4
		world.view["selected"] = 1
		world.view["planets"][4]["available"] = false
	if view.begins_with("station"):
		world.station_row = 2
		world.view["selected"] = 2 if view == "station" else 1
		world.view["planets"][2]["selectable"] = view == "station"
	world.refuse = view == "refused"
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	if view == "refused":
		panel.highlight(0)
		panel.travel()
		# The panel reads the answer after its first frame.
		host.get_tree().create_timer(0.2).timeout.connect(func() -> void:
			if is_instance_valid(panel):
				panel.travel())
	return panel
