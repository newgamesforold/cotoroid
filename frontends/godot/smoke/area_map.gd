# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the Map screen and the mini-map (ADR-0048) against a stand-in world: the screen
# opens and holds the clock, an area with no map says so, the notes list and its choice, the tooltip over a marker, the fog
# data reaches the view, the arrow follows facing through the map's axes, the mini-map centres on
# the leader and hides when it may not show. Prints AREA_MAP_OK.
extends Node

const PANEL := preload("res://scripts/map_panel.gd")
const MINI := preload("res://scripts/mini_map.gd")
const VIEW := preload("res://scripts/area_map_view.gd")
const KEYMAP := preload("res://scripts/keymap.gd")


class StubWorld:
	extends RefCounted
	var map: Dictionary = {}
	var held := false

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		held = on

	func area_map() -> Dictionary:
		return map

	func entity_name(i: int) -> String:
		return "Member %d" % i

	# The adapter's nearest-point rule, as the Rust one (area_map.rs `marker_at`).
	func map_marker_at(points: PackedVector2Array, at: Vector2, radius: float) -> int:
		var best := -1
		var best_d := INF
		for i in points.size():
			var d := points[i].distance_to(at)
			if d <= radius and d < best_d:
				best = i
				best_d = d
		return best

	var at := Vector3.ZERO

	func interpolated_position(_i: int) -> Vector3:
		return at


var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("area_map FAIL: %s" % what)


static func sample() -> Dictionary:
	var explored := PackedByteArray()
	explored.resize(12)
	explored[5] = 1
	return {
		"ok": true, "name": "Somewhere", "picture": "", "columns": 4, "rows": 3, "arrow_turn_degrees": 90, "explored": explored,
		"notes": [{"text": "First", "x": 0.3, "y": 0.5}, {"text": "Second", "x": 0.4, "y": 0.5}],
		"party": [
			{"entity": 0, "leader": true, "x": 0.25, "y": 0.5, "facing": 0.0, "east": Vector2(0.0, 0.01), "north": Vector2(0.01, 0.0)},
			{"entity": 1, "leader": false, "x": 0.3, "y": 0.5, "facing": 0.0, "east": Vector2(0.01, 0.0), "north": Vector2(0.0, 0.01)},
		],
	}


func _ready() -> void:
	KEYMAP.install()
	var world := StubWorld.new()
	var panel := PANEL.new()
	panel.setup(world)
	add_child(panel)

	world.map = {"ok": false}
	_check(panel.open() and world.held, "the screen opens and holds the clock")
	var none := panel.find_child("Notes", true, false) as Control
	_check(not none.is_visible_in_tree(), "an area with no map shows no notes")
	panel.close()
	_check(not world.held, "closing lets the clock go")

	world.map = sample()
	panel.open()
	var notes := panel.find_child("Notes", true, false) as Control
	_check(notes.get_child_count() == 2 and notes.is_visible_in_tree(), "the notes are listed")
	panel.select_note(1)
	var view: Control = panel.find_child("MapView", true, false)
	_check(view.chosen_note == 1 and (notes.get_child(1) as Button).button_pressed, "a note can be chosen")
	view.size = Vector2(100.0, 100.0)
	var way: Vector2 = view._heading(world.map["party"][0])
	_check(way.distance_to(Vector2(0.0, -1.0)) < 0.001, "the arrow facing east on a NorthAxis 2 map points up: %s" % way)
	world.map["arrow_turn_degrees"] = 0
	view.data = world.map
	_check(view._heading(world.map["party"][0]).distance_to(Vector2(1.0, 0.0)) < 0.001, "on a NorthAxis 0 map it points east")
	# An 11 by 11 grid with a block of 5 by 5 explored cells in the middle.
	var seen := PackedByteArray()
	seen.resize(121)
	for y in range(3, 8):
		for x in range(3, 8):
			seen[y * 11 + x] = 1
	var fog_image: Image = view._make_fog(11, 11, seen).get_image()
	var px: int = view.FOG_PX
	var fog_at := func(column: int, row: int) -> float:
		return fog_image.get_pixel(column * px + px / 2, row * px + px / 2).a
	_check(fog_at.call(0, 0) > 0.99 and fog_at.call(1, 6) > 0.99, "deep unexplored ground is opaque: %s" % fog_at.call(0, 0))
	_check(fog_at.call(3, 5) > 0.0 and fog_at.call(3, 5) < 0.6, "an explored cell next to unexplored ground is fogged under 60%%: %s" % fog_at.call(3, 5))
	_check(fog_at.call(4, 5) < 0.01 and fog_at.call(5, 5) < 0.01, "explored ground two cells from unexplored ground is clear: %s" % fog_at.call(4, 5))
	_check(fog_at.call(3, 3) < fog_at.call(3, 5) + 0.3 and fog_at.call(3, 3) > 0.0, "a corner cell takes the nearest fade only, it does not add up: %s" % fog_at.call(3, 3))
	_check(view._get_tooltip(Vector2(25.0, 50.0)) == "Member 0", "the tooltip names the leader under the pointer")
	_check(view._get_tooltip(Vector2(30.0, 50.0)) == "Member 1", "a member stands over a note at the same place")
	_check(view._get_tooltip(Vector2(40.0, 52.0)) == "Second", "the tooltip gives a map note's text")
	_check(view._get_tooltip(Vector2(80.0, 5.0)) == "", "nothing near, no tooltip")
	_check(view.mouse_filter != Control.MOUSE_FILTER_IGNORE, "the Map screen's view takes the pointer")
	panel.close()

	var mini := MINI.new()
	mini.setup(world)
	add_child(mini)
	await get_tree().process_frame
	mini.update(1.0, false)
	_check(not mini.shown(), "the mini-map hides when it may not show")
	world.map = {"ok": false}
	mini.update(1.0, true)
	_check(not mini.shown(), "an area with no map has no mini-map")
	world.map = sample()
	mini.update(1.0, true)
	_check(mini.shown(), "the mini-map shows")
	await get_tree().process_frame
	mini.update(1.0, true)
	var small: Control = mini.find_child("MapView", true, false)
	var clip: Control = small.get_parent()
	var leader_at: Vector2 = small.position + small.size * Vector2(0.25, 0.5)
	_check(leader_at.distance_to(clip.size * 0.5) < 1.0, "it centres on the leader")

	# Between refreshes the leader moves on every frame: 1 m east is 0.01 of the map along y here.
	world.at = Vector3(10.0, 0.0, 0.0)
	mini.update(0.01, true)
	leader_at = small.position + small.size * Vector2(0.25, 0.5 + 0.1)
	_check(leader_at.distance_to(clip.size * 0.5) < 1.0, "it follows the leader between refreshes")

	_check(is_equal_approx(MINI.zoomed(MINI.SHOWN_MIN, true), MINI.SHOWN_MIN), "zoom in stops at the least")
	_check(is_equal_approx(MINI.zoomed(MINI.SHOWN_MAX, false), MINI.SHOWN_MAX), "zoom out stops at the most")
	_check(MINI.zoomed(0.3, true) < 0.3 and MINI.zoomed(0.3, false) > 0.3, "the wheel steps the shown part")
	var wheel := InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_UP
	wheel.pressed = true
	wheel.position = Vector2(-50.0, -50.0)
	_check(not mini.takes_wheel(wheel), "a wheel off the frame is not the mini-map's")
	wheel.position = mini.find_child("Frame", true, false).get_global_rect().get_center()
	_check(mini.takes_wheel(wheel), "a wheel on the frame is the mini-map's")
	wheel.button_index = MOUSE_BUTTON_LEFT
	_check(not mini.takes_wheel(wheel), "a click on the frame still goes to the world")

	# KotOR II: the domain is 588 by 294, spread over the whole 512 by 256 picture; KotOR I's 440 by 256 crops it.
	_check(VIEW.domain_of(sample()) == Vector2(440.0, 256.0), "a map with no domain is KotOR I's")
	_check(VIEW.picture_part(Vector2(440.0, 256.0)) == Vector2(440.0, 256.0), "KotOR I shows the first 440 columns")
	_check(VIEW.picture_part(Vector2(588.0, 294.0)) == Vector2(512.0, 256.0), "KotOR II shows the whole picture")
	var k2 := sample()
	k2["domain"] = Vector2(588.0, 294.0)
	world.map = k2
	panel.open()
	var holder := panel.find_child("MapView", true, false).get_parent() as AspectRatioContainer
	_check(is_equal_approx(holder.ratio, 2.0), "the Map screen is 2:1 for KotOR II: %s" % holder.ratio)
	panel.close()
	var mini_k2 := MINI.new()
	mini_k2.setup(world)
	add_child(mini_k2)
	await get_tree().process_frame
	mini_k2.update(1.0, true)
	await get_tree().process_frame
	mini_k2.update(1.0, true)
	var wide: Control = mini_k2.find_child("MapView", true, false)
	clip = wide.get_parent()
	_check(is_equal_approx(wide.size.x, clip.size.x * 588.0 / 120.0) and is_equal_approx(wide.size.y * 2.0, wide.size.x), "the mini-map shows 120 of KotOR II's 588 units: %s" % wide.size)

	if _failures == 0:
		print("AREA_MAP_OK")
	get_tree().quit(1 if _failures > 0 else 0)
