# SPDX-License-Identifier: GPL-3.0-or-later
#
# The one node that looks after the modern emitter views (scripts/fx_particles.gd), so that no
# emitter needs a script of its own. Each frame it does two integer compares: the modern-effects
# tier's `version` (the Graphics page applies live) and how many modern nodes are in the tree
# (a model copied after the tier changed, or an area loaded, brings new ones). When either
# changed it has `FxParticles.apply_all` show the right view of every emitter, sprite, lightning
# and chunk node (a short wait after new nodes appear, so a burst of spawns costs one pass).
# Once a second it thins the GPU particles to the budget, notices that the area's volumetric fog
# was switched on or off (fill smoke has a haze body only while it is on), and refreshes
# the list of fire lights, of which the MAX_FIRE_LIGHTS nearest the camera are lit. The lit ones
# flicker: a few sines of the time, written every second frame. Presentation only.
extends Node

const FX := preload("res://scripts/fx_particles.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")
const BURST_FX := preload("res://scripts/fx_burst.gd")
const SETTLE := 0.2

var _version := -1
var _count := -1
var _settle := 0.0
var _slow := 0.0
var _fog := false
var _lights: Array[OmniLight3D] = []
var _lit: Array[OmniLight3D] = []
var _frame := 0


func _count_nodes(tree: SceneTree) -> int:
	return tree.get_node_count_in_group(FX.GROUP) + tree.get_node_count_in_group(FX.EXTRA_GROUP) \
		+ tree.get_node_count_in_group("model_sprites") + tree.get_node_count_in_group(BURST_FX.GROUP)


# Every modern view at the current tier: the emitters, sprites, lightning and chunks, and the bursts.
func _apply(tree: SceneTree) -> void:
	FX.apply_all(tree, MODERN_FX.tier)
	for burst in tree.get_nodes_in_group(BURST_FX.GROUP):
		BURST_FX.apply_tier(burst, MODERN_FX.tier)


func _process(delta: float) -> void:
	var tree := get_tree()
	var count := _count_nodes(tree)
	if MODERN_FX.version != _version:
		_version = MODERN_FX.version
		_count = count
		_settle = 0.0
		_apply(tree)
	elif count != _count:
		_count = count
		_settle = SETTLE
	if _settle > 0.0:
		_settle -= delta
		if _settle <= 0.0:
			_apply(tree)
	_slow += delta
	if _slow >= 1.0:
		_slow = 0.0
		_every_second(tree)
	_frame += 1
	if _frame % 2 == 0 and not _lit.is_empty():
		_flicker()


func _every_second(tree: SceneTree) -> void:
	FX.enforce_budget(tree)
	FX.forget_environment()
	var fog := FX.fog_ready(self)
	if fog != _fog:
		_fog = fog
		_apply(tree)
	_refresh_lights(tree)


# The lights of the fire emitters that are on, the nearest to the camera first, lit up to the cap.
func _refresh_lights(tree: SceneTree) -> void:
	_lights.clear()
	for node in tree.get_nodes_in_group(FX.LIGHT_GROUP):
		var light := node as OmniLight3D
		if light != null and light.is_inside_tree() and bool(light.get_meta("fx_on", false)):
			_lights.append(light)
		elif light != null:
			light.visible = false
	var camera := get_viewport().get_camera_3d() if get_viewport() != null else null
	if camera != null:
		var at := camera.global_position
		_lights.sort_custom(func(a: OmniLight3D, b: OmniLight3D) -> bool:
			return a.global_position.distance_squared_to(at) < b.global_position.distance_squared_to(at))
	_lit.clear()
	for i in _lights.size():
		var on := i < FX.MAX_FIRE_LIGHTS
		_lights[i].visible = on
		if on:
			_lit.append(_lights[i])


func _flicker() -> void:
	var t := CLOCK.time   # the effects clock: a paused game holds the flames still
	for light in _lit:
		if not is_instance_valid(light):
			continue
		var phase := float(light.get_instance_id() % 97)
		var f := 0.85 + 0.09 * sin(t * 9.0 + phase) + 0.06 * sin(t * 23.0 + phase * 1.7)
		light.light_energy = float(light.get_meta("fx_energy", 0.9)) * f
