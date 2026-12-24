# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the lightning bolt (scripts/fx_lightning.gd and fx_lightning_bolt.gd):
# synthetic emitter dictionaries only, no game content. Checks: make returns a MeshInstance3D
# named Lightning sharing one material; the settings read back; zero width or zero alpha gives
# null; the bolt runs from the origin to the emitter's reference child (else a default length);
# the mesh is built, jagged, and changes between restrikes; forks and the light appear from the
# tiers that promise them; drive hides and shows; tier 0 hides; concurrent bolts are capped; the
# shader is a spatial shader and frames render with no error printed.
# Prints FX_PARTICLES_LIGHTNING_SMOKE_OK.
extends Node

const LIGHTNING := preload("res://scripts/fx_lightning.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_particles_lightning_smoke FAIL: %s" % what)


func _verts(node: MeshInstance3D) -> int:
	if node.mesh == null or node.mesh.get_surface_count() == 0:
		return 0
	return node.mesh.surface_get_array_len(0)


func _points(node: MeshInstance3D) -> PackedVector3Array:
	if node.mesh == null or node.mesh.get_surface_count() == 0:
		return PackedVector3Array()
	return node.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]


func _controllers(width: float, alpha: float, zigzag: float = 25.0, radius: float = 0.4) -> Dictionary:
	return {
		"lightningsubdiv": [2.0], "lightningzigzag": [zigzag], "lightningradius": [radius],
		"lightningscale": [0.3], "lightningdelay": [0.05], "sizestart": [width], "sizemid": [width],
		"sizeend": [width], "alphastart": [alpha], "alphamid": [alpha], "alphaend": [alpha],
		"colormid": [0.2, 0.4, 1.0],
	}


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _run() -> void:
	var e := {"update": "lightning", "blend": "lighten", "render": "linked", "branch_count": 3}
	var a: MeshInstance3D = LIGHTNING.make(e, _controllers(0.1, 1.0), 7)
	var b: MeshInstance3D = LIGHTNING.make(e, _controllers(0.2, 0.5), 8)
	_check(a != null and b != null, "make returns nodes")
	if a == null or b == null:
		get_tree().quit(1)
		return
	_check(a.name == "Lightning", "named Lightning")
	_check(a.material_override == b.material_override and a.material_override != null, "one material")
	_check(a.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "no shadow")
	var tint: Color = b.get_instance_shader_parameter("tint")
	_check(absf(tint.a - 0.5) < 0.001 and absf(tint.b - 1.0) < 0.001, "tint uniform")
	_check(absf(a.radius - 0.4) < 0.001 and a.zigzag == 25 and a.branch_cap == 3, "data read back")
	_check(absf(a.delay - 0.05) < 0.001 and absf(a.halo_width - 0.15) < 0.001, "delay and width read back")
	var flat := _controllers(0.0, 1.0)
	flat["lightningscale"] = [0.0]
	_check(LIGHTNING.make(e, flat, 1) == null, "zero width is null")
	_check(LIGHTNING.make(e, _controllers(0.1, 0.0), 1) == null, "zero alpha is null")

	var shader: Shader = (a.material_override as ShaderMaterial).shader
	_check(shader != null and shader.get_mode() == Shader.MODE_SPATIAL, "shader is spatial")

	var camera := Camera3D.new()
	add_child(camera)
	camera.position = Vector3(0, 0.5, 6.0)
	camera.current = true

	# a: reference child 4 m along +Z; b: none (default length along +Y).
	var holder := Node3D.new()
	add_child(holder)
	var ref := Node3D.new()
	ref.position = Vector3(0, 0, 4)
	ref.set_meta("extras", {"kotor": {"type": "reference", "reference": {"model": "x"}}})
	holder.add_child(ref)
	LIGHTNING.apply_tier(a, 3)
	holder.add_child(a)
	add_child(b)
	LIGHTNING.apply_tier(b, 3)
	await _frames(4)
	_check(a.target().is_equal_approx(Vector3(0, 0, 4)), "target is the reference child")
	_check(b.target().is_equal_approx(Vector3(0, 1.6, 0)) or b.target().y > 0.9, "default length along +Y")
	var pts := _points(a)
	_check(pts.size() > 0, "mesh built")
	if pts.size() > 0:
		_check(pts[0].is_zero_approx(), "starts at the origin")
		# One quad per segment: the vertex 4 per segment holds its start, CUSTOM0 its end.
		var c0: PackedFloat32Array = a.mesh.surface_get_arrays(0)[Mesh.ARRAY_CUSTOM0]
		var last := 4 * 31
		_check(pts.size() >= 4 * 32 and Vector3(c0[last * 4], c0[last * 4 + 1], c0[last * 4 + 2]).is_equal_approx(Vector3(0, 0, 4)), "main path ends at the target")
		var off := 0.0
		for i in 32:
			off = maxf(off, Vector2(pts[4 * i].x, pts[4 * i].y).length())
		_check(off > 0.05, "bolt is jagged (%.3f m off the line)" % off)
	var first_light := a.get_node_or_null("BoltLight") as OmniLight3D
	_check(first_light != null and not first_light.shadow_enabled, "tier 3 has a light, no shadow")
	var branchy := _verts(a)
	_check(branchy > 4 * 32 + 4 * 3, "tier 3 draws forks (%d vertices)" % branchy)

	# Restrikes change the shape.
	var before := _points(a)
	var changed := false
	for i in 12:
		await get_tree().create_timer(0.07).timeout
		var now := _points(a)
		if now.size() != before.size() or (now.size() > 16 and not now[16].is_equal_approx(before[16])):
			changed = true
			break
	_check(changed, "the shape changes between restrikes")

	LIGHTNING.apply_tier(a, 1)
	await _frames(12)
	_check(_verts(a) < branchy and _verts(a) > 0, "tier 1 is the main bolt only (%d vertices)" % _verts(a))
	_check(float(a.get_instance_shader_parameter("quality")) == 0.0, "tier 1 cheap")
	LIGHTNING.apply_tier(a, 4)
	_check(float(a.get_instance_shader_parameter("quality")) == 2.0, "tier 4 glow")
	LIGHTNING.apply_tier(a, 3)

	LIGHTNING.drive(a, false, Color.WHITE, 1.0)
	_check(not a.visible, "drive off hides")
	LIGHTNING.drive(a, true, Color(1, 1, 1, 0.5), 2.0)
	_check(a.visible, "drive on shows")
	_check(absf(a.wscale - 2.0) < 0.001, "size scale")
	_check(absf((a.get_instance_shader_parameter("tint") as Color).a - 0.5) < 0.001, "tint multiplies")
	LIGHTNING.apply_tier(a, 0)
	_check(not a.visible, "tier 0 hides")
	LIGHTNING.apply_tier(a, 3)

	# Concurrency cap: far more bolts than the cap, only the cap draws.
	var crowd := []
	for i in 20:
		var n: MeshInstance3D = LIGHTNING.make(e, _controllers(0.1, 1.0), 100 + i)
		LIGHTNING.apply_tier(n, 3)
		add_child(n)
		crowd.append(n)
	await _frames(4)
	var drawn := 0
	for n in crowd:
		if _verts(n) > 0:
			drawn += 1
	_check(drawn <= 12 and drawn > 0, "at most 12 bolts draw (%d)" % drawn)

	if _failures == 0:
		print("FX_PARTICLES_LIGHTNING_SMOKE_OK")
	get_tree().quit(0 if _failures == 0 else 1)
