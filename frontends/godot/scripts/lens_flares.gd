# SPDX-License-Identifier: GPL-3.0-or-later
#
# Lens flares of lamps. A model's light node
# can carry flare textures and a flare radius (`extras.kotor.light.flare_textures`, `flare_radius`,
# exported since converter v13 and never drawn) and, since converter v18, the authored `flare_sizes`,
# `flare_positions` and `flare_color_shifts` that go with each texture. In the K1CP profile 59 light
# nodes of 48 of the 2,847 cached models have flare textures; the node's `flare` flag is 0 on every
# light, so the flag is not what decides (reone draws a flare for any light with flare textures,
# `scene/graph.cpp` `updateFlareLights`, and so does this).
#
# The rule, from reone (GPL-3.0; studied for what the data means, no code ported): the
# closest MAX_FLARES lights that have flare textures and are within their flare radius of the
# camera draw their flare as camera-facing pictures tinted by the light's colour, and only where
# the lamp is in the camera's view: occlusion is required, done by testing the lamp's screen
# position against the scene depth (shaders/fx_lens_flare.gdshader), which also fades it at the
# screen edge.
#
# Each texture of a light is one element drawn at its authored size and position:
#   size      the authored number x SIZE_SCALE metres (reone draws the first flare at 0.2 x size
#             metres), at most MAX_SIZE_M (K1CP sizes run 0.2 to 150; the 14 above 100 would be
#             20 to 30 m). A capped size is counted (`size_capped`).
#   position  along the line from the lamp to the centre of the screen: 1 is the lamp (66 of the 80
#             K1CP values), smaller values are ghosts toward the centre (the three 6-flare lamps
#             hold 0.35 to 0.7). The shader places the picture there.
#   colour shift  not used: 34 of 80 are (0,0,0), so they are not a multiplier, and no reference
#             says what they are. Counted (`shifts_unused`), the light's own colour tints the picture.
# A cache older than converter v18 has no sizes: the first texture is drawn alone at 0.9 m, as
# before, and counted (`legacy_cache`).
#
# Provisional (the original's data say nothing about flares): the unit and scale of
# a size (reone's 0.2 per unit; KotOR.js passes the number as pixels instead), the reading of a
# position (1 at the lamp; KotOR.js hands it to three.js, whose own convention is 0 at the lamp),
# the cap, and that colour shifts are not applied. The lights themselves, the lamp ranking and every
# lighting setting are not touched: flares are separate nodes.
extends Node

const SHADER := preload("res://shaders/fx_lens_flare.gdshader")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const GROUP := &"lens_flare"
const MAX_FLARES := 4           # reone's kMaxFlareLights
const FADE_BAND := 0.25         # the outer share of the radius the flare fades over
const LEGACY_SIZE_M := 0.9      # a cache without sizes (converter v17 and older)
const SIZE_SCALE := 0.2         # metres per authored size unit (reone light.cpp)
const MAX_SIZE_M := 10.0

var camera: Camera3D
## Resolves a texture resref to a file path (a world's `effect_texture_path`).
var path_of := Callable()
var stats := {
	"materials": 0, "no_textures": 0, "missing_texture": 0, "shown": 0, "in_range": 0, "over_cap": 0,
	"elements": 0, "size_capped": 0, "no_size": 0, "list_mismatch": 0, "legacy_cache": 0, "shifts_unused": 0,
}

var _textures := {}       # resref -> Texture2D or null
var _warned := {}


## Gives the model `root` a flare node under each of its lights that has flare textures. Returns the
## number made. Static: it runs where a model is built (creature_model.gd), before any manager exists.
static func attach(root: Node3D) -> int:
	var made := 0
	for found in root.find_children("*", "Node3D", true, false):
		var node := found as Node3D
		if node == null or not node.has_meta("extras"):
			continue
		var extras: Variant = node.get_meta("extras", null)
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if not (kotor is Dictionary) or kotor.get("type", "") != "light":
			continue
		var spec: Variant = kotor.get("light", null)
		if not (spec is Dictionary):
			continue
		var textures: Variant = spec.get("flare_textures", null)
		if not (textures is Array) or textures.is_empty():
			continue
		var radius := float(spec.get("flare_radius", 0.0)) if (spec.get("flare_radius", 0) is float or spec.get("flare_radius", 0) is int) else 0.0
		if radius <= 0.0:
			continue
		var parsed := elements_of(spec)
		var flare := Node3D.new()
		flare.name = "LensFlare"
		flare.visible = false
		flare.set_meta("flare", {
			"elements": parsed["elements"], "radius": radius, "colour": _colour_of(spec.get("color", null)),
			"legacy": parsed["legacy"], "mismatch": parsed["mismatch"], "no_size": parsed["no_size"], "shifts": parsed["shifts"],
		})
		for i in parsed["elements"].size():
			var quad := MeshInstance3D.new()
			quad.name = "Quad" if i == 0 else "Quad%d" % i
			var mesh := QuadMesh.new()
			mesh.size = Vector2.ONE
			quad.mesh = mesh
			quad.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			flare.add_child(quad)
		flare.add_to_group(GROUP)
		node.add_child(flare)
		made += 1
	return made


## The elements a light's flare lists make: {"elements": [{"texture", "size_m", "position", "capped"}],
## "legacy": no sizes in the cache (the first texture alone, 0.9 m), "mismatch": the lists differ in
## length (the shortest wins), "no_size": elements left out for a size that is not above 0, "shifts":
## colour shifts that are not zero (not applied)}.
static func elements_of(spec: Dictionary) -> Dictionary:
	var textures: Array = spec.get("flare_textures", [])
	var sizes: Variant = spec.get("flare_sizes", null)
	var positions: Variant = spec.get("flare_positions", null)
	var out := {"elements": [], "legacy": false, "mismatch": false, "no_size": 0, "shifts": 0}
	if not (sizes is Array) or not (positions is Array):
		out["legacy"] = true
		out["elements"].append({"texture": str(textures[0]), "size_m": LEGACY_SIZE_M, "position": 1.0, "capped": false})
		return out
	var n := mini(textures.size(), mini(sizes.size(), positions.size()))
	out["mismatch"] = not (textures.size() == sizes.size() and sizes.size() == positions.size())
	var shifts: Variant = spec.get("flare_color_shifts", null)
	if shifts is Array:
		for s in shifts:
			if s is Array and s.size() >= 3 and (float(s[0]) != 0.0 or float(s[1]) != 0.0 or float(s[2]) != 0.0):
				out["shifts"] += 1
	for i in n:
		var authored := float(sizes[i]) if (sizes[i] is float or sizes[i] is int) else 0.0
		var at := float(positions[i]) if (positions[i] is float or positions[i] is int) else 1.0
		if not (authored > 0.0) or is_inf(authored):
			out["no_size"] += 1
			continue
		var metres := authored * SIZE_SCALE
		out["elements"].append({
			"texture": str(textures[i]), "size_m": minf(metres, MAX_SIZE_M), "position": at, "capped": metres > MAX_SIZE_M,
		})
	return out


static func _colour_of(v: Variant) -> Color:
	if v is Array and v.size() >= 3:
		var c := Color(float(v[0]), float(v[1]), float(v[2]), 1.0)
		var m := maxf(c.r, maxf(c.g, c.b))
		return Color(c.r / m, c.g / m, c.b / m, 1.0) if m > 0.001 else Color.WHITE
	return Color.WHITE


func setup(cam: Camera3D, resolver: Callable) -> void:
	camera = cam
	path_of = resolver
	name = "LensFlares"


## One frame: the closest flares in range are shown (faded toward the edge of their radius), the
## rest hidden. A flare whose texture is not in the cache is counted and stays hidden.
func update() -> void:
	if camera == null or not is_inside_tree():
		return
	var origin := camera.global_position
	var candidates: Array = []
	for n in get_tree().get_nodes_in_group(GROUP):
		var flare := n as Node3D
		if flare == null or not flare.is_inside_tree():
			continue
		if not flare.get_parent_node_3d().is_visible_in_tree():
			flare.visible = false
			continue
		var spec: Dictionary = flare.get_meta("flare")
		var d2 := flare.global_position.distance_squared_to(origin)
		var r := float(spec.radius)
		if d2 < r * r:
			candidates.append([d2, flare])
		else:
			flare.visible = false
	stats["in_range"] = candidates.size()
	candidates.sort_custom(func(a: Array, b: Array) -> bool: return a[0] < b[0])
	stats["over_cap"] = maxi(candidates.size() - MAX_FLARES, 0)
	var shown := 0
	for i in candidates.size():
		var flare: Node3D = candidates[i][1]
		if i >= MAX_FLARES or not _show(flare, sqrt(float(candidates[i][0]))):
			flare.visible = false
		else:
			shown += 1
	stats["shown"] = shown


func _show(flare: Node3D, distance: float) -> bool:
	var spec: Dictionary = flare.get_meta("flare")
	var elements: Array = spec.elements
	if not flare.has_meta("flare_counted"):
		flare.set_meta("flare_counted", true)
		stats["elements"] += elements.size()
		stats["legacy_cache"] += 1 if spec.legacy else 0
		stats["list_mismatch"] += 1 if spec.mismatch else 0
		stats["no_size"] += int(spec.no_size)
		stats["shifts_unused"] += int(spec.shifts)
	var r := float(spec.radius)
	var fade := clampf((r - distance) / (r * FADE_BAND), 0.0, 1.0)
	var any := false
	for i in elements.size():
		var quad := flare.get_node_or_null("Quad" if i == 0 else "Quad%d" % i) as MeshInstance3D
		if quad == null:
			continue
		var material := quad.material_override as ShaderMaterial
		if material == null:
			var element: Dictionary = elements[i]
			var tex := _texture(str(element.texture))
			if tex == null:
				# Counted once per picture; the other pictures of the light still draw.
				if not quad.has_meta("flare_counted"):
					quad.set_meta("flare_counted", true)
					stats["missing_texture"] += 1
				quad.visible = false
				continue
			material = ShaderMaterial.new()
			material.shader = SHADER
			material.set_shader_parameter("flare_tex", tex)
			material.set_shader_parameter("tint", spec.colour)
			material.set_shader_parameter("size_m", float(element.size_m))
			material.set_shader_parameter("pos_t", float(element.position))
			quad.material_override = material
			stats["materials"] += 1
			stats["size_capped"] += 1 if element.capped else 0
		material.set_shader_parameter("strength", fade)
		quad.visible = true
		any = true
	flare.visible = any
	return any


func _texture(resref: String) -> Texture2D:
	if _textures.has(resref):
		return _textures[resref]
	var tex: Texture2D = null
	if path_of.is_valid():
		var path := str(path_of.call(resref))
		tex = CACHE_TEXTURES.texture(path, true, true)
	_textures[resref] = tex
	if tex == null and not _warned.has(resref):
		_warned[resref] = true
		push_warning("lens_flares: flare texture %s is not in the asset cache; counted in stats as missing_texture" % resref)
	return tex
