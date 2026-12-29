# SPDX-License-Identifier: GPL-3.0-or-later
#
# The modern drawing of lightsaber blades (graphics programme, group B).
# Presentation only: scripts/gear.gd decides when a blade is lit
# (the core says whether the wielder is in combat) and plays the powerup and powerdown clips;
# this changes how a held blade looks at tier 1 and above of scripts/modern_fx.gd.
#
#   Body     the converter's `saber` mesh nodes, and the additive glow strips a blade model also
#            carries, get one shader in place of the additive material: the blade's own texture
#            added as the original does, and only its near-white part goes white-hot with an HDR
#            boost (shaders/fx_combat_saber_core.gdshader). The strips are flat, all in one plane,
#            and the original engine turns them to the camera; each is drawn as a capsule of light
#            round its centre line (`_face_camera`), so the width and colour are the original's
#            side on and the blade is a round glow end on (drawn fixed, a blade pointing at the
#            camera showed a star). Earlier,
#            the glow planes used to be hidden and the shoulders whitened, which left
#            the blade pale and, seen from the side of a plane, thinner than the original.
#   Halo     a faint material overlay on the `saber` meshes, the soft outer glow.
#   Trail    a swept ribbon between the blade's base and tip over the last ~0.13 s, a fixed
#            strip mesh placed by its shader from two small arrays that the script shifts about
#            90 times a second per lit blade (shaders/fx_combat_saber_trail.gdshader). It has no
#            area while the blade is still. Tier 2 and up.
#   Light    one soft unshadowed OmniLight3D in the blade's colour, at most MAX_LIGHTS blades at
#            a time, its energy following the blade's ignition (the clip's scale).
#
# The colour is read from the blade's own texture (its most saturated bright texel), never from
# a name. A weapon with no `saber` mesh node (a dummy blade, a model that failed) is left as it
# is. `attach` returns {} then. `detach` puts the original materials back
# (the tier went to 0).
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CORE := preload("res://shaders/fx_combat_saber_core.gdshader")
const HALO := preload("res://shaders/fx_combat_saber_halo.gdshader")
const TRAIL := preload("res://shaders/fx_combat_saber_trail.gdshader")

const SAMPLES := 6
const SAMPLE_DT := 1.0 / 90.0
const MAX_LIGHTS := 4
const LIGHT_ENERGY := 0.9
const LIGHT_RANGE := 2.6
const JUMP_M := 3.0                   # a tip that moves this far in one sample teleported: no ribbon
const DEFAULT_COLOUR := Color(0.3, 0.55, 1.0)

static var _lights := 0
static var _trail_mesh: ArrayMesh


## Number of lights given out (the smoke test reads it).
static func lights_live() -> int:
	return _lights


## Takes over the blade of `weapon` (a held weapon model instance). Returns the record `update`
## and `detach` use, or {} when there is no `saber` mesh node.
static func attach(weapon: Node3D) -> Dictionary:
	var blades: Array[MeshInstance3D] = []
	var planes: Array[MeshInstance3D] = []
	for found in weapon.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null:
			continue
		if str(_kotor(mi).get("type", "")) == "saber":
			blades.append(mi)
		elif _is_additive(mi):
			planes.append(mi)
	if blades.is_empty():
		return {}
	var first := blades[0]
	var material := first.mesh.surface_get_material(0) as BaseMaterial3D
	var texture: Texture2D = material.albedo_texture if material != null else null
	var colour := _blade_colour(texture, material)
	var rec := {
		"weapon": weapon, "blades": blades, "planes": planes, "colour": colour, "originals": [],
		"plane_visible": [], "plane_originals": [], "lit": false, "shown": false, "acc": 0.0, "last_tip": Vector3.ZERO,
		"light": null, "trail": null,
		"base_hist": _history(), "tip_hist": _history(),
	}
	for mi in blades:
		(rec.originals as Array).append([mi.material_override, mi.material_overlay])
		mi.material_override = _body_material(texture, colour)
		_face_camera(mi)
		mi.material_overlay = _halo_material(texture, colour)
	for mi in planes:
		(rec.plane_visible as Array).append(mi.visible)
		(rec.plane_originals as Array).append([mi.material_override, mi.material_overlay])
		var pmat := mi.mesh.surface_get_material(0) as BaseMaterial3D
		var ptex: Texture2D = pmat.albedo_texture if pmat != null and pmat.albedo_texture != null else texture
		mi.material_override = _body_material(ptex, colour)
		_face_camera(mi)
	# The blade's axis: its longest side. The base is the end nearest the blade node's origin.
	var box := first.mesh.get_aabb()
	var axis := 0
	for i in 3:
		if box.size[i] > box.size[axis]:
			axis = i
	var a := box.get_center()
	var b := box.get_center()
	a[axis] = box.position[axis]
	b[axis] = box.end[axis]
	rec["base_local"] = a if a.length() <= b.length() else b
	rec["tip_local"] = b if a.length() <= b.length() else a
	# A flat strip is drawn as a capsule, whose bright part ends a half width short of the strip: past
	# it there is only glow, and a trail as long as the strip would stick out of the tip.
	var half: Vector2 = Vector2.ZERO
	var measured: Variant = (first.material_override as ShaderMaterial).get_shader_parameter("strip_half")
	if measured is Vector2:
		half = measured
	var glow := ((rec.tip_local as Vector3) - (rec.base_local as Vector3)).normalized() * minf(half.x, half.y)
	rec["base_local"] = (rec.base_local as Vector3) + glow
	rec["tip_local"] = (rec.tip_local as Vector3) - glow
	rec["mid_local"] = box.get_center()
	if MODERN_FX.at_least(MODERN_FX.FAST):
		rec["trail"] = _make_trail(weapon, colour)
	if _lights < MAX_LIGHTS:
		var light := OmniLight3D.new()
		light.name = "BladeLight"
		light.light_color = colour.lerp(Color(1, 1, 1), 0.1)
		light.omni_range = LIGHT_RANGE
		light.omni_attenuation = 1.5
		light.light_specular = 0.0
		light.shadow_enabled = false
		light.light_energy = 0.0
		light.visible = false
		weapon.add_child(light)
		rec["light"] = light
		_lights += 1
	return rec


## The blade colour of `weapon` read from its first `saber` mesh as `attach` reads it, or null for a
## weapon with no saber mesh (not a lightsaber). For a weapon `attach` never saw (tier 0).
static func weapon_colour(weapon: Node3D) -> Variant:
	if weapon == null or not is_instance_valid(weapon):
		return null
	for found in weapon.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh != null and str(_kotor(mi).get("type", "")) == "saber":
			var material := mi.mesh.surface_get_material(0) as BaseMaterial3D
			return _blade_colour(material.albedo_texture if material != null else null, material)
	return null


## Puts the original materials and glow planes back and frees the trail and the light.
static func detach(rec: Dictionary) -> void:
	if rec.is_empty():
		return
	var blades: Array = rec.blades
	for n in blades.size():
		var mi: MeshInstance3D = blades[n]
		if is_instance_valid(mi):
			mi.material_override = rec.originals[n][0]
			mi.material_overlay = rec.originals[n][1]
	var planes: Array = rec.planes
	for n in planes.size():
		if is_instance_valid(planes[n]):
			(planes[n] as MeshInstance3D).visible = rec.plane_visible[n]
			(planes[n] as MeshInstance3D).material_override = rec.plane_originals[n][0]
			(planes[n] as MeshInstance3D).material_overlay = rec.plane_originals[n][1]
	for key in ["trail", "light"]:
		var node: Variant = rec.get(key)
		if is_instance_valid(node) and node is Node:
			(node as Node).queue_free()
	if rec.get("light") != null:
		_lights = maxi(_lights - 1, 0)
	rec["light"] = null
	rec["trail"] = null


## A weapon that went away without `detach` (its entity was freed): gives its light back.
static func forget(rec: Dictionary) -> void:
	if not rec.is_empty() and rec.get("light") != null:
		_lights = maxi(_lights - 1, 0)
		rec["light"] = null


## One frame: `lit` is the wielder's state, `dt` the frame's seconds, `held` the game clock hold.
static func update(rec: Dictionary, lit: bool, dt: float, held: bool) -> void:
	if rec.is_empty():
		return
	var blade: MeshInstance3D = rec.blades[0]
	if not is_instance_valid(blade):
		return
	# The ignition: the clip scales the blade between 0 and 1.
	var ignition := clampf(maxf(blade.scale.x, maxf(blade.scale.y, blade.scale.z)), 0.0, 1.0)
	var on := lit and ignition > 0.05 and blade.is_inside_tree() and blade.is_visible_in_tree()
	var light: Variant = rec.get("light")
	if is_instance_valid(light) and light is OmniLight3D:
		var l := light as OmniLight3D
		l.visible = on
		if on:
			l.light_energy = LIGHT_ENERGY * ignition
			l.position = (rec.weapon as Node3D).to_local(blade.global_transform * (rec.mid_local as Vector3))
	var trail: Variant = rec.get("trail")
	if not (trail is MeshInstance3D) or not is_instance_valid(trail):
		return
	var t := trail as MeshInstance3D
	if not on or ignition < 0.6:
		t.visible = false
		rec["shown"] = false
		return
	var base_w: Vector3 = blade.global_transform * (rec.base_local as Vector3)
	var tip_w: Vector3 = blade.global_transform * (rec.tip_local as Vector3)
	var material := t.material_override as ShaderMaterial
	var base_hist: PackedVector3Array = rec.base_hist
	var tip_hist: PackedVector3Array = rec.tip_hist
	if not bool(rec.shown) or tip_w.distance_to(rec.last_tip) > JUMP_M:
		# Just lit, or jumped: no history to sweep.
		for i in SAMPLES:
			base_hist[i] = base_w
			tip_hist[i] = tip_w
		rec["acc"] = 0.0
		rec["shown"] = true
	elif not held:
		rec["acc"] = float(rec.acc) + dt
		if float(rec.acc) >= SAMPLE_DT:
			rec["acc"] = fmod(float(rec.acc), SAMPLE_DT)
			for i in range(SAMPLES - 1, 0, -1):
				base_hist[i] = base_hist[i - 1]
				tip_hist[i] = tip_hist[i - 1]
			base_hist[0] = base_w
			tip_hist[0] = tip_w
		else:
			# Between samples the newest follows the blade, so the ribbon meets it.
			base_hist[0] = base_w
			tip_hist[0] = tip_w
	rec["last_tip"] = tip_w
	rec["base_hist"] = base_hist
	rec["tip_hist"] = tip_hist
	material.set_shader_parameter("base_hist", base_hist)
	material.set_shader_parameter("tip_hist", tip_hist)
	t.visible = true


# ---- parts ----

static func _make_trail(weapon: Node3D, colour: Color) -> MeshInstance3D:
	var t := MeshInstance3D.new()
	t.name = "BladeTrail"
	t.mesh = _trail_strip()
	var m := ShaderMaterial.new()
	m.shader = TRAIL
	m.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	m.set_shader_parameter("samples", SAMPLES)
	t.material_override = m
	t.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	t.top_level = true
	t.custom_aabb = AABB(Vector3(-1000, -1000, -1000), Vector3(2000, 2000, 2000))
	t.visible = false
	weapon.add_child(t)
	t.global_transform = Transform3D.IDENTITY
	return t


# The fixed strip: SAMPLES columns by two rows; the shader places the vertices.
static func _trail_strip() -> ArrayMesh:
	if _trail_mesh != null:
		return _trail_mesh
	var verts := PackedVector3Array()
	var uvs := PackedVector2Array()
	var indices := PackedInt32Array()
	for i in SAMPLES:
		var u := float(i) / float(SAMPLES - 1)
		verts.append(Vector3.ZERO)
		uvs.append(Vector2(u, 0.0))
		verts.append(Vector3.ZERO)
		uvs.append(Vector2(u, 1.0))
	for i in SAMPLES - 1:
		var a := i * 2
		indices.append_array(PackedInt32Array([a, a + 1, a + 2, a + 1, a + 3, a + 2]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	_trail_mesh = mesh
	return mesh


static func _body_material(texture: Texture2D, colour: Color) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = CORE
	m.set_shader_parameter("use_tex", texture != null)
	if texture != null:
		m.set_shader_parameter("blade_tex", texture)
	m.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	return m


# A flat strip (no thickness: the original's blade strips, which the original engine turns to face
# the camera) is drawn as a capsule of light round its centre line (fx_combat_saber_core.gdshader):
# its box gives the length (the longest side) and the width, and its UVs the texture's across line
# (the UV component that follows the width; its middle is the centre line). A mesh with thickness,
# or one whose UVs do not follow its width, is drawn as it is.
static func _face_camera(mi: MeshInstance3D) -> void:
	var m := mi.material_override as ShaderMaterial
	var size := mi.mesh.get_aabb().size
	var order := [0, 1, 2]
	order.sort_custom(func(a: int, b: int) -> bool: return size[a] > size[b])
	if size[order[1]] <= 0.0 or size[order[2]] > size[order[1]] * 0.05:
		return
	var axis := Vector3.ZERO
	axis[order[0]] = 1.0
	var width := Vector3.ZERO
	width[order[1]] = 1.0
	m.set_shader_parameter("strip_centre", mi.mesh.get_aabb().get_center())
	m.set_shader_parameter("strip_axis", axis)
	m.set_shader_parameter("strip_width", width)
	var across := _across_line(mi.mesh, mi.mesh.get_aabb().get_center(), axis, width, Vector2(size[order[0]], size[order[1]]) * 0.5)
	if across.is_empty():
		return
	m.set_shader_parameter("across_mid", across[0])
	m.set_shader_parameter("across_edge", across[1])
	m.set_shader_parameter("strip_half", Vector2(size[order[0]], size[order[1]]) * 0.5)
	# The capsule turns out of the strip's flat box: keep the mesh from being culled while it shows.
	mi.extra_cull_margin = maxf(mi.extra_cull_margin, size[order[1]])


# The texture's across line of a strip: [the UV at the centre line, the UV step from there to the
# edge]. Measured on the strip's middle half: the mean UV of its vertices on the centre line and of
# those on one edge (the original's strips map a round glow texture on a slanted line, centre to
# edge, so its glow is narrower than the texture's straight row). Without such vertices, the UV
# component that follows the width most closely (the other held at its middle); [] when neither does.
static func _across_line(mesh: Mesh, centre: Vector3, axis: Vector3, width: Vector3, half: Vector2) -> Array:
	var arrays := mesh.surface_get_arrays(0)
	var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var uvs: Variant = arrays[Mesh.ARRAY_TEX_UV]
	if not (uvs is PackedVector2Array) or (uvs as PackedVector2Array).size() != verts.size() or verts.is_empty():
		return []
	var mid_sum := Vector2.ZERO
	var mid_n := 0
	var edge_sum := Vector2.ZERO
	var edge_n := 0
	for i in verts.size():
		var p := verts[i] - centre
		if absf(p.dot(axis)) > half.x * 0.5:
			continue
		var w := p.dot(width) / half.y
		if absf(w) < 0.1:
			mid_sum += (uvs as PackedVector2Array)[i]
			mid_n += 1
		elif w > 0.9:
			edge_sum += (uvs as PackedVector2Array)[i]
			edge_n += 1
	if mid_n > 0 and edge_n > 0:
		return [mid_sum / mid_n, edge_sum / edge_n - mid_sum / mid_n]
	var best := -1
	var best_corr := 0.5
	var lo := Vector2(INF, INF)
	var hi := Vector2(-INF, -INF)
	for uv in uvs as PackedVector2Array:
		lo = lo.min(uv)
		hi = hi.max(uv)
	for c in 2:
		var mu := 0.0
		var mw := 0.0
		for i in verts.size():
			mu += (uvs as PackedVector2Array)[i][c]
			mw += (verts[i] - centre).dot(width)
		mu /= verts.size()
		mw /= verts.size()
		var cov := 0.0
		var su := 0.0
		var sw := 0.0
		for i in verts.size():
			var du: float = (uvs as PackedVector2Array)[i][c] - mu
			var dw := (verts[i] - centre).dot(width) - mw
			cov += du * dw
			su += du * du
			sw += dw * dw
		var corr := absf(cov) / sqrt(maxf(su * sw, 1e-12))
		if corr > best_corr:
			best_corr = corr
			best = c
	if best < 0:
		return []
	var mid := (lo + hi) * 0.5
	var edge := Vector2.ZERO
	edge[best] = (hi[best] - lo[best]) * 0.5
	return [mid, edge]


static func _halo_material(texture: Texture2D, colour: Color) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = HALO
	m.set_shader_parameter("use_tex", texture != null)
	if texture != null:
		m.set_shader_parameter("blade_tex", texture)
	m.set_shader_parameter("tint", Color(colour.r, colour.g, colour.b, 1.0))
	return m


## The blade's colour: the most saturated bright texel of its texture (sampled on a grid),
## brightest channel scaled to 1; the material's colour or a blue when there is none.
static func _blade_colour(texture: Texture2D, material: BaseMaterial3D) -> Color:
	if texture != null:
		var image := texture.get_image()
		if image != null and not image.is_empty():
			if image.is_compressed():
				image.decompress()
			var best := -1.0
			var pick := Color(0, 0, 0)
			var step_x := maxi(image.get_width() / 8, 1)
			var step_y := maxi(image.get_height() / 8, 1)
			for y in range(0, image.get_height(), step_y):
				for x in range(0, image.get_width(), step_x):
					var c := image.get_pixel(x, y)
					var hi := maxf(c.r, maxf(c.g, c.b))
					var lo := minf(c.r, minf(c.g, c.b))
					var score := (hi - lo) * 0.7 + hi * 0.3
					if hi > 0.1 and score > best:
						best = score
						pick = c
			if best >= 0.0:
				var m := maxf(pick.r, maxf(pick.g, pick.b))
				return Color(pick.r / m, pick.g / m, pick.b / m)
	if material != null:
		var a := material.albedo_color
		var m2 := maxf(a.r, maxf(a.g, a.b))
		if m2 > 0.1 and minf(a.r, minf(a.g, a.b)) < 0.9:
			return Color(a.r / m2, a.g / m2, a.b / m2)
	return DEFAULT_COLOUR


static func _kotor(node: Node) -> Dictionary:
	if not node.has_meta("extras"):
		return {}
	var extras: Variant = node.get_meta("extras", null)
	if not (extras is Dictionary):
		return {}
	var kotor: Variant = extras.get("kotor", null)
	return kotor if kotor is Dictionary else {}


# Whether the mesh is an additive glow (the converter marks it, material_fixups.gd).
static func _is_additive(mi: MeshInstance3D) -> bool:
	for s in mi.mesh.get_surface_count():
		var material := mi.mesh.surface_get_material(s)
		if material == null:
			continue
		var extras: Variant = material.get_meta("extras", null)
		if extras is Dictionary:
			var kotor: Variant = extras.get("kotor", null)
			if kotor is Dictionary and kotor.get("blending", "") == "additive":
				return true
	return false


# The shader's two arrays hold 16 positions; SAMPLES of them are used.
static func _history() -> PackedVector3Array:
	var h := PackedVector3Array()
	h.resize(16)
	return h


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_trail_mesh = null
