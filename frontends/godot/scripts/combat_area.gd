# SPDX-License-Identifier: GPL-3.0-or-later
#
# The reach of a grenade or an area power, on the floor while it is being aimed
# (ADR-0047 section 5). A flat ring and a
# faint disc, drawn over what is in front of them so that a step in the floor cannot hide part of
# the edge. Not a decal: the room meshes do not take decals, and the characters would.
#
# While something is thrown, whoever it would hit has a red ring and disc under their feet, friend
# or foe, also drawn over what is in front.
#
# Presentation only. The size is what the power's own script searches (`world.power_area`), and that
# script says as well whom it would hit there (`world.struck_at`).
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")

## Off the floor, metres.
const LIFT_M := 0.05
const DISC_ALPHA := 0.14
const STRUCK_ALPHA := 0.12

var _holder: Node3D
var _parent: Node
# The marks under the people who would be hit, reused; the first _struck_count of them show.
var _struck: Array[Node3D] = []
var _struck_count := 0


func _init(parent: Node) -> void:
	_parent = parent
	_holder = Node3D.new()
	_holder.name = "CombatArea"
	_holder.visible = false
	parent.add_child(_holder)
	var rim := TorusMesh.new()
	rim.inner_radius = 0.975
	rim.outer_radius = 1.0
	rim.rings = 96
	rim.ring_segments = 4
	_holder.add_child(_part(rim, Color(UI.GOLD, 0.95)))
	_holder.add_child(_part(_disc(0.975), Color(UI.GOLD, DISC_ALPHA)))


func _disc(radius: float) -> CylinderMesh:
	var disc := CylinderMesh.new()
	disc.top_radius = radius
	disc.bottom_radius = radius
	disc.height = 0.01
	disc.radial_segments = 96
	disc.rings = 1
	disc.cap_bottom = false
	return disc


# A mark under someone who would be hit, one metre in radius.
func _struck_mark() -> Node3D:
	var rim := TorusMesh.new()
	rim.inner_radius = 0.86
	rim.outer_radius = 1.0
	rim.rings = 48
	rim.ring_segments = 4
	var mark := Node3D.new()
	mark.name = "Struck"
	mark.add_child(_part(_disc(0.86), Color(UI.ERROR, STRUCK_ALPHA)))
	mark.add_child(_part(rim, Color(UI.ERROR, 1.0)))
	_parent.add_child(mark)
	return mark


func _part(mesh: Mesh, colour: Color) -> MeshInstance3D:
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.no_depth_test = true
	material.albedo_color = colour
	var part := MeshInstance3D.new()
	part.mesh = mesh
	part.material_override = material
	part.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	return part


## Shows the reach around `centre`, `radius` metres.
func show_at(centre: Vector3, radius: float) -> void:
	_holder.global_transform = Transform3D(Basis.IDENTITY.scaled(Vector3(radius, 1.0, radius)), centre + Vector3(0, LIFT_M, 0))
	_holder.visible = true


func hide_area() -> void:
	_holder.visible = false
	mark_struck([])


## Marks those who would be hit: [{"at": Vector3, "radius": float}], none for an empty list.
func mark_struck(people: Array) -> void:
	for n in maxi(people.size(), _struck.size()):
		if n == _struck.size():
			_struck.append(_struck_mark())
		_struck[n].visible = n < people.size()
		if n < people.size():
			var radius: float = people[n]["radius"]
			_struck[n].global_transform = Transform3D(Basis.IDENTITY.scaled(Vector3(radius, 1.0, radius)), people[n]["at"] + Vector3(0, LIFT_M, 0))
	_struck_count = people.size()


## Where the marks of those who would be hit are (what the smoke reads).
func struck_places() -> Array:
	return _struck.slice(0, _struck_count).map(func(mark: Node3D) -> Vector3: return mark.global_position - Vector3(0, LIFT_M, 0))


## How far it reaches while it shows, else 0 (what the smoke reads).
func shown_radius() -> float:
	return _holder.global_transform.basis.get_scale().x if _holder.visible else 0.0
