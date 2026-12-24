# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects' clock. Whenever the world's clock is held (the tactical pause, a screen, the pause
# menu: `world.clock_held()`, the one signal the combat and explosion effects already use) every
# effect holds with it, and carries on from the same place when the clock runs again.
#
# Three things move on their own and none of them knows the game is paused:
#   * Particle nodes (GPUParticles3D, CPUParticles3D) advance by the engine's frame time. `sync`
#     sets their `speed_scale` to 0 when the hold starts and puts it back when it ends. Particles
#     are neither lost nor reset: the simulation just stops (the same hold fx_combat, fx_combat_vfx
#     and explosion_fx use).
#   * Shaders that read the engine's TIME (flipbooks, drifting noise, flicker, the force fields and
#     holograms) read `cot_fx_time` instead, a global uniform that this script advances only while
#     the clock runs. The uniform is declared in project.godot ([shader_globals]) like `cot_fx_tier`.
#   * Scripts with a `_process` of their own (lightning, force-field ripples) take their delta from
#     `step`, which is 0 while held.
# `time` is a running total of unheld frame time; it only has to be smooth, never absolute.
# Presentation only: nothing here decides an outcome.
extends RefCounted

const UNIFORM := &"cot_fx_time"
const SCALE_META := &"cotoroid_fx_hold_scale"
## A node with this meta set is left alone by the hold (it holds itself).
const EXEMPT_META := &"cotoroid_fx_hold_exempt"

## Whether the effects are held now.
static var held := false
## Seconds of effect time: advances only while not held.
static var time := 0.0


## One frame. Call it each frame with the world's `clock_held()` and the frame's delta. Advances
## `time`, writes the shader uniform, and holds or releases the particle nodes when `now_held`
## changed. `tree` may be null (a script run without one: only the clock moves).
static func sync(tree: SceneTree, now_held: bool, delta: float) -> void:
	if not now_held:
		time += delta
	RenderingServer.global_shader_parameter_set(UNIFORM, time)
	if now_held != held:
		held = now_held
		if tree != null:
			apply(tree)


## `delta`, or 0 while held: for a `_process` that has its own clock.
static func step(delta: float) -> float:
	return 0.0 if held else delta


## Holds or releases every particle node in `tree` to match `held`.
static func apply(tree: SceneTree) -> int:
	if tree == null or tree.root == null:
		return 0
	var changed := 0
	for type_name in ["GPUParticles3D", "CPUParticles3D"]:
		for found in tree.root.find_children("*", type_name, true, false):
			if adopt(found):
				changed += 1
	return changed


## Brings one particle node in line with `held` (a node built while held starts held). Returns
## whether it changed.
static func adopt(node: Node) -> bool:
	if node == null or not is_instance_valid(node) or node.has_meta(EXEMPT_META):
		return false
	if not (node is GPUParticles3D or node is CPUParticles3D):
		return false
	var scale: float = node.speed_scale
	if held:
		if scale <= 0.0:
			return false
		node.set_meta(SCALE_META, scale)
		node.speed_scale = 0.0
		return true
	if node.has_meta(SCALE_META):
		var was: float = node.get_meta(SCALE_META)
		node.remove_meta(SCALE_META)
		# A node that set its own speed during the hold keeps it.
		if scale <= 0.0:
			node.speed_scale = was
			return true
	return false


## Back to a running clock (a new area or a test).
static func reset() -> void:
	held = false
	time = 0.0


# ---- the driver ----

static var _driver: Node


## Makes sure one driver node exists in the scene tree: each frame it asks the current scene's
## `world` whether the clock is held (the one signal) and calls `sync`. Without a scene or a world
## (a bare test scene) the clock simply runs. Does nothing without a tree.
static func ensure_driver() -> void:
	if is_instance_valid(_driver):
		return
	var tree := Engine.get_main_loop() as SceneTree
	if tree == null or tree.root == null:
		return
	_driver = (load("res://scripts/fx_clock_driver.gd") as GDScript).new()
	_driver.name = "FxClockDriver"
	tree.root.add_child.call_deferred(_driver)


## For a scene with no world (a gallery, a measuring tool, a test): 1 holds the effects, 0 runs them, -1 asks the
## world. The driver follows it like the world.
static var override := -1


## The game's own answer: whether the current scene's world holds its clock.
static func world_held(tree: SceneTree) -> bool:
	if override >= 0:
		return override == 1
	var scene := tree.current_scene
	if scene == null:
		return false
	var world: Variant = scene.get("world")
	if is_instance_valid(world) and world is Object and (world as Object).has_method("clock_held"):
		return bool(world.clock_held())
	return false


## Drops the driver reference (the game is quitting; the node is the tree's).
static func release_caches() -> void:
	_driver = null
