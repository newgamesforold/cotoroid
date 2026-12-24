# SPDX-License-Identifier: GPL-3.0-or-later
#
# The reach of a grenade or an area power, on the floor while it is being aimed
# (ADR-0047 section 5). A flat ring and a
# faint disc, drawn over what is in front of them so that a step in the floor cannot hide part of
# the edge. Not a decal: the room meshes do not take decals, and the characters would.
#
# Presentation only. The size is what the power's own script searches (`world.power_area`), and it
# is the same whoever is inside: whom a blast hurts is the script's to decide, so no one is marked.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")

## Off the floor, metres.
const LIFT_M := 0.05
const DISC_ALPHA := 0.14

var _holder: Node3D


func _init(parent: Node) -> void:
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
	var disc := CylinderMesh.new()
	disc.top_radius = 0.975
	disc.bottom_radius = 0.975
	disc.height = 0.01
	disc.radial_segments = 96
	disc.rings = 1
	disc.cap_bottom = false
	_holder.add_child(_part(disc, Color(UI.GOLD, DISC_ALPHA)))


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


## How far it reaches while it shows, else 0 (what the smoke reads).
func shown_radius() -> float:
	return _holder.global_transform.basis.get_scale().x if _holder.visible else 0.0
