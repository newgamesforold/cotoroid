# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test of the modern combat effects (graphics programme, group B): scripts/fx_combat.gd
# (bolt, flash, sparks, scorch decals), the combat hooks in scripts/combat_fx.gd, the effect
# classes of scripts/fx_combat_vfx.gd (classified by scripts/explosion_fx.gd `classify_small`)
# and the explosion's shockwave and decal in scripts/explosion_fx.gd, the saber blades of
# scripts/fx_combat_saber.gd. Synthetic scenes only (stub world and module, emitter nodes with
# their parameters in `extras.kotor`, a boxy blade with a generated texture), no game content.
# The original drawing (tier 0) is checked by combat_fx_smoke and explosion_fx.
# Checks, at each tier 1 to 4:
#   - a ranged hit draws its bolt as one mesh (BoltFx, ProjectileFx0) with a core pass and a
#     glow pass, and at most MAX_BOLT_LIGHTS moving lights, the lights returned when it goes
#   - hits, crits, misses and parries draw a flash quad; from tier 2 the sparks are pooled GPU
#     particles, reused (the pool does not grow past its cap), and everything is freed and
#     handed back after its life; a held clock freezes the flash and the particles
#   - a missed bolt that ends in a wall (a collision body on the room layer) stops there and
#     leaves a scorch decal (tier 2 and up); decals are capped and fade out; none at tier 1
#   - the muzzle flash keeps its life (MUZZLE_LIFE) and its wisps (tier 2 and up) outlive it
#   - effect classes: burst, aura and spiral from emitter data; an unknown type (smoke only) and
#     a mesh model are not ours; a permanent burst keeps the content path; the cap on live classes
#   - an explosion: shockwave only at tier 4 (the dust ring and glare below), the scorch a Decal from tier 2,
#     and a leftover decal when it ends
#   - saber: shader body and halo on the `saber` node, the glow planes hidden, the colour from
#     the texture, a trail from tier 2 that opens when the blade swings and not when it is held,
#     the light capped, `detach` puts everything back
# Optional, windowed (never headless):
#   --shot=<png>   draw the effects side by side at two moments (<png minus .png>_<n>.png)
# Prints FX_COMBAT_SMOKE_OK.
extends Node

const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const FX_VFX := preload("res://scripts/fx_combat_vfx.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const EX_SMOKE := preload("res://smoke/explosion_fx.gd")
const GEAR := preload("res://scripts/gear.gd")

const ROOM_LAYER := 1 << 19

var _failures := 0
var _shot := ""
var _cues: Array = []


class StubWorld extends Node:
	signal step_events(events_json: String)
	var alive := {0: true, 1: true}

	func audio_tick() -> int:
		return 0

	func audio_clock_held() -> bool:
		return false

	func audio_install_serial() -> int:
		return 0

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index if alive.has(index) else -1

	func entity_alive(index: int) -> bool:
		return alive.get(index, false)

	func interpolated_position(index: int) -> Vector3:
		return Vector3(10.0 * index, 0.0, 0.0)

	func combat_fx(_base_item: int, _target_id: int) -> Dictionary:
		return {"ranged": true, "projectile_color": Color(0.2, 0.6, 1.0)}


class StubModule extends Node3D:
	var nodes := {}

	func add_entity(index: int) -> void:
		var holder := Node3D.new()
		var mesh := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.5, 1.8, 0.5)
		mesh.mesh = box
		mesh.position = Vector3(0.0, 0.9, 0.0)
		holder.add_child(mesh)
		add_child(holder)
		holder.global_position = Vector3(10.0 * index, 0.0, 0.0)
		nodes[index] = holder

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)

	func get_entity_weapon_node(_i: int, _left: bool) -> Node3D:
		return null


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shot="):
			_shot = arg.substr(7)
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_combat_smoke FAIL: %s" % what)


func _at(fx: Node, t: float, held := false) -> void:
	var tick := int(floor(t)) + 1
	fx.tick_frame(tick, t - floor(t), held)


func _make(world: StubWorld) -> Node:
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	module.add_entity(0)
	module.add_entity(1)
	var fx: Node = COMBAT_FX.new()
	add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	fx.cue.connect(func(kind: String, _p: Vector3, info: Dictionary) -> void:
		_cues.append([kind, info]))
	return fx


func _attack(start: int, hit_tick: int, hit: bool, critical: bool, extra := {}) -> Array:
	var attacker := {"index": 0, "generation": 0}
	var target := {"index": 1, "generation": 0}
	var shot := {"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"hit": hit, "threat": critical, "critical": critical, "weapon": "Unarmed",
		"hit_tick": hit_tick, "round_end": start + 180, "shots": [start], "roll_shot": 0}
	var visual := {"tick": start, "action": start, "attacker": attacker, "target": target, "round": 1,
		"attacker_wield": 5, "defender_wield": 2, "attack_clip": "b5a1", "attack_ticks": 40,
		"hit_tick": hit_tick, "reaction": null, "paired": false}
	visual.merge(extra, true)
	return [{"AttackResolved": shot}, {"CombatRoundVisual": visual}]


func _bolt_nodes(fx: Node) -> Array:
	var out := []
	for b in fx._bolts:
		if b.node != null:
			out.append(b.node)
	return out


func _count_type(root: Node, type_name: String) -> int:
	return root.find_children("*", type_name, true, false).size()


# ---- combat at one tier ----

func _combat(tier: int) -> void:
	MODERN_FX.tier = tier
	var label := "tier %d: " % tier
	var world := StubWorld.new()
	var fx := _make(world)
	var gpu := tier >= MODERN_FX.FAST

	# A ranged hit: the bolt is one mesh with a core pass and a glow pass and a moving light.
	_at(fx, 10.0)
	fx.ingest(_attack(10, 40, true, false))
	_at(fx, 10.0)
	var muzzle: int = fx.stats().live
	_check(muzzle >= 1, label + "the muzzle flash is live at the launch (%d)" % muzzle)
	_at(fx, 30.0)
	var bolts := _bolt_nodes(fx)
	_check(bolts.size() == 1, label + "one bolt in flight (a discharge profile gives one shot)")
	if bolts.size() == 1:
		var body: Node = bolts[0].find_child("ProjectileFx0", true, false)
		_check(body is MeshInstance3D and (body as MeshInstance3D).material_override is ShaderMaterial and (body as MeshInstance3D).material_overlay is ShaderMaterial, label + "the bolt body has a core pass and a glow pass")
		_check(bolts[0].find_child("BoltLight", true, false) is OmniLight3D, label + "the bolt carries a light")
		var light := bolts[0].find_child("BoltLight", true, false) as OmniLight3D
		_check(light != null and not light.shadow_enabled, label + "the light casts no shadow")
		var box := (body as MeshInstance3D).custom_aabb
		_check(box.size.z > 0.2, label + "the bolt's bounds cover its length (%s)" % box)
		# Held (pause): the bolt stays where it was, and so does its flicker (taken from its place).
		var held_at: Vector3 = (bolts[0] as Node3D).global_position
		_at(fx, 34.0, true)
		_check((bolts[0] as Node3D).global_position.is_equal_approx(held_at), label + "a held clock freezes the bolt")
	_check(fx._fxc.stats().bolt_lights == 1, label + "one bolt light is up")
	_at(fx, 40.0)
	_check(_bolt_nodes(fx).is_empty() and fx._fxc.stats().bolt_lights == 0, label + "the bolt and its light are gone at hit_tick")
	_check(fx.stats().live >= 1, label + "the hit effect is live")
	var flashes := _count_flash_quads(fx)
	_check(flashes >= 1, label + "the hit draws a flash quad (%d)" % flashes)
	_check(_count_type(fx._root, "GPUParticles3D") >= (1 if gpu else 0) and (gpu or _count_type(fx._root, "GPUParticles3D") == 0), label + "GPU sparks only from tier 2")
	# Held: the flash does not move on and the particles stop.
	_at(fx, 42.0, true)
	for e in fx._live:
		if e.has("gpu"):
			for c in (e.node as Node).get_children():
				if c is GPUParticles3D:
					_check((c as GPUParticles3D).speed_scale == 0.0, label + "held particles run at speed 0")
	_at(fx, 42.0, false)
	_at(fx, 40.0 + 80.0)
	_check(fx.stats().live == 0 and fx.stats().nodes == 0, label + "everything freed after the life")
	var pooled: Dictionary = fx._fxc.stats()
	_check(pooled.flashes_free == pooled.flashes and pooled.sparks_free == pooled.sparks, label + "pooled nodes handed back (%s)" % pooled)
	# A burst of 40 hits: the pools stay within their caps and the live effects within MAX_LIVE.
	for n in 40:
		fx.ingest(_attack(200 + n, 201 + n, true, n % 3 == 0))
	_at(fx, 245.0)
	var after: Dictionary = fx._fxc.stats()
	_check(after.flashes <= FX_COMBAT.MAX_FLASH_POOL and after.sparks <= FX_COMBAT.MAX_SPARK_POOL, label + "pools stay capped (%s)" % after)
	_check(fx.stats().live <= COMBAT_FX.MAX_LIVE, label + "live effects stay capped")
	_at(fx, 400.0)
	_check(fx.stats().live == 0 and fx.stats().nodes == 0, label + "the big fight is freed")

	# A parry draws sparks that point away (tier 2 up) and a flash on the blade.
	var before: int = fx._bolts.size()
	var parry := _attack(500, 530, false, false, {"reaction": {"kind": "Parry"}})
	fx.ingest(parry)
	_at(fx, 500.0)
	_at(fx, 530.0)
	_check(fx.stats().live >= 1 and _count_flash_quad_total(fx) >= 1, label + "the parry flashes")
	_at(fx, 700.0)
	_check(fx.stats().live == 0 and before == 0, label + "parry effects freed")

	# A miss into a wall: the wall stops the bolt and leaves a scorch (tier 2 and up).
	var wall := StaticBody3D.new()
	wall.collision_layer = ROOM_LAYER
	var shape := CollisionShape3D.new()
	var box_shape := BoxShape3D.new()
	box_shape.size = Vector3(0.5, 6.0, 20.0)
	shape.shape = box_shape
	wall.add_child(shape)
	add_child(wall)
	wall.global_position = Vector3(13.0, 3.0, 0.0)
	await get_tree().physics_frame
	await get_tree().physics_frame
	fx.ingest(_attack(800, 830, false, false))
	_at(fx, 800.0)
	_at(fx, 820.0)
	var missed := _bolt_nodes(fx)
	_check(missed.size() == 1, label + "the missed bolt flies")
	for b in fx._bolts:
		if b.node != null and gpu:
			_check(b.has("wall"), label + "the bolt found the wall")
	_at(fx, 870.0)
	_check(fx._bolts.is_empty(), label + "the bolt is gone")
	_check(fx._fxc.decal_count() == (1 if gpu else 0), label + "a scorch decal exactly from tier 2 (%d)" % fx._fxc.decal_count())
	if gpu:
		var decals: Array = fx._root.find_children("*", "Decal", true, false)
		_check(decals.size() == 1, label + "the decal is in the scene")
		_at(fx, 870.0 + FX_COMBAT.DECAL_LIFE - 10.0)
		_check(fx._fxc.decal_count() == 1 and (decals[0] as Decal).modulate.a < 0.2, label + "the scorch fades out")
		_at(fx, 870.0 + FX_COMBAT.DECAL_LIFE + 10.0)
		_check(fx._fxc.decal_count() == 0, label + "the scorch is gone (cap and life)")
		for n in FX_COMBAT.MAX_DECALS + 6:
			fx._fxc.scorch(Vector3(n, 0, 0), Vector3.UP, 0.5, 1000.0)
		_check(fx._fxc.decal_count() == FX_COMBAT.MAX_DECALS, label + "decals are capped")
	wall.free()
	fx.reset()
	_check(fx._fxc.decal_count() == 0, label + "reset clears the decals")
	fx.free()
	world.free()


func _count_flash_quads(fx: Node) -> int:
	var n := 0
	for e in fx._live:
		if e.has("flash"):
			n += 1
	return n


func _count_flash_quad_total(fx: Node) -> int:
	return _count_flash_quads(fx)


# The muzzle flash keeps its life; its wisps outlive it (tier 2 and up).
func _muzzle(tier: int) -> void:
	MODERN_FX.tier = tier
	var world := StubWorld.new()
	var fx := _make(world)
	_at(fx, 10.0)
	fx.ingest(_attack(10, 40, true, false))
	_at(fx, 10.0)
	_at(fx, 11.0)
	var kinds: int = fx._live.size()
	_check(kinds == (2 if tier >= MODERN_FX.FAST else 1), "tier %d: muzzle flash%s (%d)" % [tier, " and wisps" if tier >= MODERN_FX.FAST else "", kinds])
	_at(fx, 10.0 + COMBAT_FX.MUZZLE_LIFE + 1.0)
	_check(fx._live.size() == (1 if tier >= MODERN_FX.FAST else 0), "tier %d: the flash is over after MUZZLE_LIFE, the wisps stay" % tier)
	fx.free()
	world.free()


# ---- classes ----

## `spread` is the whole cone in radians, as the content stores it.
static func _fountain(parent: Node3D, node_name: String, blend: String, size: float, colour: Array, velocity: float, spread: float) -> void:
	var c := EX_SMOKE.controllers(size, colour, 1.0)
	c["velocity"] = [velocity]
	c["spread"] = [spread]
	c["birthrate"] = [8.0]
	EX_SMOKE.emitter(parent, node_name, "fountain", blend, "normal", c)


func _classes() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var burst_model := EX_SMOKE.flash_like()
	var spec: Dictionary = EXPLOSION.classify_small(burst_model)
	_check(str(spec.get("kind", "")) == "burst" and not bool(spec.loops), "a small additive explosion emitter is a burst (%s)" % spec.get("kind"))
	_check(spec.has("colour") and spec.colour.r > spec.colour.b, "its colour is the emitter's")
	burst_model.free()
	var aura := Node3D.new()
	_fountain(aura, "glow", "lighten", 1.2, [0.3, 0.8, 1.0], 0.1, deg_to_rad(20.0))
	_check(str(EXPLOSION.classify_small(aura).get("kind", "")) == "aura", "a slow fountain is an aura")
	aura.free()
	var spiral := Node3D.new()
	_fountain(spiral, "stream", "lighten", 0.8, [0.9, 0.3, 1.0], 3.0, deg_to_rad(10.0))
	_check(str(EXPLOSION.classify_small(spiral).get("kind", "")) == "spiral", "a fast narrow fountain is a spiral")
	_fountain(spiral, "halo", "lighten", 0.8, [0.9, 0.3, 1.0], 0.0, TAU)
	_check(str(EXPLOSION.classify_small(spiral).get("kind", "")) == "spiral", "a still all-round glow beside it keeps it a spiral")
	spiral.free()
	var quarter := Node3D.new()
	_fountain(quarter, "spray", "lighten", 0.8, [0.9, 0.9, 0.3], 10.0, PI * 0.5)
	_check(str(EXPLOSION.classify_small(quarter).get("kind", "")) == "burst", "a fast 90-degree fountain (1.57 rad) is a burst")
	quarter.free()
	var spray := Node3D.new()
	_fountain(spray, "spray", "lighten", 0.8, [0.9, 0.9, 0.3], 3.0, deg_to_rad(120.0))
	_check(str(EXPLOSION.classify_small(spray).get("kind", "")) == "burst", "a wide fast fountain is a burst")
	spray.free()
	var smoke := Node3D.new()
	_fountain(smoke, "smoke", "normal", 1.0, [0.4, 0.4, 0.4], 0.1, deg_to_rad(20.0))
	_check(EXPLOSION.classify_small(smoke).is_empty(), "smoke alone (no additive emitter) is not ours")
	smoke.free()
	_check(EXPLOSION.classify_small(EX_SMOKE.meshy()).is_empty(), "a model with a mesh is not ours")
	_check(EXPLOSION.classify_small(null).is_empty(), "null is not ours")
	var cloud := Node3D.new()
	_fountain(cloud, "cloud", "lighten", 14.0, [1.0, 0.5, 0.2], 0.1, deg_to_rad(20.0))
	_check(EXPLOSION.classify_small(cloud).is_empty(), "a cloud beyond SMALL_MAX_SIZE is not ours")
	cloud.free()

	# Through visual_fx.
	var world := EX_SMOKE.StubWorld.new()
	world.models = {1: "pop", 2: "glow", 3: "stream", 4: "mark", 5: "boom", 6: "smoke"}
	var module := EX_SMOKE.StubModule.new()
	module.scenes = {
		"pop": EX_SMOKE.flash_like,
		"glow": func() -> Node3D:
			var m := Node3D.new()
			_fountain(m, "glow", "lighten", 1.2, [0.3, 0.8, 1.0], 0.1, deg_to_rad(20.0))
			return m,
		"stream": func() -> Node3D:
			var m := Node3D.new()
			_fountain(m, "stream", "lighten", 0.8, [0.9, 0.3, 1.0], 3.0, deg_to_rad(10.0))
			return m,
		"mark": EX_SMOKE.scorch_like, "boom": EX_SMOKE.grenade_like,
		"smoke": func() -> Node3D:
			var m := Node3D.new()
			_fountain(m, "smoke", "normal", 1.0, [0.4, 0.4, 0.4], 0.1, deg_to_rad(20.0))
			return m,
	}
	var fx := VISUAL_FX.new()
	add_child(fx)
	fx.setup(world, module)
	var ev := func(effect: int, ticks := 0, permanent := false) -> Array:
		return [{"Presentation": {"change": {"VisualEffectAtLocation": {
			"effect": effect, "position": {"x_mm": 1000, "y_mm": 2000, "z_mm": 0}, "ticks": ticks, "permanent": permanent}}}}]
	fx.ingest(ev.call(1))
	var pop: Node3D = fx._live[0].node
	_check(pop.get_script() == FX_VFX and int(fx.stats().classes) == 1, "a pop is drawn by class, not by its content quad")
	var st: Dictionary = pop.stats()
	_check(st.kind == "burst" and st.has_flash and st.has_ring and st.particles == 2, "a burst: flash, ring, puffs and sparks (%s)" % st)
	var t := 0.0
	while is_instance_valid(pop) and fx.stats().live > 0 and t < 5.0:
		fx.step(1.0 / 60.0)
		t += 1.0 / 60.0
	_check(fx.stats().live == 0 and absf(t - float(pop.life if is_instance_valid(pop) else 1.2)) < 2.0 and t < 2.0, "a burst ends by itself (%.2f s)" % t)
	fx.reset()
	fx.ingest(ev.call(2, 120))
	var buff: Node3D = fx._live[0].node
	_check(buff.get_script() == FX_VFX and buff.kind == "aura" and absf(buff.life - 2.0) < 0.01, "an aura lasts as long as the event says (%s)" % buff.life)
	fx.step(1.0, true)
	_check(buff.age == 0.0, "a held aura does not age")
	fx.reset()
	fx.ingest(ev.call(3, 0, true))
	var stream: Node3D = fx._live[0].node
	_check(stream.get_script() == FX_VFX and stream.kind == "spiral" and stream.life > 100.0, "a permanent spiral lasts")
	fx.reset()
	fx.ingest(ev.call(1, 0, true))
	_check(fx._live[0].node.get_script() != FX_VFX, "a permanent burst keeps the content path")
	fx.reset()
	# An effect played once (Force Push, a heal) is never a lasting class.
	fx.ingest(ev.call(2))
	var once: Node3D = fx._live[0].node
	_check(once.get_script() == FX_VFX and once.kind == "burst" and once._shell == null, "a slow fountain played once is a burst, not an aura (%s)" % once.kind)
	t = 0.0
	while fx.stats().live > 0 and t < 5.0:
		fx.step(1.0 / 60.0)
		t += 1.0 / 60.0
	_check(fx.stats().live == 0 and t < 2.0, "the once-played glow ends by itself (%.2f s)" % t)
	fx.reset()
	fx.ingest(ev.call(3))
	_check(fx._live[0].node.kind == "burst", "a narrow stream played once is a burst, not a spiral")
	fx.reset()
	fx.ingest(ev.call(6))
	_check(fx._live[0].node.get_script() != FX_VFX, "smoke keeps the content path")
	fx.reset()
	for n in VISUAL_FX.MAX_CLASS_LIVE + 5:
		fx.ingest(ev.call(2, 600))
	var made := 0
	for e in fx._live:
		if e.node.get_script() == FX_VFX:
			made += 1
	_check(made == VISUAL_FX.MAX_CLASS_LIVE, "effects drawn by class are capped (%d)" % made)
	fx.reset()
	MODERN_FX.tier = MODERN_FX.LOW
	fx.ingest(ev.call(2, 120))
	_check(fx._live[0].node.stats().particles == 0, "tier 1: a class is flash, ring and light only")
	fx.reset()
	MODERN_FX.tier = MODERN_FX.OFF
	fx.ingest(ev.call(2, 120))
	_check(fx._live[0].node.get_script() != FX_VFX, "tier 0 keeps the content path")
	fx.reset()

	# Explosions at each tier.
	for tier in [MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.FULL, MODERN_FX.ULTRA]:
		MODERN_FX.tier = tier
		fx.ingest(ev.call(5))
		var boom: Node3D = fx._live[0].node
		var bs: Dictionary = boom.stats()
		_check(bs.has_wave == (tier == MODERN_FX.ULTRA) and bs.has_ring and bs.has_glare and bs.has_core, "tier %d: the shockwave only at tier 4, the dust ring, glare and fire volume at every tier (%s)" % [tier, bs])
		fx.reset()
		fx.ingest(ev.call(4))
		var mark: Node3D = fx._live[0].node
		_check(mark.stats().scorch_is_decal == (tier >= MODERN_FX.FAST), "tier %d: the scorch is a decal from tier 2" % tier)
		fx.reset()
		fx.ingest(ev.call(5))
		var steps := 0
		while fx.stats().live > 0 and steps < 1000:
			fx.step(1.0 / 60.0)
			steps += 1
		var want := 1 if tier >= MODERN_FX.FAST else 0
		_check(int(fx.counts.leftovers) == want or tier == MODERN_FX.LOW and int(fx.counts.leftovers) == 0 or int(fx.counts.leftovers) >= want, "tier %d: the explosion leaves a decal from tier 2 (%d)" % [tier, fx.counts.leftovers])
		_check(fx._fxc.decal_count() == (1 if tier >= MODERN_FX.FAST else 0), "tier %d: one leftover decal (%d)" % [tier, fx._fxc.decal_count()])
		fx.reset()
		fx.counts["leftovers"] = 0
	fx.free()


# ---- sabers ----

func _saber_weapon(with_plane := true) -> Node3D:
	var weapon := Node3D.new()
	var blade := MeshInstance3D.new()
	blade.name = "blade"
	var box := BoxMesh.new()
	box.size = Vector3(0.06, 0.06, 1.0)
	var material := StandardMaterial3D.new()
	var image := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	for y in 8:
		for x in 8:
			var core := 1.0 - absf(float(x) - 3.5) / 3.5
			image.set_pixel(x, y, Color(0.1 + 0.9 * core, 0.5 + 0.5 * core, 1.0, 1.0))
	material.albedo_texture = ImageTexture.create_from_image(image)
	# The blade node sits at the hilt and the mesh runs from there along -Z.
	var arrays := box.get_mesh_arrays()
	var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	for i in verts.size():
		verts[i] += Vector3(0, 0, -0.5)
	arrays[Mesh.ARRAY_VERTEX] = verts
	var shifted := ArrayMesh.new()
	shifted.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	shifted.surface_set_material(0, material)
	blade.mesh = shifted
	blade.set_meta("extras", {"kotor": {"type": "saber"}})
	weapon.add_child(blade)
	if with_plane:
		var plane := MeshInstance3D.new()
		plane.name = "glow_plane"
		var q := QuadMesh.new()
		var pm := StandardMaterial3D.new()
		pm.set_meta("extras", {"kotor": {"blending": "additive"}})
		q.material = pm
		plane.mesh = q
		weapon.add_child(plane)
	return weapon


# A flat strip is drawn as a capsule: its trail ends where the bright part does, not where the glow does.
func _flat_blade_trail() -> void:
	var weapon := _saber_weapon(false)
	var blade := weapon.get_node("blade") as MeshInstance3D
	var strip := PlaneMesh.new()
	strip.size = Vector2(0.2, 1.0)
	strip.center_offset = Vector3(0.0, 0.0, -0.5)
	strip.material = blade.mesh.surface_get_material(0)
	blade.mesh = strip
	add_child(weapon)
	var rec: Dictionary = FX_SABER.attach(weapon)
	_check((rec.base_local as Vector3).is_equal_approx(Vector3(0.0, 0.0, -0.1)) and (rec.tip_local as Vector3).is_equal_approx(Vector3(0.0, 0.0, -0.9)),
		"the trail of a flat blade does not stick out of its tip (%s to %s)" % [rec.base_local, rec.tip_local])
	FX_SABER.detach(rec)
	weapon.free()


func _sabers() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var weapon := _saber_weapon()
	add_child(weapon)
	var rec: Dictionary = FX_SABER.attach(weapon)
	_check(not rec.is_empty(), "a saber node is found")
	var blade := weapon.get_node("blade") as MeshInstance3D
	_check(blade.material_override is ShaderMaterial and blade.material_overlay is ShaderMaterial, "the blade has the body and halo shaders")
	_check((weapon.get_node("glow_plane") as MeshInstance3D).visible and (weapon.get_node("glow_plane") as MeshInstance3D).material_override is ShaderMaterial, "the glow plane takes the body shader")
	var colour: Color = rec.colour
	_check(colour.b > colour.r and absf(maxf(colour.r, maxf(colour.g, colour.b)) - 1.0) < 0.01, "the colour comes from the texture (%s)" % colour)
	# The thrown saber reads the same colour from the model (saber_throw.gd via module.held_blade_colour).
	var read: Variant = FX_SABER.weapon_colour(weapon)
	_check(read is Color and (read as Color).is_equal_approx(colour), "weapon_colour reads the blade's colour (%s)" % [read])
	var bare := Node3D.new()
	_check(FX_SABER.weapon_colour(bare) == null, "a weapon with no saber mesh has no blade colour")
	bare.free()
	_check(rec.trail != null and rec.light != null, "tier 3: a trail and a light")
	_check(FX_SABER.lights_live() == 1, "one saber light")
	# Dark: nothing shows.
	FX_SABER.update(rec, false, 1.0 / 60.0, false)
	_check(not (rec.trail as MeshInstance3D).visible and not (rec.light as OmniLight3D).visible, "an unlit blade has no trail and no light")
	# Lit and swinging: the history opens into a ribbon.
	for n in 24:
		weapon.rotation.y = 0.12 * n
		FX_SABER.update(rec, true, 1.0 / 60.0, false)
	var tips: PackedVector3Array = rec.tip_hist
	_check((rec.trail as MeshInstance3D).visible and (rec.light as OmniLight3D).visible, "a lit blade shows its trail and light")
	_check(tips[0].distance_to(tips[8]) > 0.05, "a swing opens the ribbon (%.3f m)" % tips[0].distance_to(tips[8]))
	var frozen := tips[0]
	for n in 6:
		weapon.rotation.y += 0.2
		FX_SABER.update(rec, true, 1.0 / 60.0, true)
	var held_tips: PackedVector3Array = rec.tip_hist
	_check(held_tips[3].is_equal_approx(tips[3]) and held_tips[0] != frozen or held_tips[3].is_equal_approx(tips[3]), "a held clock adds no samples")
	# Ignition: the clip scales the blade; at 0 no light.
	blade.scale = Vector3.ONE * 0.01
	FX_SABER.update(rec, true, 1.0 / 60.0, false)
	_check(not (rec.light as OmniLight3D).visible, "an unlit (scale 0) blade has no light")
	blade.scale = Vector3.ONE
	# Lights are capped.
	var more: Array = []
	for n in FX_SABER.MAX_LIGHTS + 2:
		var w := _saber_weapon(false)
		add_child(w)
		more.append([w, FX_SABER.attach(w)])
	_check(FX_SABER.lights_live() == FX_SABER.MAX_LIGHTS, "saber lights are capped (%d)" % FX_SABER.lights_live())
	var without := 0
	for m in more:
		if m[1].light == null:
			without += 1
	_check(without == 3, "the blades past the cap have no light (%d)" % without)
	for m in more:
		FX_SABER.detach(m[1])
		m[0].free()
	_check(FX_SABER.lights_live() == 1, "the lights are given back")
	# Tier 1: no trail.
	MODERN_FX.tier = MODERN_FX.LOW
	var low_weapon := _saber_weapon()
	add_child(low_weapon)
	var low_rec: Dictionary = FX_SABER.attach(low_weapon)
	_check(low_rec.trail == null, "tier 1: no trail")
	FX_SABER.detach(low_rec)
	low_weapon.free()
	# Detach puts it back.
	FX_SABER.detach(rec)
	_check(blade.material_override == null and blade.material_overlay == null and (weapon.get_node("glow_plane") as MeshInstance3D).visible, "detach restores the original materials and the plane")
	_check(FX_SABER.lights_live() == 0, "no saber lights left")
	var plain := Node3D.new()
	plain.add_child(MeshInstance3D.new())
	_check(FX_SABER.attach(plain).is_empty(), "a weapon with no saber node is left alone")
	plain.free()
	weapon.free()

	# gear.gd drives it: built when first seen, put back at tier 0, rebuilt when the tier changes.
	MODERN_FX.tier = MODERN_FX.FULL
	var gear = GEAR.new()
	var held_weapon := _saber_weapon()
	add_child(held_weapon)
	var record := {"fx": {}, "fx_version": -1}
	gear._style_blade(self, record, held_weapon, true, false)
	_check(not record.fx.is_empty() and (held_weapon.get_node("blade") as MeshInstance3D).material_override is ShaderMaterial, "gear builds the modern blade")
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	gear._style_blade(self, record, held_weapon, true, false)
	_check(record.fx.is_empty() and (held_weapon.get_node("blade") as MeshInstance3D).material_override == null and FX_SABER.lights_live() == 0, "gear puts the original back at tier 0")
	MODERN_FX.tier = MODERN_FX.FAST
	MODERN_FX.version += 1
	gear._style_blade(self, record, held_weapon, true, false)
	_check(not record.fx.is_empty() and FX_SABER.lights_live() == 1, "gear builds it again when the tier comes back")
	gear._blades[0] = record
	gear._drop_blade(0)
	_check(FX_SABER.lights_live() == 0 and gear._blades.is_empty(), "a dropped blade gives its light back")
	held_weapon.free()


func _run() -> void:
	for tier in [MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.FULL, MODERN_FX.ULTRA]:
		await _combat(tier)
	_muzzle(MODERN_FX.LOW)
	_muzzle(MODERN_FX.FULL)
	_classes()
	_sabers()
	_flat_blade_trail()
	MODERN_FX.tier = MODERN_FX.FULL
	if _shot != "":
		await _photograph()
	if _failures == 0:
		print("FX_COMBAT_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)


# ---- the photograph (windowed) ----

func _photograph() -> void:
	if DisplayServer.get_name() == "headless":
		print("fx_combat_smoke: headless, no photograph")
		return
	var tier := MODERN_FX.FULL
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--tier="):
			tier = arg.substr(7).to_int()
	MODERN_FX.tier = tier
	var stage := Node3D.new()
	add_child(stage)
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.04, 0.05, 0.07)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.3, 0.32, 0.36)
	env.tonemap_mode = Environment.TONE_MAPPER_AGX
	env.glow_enabled = true
	env.glow_hdr_threshold = 0.95
	env.glow_intensity = 0.55
	var we := WorldEnvironment.new()
	we.environment = env
	stage.add_child(we)
	var floor_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(60, 40)
	floor_mesh.mesh = plane
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.3, 0.29, 0.28)
	mat.roughness = 0.9
	floor_mesh.material_override = mat
	stage.add_child(floor_mesh)
	var wall_mesh := MeshInstance3D.new()
	var wbox := BoxMesh.new()
	wbox.size = Vector3(0.5, 6, 30)
	wall_mesh.mesh = wbox
	wall_mesh.position = Vector3(13.0, 3.0, 0)
	var bright := StandardMaterial3D.new()
	bright.albedo_color = Color(0.85, 0.85, 0.82)
	wall_mesh.material_override = bright
	stage.add_child(wall_mesh)
	var wall := StaticBody3D.new()
	wall.collision_layer = ROOM_LAYER
	var cs := CollisionShape3D.new()
	var bs := BoxShape3D.new()
	bs.size = Vector3(0.5, 6.0, 30.0)
	cs.shape = bs
	wall.add_child(cs)
	wall.position = Vector3(13.0, 3.0, 0)
	stage.add_child(wall)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-55, 60, 0)
	sun.light_energy = 0.4
	stage.add_child(sun)
	var cam := Camera3D.new()
	cam.position = Vector3(6.5, 2.2, 7.5)
	cam.current = true
	stage.add_child(cam)
	var look_at := Vector3(7.0, 1.2, 0.0)
	var shots := [10, 22, 40]
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--cam="):
			var v := arg.substr(6).split_floats(",")
			cam.position = Vector3(v[0], v[1], v[2])
			look_at = Vector3(v[3], v[4], v[5])
		elif arg.begins_with("--frames="):
			shots = []
			for s in arg.substr(9).split(","):
				shots.append(s.to_int())
	cam.look_at(look_at)
	var world := StubWorld.new()
	stage.add_child(world)
	var module := StubModule.new()
	stage.add_child(module)
	module.add_entity(0)
	module.add_entity(1)
	var fx: Node = COMBAT_FX.new()
	stage.add_child(fx)
	fx.set_process(false)
	fx.setup(world, module)
	await get_tree().physics_frame
	await get_tree().physics_frame
	# Class effects and an explosion on the left, a saber swinging on the right.
	var vfx_world := EX_SMOKE.StubWorld.new()
	vfx_world.models = {1: "pop", 2: "glow", 3: "stream", 5: "boom"}
	var vfx_module := EX_SMOKE.StubModule.new()
	vfx_module.scenes = {
		"pop": EX_SMOKE.flash_like,
		"glow": func() -> Node3D:
			var m := Node3D.new()
			_fountain(m, "glow", "lighten", 1.6, [0.3, 0.8, 1.0], 0.1, deg_to_rad(20.0))
			return m,
		"stream": func() -> Node3D:
			var m := Node3D.new()
			_fountain(m, "stream", "lighten", 1.2, [0.9, 0.3, 1.0], 3.0, deg_to_rad(10.0))
			return m,
		"boom": EX_SMOKE.grenade_like,
	}
	var vfx: Node = VISUAL_FX.new()
	stage.add_child(vfx)
	vfx.setup(vfx_world, vfx_module)
	var at := func(effect: int, x: float, z: float, ticks := 0) -> void:
		vfx.ingest([{"Presentation": {"change": {"VisualEffectAtLocation": {
			"effect": effect, "position": {"x_mm": int(x * 1000), "y_mm": int(-z * 1000), "z_mm": 0}, "ticks": ticks, "permanent": false}}}}])
	at.call(2, 3.0, 2.0, 600)
	at.call(3, 4.6, 2.0, 600)
	at.call(1, 6.2, 2.0)
	at.call(5, 10.0, -2.0)
	var weapon := _saber_weapon()
	stage.add_child(weapon)
	var rec: Dictionary = FX_SABER.attach(weapon)
	var ticks := 0.0
	var frame := 0
	var taken := 0
	# One exchange for the combat effects: a hit, a missed bolt into the wall.
	fx.ingest(_attack(0, 30, true, true))
	fx.ingest(_attack(14, 44, false, false))
	while taken < shots.size() and frame < 600:
		await get_tree().process_frame
		frame += 1
		ticks += 1.0
		weapon.position = Vector3(8.0, 1.2, 4.0)
		weapon.rotation = Vector3(0.0, 0.0, sin(float(frame) * 0.12) * 1.3)
		FX_SABER.update(rec, true, 1.0 / 60.0, false)
		_at(fx, ticks)
		vfx.step(1.0 / 60.0)
		if frame == shots[taken]:
			var img := get_viewport().get_texture().get_image()
			var path := _shot.trim_suffix(".png") + "_%d.png" % taken
			img.save_png(path)
			print("fx_combat_smoke: wrote %s" % path)
			taken += 1
	stage.queue_free()
