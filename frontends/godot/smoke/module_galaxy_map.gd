# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the galaxy map panel (protocol v25, ADR-0040). Loads
# scenes/module.tscn with the user args of the module smoke test (--content=<dir>
# --cache=<dir> --module=<m>, the synthetic module whose load script opens the map),
# holds the clock (--hold-clock=1 is passed to the scene), presses the real buttons
# and prints one line per observation (`galaxy_map: name=value`). Run it with
# `--fixed-fps 60` so it is not paced in real time:
#   godot --headless --fixed-fps 60 --path frontends/godot res://smoke/module_galaxy_map.tscn -- --content=<dir> --cache=<dir> --module=<m> --hold-clock=1 [--end=cancel]
#   opened          the map opened (tick)
#   open_serial     maps opened so far (1)
#   hold_clock      the scene holds the clock
#   panel_visible   the panel is shown
#   planets         planets the core's view lists
#   available       how many of them are available
#   selectable      how many of them are selectable
#   here, selected  the rows the view reports
#   listed          the planet rows the panel lists (the available ones)
#   locked          the listed rows whose button is disabled (not selectable)
#   current_marked  the row of the `here` planet is marked Current
#   highlighted     the row highlighted when the panel opened
#   locked_highlight  highlighting a locked row is refused by the panel
#   held_ticks      core ticks that passed in 120 frames with the map open (0)
#   refusal_<row>   the core's refusal name of a pick of an unavailable, a locked,
#                   the current and an unknown planet (sent through the adapter)
#   still_open      the map is still open after the refusals
#   here_travel_off the Travel button is disabled while the current planet is highlighted
#   travel_here     the panel's message after travel() on the current planet (the core refuses it)
#   charted         the listed planets that stand on the star chart (a hit area each)
#   station_tall    the last-area station is drawn as a station (over twice as tall as wide), not a globe
#   labels_part     how far overlapping names move sideways to part
#   end             `pick` (default) or `cancel` (Esc, which sends CancelGalaxyMap): how the run ends
#   cancel_button   the Cancel button exists (cancel runs only)
#   end_result      the core's answer to the final command (accepted)
#   closed          the panel is hidden and the context is the world again
#   running_again   core ticks pass again after the map closed
#   late_pick       the refusal name of a pick after the map closed (no_galaxy_map)
extends Node

var _main: Node3D
var _world: CotoroidWorld


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("galaxy_map: %s=%s" % [name, value])


# Waits physics frames until `cond` is true; false after `limit` frames.
func _until(cond: Callable, limit: int) -> bool:
	for i in limit:
		if cond.call():
			return true
		await get_tree().physics_frame
	return cond.call()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _button(node: Node, text: String) -> Button:
	if node is Button and (node.text == text or node.name == text):
		return node
	for child in node.get_children():
		var found := _button(child, text)
		if found != null:
			return found
	return null


# Sends a pick through the adapter and returns the core's refusal name ("accepted"
# when it was accepted).
func _pick(planet: int) -> String:
	var id := _world.choose_planet(planet)
	await _frames(3)
	var result: Dictionary = _world.galaxy_map_result(id)
	return result["reason"] if result["state"] == "refused" else result["state"]


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("module_galaxy_map: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	var panel = _main.get("_galaxy")
	var end := "pick"
	for arg in OS.get_cmdline_user_args():
		if arg == "--end=cancel":
			end = "cancel"
	var opened: bool = await _until(func(): return _world.galaxy_map_open(), 600)
	_say("opened", _world.tick() if opened else "no")
	if not opened:
		_say("stopped_at", "tick %d, %s" % [_world.tick(), _world.control_text()])
		get_tree().quit(1)
		return
	await _frames(3)
	_say("open_serial", _world.galaxy_map_serial())
	_say("hold_clock", _world.hold_clock_for_screens())
	_say("panel_visible", panel.panel_visible())
	var view := _world.galaxy_map_view()
	var planets: Array = view["planets"]
	var available := 0
	var selectable := 0
	for p in planets:
		if p["available"]:
			available += 1
		if p["selectable"]:
			selectable += 1
	var here: int = view["here"]
	_say("planets", planets.size())
	_say("available", available)
	_say("selectable", selectable)
	_say("here", here)
	_say("selected", view["selected"])
	_say("listed", panel.listed_rows())
	var locked := []
	for row in panel.listed_rows():
		if panel.row_button(row).disabled:
			locked.append(row)
	_say("locked", locked)
	var here_button: Button = panel.row_button(here)
	_say("current_marked", here_button != null and panel.row_is_current(here))
	_say("highlighted", panel.highlighted())
	_say("locked_highlight", not locked.is_empty() and panel.highlight(locked[0]))
	var start := _world.tick()
	await _frames(120)
	_say("held_ticks", _world.tick() - start)
	# The core's refusals, through the adapter: the first row that is not available,
	# the first that is drawn but locked, the current planet, and a number that is
	# not a row.
	var not_available := -1
	for p in planets:
		if not p["available"]:
			not_available = p["row"]
			break
	var refusals := {}
	for row in [not_available, locked[0] if not locked.is_empty() else -2, here, 9999]:
		var why: String = await _pick(row)
		refusals[row] = why
		_say("refusal_%d" % row, why)
	_say("still_open", _world.galaxy_map_open() and panel.panel_visible())
	# The panel shows the refusal in the core's words.
	if panel.highlight(here):
		var here_travel := _button(panel, "Travel")
		_say("here_travel_off", here_travel != null and here_travel.disabled)
		panel.travel()
		await _frames(3)
		_say("travel_here", "'%s'" % panel.message_text())
	else:
		_say("travel_here", "not highlightable")
	var charted := 0
	for row in panel.listed_rows():
		if panel._hits.has(row):
			charted += 1
	_say("charted", charted)
	# The last-area station has no model in the content: the panel builds it, a station and not a globe.
	var station: Node3D = panel._planet_body({"row": 0, "model": "", "icon": "lbl_strforge"}, 1.0)
	var hull := (station.get_child(0) as MeshInstance3D).get_aabb().size * station.scale
	_say("station_tall", hull.y > 2.0 * hull.x and hull.y > 2.0 * hull.z)
	station.free()
	# Two names that overlap by 20 part by 12 each (a gap of 4); one on another line stays.
	var boxes: Array[Rect2] = [Rect2(0, 0, 100, 10), Rect2(80, 5, 100, 10), Rect2(50, 40, 100, 10)]
	_say("labels_part", panel.label_shifts(boxes, 4.0))
	# A picture of the open panel (windowed runs only): --out=<png>, outside the repository.
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			await RenderingServer.frame_post_draw
			get_viewport().get_texture().get_image().save_png(arg.substr(6))
			_say("picture", arg.substr(6))
	_say("end", end)
	if end == "cancel":
		_say("cancel_button", _button(panel, "Cancel") != null)
		var esc := InputEventKey.new()
		esc.keycode = KEY_ESCAPE
		esc.pressed = true
		panel._unhandled_key_input(esc)
		await _frames(3)
	else:
		# Highlight a planet the party can go to and press Travel.
		var target := -1
		for p in planets:
			if p["available"] and p["selectable"] and p["row"] != here:
				target = p["row"]
				break
		if target < 0 or not panel.highlight(target):
			printerr("module_galaxy_map: no planet to travel to")
			get_tree().quit(4)
			return
		var travel := _button(panel, "Travel")
		if travel == null or travel.disabled:
			printerr("module_galaxy_map: no usable Travel button")
			get_tree().quit(4)
			return
		travel.emit_signal("pressed")
		await _frames(3)
	_say("end_result", "'%s'" % _world.last_result())
	await _frames(5)
	_say("closed", (not panel.panel_visible()) and not _world.galaxy_map_open())
	_say("late_pick", await _pick(1))
	var ticks := _world.tick()
	await _frames(60)
	_say("running_again", _world.tick() > ticks)
	get_tree().quit(0)
