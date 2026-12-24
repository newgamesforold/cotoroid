# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the power rehearsal (scripts/power_rehearsal.gd): at each effects tier every
# designed power look and every status look plays on the stage without errors, what they drew with is
# kept, a look is asked for once a session, nothing is left in the scene or on the bodies, the world's
# creatures are never asked about, and nothing is wanted headless or at the original's tier.
# Prints POWER_REHEARSAL_OK.
extends Node

const POWERS := preload("res://scripts/power_rehearsal.gd")
const EFFECTS := preload("res://scripts/effect_rehearsal.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")
const TWINS := preload("res://scripts/body_twins.gd")
const SABER := preload("res://scripts/fx_combat_saber.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const MAX_FRAMES := 400

var _failures := 0


# Knows every designed power by a row number of its own, and one power with no look. It answers no
# question about a creature: the stage must not ask one.
class StubWorld extends Node:
	var names: Array = []
	var present := PackedInt32Array()

	func powers_present() -> PackedInt32Array:
		return present

	func spell_constant_name(spell: int) -> String:
		return names[spell] if spell < names.size() else ""

	func spell_side(spell: int) -> String:
		return ["light", "dark", "universal"][spell % 3]

	func power_area(spell: int) -> Dictionary:
		return {"radius": 5.0, "on_caster": true} if spell % 2 == 0 else {}


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("power_rehearsal FAIL: %s" % what)


func _box_mesh() -> ArrayMesh:
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, BoxMesh.new().get_mesh_arrays())
	mesh.surface_set_material(0, StandardMaterial3D.new())
	return mesh


func _model(type := "") -> Node3D:
	var root := Node3D.new()
	var mesh := MeshInstance3D.new()
	mesh.mesh = _box_mesh()
	if type != "":
		mesh.set_meta("extras", {"kotor": {"type": type}})
	root.add_child(mesh)
	return root


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	REGISTRY.families()
	world.names = REGISTRY._powers.keys()
	world.names.sort()
	_check(world.names.size() > 20, "the families name their powers (%d)" % world.names.size())
	world.names.append("FORCE_POWER_WITH_NO_LOOK")
	world.present = PackedInt32Array(range(world.names.size() + 1))
	_check(POWERS.wanted(world).is_empty() and not POWERS.wants_saber(), "nothing is wanted headless")
	var was := MODERN_FX.tier
	MODERN_FX.tier = MODERN_FX.OFF
	_check(POWERS.new_powers(world).is_empty(), "the original's effects have no designed looks to rehearse")
	for tier in [MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.FULL, MODERN_FX.ULTRA]:
		_tier(tier, world)
	MODERN_FX.tier = was
	POWERS.release()
	EFFECTS.release()
	_check(POWERS._done.is_empty() and EFFECTS._kept.is_empty() and EFFECTS._decals.is_empty(), "release lets go of everything")
	if _failures == 0:
		print("POWER_REHEARSAL_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _tier(tier: int, world: StubWorld) -> void:
	MODERN_FX.tier = tier
	EFFECTS.release()
	var label := "tier %d: " % tier
	var wanted: Array = POWERS.new_powers(world)
	var looks := {}
	for spell in wanted:
		var info := REGISTRY.power_look_of(world.names[spell])
		looks[str(info.look)] = true
	_check(wanted.size() > 15 and not wanted.has(world.names.size() - 1), label + "each designed look is wanted, an undesigned power is not")
	var children := get_child_count()
	var saber := _model("saber")
	var is_saber: bool = SABER.weapon_colour(saber) != null
	_check(is_saber, label + "the stub blade reads as a lightsaber")
	var stage := POWERS.open_stage(self, world, wanted, [_model(), _model()], saber, Transform3D.IDENTITY)
	var frames := 0
	var programs := 0
	var twins := 0
	while stage.step() and frames < MAX_FRAMES:
		frames += 1
		for node in stage.power.find_children("*", "GPUParticles3D", true, false) + stage.status.find_children("*", "GPUParticles3D", true, false):
			programs += 1
			_check(EFFECTS._kept.has(node.process_material), label + "the particle program of %s is kept" % node.name)
		for node in stage.actors.find_children("*", "MeshInstance3D", true, false):
			if TWINS.is_twin(node):
				twins += 1
				var m: Material = node.material_override
				_check(m == null or EFFECTS._kept.has(m) or (m is ShaderMaterial and EFFECTS._kept.has(m.shader)), label + "the shell of %s is kept" % node.name)
	_check(frames > 15 and frames < MAX_FRAMES, label + "the rehearsal ends (%d frames)" % frames)
	_check(twins > 0, label + "looks are drawn on the bodies")
	_check(programs > 0 or tier <= MODERN_FX.LOW, label + "particles are rehearsed (%d)" % programs)
	var stats: Dictionary = stage.power.stats()
	for look in looks:
		_check(int(stats.designed.get(look, 0)) > 0, label + "%s plays" % look)
	_check(int(stats.undesigned) == 0 and int(stats.looks_over_cap) == 0, label + "no look is refused")
	_check(int(stats.released) == wanted.size() and int(stats.holds) >= wanted.size() and int(stats.pulses) > 0, label + "every power lands, holds and hurts")
	_check(int(stage.status.stats().drawn) >= STATUS_LOOKS.STYLES.size(), label + "every status look is drawn")
	_check(POWERS.new_powers(world).is_empty(), label + "a look is asked for once a session")
	stage.clear()
	stage.free()
	_check(get_child_count() == children, label + "nothing is left")
	_check(SABER.lights_live() == 0, label + "the blade's light went back")
