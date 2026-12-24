# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the redesigned energy shield (scripts/fx_redesign/fx_hex_shield.gd, the shield
# path of scripts/visual_fx.gd) and the redesigned field ripple (scripts/fx_field_ripple.gd), on a
# stub world with synthetic names and rows (no content). Checks: tier 0 builds no hex
# shield; a modern tier builds one for a ForceShield effect announced by an EffectApplied event, for a
# payload that says so and for a row of the energy-shield name family, never for a plain visual;
# what it soaks picks the tint and density; a Damaged event ripples it where the attacker is (only
# a type it soaks); at most four ripples live; the effect's end collapses it before it is freed;
# a held clock freezes it; tier 1 makes no sparks, tier 2 does; the shader's uniforms exist; with a
# body it wraps the body (twins, the body's frame for hits) instead of drawing the sphere; and the
# field ripple's redesigned life, width and sparks. Prints FX_HEX_SHIELD_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const HEX := preload("res://scripts/fx_redesign/fx_hex_shield.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_hex_shield.gdshader")
const RIPPLE := preload("res://scripts/fx_field_ripple.gd")

const ENERGY := 8176
const ALL := 8183
const BLASTER := 4096
const BLUDGEON := 1
const DT := 1.0 / 60.0

var _failures := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-4, 0, 3)}
	var sizes := {1: 3, 2: 3, 3: 5}

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions[i]

	var kept: Array = []

	func kept_visuals() -> Array:
		return kept

	func entity_size_category(i: int) -> int:
		return int(sizes.get(i, 3))

	func visual_effect_name(effect: int) -> String:
		return "VFX_DUR_SHIELD_SYNTHETIC" if effect == 77 else ("VFX_SYNTHETIC_POP" if effect == 78 else "")

	func visual_effect_phases(_effect: int, _size: int) -> Dictionary:
		return {"impact": [], "duration": [], "cessation": [], "lasting": false, "prog": []}

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_hex_shield_smoke FAIL: %s" % what)


func _make() -> Array:
	var w := StubWorld.new()
	add_child(w)
	var v := VISUAL_FX.new()
	add_child(v)
	v.setup(w, null)
	return [w, v]


func _shields(v: Node) -> Array:
	var out := []
	for e in v._live:
		if is_instance_valid(e.node) and e.node.get_script() == HEX:
			out.append(e.node)
	return out


func _applied(id: int, mask: int, permanent: bool) -> Dictionary:
	return {"EffectApplied": {"tick": 1, "target": {"index": 1, "generation": 0}, "effect": id, "kind": "ForceShield", "values": [3, mask, 50],
		"creator": null, "spell": -1, "duration": "Permanent" if permanent else "Temporary", "expires": null}}


func _visual(entity: int, effect: int, kept: Variant, extra := {}) -> Dictionary:
	var p := {"effect": effect, "ticks": 600, "permanent": false, "entity": {"index": entity, "generation": 0}}
	if kept != null:
		p["kept"] = kept
	p.merge(extra, true)
	return {"Presentation": {"change": {"VisualEffectOnObject": p}}}


func _damaged(target: int, source: int, bits: int, tick := 5) -> Dictionary:
	return {"Damaged": {"tick": tick, "target": {"index": target, "generation": 0}, "source": {"index": source, "generation": 0} if source > 0 else null,
		"cause": "Effect", "amount": 8, "damage_type": bits, "applied": 0, "prevented": null, "hit_points": 20}}


func _tint(s: Node) -> Color:
	return s._mat.get_shader_parameter("tint")


func _run() -> void:
	MODERN_FX.tier = 3
	_check(SHADER.get_code().contains("uniform vec4 hit3") and SHADER.get_code().contains("uniform float collapse") and SHADER.get_code().contains("uniform float scan_on"), "the shader declares its hit, collapse and scan uniforms")

	# Tier 0 (the original's look): nothing is built.
	MODERN_FX.tier = MODERN_FX.OFF
	var made := _make()
	var v: Node = made[1]
	v.ingest([_applied(9, ENERGY, false), _visual(1, 50, 9)])
	_check(_shields(v).is_empty(), "tier 0 builds no hex shield")
	_check(int(v.counts.hex_shields) == 0 and int(v.counts.designed_replaced) == 0, "and counts none")
	v.queue_free()
	made[0].queue_free()

	MODERN_FX.tier = 3
	_check(MODERN_FX.redesign(), "tier 3 draws the redesign")
	made = _make()
	var w: Node = made[0]
	v = made[1]
	# An announced energy-only ForceShield, then its visual (kept id 9).
	v.ingest([_visual(1, 50, 9), _applied(9, ENERGY, false)])
	var list := _shields(v)
	_check(list.size() == 1, "an announced ForceShield draws one hex shield (any event order)")
	var s: Node = list[0]
	_check(_tint(s).is_equal_approx(HEX.PALETTE.TECH_SHIELD), "an energy-only shield is tech_shield cyan")
	_check(not bool(s.spec.dense), "and not dense")
	_check(is_equal_approx(float(s.stats().radius), 0.85), "a medium holder gets the 0.85 m sphere")
	_check(int(v.counts.hex_shields) == 1 and int(v.counts.designed_replaced) == 1, "counted as built and as replaced")
	_check(s.kind == "aura", "it reads as a lasting aura to the board's stand-in check")
	# Raise.
	_check(float(s.stats().raise) < 1.0, "it starts raising")
	for i in 30:
		v.step(DT)
	_check(float(s.stats().raise) >= 1.0, "and is up after 0.3 s")

	# A hit: ripple towards the attacker (entity 2 is at +x), only for a type it soaks.
	v.ingest([_damaged(1, 2, BLASTER)])
	_check(int(v.counts.hex_hits) == 1 and s.stats().hits_live == 1, "a Damaged event ripples the shield")
	var h: Vector4 = s._mat.get_shader_parameter("hit0")
	_check(h.x > 0.5 and h.w >= 0.0, "the ripple is on the side of the attacker (%s)" % h)
	v.ingest([_damaged(1, 2, BLUDGEON)])
	_check(int(v.counts.hex_hits_unsoaked) == 1 and s.stats().hits_live == 1, "a hit of a type it does not soak draws nothing, and is counted")
	v.ingest([_damaged(2, 1, BLASTER)])
	_check(int(v.counts.hex_hits) == 1, "a creature with no shield draws nothing")
	for i in 5:
		v.ingest([_damaged(1, 2, BLASTER, 10 + i)])
	_check(s.stats().hits_live == 4 and int(HEX.counts.hits_recycled) >= 1, "at most four ripples live; the cap counts the one it recycles (%s)" % s.stats())
	var sparks_t3: int = int(HEX.counts.sparks)
	_check(sparks_t3 > 0, "tier 3 throws sparks off a hit")
	for i in 60:
		v.step(DT)
	_check(s.stats().hits_live == 0, "ripples fall back (0.8 s)")

	# Held clock.
	var t0: float = s._t
	for i in 10:
		v.step(DT, true)
	_check(is_equal_approx(s._t, t0), "a held clock freezes the shield")

	# Tier 1: no sparks.
	MODERN_FX.tier = 1
	var before := int(HEX.counts.sparks)
	v.ingest([_damaged(1, 2, BLASTER, 30)])
	_check(int(HEX.counts.sparks) == before and s.stats().hits_live == 1, "tier 1 ripples without sparks")
	MODERN_FX.tier = 3

	# The end collapses, then frees.
	v.ingest([{"EffectRemoved": {"effect": 9}}])
	v.step(DT)
	_check(float(s.stats().collapse) >= 0.0 and not _shields(v).is_empty(), "the effect's end starts the collapse and keeps the node")
	_check(int(HEX.counts.pops) == 1, "a collapse pop is counted")
	for i in 20:
		v.step(DT)
	_check(float(s.stats().collapse) > 0.15, "the cells drop out over the collapse")
	for i in 60:
		v.step(DT)
	_check(_shields(v).is_empty(), "the shield is freed after the collapse")
	v.ingest([_damaged(1, 2, BLASTER, 99)])
	_check(int(v.counts.hex_hits) == 6 or int(v.counts.hex_hits) >= 5, "a hit on a creature whose shield is gone is not drawn")

	# What it soaks picks the look: everything / permanent is white-cyan and denser.
	v.ingest([_applied(11, ALL, true), _visual(1, 50, 11)])
	var all: Node = _shields(v)[0]
	_check(_tint(all).is_equal_approx(HEX.ALL_DAMAGE_TINT) and bool(all.spec.dense), "a shield that soaks everything is white-cyan and dense")
	_check(float(all._mat.get_shader_parameter("cell_scale")) > 1.0 / HEX.CELL_M + 0.1, "with denser cells")
	# A payload that says so (the board).
	v.ingest([_visual(2, 51, null, {"shield": {"mask": ENERGY, "permanent": false}})])
	_check(_shields(v).size() == 2, "a payload `shield` draws a hex shield")
	# A script's own visual of a shield-named row, with no shield behind it (a ghost): the row's own look.
	v.ingest([_visual(2, 77, 12, {"permanent": true}), _visual(2, 77, null)])
	_check(_shields(v).size() == 2, "a shield-named visual with no force shield behind it is not a hex shield")
	_check(str(v.draw_path_of(77, null, 2, {"kept": 12}).path) != "shield", "and its path says so")
	# A plain visual keeps the content path.
	var spawned_before := int(v.counts.spawned)
	v.ingest([_visual(1, 78, null)])
	_check(_shields(v).size() == 2 and int(v.counts.hex_shields) == 3, "a plain visual is not a shield")
	_check(int(v.counts.spawned) == spawned_before, "and (with no module) draws nothing here")
	# A large holder: the bigger sphere.
	v.ingest([_visual(3, 50, null, {"shield": {"mask": ENERGY, "permanent": false}})])
	var big: Node = _shields(v).back()
	_check(is_equal_approx(float(big.stats().radius), 1.2), "a large holder gets the 1.2 m sphere")
	# The cap on live shields counts what it turns away.
	for i in 12:
		v.ingest([_visual(1, 50, null, {"shield": {"mask": ENERGY, "permanent": false}})])
	_check(_shields(v).size() <= v.MAX_HEX_SHIELDS and int(v.counts.hex_over_cap) > 0, "the live-shield cap holds and counts the refusals")
	v.reset()
	_check(_shields(v).is_empty(), "reset frees every shield")
	# After a restore the snapshot says which kept visual is a force shield's.
	w.kept = [
		{"index": 1, "effect": 50, "kept": 21, "permanent": false, "ticks_left": 300, "shield": {"mask": ENERGY, "permanent": false}},
		{"index": 2, "effect": 77, "kept": 22, "permanent": true, "ticks_left": 0},
	]
	v.resync()
	_check(_shields(v).size() == 1 and int(_shields(v)[0].spec.mask) == ENERGY, "a restored force shield is a hex shield with its mask; a restored shield-named visual is not")
	w.kept = []
	v.reset()

	# Tier 2 sparks and the collapse pop.
	MODERN_FX.tier = 2
	v.ingest([_visual(1, 50, null, {"shield": {"mask": ENERGY, "permanent": false}})])
	var t2: Node = _shields(v)[0]
	var s0 := int(HEX.counts.sparks)
	t2.hit(Vector3(1, 0, 0))
	_check(int(HEX.counts.sparks) > s0, "tier 2 throws sparks off a hit")
	t2.begin_end()
	_check(int(HEX.counts.sparks) > s0 + 6, "and a pop of sparks at the collapse")
	v.reset()
	v.queue_free()
	w.queue_free()

	# Body mode: with a body, the shield wraps it instead of drawing a sphere.
	MODERN_FX.tier = 3
	var body := Node3D.new()
	add_child(body)
	var limb := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(0.4, 1.6, 0.25)
	var am := ArrayMesh.new()
	am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, box.get_mesh_arrays())
	limb.mesh = am
	limb.position = Vector3(0, 0.9, 0)
	body.add_child(limb)
	# A weapon on a hand hook: left out of the wrap.
	var hook := Node3D.new()
	body.add_child(hook)
	var blade := MeshInstance3D.new()
	blade.mesh = am
	var weapon := Node3D.new()
	weapon.add_child(blade)
	hook.add_child(weapon)
	body.rotation.y = PI * 0.5
	var wrapped: Node3D = HEX.new()
	wrapped.top_level = true
	add_child(wrapped)
	wrapped.global_position = Vector3(0, 1.0, 0)
	wrapped.build({"radius": 0.85, "centre_y": 1.0, "body": body, "exclude": [weapon]})
	_check(wrapped.stats().mode == "body" and int(wrapped.stats().twins) == 1, "with a body the shield wraps it: one twin per visible mesh, the held weapon left out (%s)" % wrapped.stats())
	_check(weapon.get_child_count() == 1, "the weapon gets no twin")
	_check(wrapped._mesh == null, "and draws no sphere")
	_check(body.get_child_count() == 3 and body.get_child(2).material_override == wrapped._mat, "the twin sits beside its original with the shield material")
	_check(float(wrapped._mat.get_shader_parameter("body_mode")) == 1.0 and float(wrapped._mat.get_shader_parameter("contact_on")) == 0.0, "the shader runs in body mode without the sphere's contact fade")
	_check(wrapped._mat.shader.code.contains("cull_back") and not wrapped._mat.shader.code.contains("cull_disabled"), "the twins draw front faces only")
	wrapped.advance(DT)
	_check(wrapped.hit(Vector3(1, 0, 0)), "a hit ripples the wrapped shield")
	var bh: Vector4 = wrapped._mat.get_shader_parameter("hit0")
	# The body faces +x after its quarter turn, so a hit from +x is on its front (local +z).
	_check(bh.z > 0.2 and absf(bh.x) < 0.05, "the ripple is in the body's own frame, on the side the hit came from (%s)" % bh)
	_check(wrapped.envelops_point(Vector3(0, 1.1, 0)), "the wrapped shield still envelops the chest (a Force aura hides inside it)")
	limb.visible = false
	wrapped.advance(DT)
	_check(not body.get_child(2).visible, "a twin follows its original's visibility")
	wrapped.queue_free()
	await get_tree().process_frame
	_check(body.get_child_count() == 2, "freeing the shield takes its twins off the body")
	var bare := Node3D.new()
	add_child(bare)
	var fallback: Node3D = HEX.new()
	add_child(fallback)
	fallback.build({"radius": 0.85, "centre_y": 1.0, "body": bare})
	_check(fallback.stats().mode == "sphere", "a body with no meshes falls back to the sphere")
	fallback.queue_free()
	bare.queue_free()
	body.queue_free()

	# Field ripple, 4.4.
	MODERN_FX.tier = 3
	var field := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(2.0, 2.0)
	field.mesh = quad
	field.position = Vector3(0, 1, 0)
	add_child(field)
	RIPPLE.mark(field)
	_check(is_equal_approx(RIPPLE.life(), 1.2), "new: the ripple lives 1.2 s")
	RIPPLE.hit(get_tree(), Vector3(0.2, 1.0, 0.0))
	_check(is_equal_approx(float(field.get_instance_shader_parameter(RIPPLE.WIDTH_UNIFORM)), 0.06), "new: the ring is 0.06 m wide")
	_check(int(RIPPLE.counts.sparks) == 1, "new: a few sparks at the struck point (tier 3)")
	RIPPLE.advance(0.6)
	var aged: Vector4 = field.get_instance_shader_parameter(RIPPLE.A) if field.get_instance_shader_parameter(RIPPLE.A) is Vector4 else Vector4(0, 0, 0, -9)
	var aged_b: Vector4 = field.get_instance_shader_parameter(RIPPLE.B) if field.get_instance_shader_parameter(RIPPLE.B) is Vector4 else Vector4(0, 0, 0, -9)
	_check(is_equal_approx(maxf(aged.w, aged_b.w), 0.8), "new: the shader's 1.6 s timeline plays in 1.2 s (0.6 s -> 0.8)")
	RIPPLE.advance(0.7)
	_check(RIPPLE.live_count() == 0, "new: it ends after 1.2 s")
	MODERN_FX.tier = 1
	var sp := int(RIPPLE.counts.sparks)
	RIPPLE.hit(get_tree(), Vector3(0.2, 1.0, 0.0))
	_check(int(RIPPLE.counts.sparks) == sp, "tier 1: no sparks")
	RIPPLE.reset()
	var inc := FileAccess.get_file_as_string("res://shaders/fx_forcefield.gdshaderinc")
	_check(inc.contains("instance uniform float fx_hit_width = 0.16") and inc.contains("/ fx_hit_width"), "the field look takes its ring width from an instance uniform that defaults to the old 0.16")

	MODERN_FX.tier = 3
	if _failures == 0:
		print("FX_HEX_SHIELD_OK")
	get_tree().quit(1 if _failures > 0 else 0)
