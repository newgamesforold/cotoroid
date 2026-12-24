# SPDX-License-Identifier: GPL-3.0-or-later
#
# Presentation only. The authoritative simulation lives in the Rust core, behind
# the CotoroidWorld node. This script turns clicks into move commands and draws
# one primitive marker per entity at the interpolated position the core reports.
extends Node3D

const MARKER_RADIUS := 0.35
const CAMERA_POSITION := Vector3(0.0, 16.0, 12.0)

@onready var world: CotoroidWorld = $World
@onready var camera: Camera3D = $Camera3D
@onready var sun: DirectionalLight3D = $Sun
@onready var label: Label = $HUD/Label

var _markers: Array[MeshInstance3D] = []
var _click_marker: MeshInstance3D
var _moved := 0
var _reached := 0
var _rejected := 0
var _last_tick := 0


func _ready() -> void:
	camera.look_at_from_position(CAMERA_POSITION, Vector3.ZERO, Vector3.UP)
	sun.rotation_degrees = Vector3(-60.0, 30.0, 0.0)
	_click_marker = _make_marker(0.15, Color(1.0, 0.85, 0.2))
	_click_marker.visible = false
	world.tick_batch.connect(_on_tick_batch)
	_update_label()


func _process(_delta: float) -> void:
	var count := world.entity_count()
	while _markers.size() < count:
		_markers.append(_make_marker(MARKER_RADIUS, Color(0.9, 0.35, 0.25)))
	for i in count:
		# interpolated_position() is in Godot metres, Y up; use as given.
		_markers[i].position = world.interpolated_position(i) + Vector3(0.0, MARKER_RADIUS, 0.0)


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		var origin := camera.project_ray_origin(event.position)
		var direction := camera.project_ray_normal(event.position)
		var hit: Variant = Plane(Vector3.UP, 0.0).intersects_ray(origin, direction)
		if hit != null:
			command_move(hit)


# Ask the core to move entity 0 to `point` (ground plane, Godot metres). The
# core decides whether and how it happens; we only show where we asked.
func command_move(point: Vector3) -> bool:
	var queued := world.move_to(0, point) >= 0
	if queued:
		_click_marker.position = Vector3(point.x, 0.15, point.z)
		_click_marker.visible = true
	return queued


func _on_tick_batch(tick: int, _ticks: int, moved: int, reached: int, rejected: int) -> void:
	_last_tick = tick
	_moved += moved
	_reached += reached
	_rejected += rejected
	_update_label()


func _update_label() -> void:
	label.text = "tick %d  |  moved %d  reached %d  rejected %d\nleft click: move entity 0" % [
		_last_tick, _moved, _reached, _rejected
	]


func _make_marker(radius: float, colour: Color) -> MeshInstance3D:
	var mesh := SphereMesh.new()
	mesh.radius = radius
	mesh.height = radius * 2.0
	var material := StandardMaterial3D.new()
	material.albedo_color = colour
	var instance := MeshInstance3D.new()
	instance.mesh = mesh
	instance.material_override = material
	add_child(instance)
	return instance
