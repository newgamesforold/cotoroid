# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of lamp lens flares (audit C9; scripts/lens_flares.gd). Checks that
#   - a light node with flare textures and a flare radius gets a flare node, and nothing else does
#     (no textures, no radius, a node that is not a light);
#   - the closest four flares in range are shown, the others hidden and counted;
#   - a flare fades toward the edge of its radius and is hidden beyond it;
#   - a texture the cache lacks is counted, not drawn and not hidden silently;
#   - every texture of a light is drawn as an element at its authored size (x 0.2 m, at most 10 m, the
#     cap counted) and position, a cache without sizes (converter v17) draws the first at 0.9 m and is
#     counted, lists of different lengths use the shortest and are counted, a size of 0 is left out
#     and counted, colour shifts that are not zero are counted as unused;
#   - the lights themselves are not touched.
# The occlusion test itself is in shaders/fx_lens_flare.gdshader and needs a renderer: not run here.
# Prints LENS_FLARES_OK.
extends Node

const FLARES := preload("res://scripts/lens_flares.gd")

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("lens_flares FAIL: %s" % what)


func _light(root: Node3D, name: String, at: Vector3, spec: Dictionary) -> Node3D:
	var n := Node3D.new()
	n.name = name
	n.position = at
	n.set_meta("extras", {"kotor": {"type": "light", "light": spec}})
	root.add_child(n)
	return n


func _flare_of(light: Node3D) -> Node3D:
	return light.get_node_or_null("LensFlare") as Node3D


func _ready() -> void:
	var png := ProjectSettings.globalize_path("user://lens_flares_smoke.png")
	var image := Image.create_empty(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(1, 1, 1, 1))
	image.save_png(png)
	var root := Node3D.new()
	add_child(root)
	var lit := {"flare_textures": ["fx_flare01"], "flare_radius": 50.0, "color": [1.0, 0.5, 0.25]}
	var near := _light(root, "near", Vector3(0, 0, -5), lit)
	var rings := _light(root, "rings", Vector3(2, 0, -7), {
		"flare_textures": ["fx_flare01", "fx_lensring", "fx_flare03"], "flare_radius": 50.0,
		"flare_sizes": [10.0, 5.0, 2.0], "flare_positions": [1.0, 0.7, 0.4],
		"flare_color_shifts": [[0.0, 0.0, 0.0], [0.2, 0.1, 0.0], [0.0, 0.0, 0.0]]})
	var plain := _light(root, "plain", Vector3(3, 0, -5), {"flare_textures": [], "flare_radius": 0.0, "color": [1.0, 1.0, 1.0]})
	var no_radius := _light(root, "no_radius", Vector3(4, 0, -5), {"flare_textures": ["fx_flare01"], "flare_radius": 0.0})
	var far := _light(root, "far", Vector3(0, 0, -45), {"flare_textures": ["fx_flare01"], "flare_radius": 50.0})
	var not_a_light := Node3D.new()
	not_a_light.set_meta("extras", {"kotor": {"type": "mesh"}})
	root.add_child(not_a_light)
	var made: int = FLARES.attach(root)
	_check(made == 3, "flares for the three lights that name textures and a radius (%d)" % made)
	_check(_flare_of(plain) == null and _flare_of(no_radius) == null and not_a_light.get_child_count() == 0, "none for a light with no textures, no radius, or a mesh")
	_check(near.get_child_count() == 1 and not (near.get_child(0) as Node3D).visible, "a flare starts hidden, its light's only child")

	var camera := Camera3D.new()
	add_child(camera)
	var manager: Node = FLARES.new()
	add_child(manager)
	var seen: Array = []
	manager.setup(camera, func(resref: String) -> String:
		seen.append(resref)
		return png if resref != "fx_flare02" else "")

	# ---- in range: shown, tinted by the light, faded by distance ----
	manager.update()
	_check(_flare_of(near).visible and _flare_of(rings).visible and _flare_of(far).visible, "the flares in range are shown")
	var mat := (_flare_of(near).get_node("Quad") as MeshInstance3D).material_override as ShaderMaterial
	_check(mat != null and mat.get_shader_parameter("flare_tex") != null, "with the first texture")
	var tint: Color = mat.get_shader_parameter("tint")
	_check(is_equal_approx(tint.r, 1.0) and is_equal_approx(tint.g, 0.5), "tinted by the light's colour (%s)" % tint)
	_check(is_equal_approx(float(mat.get_shader_parameter("strength")), 1.0), "full strength well inside the radius")
	var far_mat := (_flare_of(far).get_node("Quad") as MeshInstance3D).material_override as ShaderMaterial
	var fade := float(far_mat.get_shader_parameter("strength"))
	_check(fade > 0.0 and fade < 1.0, "a flare near the edge of its radius is faded (%f)" % fade)
	_check(manager.stats.legacy_cache == 2, "a cache without sizes: counted for each light (%d)" % manager.stats.legacy_cache)
	_check(is_equal_approx(float(mat.get_shader_parameter("size_m")), 0.9) and is_equal_approx(float(mat.get_shader_parameter("pos_t")), 1.0), "and drawn at 0.9 m, at the lamp")
	_check(rings.get_node("LensFlare").get_child_count() == 3, "one quad per authored texture (%d)" % rings.get_node("LensFlare").get_child_count())
	var sizes: Array = []
	var spots: Array = []
	for q in rings.get_node("LensFlare").get_children():
		var m := (q as MeshInstance3D).material_override as ShaderMaterial
		sizes.append(snappedf(float(m.get_shader_parameter("size_m")), 0.001))
		spots.append(snappedf(float(m.get_shader_parameter("pos_t")), 0.001))
	var same := func(a: Array, b: Array) -> bool:
		return a.size() == b.size() and range(a.size()).all(func(i: int) -> bool: return is_equal_approx(float(a[i]), float(b[i])))
	_check(same.call(sizes, [2.0, 1.0, 0.4]) and same.call(spots, [1.0, 0.7, 0.4]), "each at its authored size x 0.2 and position (%s, %s)" % [sizes, spots])
	_check(manager.stats.shifts_unused == 1, "a colour shift that is not zero is counted, unused (%d)" % manager.stats.shifts_unused)
	_check(seen.count("fx_flare01") == 1, "a texture is resolved once")

	# ---- beyond the radius: hidden ----
	camera.global_position = Vector3(0, 0, 40)
	manager.update()
	_check(not _flare_of(far).visible, "beyond its radius a flare is hidden")
	_check(_flare_of(near).visible, "while another still in range stays")
	camera.global_position = Vector3(0, 0, 200)
	manager.update()
	_check(not _flare_of(near).visible and manager.stats.shown == 0, "all hidden when none is in range")

	# ---- more than four: the closest four ----
	var crowd := Node3D.new()
	add_child(crowd)
	var lamps: Array = []
	for i in 6:
		lamps.append(_light(crowd, "lamp%d" % i, Vector3(float(i), 0, -2), {"flare_textures": ["fx_flare01"], "flare_radius": 100.0}))
	FLARES.attach(crowd)
	camera.global_position = Vector3(0, 0, 0)
	root.visible = false
	manager.update()
	var shown := lamps.filter(func(l: Node3D) -> bool: return _flare_of(l).visible)
	_check(shown.size() == 4, "no more than four at once (%d)" % shown.size())
	_check(_flare_of(lamps[0]).visible and _flare_of(lamps[3]).visible and not _flare_of(lamps[5]).visible, "the closest ones")
	_check(manager.stats.over_cap == 2 and manager.stats.in_range == 6, "and what the cap turned away is counted (%s)" % manager.stats)
	_check(not _flare_of(near).visible, "a flare under a hidden node is not shown")

	# ---- a texture the cache lacks ----
	root.visible = true
	crowd.visible = false
	camera.global_position = Vector3(2, 0, -6.0)
	var odd := _light(root, "odd", Vector3(2, 1, -6), {"flare_textures": ["fx_flare02"], "flare_radius": 20.0})
	FLARES.attach(root)
	manager.update()
	_check(not _flare_of(odd).visible and manager.stats.missing_texture == 1, "a texture the cache lacks: hidden and counted (%d)" % manager.stats.missing_texture)
	manager.update()
	_check(manager.stats.missing_texture == 1, "counted once, not every frame")

	# ---- the cap, lists of different lengths and a size of 0 ----
	root.visible = false
	crowd.visible = false
	var aux := Node3D.new()
	add_child(aux)
	camera.global_position = Vector3.ZERO
	var big := _light(aux, "big", Vector3(-2, 0, -7), {"flare_textures": ["fx_flare01"], "flare_radius": 50.0, "flare_sizes": [150.0], "flare_positions": [1.0]})
	var uneven := _light(aux, "uneven", Vector3(-3, 0, -7), {"flare_textures": ["fx_flare01", "fx_lensring"], "flare_radius": 50.0, "flare_sizes": [10.0], "flare_positions": [1.0, 0.5]})
	var zero := _light(aux, "zero", Vector3(-4, 0, -7), {"flare_textures": ["fx_flare01", "fx_lensring"], "flare_radius": 50.0, "flare_sizes": [0.0, 4.0], "flare_positions": [1.0, 0.6]})
	FLARES.attach(aux)
	manager.update()
	var big_mat := (_flare_of(big).get_node("Quad") as MeshInstance3D).material_override as ShaderMaterial
	_check(is_equal_approx(float(big_mat.get_shader_parameter("size_m")), 10.0) and manager.stats.size_capped == 1, "a size of 150 is held to 10 m and counted (%d)" % manager.stats.size_capped)
	_check(_flare_of(uneven).get_child_count() == 1 and manager.stats.list_mismatch == 1, "lists of different lengths: the shortest, counted (%d)" % manager.stats.list_mismatch)
	_check(_flare_of(zero).get_child_count() == 1 and manager.stats.no_size == 1, "a size of 0 is left out, counted (%d)" % manager.stats.no_size)

	if _failures == 0:
		print("LENS_FLARES_OK: flares attach to lights with textures, four at a time, faded, missing textures counted")
		get_tree().quit(0)
	else:
		get_tree().quit(1)
