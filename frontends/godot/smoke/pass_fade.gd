# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the fade of a creature the leader walks through (scripts/pass_fade.gd):
# a stub world stands in for CotoroidWorld. A passed creature goes to
# about 38% opacity over about 0.2 s on every mesh of its model (a body, a head and a weapon on
# hooks), not on its name tag; it returns to opaque over about 0.3 s once the flag clears; a
# creature that was never passed is untouched. Prints PASS_FADE_OK.
extends Node

const PASS_FADE := preload("res://scripts/pass_fade.gd")

var _failures := 0


class StubWorld extends Node:
	var passed := {}

	func entity_alive(_i: int) -> bool:
		return true

	func entity_passed_through(i: int) -> bool:
		return passed.get(i, false)


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("pass_fade FAIL: %s" % what)


func _holder() -> Node3D:
	var holder := Node3D.new()
	var body := MeshInstance3D.new()
	body.mesh = BoxMesh.new()
	holder.add_child(body)
	var hook := Node3D.new()
	holder.add_child(hook)
	var head := MeshInstance3D.new()
	head.mesh = BoxMesh.new()
	hook.add_child(head)
	var weapon := MeshInstance3D.new()
	weapon.mesh = BoxMesh.new()
	hook.add_child(weapon)
	var tag := Label3D.new()
	holder.add_child(tag)
	add_child(holder)
	return holder


func _meshes(holder: Node3D) -> Array:
	return holder.find_children("*", "MeshInstance3D", true, false)


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var nodes: Array = [_holder(), _holder()]
	var fade := PASS_FADE.new()
	var most := 1.0 - PASS_FADE.OPACITY_PASSED

	fade.update(world, nodes, 0.1)
	_check(fade.transparency_of(0) == 0.0, "nothing is faded while nobody is passed")

	world.passed[0] = true
	fade.update(world, nodes, 0.1)
	var halfway: float = fade.transparency_of(0)
	_check(halfway > 0.0 and halfway < most, "halfway through the fade-out after 0.1 s")
	fade.update(world, nodes, 0.2)
	_check(is_equal_approx(fade.transparency_of(0), most), "fully faded by 0.3 s: opacity %.2f" % (1.0 - fade.transparency_of(0)))
	for mesh in _meshes(nodes[0]):
		_check(is_equal_approx((mesh as GeometryInstance3D).transparency, most), "every mesh of the passed creature is faded")
	_check(nodes[0].find_children("*", "Label3D", true, false)[0].transparency == 0.0, "the name tag is not faded")
	for mesh in _meshes(nodes[1]):
		_check((mesh as GeometryInstance3D).transparency == 0.0, "another creature is not faded")

	world.passed[0] = false
	fade.update(world, nodes, 0.1)
	var back: float = fade.transparency_of(0)
	_check(back > 0.0 and back < most, "halfway back after 0.1 s")
	fade.update(world, nodes, 0.25)
	_check(fade.transparency_of(0) == 0.0, "opaque again after the fade-in")
	for mesh in _meshes(nodes[0]):
		_check((mesh as GeometryInstance3D).transparency == 0.0, "every mesh is opaque again")

	if _failures == 0:
		print("PASS_FADE_OK")
	get_tree().quit(1 if _failures > 0 else 0)
