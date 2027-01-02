# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the grass (scripts/grass.gd, effects-gaps audit D1): synthetic walkmesh
# triangles and a synthetic `area_grass()` dictionary, no game content. Headless Godot cannot judge
# pixels; this tests the data path:
#   - the seed is a fixed function of the area name; faces get different generators
#   - only faces with a grass material, not degenerate, facing up take grass
#   - placement is deterministic, lies inside its triangle, scales with the density and the share,
#     and a lower share keeps a subset of a higher share's tufts
#   - the cap thins evenly (no floor is left bare to fill another), never exceeds the cap and says so
#   - the atlas quarter follows the weights; no weights spread evenly
#   - a tuft takes the light of the floor under it, read once a square, and its chunk shows once it is lit
#   - the tuft mesh and the MultiMesh buffer lay out as Godot reads them
#   - the node builds chunks, follows the effects tier (density, sway), draws nothing and says so
#     when the texture is missing or the area has no grass floor, and clears
# Prints GRASS_SMOKE_OK.
extends Node

const GRASS := preload("res://scripts/grass.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if ok:
		print("grass_smoke ok: ", what)
	else:
		_failures += 1
		printerr("grass_smoke FAIL: ", what)


# Two grass floors of 100 m2 each, a wall, a degenerate face and a floor of another material.
# Faces: 0 floor A (material 3), 1 floor B (3), 2 wall (3), 3 degenerate (3), 4 other floor (5).
func _mesh() -> Dictionary:
	var tris := PackedVector3Array([
		Vector3(0, 0, 0), Vector3(0, 0, 20), Vector3(10, 0, 0),
		Vector3(10, 0, 0), Vector3(0, 0, 20), Vector3(10, 0, 20),
		Vector3(0, 0, 0), Vector3(10, 0, 0), Vector3(0, 5, 0),
		Vector3(1, 0, 1), Vector3(1, 0, 1), Vector3(2, 0, 2),
		Vector3(20, 0, 0), Vector3(20, 0, 10), Vector3(30, 0, 0),
	])
	return {
		"tris": tris,
		"mats": PackedInt32Array([3, 3, 3, 3, 5]),
		"classes": PackedInt32Array([0, 0, 1, 2, 0]),
	}


func _grass_dict() -> Dictionary:
	return {
		"tex_name": "syn_grass", "density": 2.0, "quad_size": 0.4,
		"ambient": Color(0.25, 0.5, 0.125), "diffuse": Color(0.0625, 0.125, 0.25), "emissive": Color(0, 0, 0),
		"probabilities": PackedFloat32Array([1.0, 0.0, 0.0, 0.0]), "materials": PackedInt32Array([3]),
	}


func _atlas() -> ImageTexture:
	var img := Image.create(8, 8, true, Image.FORMAT_RGBA8)
	img.fill(Color(0.2, 0.6, 0.2, 1.0))
	return ImageTexture.create_from_image(img)


func _inside(p: Vector3, a: Vector3, b: Vector3, c: Vector3) -> bool:
	var n := (b - a).cross(c - a)
	if absf((p - a).dot(n.normalized())) > 1e-3:
		return false
	var s0 := (b - a).cross(p - a).dot(n)
	var s1 := (c - b).cross(p - b).dot(n)
	var s2 := (a - c).cross(p - c).dot(n)
	return s0 >= -1e-3 and s1 >= -1e-3 and s2 >= -1e-3


func _run() -> void:
	var m := _mesh()
	var tris: PackedVector3Array = m.tris
	var mats: PackedInt32Array = m.mats
	var classes: PackedInt32Array = m.classes
	var weights := PackedFloat32Array([1.0, 0.0, 0.0, 0.0])

	# Seeds.
	_check(GRASS.seed_for("tar_m02aa") == GRASS.seed_for("tar_m02aa"), "the seed repeats")
	_check(GRASS.seed_for("tar_m02aa") != GRASS.seed_for("tar_m03aa"), "another area, another seed")
	_check(GRASS.seed_for("") == 2166136261, "FNV-1a of nothing is its offset basis")
	_check(GRASS.seed_for("a") == 0xE40C292C, "FNV-1a of one letter is the published value")
	_check(GRASS.face_seed(7, 0) != GRASS.face_seed(7, 1), "faces get their own generators")

	# Which faces.
	var faces := GRASS.grass_faces(tris, mats, classes, PackedInt32Array([3]))
	_check(faces == PackedInt32Array([0, 1]), "only the two grass floors take grass (%s)" % str(faces))
	_check(GRASS.grass_faces(tris, mats, classes, PackedInt32Array()).is_empty(), "no grass material, no faces")
	_check(GRASS.grass_faces(tris, mats, classes, PackedInt32Array([5])) == PackedInt32Array([4]), "the flag selects the material, not the code")

	# Placement.
	var a := GRASS.place(tris, faces, 2.0, weights, "syn_area", 1.0, 100000)
	var b := GRASS.place(tris, faces, 2.0, weights, "syn_area", 1.0, 100000)
	_check(a.positions == b.positions and a.quarters == b.quarters and a.yaws == b.yaws, "the same area gives the same tufts")
	var other := GRASS.place(tris, faces, 2.0, weights, "other_area", 1.0, 100000)
	_check(other.positions != a.positions, "another area gives other tufts")
	_check(absf(float(a.area) - 200.0) < 0.01, "the floor is 200 m2 (%f)" % float(a.area))
	# 0.25 * 2.0 * 200 = 100 tufts expected.
	_check(a.wanted == 100 and absi(int(a.placed) - 100) <= 2 and not a.capped, "density 2.0 on 200 m2 wants 100 tufts (placed %d)" % int(a.placed))
	var half := GRASS.place(tris, faces, 2.0, weights, "syn_area", 0.5, 100000)
	_check(absi(int(half.placed) - 50) <= 2, "half the share, half the tufts (%d)" % int(half.placed))
	var all_in := true
	for p in a.positions:
		if not (_inside(p, tris[0], tris[1], tris[2]) or _inside(p, tris[3], tris[4], tris[5])):
			all_in = false
	_check(all_in, "every tuft lies on a grass floor")
	# Prefix property: every tuft of the lower share is among the higher share's.
	var big := GRASS.place(tris, faces, 8.0, weights, "syn_area", 1.0, 100000)
	var small := GRASS.place(tris, faces, 8.0, weights, "syn_area", 0.5, 100000)
	var keep := {}
	for p in big.positions:
		keep[p] = true
	var subset := true
	for p in small.positions:
		if not keep.has(p):
			subset = false
	_check(subset and small.placed < big.placed, "a lower share keeps a subset of the tufts (%d of %d)" % [int(small.placed), int(big.placed)])
	_check(GRASS.place(tris, faces, 0.0, weights, "x", 1.0, 100).placed == 0, "density 0 plants nothing")

	# The cap.
	var capped := GRASS.place(tris, faces, 8.0, weights, "syn_area", 1.0, 120)
	_check(capped.capped and int(capped.placed) <= 120 and capped.wanted == 400, "the cap holds and is reported (%d of %d)" % [int(capped.placed), int(capped.wanted)])
	var in_a := 0
	var in_b := 0
	for p in capped.positions:
		if _inside(p, tris[0], tris[1], tris[2]):
			in_a += 1
		else:
			in_b += 1
	_check(in_a > 30 and in_b > 30, "the cap thins both floors alike (%d, %d)" % [in_a, in_b])

	# Quarters.
	var only_ul := true
	for q in a.quarters:
		if q != 0:
			only_ul = false
	_check(only_ul, "weights 1,0,0,0 draw only the upper left quarter")
	_check(GRASS.pick_quarter(PackedFloat32Array([0.0, 1.0, 0.0, 0.0]), 0.5) == 1, "weights 0,1,0,0 draw the upper right")
	_check(GRASS.pick_quarter(PackedFloat32Array([0.0, 0.0, 0.0, 1.0]), 0.0) == 3, "weights 0,0,0,1 draw the lower right")
	_check(GRASS.pick_quarter(PackedFloat32Array([1.0, 1.0, 1.0, 1.0]), 0.6) == 2, "equal weights split evenly")
	_check(GRASS.pick_quarter(PackedFloat32Array(), 0.9) == 3, "no weights spread evenly")
	var counts := [0, 0, 0, 0]
	var spread := GRASS.place(tris, faces, 40.0, PackedFloat32Array([1.0, 1.0, 2.0, 0.0]), "syn_area", 1.0, 100000)
	for q in spread.quarters:
		counts[q] += 1
	_check(counts[3] == 0 and counts[2] > counts[0] and counts[2] > counts[1] and counts[0] > 0 and counts[1] > 0, "weights 1,1,2,0 are followed (%s)" % str(counts))

	# Chunks.
	_check(GRASS.chunk_of(Vector3(0.1, 3.0, 0.1)) == Vector2i(0, 0), "chunk of the origin")
	_check(GRASS.chunk_of(Vector3(-0.1, 0.0, 16.1)) == Vector2i(-1, 1), "chunk of a negative x")

	# Mesh and buffer.
	var mesh := GRASS.tuft_mesh(3, 3)
	var arrays := mesh.surface_get_arrays(0)
	var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var index: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	_check(verts.size() == 3 * 4 * 2 and index.size() == 3 * 3 * 6, "3 planes of 3 divisions: %d vertices, %d indices" % [verts.size(), index.size()])
	var top := 0.0
	var low := 1.0
	for v in verts:
		top = maxf(top, v.y)
		low = minf(low, v.y)
	_check(is_equal_approx(top, 1.0) and is_equal_approx(low, 0.0), "a tuft is one unit high from its root")
	var uvs: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV]
	var uv_ok := true
	for i in verts.size():
		if not is_equal_approx(uvs[i].y, 1.0 - verts[i].y):
			uv_ok = false
	_check(uv_ok, "UV.y is 1 at the root and 0 at the top")
	var one := {
		"positions": PackedVector3Array([Vector3(1, 2, 3)]), "quarters": PackedInt32Array([2]),
		"yaws": PackedFloat32Array([PI * 0.5]), "sizes": PackedFloat32Array([1.5]), "phases": PackedFloat32Array([0.25]),
	}
	var buf := GRASS.chunk_buffer(PackedInt32Array([0]), one, 0.4)
	# Godot reads 12 floats of transform rows (basis rows with the origin last), then the colour and the custom data.
	_check(buf.size() == 20, "20 floats per tuft")
	var t := Transform3D(Basis(Vector3(buf[0], buf[4], buf[8]), Vector3(buf[1], buf[5], buf[9]), Vector3(buf[2], buf[6], buf[10])), Vector3(buf[3], buf[7], buf[11]))
	_check(t.origin.is_equal_approx(Vector3(1, 2, 3)), "the instance sits at its point")
	_check((t.basis * Vector3(0, 1, 0)).is_equal_approx(Vector3(0, 0.6, 0)), "the tuft is quad size x size tall (%s)" % str(t.basis * Vector3(0, 1, 0)))
	_check((t.basis * Vector3(1, 0, 0)).is_equal_approx(Basis(Vector3.UP, PI * 0.5) * Vector3(0.6, 0, 0)), "the yaw turns it about the vertical")
	_check(buf[12] == 1.0 and buf[13] == 1.0 and buf[14] == 1.0 and buf[15] == 1.0, "a tuft's colour is white until its floor's light is read")
	_check(is_equal_approx(buf[16], 2.0) and is_equal_approx(buf[17], 0.25), "the custom data holds the quarter and the phase")

	# Sway.
	_check(GRASS.sway_for(0, 0) == 0.0, "classic tier does not sway")
	_check(GRASS.sway_for(0, 2) > 0.0 and GRASS.sway_for(3, 2) > GRASS.sway_for(1, 2), "more wind, more sway")
	_check(GRASS.sway_for(1000, 4) <= GRASS.SWAY_MAX, "the sway is bounded")

	await _node_checks(tris, mats, classes)
	await _light_checks(tris, mats, classes)

	if _failures == 0:
		print("GRASS_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("grass_smoke: %d checks failed" % _failures)
		get_tree().quit(1)


# Floor light that is told by place: 0.5 grey west of x = 5, none north of z = 10, and what the grass asked for.
class FloorLight:
	extends Node
	var asked := 0
	var following: Array = []

	func floor_light(at: Vector3) -> Variant:
		asked += 1
		if at.z > 10.0:
			return null
		return Color(0.5, 0.5, 0.5) if at.x < 5.0 else Color(0.1, 0.1, 0.1)

	func follow_mode(m: ShaderMaterial) -> void:
		following.append(m)

	func unfollow_mode(m: ShaderMaterial) -> void:
		following.erase(m)


# A tuft takes the light of the floor under it, a chunk shows once it is lit.
func _light_checks(tris: PackedVector3Array, mats: PackedInt32Array, classes: PackedInt32Array) -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	var light := FloorLight.new()
	add_child(light)
	var grass := GRASS.new()
	grass.setup(null, null, Callable(), light)
	grass.atlas_override = _atlas()
	add_child(grass)
	var g := _grass_dict()
	g["density"] = 40.0
	var n := grass.set_source(g, tris, mats, classes, 0, "syn_area")
	var chunks := grass.get_node("GrassChunks").get_children()
	_check(chunks.all(func(c: Node) -> bool: return not (c as Node3D).visible), "no chunk shows before its light is read")
	_check(light.following.size() == 1, "the material follows the lighting mode")
	for i in 30:
		await get_tree().physics_frame
		await get_tree().process_frame
	_check(chunks.all(func(c: Node) -> bool: return (c as Node3D).visible), "every chunk is lit and shown")
	_check(light.asked > 0 and light.asked < n, "the floor is asked once a square, not once a tuft (%d for %d)" % [light.asked, n])
	# (Headless Godot keeps no multimesh, so the light is asked for again and not read from the chunk.)
	var tufts := GRASS.place(tris, GRASS.grass_faces(tris, mats, classes, g["materials"]), 40.0, g["probabilities"], "syn_area", GRASS.TIER_DENSITY[3], 100000)
	var idx := PackedInt32Array(range(n))
	var lights := grass.floor_lights(idx)
	var right := lights.size() == n and int(tufts.placed) == n
	var black := 0
	for i in lights.size():
		var at: Vector3 = tufts.positions[i]
		black += int(lights[i].r <= 0.0)
		var cell := GRASS.light_cell(at)
		if cell.z < 10 and absf(lights[i].r - (0.5 if cell.x < 5 else 0.1)) > 0.01:
			right = false
	_check(right, "a tuft has the light of the floor under it")
	_check(black == 0, "a tuft over a floor with no lightmap is not black (%d)" % black)
	grass.clear()
	_check(light.following.is_empty(), "clearing lets go of the material")
	# An area that gives its grass a colour: no floor is asked, and the shader gets the colour.
	light.asked = 0
	g["emissive"] = Color(0.25, 0.34, 0.21)
	grass.set_source(g, tris, mats, classes, 0, "syn_area")
	var own := grass.get_node("GrassChunks").get_children()
	_check(own.all(func(c: Node) -> bool: return (c as Node3D).visible) and light.asked == 0, "grass with a colour of its own shows at once")
	var coloured := (own[0] as MultiMeshInstance3D).material_override as ShaderMaterial
	_check((coloured.get_shader_parameter("own_colour") as Vector3).is_equal_approx(Vector3(0.25, 0.34, 0.21)), "and its colour reaches the shader")
	grass.clear()
	grass.queue_free()
	light.queue_free()


func _node_checks(tris: PackedVector3Array, mats: PackedInt32Array, classes: PackedInt32Array) -> void:
	var camera := Camera3D.new()
	add_child(camera)
	var grass := GRASS.new()
	grass.setup(null, camera)
	grass.atlas_override = _atlas()
	add_child(grass)
	var g := _grass_dict()
	g["density"] = 8.0
	MODERN_FX.tier = MODERN_FX.FULL
	var n_full := grass.set_source(g, tris, mats, classes, 2, "syn_area")
	_check(n_full > 0 and grass.stats.placed == n_full, "tier 3 builds the tufts (%d)" % n_full)
	_check(grass.stats.chunks >= 2 and grass.get_node("GrassChunks").get_child_count() == grass.stats.chunks, "the floor is split into chunks (%d)" % int(grass.stats.chunks))
	var in_chunks := 0
	for k in grass.get_node("GrassChunks").get_children():
		in_chunks += (k as MultiMeshInstance3D).multimesh.instance_count
	_check(in_chunks == n_full, "every placed tuft is in a chunk (%d of %d)" % [in_chunks, n_full])
	var inst := grass.get_node("GrassChunks").get_child(0) as MultiMeshInstance3D
	var mat := inst.material_override as ShaderMaterial
	_check(mat != null and is_equal_approx(float(mat.get_shader_parameter("sway_amount")), GRASS.sway_for(2, 3)), "the wind power sets the sway")
	_check(mat != null and mat.get_shader_parameter("atlas") != null, "the atlas reaches the shader")
	_check(inst.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "grass casts no shadow")
	_check(grass.text().begins_with("grass (tier 3)"), "the text names the tier (%s)" % grass.text())
	# The draw distance follows the tier: the shader's fade and the chunk's range agree with the table.
	var fade3 := GRASS.fade_for(3)
	_check(mat != null and is_equal_approx(float(mat.get_shader_parameter("fade_start")), fade3.x)
			and is_equal_approx(float(mat.get_shader_parameter("fade_end")), fade3.y), "the tier's fade reaches the shader")
	_check(is_equal_approx(inst.visibility_range_end, fade3.y + GRASS.CHUNK * 1.5), "a chunk is drawn to the fade end and a chunk more (%.1f)" % inst.visibility_range_end)
	for t in 5:
		var f := GRASS.fade_for(t)
		_check(f.x > 0.0 and f.y > f.x, "tier %d fades over a real band (%s)" % [t, str(f)])
	_check(GRASS.fade_for(4).y > GRASS.fade_for(3).y and GRASS.fade_for(3).y > GRASS.fade_for(2).y
			and GRASS.fade_for(2).y > GRASS.fade_for(1).y, "a higher effects tier draws grass further")
	_check(GRASS.fade_for(9) == GRASS.fade_for(4) and GRASS.fade_for(-1) == GRASS.fade_for(0), "a tier off the table is clamped")
	# The tier follows the effects level: ultra plants more, low fewer, classic is the content's density.
	MODERN_FX.tier = MODERN_FX.ULTRA
	MODERN_FX.version += 1
	var n_ultra := grass.set_source(g, tris, mats, classes, 2, "syn_area")
	MODERN_FX.tier = MODERN_FX.LOW
	MODERN_FX.version += 1
	var n_low := grass.set_source(g, tris, mats, classes, 2, "syn_area")
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var n_off := grass.set_source(g, tris, mats, classes, 2, "syn_area")
	_check(n_ultra > n_full and n_full > n_off and n_off > n_low, "density follows the tier (%d %d %d %d)" % [n_ultra, n_full, n_off, n_low])
	var off_mat := (grass.get_node("GrassChunks").get_child(0) as MultiMeshInstance3D).material_override as ShaderMaterial
	_check(float(off_mat.get_shader_parameter("sway_amount")) == 0.0, "no sway at the classic tier")
	# A live tier change rebuilds by itself.
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	grass._process(0.016)
	_check(grass.stats.tier == MODERN_FX.FULL and grass.stats.placed == n_full, "a tier change rebuilds the grass")
	# The cap is counted.
	var dense := g.duplicate()
	dense["density"] = 2000.0
	var n_cap := grass.set_source(dense, tris, mats, classes, 0, "syn_area")
	_check(grass.stats.capped and n_cap <= int(grass.stats.cap), "a dense area is capped and the stats say so (%d of %d)" % [n_cap, int(grass.stats.wanted)])
	_check("CAPPED" in grass.text(), "the text says it is capped")
	# Nothing to draw, said so.
	_check(grass.set_source({}, tris, mats, classes, 0, "syn_area") == 0 and grass.get_node_or_null("GrassChunks") == null, "an area with no grass draws none")
	var no_floor := g.duplicate()
	no_floor["materials"] = PackedInt32Array([9])
	_check(grass.set_source(no_floor, tris, mats, classes, 0, "syn_area") == 0 and int(grass.stats.faces) == 0, "grass with no floor of its material draws none")
	grass.atlas_override = null
	_check(grass.set_source(g, tris, mats, classes, 0, "syn_area") == 0 and not grass.stats.tex_found, "a missing texture draws none and is reported")
	grass.atlas_override = _atlas()
	grass.enabled = false
	_check(grass.set_source(g, tris, mats, classes, 0, "syn_area") == 0 and grass.text() == "grass: off", "--grass=0 switches it off")
	grass.enabled = true
	grass.set_source(g, tris, mats, classes, 0, "syn_area")
	grass.clear()
	await get_tree().process_frame
	_check(grass.get_node_or_null("GrassChunks") == null and int(grass.stats.placed) == 0, "clear frees the tufts")
	MODERN_FX.tier = MODERN_FX.FULL
	grass.queue_free()
	camera.queue_free()
