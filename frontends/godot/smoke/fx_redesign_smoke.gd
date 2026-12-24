# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the effects redesign foundation (scripts/fx_redesign/): the palette, the family
# registry, the power-look runner and visual_fx.gd's suppression hook, on a stub world and module
# (synthetic rows and names; no content). Checks: at tier 0 nothing is designed or
# skipped; at a modern tier a designed cast gathers, releases on CastCompleted, claims its script
# visuals (counted as designed_replaced) until its end plus 1 s; a hold follows EffectApplied /
# Damaged / EffectRemoved; an area cast claims its victims; a held clock freezes the look; tier 1
# makes no GPU particles and reads no screen texture; the per-cast caps hold and count refusals.
# Prints FX_REDESIGN_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FOLLOWERS := preload("res://smoke/fx_followers.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const SCREEN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")

const DT := 1.0 / 60.0
# The stub's own rows and names (synthetic; the real ones come from the profile's nwscript.nss).
const NAMES := {1: "FORCE_POWER_FORCE_PUSH", 2: "FORCE_POWER_FORCE_WAVE", 3: "FORCE_POWER_FORCE_WHIRLWIND", 4: "FORCE_POWER_SYNTHETIC_NONE"}
const VFX_NAMES := {10: "VFX_SYNTHETIC_FORCE_JUMP", 11: "VFX_SYNTHETIC_POP"}

var _failures := 0
var _orphans := {}   # followers already reported
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-4, 0, 3)}
	var held := false

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return held

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(NAMES.get(spell, ""))

	func visual_effect_name(effect: int) -> String:
		return str(VFX_NAMES.get(effect, ""))

	func visual_effect_model(_effect: int) -> String:
		return "stub_model"

	func kept_visuals() -> Array:
		return []


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)

	func instance_model(_resref: String) -> Node3D:
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		mesh.mesh = BoxMesh.new()
		root.add_child(mesh)
		return root


var world: StubWorld
var module: StubModule
var power: Node
var vfx: Node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_redesign FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _cast(spell: int, caster: int, target: int, gather_ticks := 15, fake := false) -> int:
	_action += 1
	var p := {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + gather_ticks, "end_tick": _tick + gather_ticks + 30}
	if fake:
		p["fake"] = true
	vfx.ingest([{"CastStarted": p}])
	return _action


func _complete(action: int, spell: int, caster: int, target: int) -> void:
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])


# A script visual on `entity`; (ADR-0062) `spell` and `creator` are its cause, -1 for none.
func _visual_on(effect: int, entity: int, spell := -1, creator := -1) -> void:
	var p := {"effect": effect, "entity": _id(entity), "ticks": 0, "permanent": false}
	if spell >= 0:
		p["spell"] = spell
	if creator >= 0:
		p["creator"] = _id(creator)
	vfx.ingest([{"Presentation": {"change": {"VisualEffectOnObject": p}}}])


func _frames(n: int, held := false) -> void:
	for f in n:
		if not held:
			_tick += 1
		vfx.step(0.0 if held else DT, held)
		power.step(0.0 if held else DT, held)
		for line in FOLLOWERS.orphans(power):
			if not _orphans.has(line):
				_orphans[line] = true
				_check(false, line)


# Steps until no designed look is live (at most `limit` frames); the frames it took.
func _settle(limit := 600) -> int:
	for f in limit:
		if power.live_looks() == 0:
			return f
		_frames(1)
	return limit


func _replaced() -> int:
	return int(vfx.stats().get("designed_replaced", 0))


func _run() -> void:
	world = StubWorld.new()
	add_child(world)
	module = StubModule.new()
	add_child(module)
	for i in world.positions:
		var holder := Node3D.new()
		module.add_child(holder)
		holder.position = world.positions[i]
		module.holders[i] = holder
	var cam := Camera3D.new()
	add_child(cam)
	cam.position = Vector3(0, 2, 8)
	cam.current = true
	vfx = VISUAL_FX.new()
	add_child(vfx)
	vfx.set_process(false)
	vfx.setup(world, module)
	power = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	vfx.designed = power
	power.player = 1

	# Palette.
	_check(PALETTE.FORCE_CORE == Color("#3A6BFF") and PALETTE.color("force_rim") == Color("#7FA6FF"), "palette tokens")
	_check(PALETTE.TOKENS.size() >= 28 and PALETTE.color("sith_lightning_core") == Color("#EAF0FF"), "palette has every token")
	_check(PALETTE.hdr("light_white", 2.0).r > 1.9, "hdr multiplies")

	# Registry: the telekinesis family is found by the folder scan.
	REGISTRY.reload()
	var rs := REGISTRY.stats()
	_check(int(rs.families) >= 1 and int(rs.conflicts) == 0 and int(rs.bad_files) == 0, "registry scan %s" % rs)
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_PUSH").get("look", "")) == "push", "push is designed")
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_WAVE").get("look", "")) == "wave", "wave is designed")
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_WHIRLWIND").get("look", "")) == "whirlwind", "whirlwind is designed")
	_check(REGISTRY.power_look_of("FORCE_POWER_SYNTHETIC_NONE").is_empty(), "an unknown power keeps today's look")
	_check(str(REGISTRY.visual_look_of("VFX_SYNTHETIC_FORCE_JUMP").get("look", "")) == "jump", "jump visual is designed")
	_check(REGISTRY.visual_look_of("VFX_SYNTHETIC_POP").is_empty(), "an unknown visual keeps today's look")

	# Tier 0 (the original's look): nothing designed, nothing skipped.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var a := _cast(1, 1, 2)
	_frames(15)
	_complete(a, 1, 1, 2)
	var spawned0 := int(vfx.stats().spawned)
	_visual_on(11, 2)
	_frames(5)
	_check(int(power.stats().casts) == 0 and power.live_looks() == 0, "tier 0: the runner does nothing")
	_check(_replaced() == 0 and int(vfx.stats().spawned) == spawned0 + 1, "tier 0: the visual is drawn as before (%s)" % vfx.stats())
	vfx.reset()

	# Style "new": push gathers, releases, claims its visuals until its end plus 1 s.
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	_check(MODERN_FX.redesign(), "redesign on at tier 3 with style new")
	a = _cast(1, 1, 2)
	_frames(5)
	_check(power.live_looks() == 1 and int(power.stats().designed.get("push", 0)) == 1, "push look made at CastStarted")
	# (ADR-0062) A cast claims what its own impact script plays, wherever it lands; nothing else.
	_check(power.claims_visual(11, 2, world.positions[2], 1, 1) and power.claims_visual(11, 3, world.positions[3], 1, 1),
		"the cast claims its own visuals, on its target and anywhere else")
	_check(not power.claims_visual(11, 2, world.positions[2]), "a visual with no power on the target is not the cast's")
	_check(not power.claims_visual(11, 2, world.positions[2], 3, 1), "another power's visual on the target is not the cast's")
	_check(not power.claims_visual(11, 2, world.positions[2], 1, 3), "the same power by another caster is not the cast's")
	_frames(5, true)
	var look: Node = power.get_children().filter(func(n: Node) -> bool: return n.get("look_id") == "push")[0]
	var age0: float = look.age
	_frames(30, true)
	_check(is_equal_approx(look.age, age0), "a held clock freezes the look")
	_complete(a, 1, 1, 2)
	_check(int(power.stats().released) == 1, "released on CastCompleted")
	spawned0 = int(vfx.stats().spawned)
	_visual_on(11, 2, 1, 1)
	_check(_replaced() == 1 and int(vfx.stats().spawned) == spawned0, "the cast's visual is replaced and counted")
	_check(int(power.stats().get("victims", 0)) >= 1, "the target is a victim")
	var screen_max := 0
	for f in 600:
		if power.live_looks() == 0:
			break
		_frames(1)
		for n in power.get_children():
			screen_max = maxi(screen_max, int(n.get_meta("fx_screen_reads", 0)))
	_check(screen_max <= 2, "at most 2 screen-read distortions per cast (%d)" % screen_max)
	_check(power.live_looks() == 0, "push ends")
	_check(power.claims_visual(11, 2, world.positions[2], 1, 1), "still claimed within the grace second")
	_frames(70)
	_check(not power.claims_visual(11, 2, world.positions[2], 1, 1), "the claim ends 1 s after the look")

	# Whirlwind: a hold from EffectApplied, a pulse on Damaged, the end on EffectRemoved.
	a = _cast(3, 1, 2)
	_frames(15)
	_complete(a, 3, 1, 2)
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(2), "effect": 777, "kind": "Stunned", "values": [], "creator": _id(1),
		"spell": 3, "duration": "Temporary", "expires": _tick + 600}}])
	_check(int(power.stats().holds) == 1, "whirlwind holds its target")
	_check("force_held" in power.replaced_looks(2), "whirlwind stands in for force_held while it holds")
	_frames(60)
	_check(power.live_looks() == 1, "whirlwind lives while held")
	# (ADR-0062) A long hold claims its own visuals for as long as it lives, and no other cause's.
	_check(power.claims_visual(11, 2, world.positions[2], 3, 1), "whirlwind claims its own visual on its target")
	_frames(250)
	_check(power.claims_visual(11, 2, world.positions[2], 3, 1), "a long hold still claims its own visuals")
	_check(not power.claims_visual(12, 2, world.positions[2]), "another visual on the held creature draws")
	vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(2), "source": _id(1), "cause": "Effect", "amount": 3, "damage_type": 8, "applied": 3, "prevented": 0, "hit_points": 10}}])
	_check(int(power.stats().pulses) == 1, "a damage tick pulses the hold")
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(2), "effect": 777, "kind": "Stunned", "reason": "Removed"}}])
	_check(int(power.stats().hold_ends) == 1 and power.replaced_looks(2).is_empty(), "the hold ends with the effect")
	_check(_settle(120) < 120, "whirlwind collapses after its hold")
	_frames(70)

	# Wave: (ADR-0062) a visual of its impact script on a creature is claimed and makes it a victim.
	a = _cast(2, 1, -1, 20)
	_frames(20)
	_complete(a, 2, 1, -1)
	var r0 := _replaced()
	var v0 := int(power.stats().get("victims", 0))
	_visual_on(11, 3, 2, 1)
	_check(_replaced() == r0 + 1 and int(power.stats().get("victims", 0)) == v0 + 1, "wave claims its visual on a creature and makes it a victim")
	_visual_on(11, 2)
	_check(_replaced() == r0 + 1, "a visual with no power during the wave draws")
	_settle()
	_frames(70)

	# A failed cast cancels its gather; an unknown power is not designed.
	a = _cast(1, 1, 2)
	_frames(3)
	vfx.ingest([{"CastFailed": {"tick": _tick, "action": a, "caster": _id(1), "spell": 1, "reason": "Interrupted"}}])
	_check(int(power.stats().cancelled) == 1, "a failed cast cancels")
	_frames(30)
	_cast(4, 1, 2)
	_check(int(power.stats().undesigned) == 1, "an unknown power is counted as undesigned")
	_frames(70)
	_check(not power.claims_visual(11, 2, world.positions[2], 1, 1) and not power.claims_visual(11, 2, world.positions[2], 4, 1),
		"nothing claimed after the cancel and the unknown cast")

	# Force Jump: a script visual with no cast.
	r0 = _replaced()
	_visual_on(10, 1)
	_check(int(power.stats().visual_looks) == 1 and _replaced() == r0 + 1, "jump visual drawn by its family and replaced")
	_frames(80)

	_settle()
	_frames(70)
	# Tier 1: no GPU particles, no screen texture.
	MODERN_FX.tier = 1
	MODERN_FX.version += 1
	a = _cast(2, 1, 2)
	_frames(15)
	_complete(a, 2, 1, 2)
	_frames(3)
	var particles := power.find_children("*", "GPUParticles3D", true, false).size()
	var screen := 0
	for m in power.find_children("*", "GeometryInstance3D", true, false):
		var mat: Variant = (m as GeometryInstance3D).material_override
		if mat is ShaderMaterial and (mat as ShaderMaterial).shader == SCREEN_SHADER:
			screen += 1
	_check(particles == 0 and screen == 0, "tier 1: no particles (%d), no screen reads (%d)" % [particles, screen])
	_check(power.live_looks() == 1, "tier 1 still draws the wave")
	_settle()

	# Tier 4: the caps hold and count; the light pool lights at most 4.
	MODERN_FX.tier = 4
	MODERN_FX.version += 1
	for k in 6:
		power.lights.flash(Vector3.ZERO, PALETTE.FORCE_RIM, 2.0, 4.0, 0.0, 0.05, 0.5, true)
	_check(int(power.lights.stats().live) == 4 and int(power.lights.stats().refused) == 2, "light pool: 4 lit, 2 refused (%s)" % power.lights.stats())
	_frames(40)
	var big := Node3D.new()
	big.set_meta("fx_particles", 0)
	_check(power.particles(big, {4: 200}) == 200 and power.particles(big, {4: 200}) == 50, "the 250 particle cap per cast")
	_check(int(power.stats().particles_refused) >= 150, "refused particles are counted")
	big.free()
	_check(not power.claims_beam(1, 1, 2), "telekinesis does not take beams")
	# A fake cast (ActionCastFakeSpellAt*) draws no designed look and claims nothing: the script's own
	# visual on its target draws as usual (K1CP's fake Force Lightning before Grrrwahrr's heal).
	_settle()
	_frames(120)  # past the earlier casts' grace
	var made0 := int(power.stats().designed.get("push", 0))
	var replaced0 := _replaced()
	a = _cast(1, 1, 2, 15, true)
	_frames(5)
	_check(power.live_looks() == 0 and int(power.stats().designed.get("push", 0)) == made0
		and int(power.stats().get("fake", 0)) == 1, "a fake cast makes no look (%s)" % power.stats())
	_complete(a, 1, 1, 2)
	spawned0 = int(vfx.stats().spawned)
	_visual_on(11, 2)
	_check(_replaced() == replaced0 and int(vfx.stats().spawned) == spawned0 + 1, "a fake cast's script visual is drawn (replaced %d->%d, spawned %d->%d, claiming %d)" % [replaced0, _replaced(), spawned0, int(vfx.stats().spawned), int(power.stats().claiming)])
	_frames(120)

	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_frames(2)
	_check(power.live_looks() == 0, "tier 0 clears the designed looks")

	if _failures == 0:
		print("FX_REDESIGN_OK casts=%d designed=%s replaced=%d" % [int(power.stats().casts), power.stats().designed, _replaced()])
		get_tree().quit(0)
	else:
		printerr("FX_REDESIGN_FAILED %d" % _failures)
		get_tree().quit(1)
