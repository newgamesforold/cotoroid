# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the grenade families (scripts/explosion_fx.gd `family_of`, scripts/fx_grenade_families.gd):
#   - `family_of` maps the nine VFX_FNF_GRENADE_* names to their family and anything else to ""
#   - every family builds from `default_spec` at tier 1 (LOW) and tier 3 (FULL), draws something, steps through
#     its whole life, holds when held, and frees cleanly; the special families ask for no burn mark and set the
#     life visual_fx.gd keeps (gas about 5.8 s)
#   - a spec with no family, or "frag", builds as before (fireball volume, flash, glare, sparks, debris, dust)
# Prints GRENADE_FAMILIES_OK.
extends Node

const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

const NAMES := {
	"VFX_FNF_GRENADE_FRAGMENTATION": "frag", "VFX_FNF_GRENADE_STUN": "stun",
	"VFX_FNF_GRENADE_THERMAL_DETONATOR": "thermal", "VFX_FNF_GRENADE_POISON": "gas",
	"VFX_FNF_GRENADE_SONIC": "sonic", "VFX_FNF_GRENADE_ADHESIVE": "adhesive",
	"VFX_FNF_GRENADE_CRYOBAN": "cryo", "VFX_FNF_GRENADE_PLASMA": "plasma", "VFX_FNF_GRENADE_ION": "ion",
}
const FAMILIES := ["frag", "thermal", "plasma", "cryo", "ion", "stun", "sonic", "gas", "adhesive"]

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("GRENADE_FAMILIES_FAIL: ", what)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	for n in NAMES:
		_check(EXPLOSION.family_of(n) == NAMES[n], "family_of(%s) is %s" % [n, NAMES[n]])
	for n in ["", "VFX_FNF_FIREBALL", "VFX_FNF_EXPLOSION", "VFX_IMP_FLAME_S", "VFX_FNF_GRENADE", "VFX_DUR_ION_THING"]:
		_check(EXPLOSION.family_of(n) == "", "family_of(%s) is empty" % n)
	for tier in [MODERN_FX.LOW, MODERN_FX.FULL]:
		MODERN_FX.tier = tier
		MODERN_FX.version += 1
		for family in FAMILIES:
			await _family(family, tier)
		await _plain(tier)
	if _failures == 0:
		print("GRENADE_FAMILIES_OK: nine names mapped, nine families built and stepped at tiers 1 and 3, no family builds as before")
	get_tree().quit(1 if _failures > 0 else 0)


func _family(family: String, tier: int) -> void:
	var tag := "%s tier %d" % [family, tier]
	var spec := EXPLOSION.default_spec()
	spec["family"] = family
	var fx = EXPLOSION.new()
	fx.build(spec)
	add_child(fx)
	var st: Dictionary = fx.stats()
	_check(int(st.children) > 0, tag + ": builds something")
	_check(float(spec.life) > 0.5 and is_equal_approx(float(spec.life), float(fx.life)), tag + ": spec.life is the effect's life")
	var special: bool = ["cryo", "ion", "stun", "sonic", "gas", "adhesive"].has(family)
	_check(bool(spec.get("no_scorch", false)) == special, tag + ": no_scorch only for the non-fire families")
	_check(String(spec.kind) == "explosion", tag + ": kind stays explosion")
	if family == "gas":
		_check(float(spec.life) >= 5.0, tag + ": gas lingers about five seconds")
	if special:
		_check(not st.has_core, tag + ": no fireball volume")
	else:
		_check(st.has_core, tag + ": keeps the fireball volume")
	var rig: Dictionary = fx._fam.stats() if fx._fam != null else {}
	if family == "ion":
		_check(int(rig.bolts) == 0 and int(rig.filaments) >= 8, tag + ": no forked lightning, filaments crawl instead (%s)" % [rig])
		_check(not _has_lightning(fx), tag + ": no lightning node anywhere")
	if family == "stun":
		_check(int(rig.bolts) == 0 and not _has_lightning(fx), tag + ": a flash-bang has no arcs")
		_check(bool(rig.strobe) and int(rig.rings) >= 2, tag + ": a strobe and a pressure ring")
	if family == "gas":
		_check(_cloud_is_normal_blend(fx), tag + ": the cloud blends normally (not additive) so it can be dark")
	if not special:
		_check(_debris_is_varied(fx), tag + ": debris spans more than 2x in size and fans out over 60 degrees")
	if family in ["cryo", "adhesive"]:
		_check(_debris_is_varied(fx), tag + ": shards or blobs vary widely in size and direction")
	if family == "adhesive":
		_check(bool(rig.puddle), tag + ": a puddle")
	if family in ["cryo", "sonic", "gas"]:
		_check(bool(rig.mist), tag + ": a mist")
	if special or family in ["thermal", "plasma"]:
		_check(int(rig.orbs) > 0, tag + ": an orb")
	if OS.get_environment("GF_VERBOSE") != "":
		print(tag, " ", rig, " particles ", st.particles, " children ", st.children, " life ", spec.life)
	# Step through the life; the held clock freezes it.
	var alive := true
	var steps := 0
	var held_checked := false
	while alive and steps < 2000:
		alive = fx.advance(1.0 / 30.0)
		steps += 1
		await get_tree().process_frame
		if not held_checked and fx.age > 0.5:
			held_checked = true
			fx.set_held(true)
			var a: float = fx.age
			fx.advance(0.5)
			_check(is_equal_approx(fx.age, a), tag + ": held effect does not age")
			fx.set_held(false)
	_check(not alive and steps > 10, tag + ": ends after its life (%d steps)" % steps)
	fx.queue_free()
	await get_tree().process_frame
	_check(not is_instance_valid(fx), tag + ": frees cleanly")


func _plain(tier: int) -> void:
	for spec in [EXPLOSION.default_spec(), _with_family("frag")]:
		var fx = EXPLOSION.new()
		fx.build(spec)
		add_child(fx)
		var st: Dictionary = fx.stats()
		var tag := "no family tier %d" % tier
		_check(st.has_core and st.has_light and st.has_glare and st.has_ring and int(st.particles) == 5, tag + ": today's fireball (volume, flash, glare, dust, sparks, debris)")
		_check(not spec.has("no_scorch") and is_equal_approx(float(spec.life), 2.6), tag + ": spec untouched")
		fx.free()


func _with_family(family: String) -> Dictionary:
	var s := EXPLOSION.default_spec()
	s["family"] = family
	return s


# Whether any node under `root` is a forked lightning bolt (scripts/fx_lightning.gd).
func _has_lightning(root: Node) -> bool:
	for n in root.find_children("*", "", true, false):
		var s: Variant = n.get_script()
		if s != null and str((s as Script).resource_path).contains("fx_lightning"):
			return true
	return false


# Every puff emitter of the cloud draws with normal blending (never blend_add), and the haze is not additive.
func _cloud_is_normal_blend(root: Node) -> bool:
	var puffs := 0
	for n in root.find_children("*", "GPUParticles3D", true, false):
		if not str(n.name).contains("Puffs"):
			continue
		puffs += 1
		var quad := (n as GPUParticles3D).draw_pass_1 as QuadMesh
		var code: String = ((quad.material as ShaderMaterial).shader as Shader).code
		if code.contains("blend_add") or not code.contains("blend_mix"):
			return false
	return puffs >= 2


# The emitters that throw pieces: some span a size range over 2x, and the throw fans over more than 60 degrees.
func _debris_is_varied(root: Node) -> bool:
	var wide_size := false
	var wide_fan := false
	var skims := 0
	for n in root.find_children("*", "GPUParticles3D", true, false):
		var nm := str(n.name)
		if not ((nm.contains("Debris") or nm.contains("Shards") or nm.contains("Blobs"))):
			continue
		var m := (n as GPUParticles3D).process_material as ParticleProcessMaterial
		if m.scale_min > 0.0 and m.scale_max / m.scale_min > 2.0:
			wide_size = true
		if m.spread > 60.0:
			wide_fan = true
		if m.flatness > 0.5:
			skims += 1
	return wide_size and wide_fan
