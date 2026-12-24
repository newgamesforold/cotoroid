# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the hover name label (scripts/hover_name.gd): the show/hide decision for a
# name and a tag, and the label itself against a stub world, a camera and a node. No game content.
# Prints HOVER_NAME_SMOKE_OK.
extends Node

const HOVER_NAME := preload("res://scripts/hover_name.gd")

var _failures := 0


class StubWorld extends Object:
	var names := {}
	var tags := {}
	var kinds := {}

	func entity_name(i: int) -> String:
		return names.get(i, "")

	func entity_tag(i: int) -> String:
		return tags.get(i, "")

	func entity_kind(i: int) -> String:
		return kinds.get(i, "placeable")


var _blocked := false
var _node: Node3D = null


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FAIL: " + what)


func _is_blocked() -> bool:
	return _blocked


func _node_of(i: int) -> Node3D:
	return _node if i == 1 or i == 2 or i == 3 else null


func _ready() -> void:
	# The pure decision.
	_check(HOVER_NAME.display_text("", "pedestal_1") == "", "empty name hidden")
	_check(HOVER_NAME.display_text("  ", "x") == "", "blank name hidden")
	_check(HOVER_NAME.display_text("pedestal_1", "pedestal_1") == "", "name equal to tag hidden")
	_check(HOVER_NAME.display_text("Pedestal_1", "pedestal_1") == "", "name equal to tag hidden, any case")
	_check(HOVER_NAME.display_text("Hologram", "pedestal_1") == "Hologram", "real name shown")

	# The label.
	var w := StubWorld.new()
	w.names = {1: "Hologram", 2: "plc_x", 3: ""}
	w.tags = {1: "pedestal_1", 2: "plc_x", 3: "t3"}
	_node = Node3D.new()
	add_child(_node)
	_node.position = Vector3(0, 0, -5)
	var cam := Camera3D.new()
	add_child(cam)
	cam.current = true
	var hn: CanvasLayer = HOVER_NAME.new()
	add_child(hn)
	hn.setup(w, cam, Callable(self, "_node_of"), Callable(self, "_is_blocked"))

	hn.update(1)
	_check(hn.shown_text() == "Hologram", "real name shown on the label")
	hn.update(-1)
	_check(hn.shown_text() == "", "nothing hovered hides the label")
	hn.update(2)
	_check(hn.shown_text() == "", "tag-equal name hidden on the label")
	hn.update(3)
	_check(hn.shown_text() == "", "empty name hidden on the label")
	hn.update(99)
	_check(hn.shown_text() == "", "entity without a node hidden")
	_blocked = true
	hn.update(1)
	_check(hn.shown_text() == "", "blocked HUD hides the label")
	_blocked = false
	hn.update(1)
	_check(hn.shown_text() == "Hologram", "label returns when unblocked")
	_node.position = Vector3(0, 0, 5)
	hn.update(1)
	_check(hn.shown_text() == "", "behind the camera hides the label")

	w.free()
	if _failures == 0:
		print("HOVER_NAME_SMOKE_OK")
		get_tree().quit(0)
	else:
		get_tree().quit(1)
