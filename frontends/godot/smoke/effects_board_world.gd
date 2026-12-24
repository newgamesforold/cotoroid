# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects board's stand-in for the core world and the module (smoke/effects_board.gd). The effect
# scripts (status_looks.gd, combat_fx.gd, beam_fx.gd) ask a `world` and a `module` about entities;
# the board has two (index 0 the hero, 1 the enemy) and answers for them here. Nothing is decided by
# the core: the board lists the looks and fires the events itself.
#
# DAMAGE_TYPES below is the board's own table of the standard DAMAGE_TYPE bit values (a stand-in for
# the core's `damage_type_names`); it is not read from content.
extends Node

## The standard damage-type bits, by name (the board's own table).
const DAMAGE_TYPES := {
	1: "bludgeoning", 2: "piercing", 4: "slashing", 8: "universal", 16: "acid", 32: "cold",
	64: "light_side", 128: "electrical", 256: "fire", 512: "dark_side", 1024: "sonic",
	2048: "ion", 4096: "blaster",
}

## The looks listed now: [{index, look, permanent, ticks_left}].
var looks: Array = []
## The game clock is held (the board's P key).
var held := false
var tick := 0
var alive := {0: true, 1: true}
var positions := {0: Vector3(-2.0, 0.0, 0.0), 1: Vector3(2.0, 0.0, 0.0)}


func entity_alive(i: int) -> bool:
	return bool(alive.get(i, false))


func entity_index_for_id(index: int, generation: int) -> int:
	return index if generation == 0 and alive.has(index) else -1


func interpolated_position(i: int) -> Vector3:
	return positions.get(i, Vector3.ZERO)


func audio_clock_held() -> bool:
	return held


func audio_tick() -> int:
	return tick


func audio_install_serial() -> int:
	return 0


func module_serial() -> int:
	return 0


func status_looks() -> Array:
	return looks


func damage_type_names(bits: int) -> PackedStringArray:
	var out := PackedStringArray()
	for bit in DAMAGE_TYPES:
		if bits & int(bit):
			out.append(str(DAMAGE_TYPES[bit]))
	return out


## The real adapter world with a profile open (the board's `_real`), or null: script visual effects
## (scripts/visual_fx.gd) ask it for an effect row's models, which it answers from the profile's
## own tables with no module loaded.
var real: Object = null


## The model the board stands in for every effect row on synthetic bodies (no profile).
const SYNTHETIC_MODEL := "board_synthetic_fx"


## (ADR-0062 V6) Whether the game data names a model no install ships (the real world says).
func visual_model_unshipped(resref: String) -> bool:
	return real != null and real.has_method("visual_model_unshipped") and bool(real.visual_model_unshipped(resref))


func visual_effect_phases(effect: int, size: int) -> Dictionary:
	if real != null and real.has_method("visual_effect_phases"):
		return real.visual_effect_phases(effect, size)
	return {"impact": [{"model": SYNTHETIC_MODEL, "at": "impact"}], "duration": [], "cessation": [], "lasting": false, "prog": []}


func visual_effect_name(_effect: int) -> String:
	return ""


func effect_texture_path(resref: String) -> String:
	if real != null and real.has_method("effect_texture_path"):
		return str(real.effect_texture_path(resref))
	return ""


## Every board body is medium sized (CREATURE_SIZE_MEDIUM).
func entity_size_category(_i: int) -> int:
	return 3


func core_point_m(x_mm: int, y_mm: int, z_mm: int) -> Vector3:
	return Vector3(x_mm, z_mm, -y_mm) / 1000.0


func kept_visuals() -> Array:
	return []


## The module stand-in: `get_entity_node(i)` is the actor's holder.
class BoardModule extends Node3D:
	var holders := {}
	## Makes a fresh copy of a converted model by resref (the board's model loader), or null.
	var loader: Callable
	## Models whose emitters a clip keys, for the board to drive each frame: [{root, player}].
	var emitter_roots: Array = []

	## A converted model, as scripts/module.gd `instance_model` gives one: its keyed emitters are
	## bound and listed in `emitter_roots`.
	func instance_model(resref: String) -> Node3D:
		if not loader.is_valid():
			return null
		var inst: Node3D = loader.call(resref)
		if inst == null:
			return null
		var emitters: Script = load("res://scripts/emitters.gd")
		var mesh_fx: Script = load("res://scripts/mesh_fx.gd")
		if emitters.bind(inst).size() + mesh_fx.bind(inst) > 0:
			var players := inst.find_children("*", "AnimationPlayer", true, false)
			emitter_roots.append({"root": inst, "player": players[0] if not players.is_empty() else null})
		return inst

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)

	func get_entity_weapon_node(_i: int, _left: bool) -> Node3D:
		return null
