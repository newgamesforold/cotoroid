# SPDX-License-Identifier: GPL-3.0-or-later
#
# The area-transition panel (ADR-0023 amendments 7, 9 and 10): near a door or a trigger that leads
# to another module, the door open or closed, a framed line at the top centre names where it leads, as the game's `areatransition`
# panel does (KotOR.js `InGameAreaTransition`: shown while the leader is within 5 m of the
# door's line). The panel only informs: walking through an open doorway leaves (the core's doorway
# rule), and so does a click on the door. Presentation only.
#
# Which doors: a door the core offers the leader now and that has a destination name
# (`entity_destination`: the core gives one only for a door whose link leaves). The frontend never
# widens that set. Which triggers: the one the core names (`trigger_exit_near`: it leads away,
# names a destination and its area is within NEAR_M of the leader). The nearer of the two is named.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")

## How near the leader must be to the door's line, metres (KotOR.js: 5).
const NEAR_M := 5.0
## Half the length of that line, along the door's width, metres (the core's doorway).
const HALF_LINE_M := 2.5
## Where the panel sits: its top, as a fraction of the screen height (the game's panel: 80 of 480).
const TOP_FRACTION := 80.0 / 480.0

var _root: Control
var _chip: PanelContainer
var _label: Label
## The door or trigger the panel names (-1: none, or a trigger the frontend holds no slot for).
var door := -1


func build(hud: Node) -> void:
	_root = Control.new()
	_root.name = "TransitionPanel"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	hud.add_child(_root)
	var column := VBoxContainer.new()
	column.set_anchors_preset(Control.PRESET_FULL_RECT)
	column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(column)
	var spacer := Control.new()
	spacer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	spacer.size_flags_stretch_ratio = TOP_FRACTION
	column.add_child(spacer)
	_chip = PanelContainer.new()
	_chip.name = "TransitionChip"
	_chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chip.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	UI.frame(_chip, UI.DEEP, UI.LINE, 1.0, 0.45, 0.6)
	column.add_child(_chip)
	var rest := Control.new()
	rest.mouse_filter = Control.MOUSE_FILTER_IGNORE
	rest.size_flags_vertical = Control.SIZE_EXPAND_FILL
	rest.size_flags_stretch_ratio = 1.0 - TOP_FRACTION
	column.add_child(rest)
	_label = UI.as_role(Label.new(), "", "name")
	_label.name = "TransitionLabel"
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_chip.add_child(_label)
	UI.adopt(_root)
	_chip.visible = false


## Shows or hides the panel for this frame. `allowed`: the world is in free play on screen (no
## conversation, screen or scripted camera).
func update(world: Object, nodes: Array, allowed: bool) -> void:
	door = -1
	var text := ""
	if allowed:
		var found := pick_exit(world, nodes)
		door = found[0]
		text = found[1]
	if text.is_empty():
		_chip.visible = false
		return
	_label.text = text
	# A long destination wraps inside 60% of the window instead of leaving it.
	_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	var font := _label.get_theme_font("font")
	var fsize := _label.get_theme_font_size("font_size")
	var wide := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, fsize).x + 2.0
	_label.custom_minimum_size.x = minf(wide, _root.get_viewport_rect().size.x * 0.6)
	_chip.visible = true


## The exit the panel names, as [index, text] ([-1, ""] when none): the door of `pick` or the
## core's nearest named trigger exit, whichever is nearer the leader (a tie goes to the door).
static func pick_exit(world: Object, nodes: Array) -> Array:
	var leader: int = world.leader_index()
	if leader < 0 or leader >= nodes.size() or not is_instance_valid(nodes[leader]):
		return [-1, ""]
	var best := -1
	var best_d := INF
	var text := ""
	var at_door := pick(world, nodes)
	if at_door >= 0:
		best = at_door
		best_d = line_distance(nodes[at_door] as Node3D, (nodes[leader] as Node3D).global_position)
		text = world.entity_destination(at_door)
	var trigger: Dictionary = world.trigger_exit_near(NEAR_M)
	if not trigger.is_empty() and float(trigger["distance"]) < best_d:
		best = int(trigger["index"])
		text = String(trigger["text"])
	return [best, text]


## The door the panel names: of the doors the core offers the leader and that name a
## destination, the one whose line is nearest the leader, within NEAR_M; -1 when none.
static func pick(world: Object, nodes: Array) -> int:
	var leader: int = world.leader_index()
	if leader < 0 or leader >= nodes.size() or not is_instance_valid(nodes[leader]):
		return -1
	var at: Vector3 = (nodes[leader] as Node3D).global_position
	var best := -1
	var best_d := NEAR_M
	for i in world.affordance_indices():
		if world.entity_kind(i) != "door":
			continue
		if i >= nodes.size() or not is_instance_valid(nodes[i]):
			continue
		if String(world.entity_destination(i)).is_empty():
			continue
		var d := line_distance(nodes[i] as Node3D, at)
		if d <= best_d:
			best_d = d
			best = i
	return best


## The ground distance, metres, from `at` to the door's line: HALF_LINE_M either side of its
## middle along its width (the holder's X axis).
static func line_distance(holder: Node3D, at: Vector3) -> float:
	var t := holder.global_transform
	var along := Vector3(t.basis.x.x, 0.0, t.basis.x.z).normalized()
	var to := Vector3(at.x - t.origin.x, 0.0, at.z - t.origin.z)
	var s := clampf(to.dot(along), -HALF_LINE_M, HALF_LINE_M)
	return (to - along * s).length()


## Whether the panel shows now, and its text (tests).
func shown() -> bool:
	return _chip != null and _chip.visible


func text() -> String:
	return _label.text if _label != null else ""
