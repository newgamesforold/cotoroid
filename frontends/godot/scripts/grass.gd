# SPDX-License-Identifier: GPL-3.0-or-later
#
# Grass. 17 of the 117 areas name a grass
# texture in their ARE (`Grass_*`), and nothing drew it. Presentation only: the core reports the
# fields (`CotoroidWorld.area_grass()`), the walkmesh faces and each face's `surfacemat.2da` row
# (`walkmesh_triangles()`, `walkmesh_materials()`); nothing here reaches the core, the protocol or a
# save, and nothing here touches the core's RNG.
#
# What the data means (reone `game/object/area.cpp` `loadGrass`, `scene/node/grass.cpp`, commit
# 9417f636; there is no research spec yet, so every number below is provisional - "no research
# request yet"):
#   * which floor: the walkmesh faces whose material row has `Grass` = 1 in `surfacemat.2da` (the core
#     reads the flag from the content; nothing here names a material);
#   * how many: round(0.25 * Grass_Density * face area) tufts per face (reone's factor, kept);
#   * which picture: `Grass_TexName` is a 2x2 atlas, the quarter is drawn by the weights
#     Grass_Prob_UL, _UR, _LL, _LR; Grass_QuadSize is a tuft's width and height in metres;
#   * light: the picture times the baked light of the floor under the tuft, as the floor itself is lit, so grass and
#     ground are of one brightness (as reone does). In KotOR II the area's Grass_Emissive takes the place of that light
#     (seen in the original's pictures of Dxun, Telos and Dantooine; ADR-0039 amendment 11). Grass_Ambient and
#     Grass_Diffuse do nothing visible and are not used.
# What is ours: tufts are crossed, divided quads (not one camera-facing card), drawn by chunk with a
# MultiMesh each; they bend with the area's `WindPower` (shaders/fx_grass.gdshader), lean away from
# the party, shrink into the ground at the far edge and are culled by chunk beyond it.
#
# Placement is deterministic: each face has its own generator, seeded from the area name and the
# face's index, and a lower density tier takes a prefix of the same tufts, so the same tufts grow in
# the same places on every visit and a tier change only adds or removes some. A cap on the number of
# tufts thins them evenly and is counted in `stats` and logged once (no silent drop).
#
# Effects tiers (modern_fx.gd): density and mesh detail follow the tier; the sway and the pushing
# need tier 1 and 2 or more. `--grass=0` switches the grass off, to compare.
extends Node3D

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const SHADER_PATH := "res://shaders/fx_grass.gdshader"

## reone's tufts per square metre per unit of `Grass_Density`.
const DENSITY_FACTOR := 0.25
## Floor faces steeper than this (the cosine of the slope to the vertical) get no grass.
const MIN_UP := 0.3
## A chunk of floor, metres on a side: the unit of culling and of draw calls.
const CHUNK := 16.0
## Tier -> the distance (from the camera) at which a tuft is full height, and at which it is gone.
## Provisional, like every number here. One pair of 22 m and 32 m at every tier showed the grass
## growing in front of a running player; the higher tiers now draw it further.
const TIER_FADE_START := [30.0, 26.0, 36.0, 45.0, 55.0]
const TIER_FADE_END := [45.0, 38.0, 54.0, 70.0, 85.0]
## Tier -> the share of the content's density, and the cap on the tufts of an area.
## Tier 0 (classic, effects off) is the content's density as reone draws it.
const TIER_DENSITY := [1.0, 0.5, 1.0, 1.4, 1.8]
const TIER_CAP := [60000, 30000, 80000, 110000, 150000]
## Tier -> crossed planes and vertical divisions of a tuft's mesh.
const TIER_PLANES := [2, 2, 2, 3, 3]
const TIER_SEGMENTS := [1, 2, 2, 3, 3]
## The bend of a tuft's top at full wind (a share of its height) for `WindPower` 1; the area's own
## power multiplies it. An area with no wind still stirs a little.
const SWAY_BASE := 0.05
const SWAY_PER_WIND := 0.05
const SWAY_MAX := 0.45
## How far a party member pushes the grass aside, metres.
const PUSH_RADIUS := 1.1
const PUSH_SLOTS := 4
## Random size of a tuft (a share of `Grass_QuadSize`).
const SIZE_MIN := 0.8
const SIZE_MAX := 1.2
## area_lighting.gd LAYER_BAKED: the visual layer of the lightmapped rooms, so the grass takes the same real-time light.
const LAYER_BAKED := 2
## The floor's light is read once for each square of this size (metres).
const LIGHT_CELL := 1.0
## The time a frame may spend on reading it (microseconds): nearest chunks first, a chunk shows once it is lit.
const LIGHT_BUDGET_USEC := 4000
## The light of a tuft whose chunk has no lightmapped floor at all.
const LIGHT_UNKNOWN := Color(0.2, 0.2, 0.2)

var enabled := true
## A picture used instead of the cache's (the smoke, which has no cache).
var atlas_override: Texture2D
## Counters of the last build (`text()`, the frame bench's log).
var stats := {}

var _world: Object
var _camera: Camera3D
var _actors: Callable
var _material: ShaderMaterial
var _chunks: Node3D
var _tris := PackedVector3Array()
var _mats := PackedInt32Array()
var _classes := PackedInt32Array()
var _grass := {}
var _wind := 0
var _area_name := ""
var _built_tier := -1
var _built_version := -1
var _push := PackedVector4Array()
var _meshes := {}
var _texture: Texture2D
var _texture_dir := ""
var _logged_cap := false
var _lighting: Object
# Chunks not lit yet: [MultiMeshInstance3D, indices of its tufts, its buffer].
var _unlit: Array = []
var _tuft_positions := PackedVector3Array()
var _cells := {}
# The physics frame from which the rooms' collision can be asked.
var _light_from := 0


func _init() -> void:
	reset_stats()
	_push.resize(PUSH_SLOTS)


func reset_stats() -> void:
	stats = {
		"area": "",
		"tex": "",
		"tex_found": false,
		"faces": 0,          # floor faces with the grass flag that take grass
		"area_m2": 0.0,
		"wanted": 0,         # tufts the density asked for at this tier
		"placed": 0,
		"capped": false,     # the cap thinned them
		"cap": 0,
		"chunks": 0,
		"tier": -1,
		"sway": 0.0,
		"rebuilds": 0,
	}


func parse_args(args: PackedStringArray) -> void:
	for a in args:
		if a == "--grass=0":
			enabled = false


## Wires the node to the world and the camera. `actors` is a Callable returning the party's nodes
## (module.gd `_probe_actors`) or an invalid Callable, `lighting` the area lighting that knows the floor's light.
func setup(world: Object, camera: Camera3D, actors := Callable(), lighting: Object = null) -> void:
	_lighting = lighting
	_world = world
	_camera = camera
	_actors = actors


## Reads the area's grass and walkmesh from the world and builds the tufts. Call it when the rooms
## are built; a new module calls it again. Returns the number of tufts placed.
func build(texture_dir := "") -> int:
	if _world == null:
		return 0
	_texture_dir = texture_dir
	var grass: Dictionary = {}
	if _world.has_method("area_grass"):
		var g: Variant = _world.call("area_grass")
		if g is Dictionary:
			grass = g
	var wind := 0
	if _world.has_method("area_lighting"):
		var l: Variant = _world.call("area_lighting")
		if l is Dictionary:
			wind = int((l as Dictionary).get("wind_power", 0))
	var area := ""
	if _world.has_method("module_name"):
		area = String(_world.call("module_name"))
	var tris := PackedVector3Array()
	var mats := PackedInt32Array()
	var classes := PackedInt32Array()
	if not grass.is_empty():
		tris = _world.call("walkmesh_triangles")
		mats = _world.call("walkmesh_materials")
		classes = _world.call("walkmesh_classes")
	return set_source(grass, tris, mats, classes, wind, area)


## The data form of `build` (the smoke uses it): `grass` as `area_grass()` returns it, the walkmesh
## as `walkmesh_triangles()`, `walkmesh_materials()` and `walkmesh_classes()`, `wind` the ARE's
## WindPower, `area` the name the placement is seeded from.
func set_source(grass: Dictionary, tris: PackedVector3Array, mats: PackedInt32Array,
		classes: PackedInt32Array, wind: int, area: String) -> int:
	_grass = grass
	_tris = tris
	_mats = mats
	_classes = classes
	_wind = wind
	_area_name = area
	_texture = null
	_built_tier = -1
	return _rebuild()


## Frees the tufts (a module change).
func clear() -> void:
	_free_chunks()
	_grass = {}
	_tris = PackedVector3Array()
	_mats = PackedInt32Array()
	_classes = PackedInt32Array()
	_built_tier = -1
	reset_stats()


func _process(_delta: float) -> void:
	if _grass.is_empty() or not enabled:
		return
	if _built_tier != MODERN_FX.tier or _built_version != MODERN_FX.version:
		_rebuild()
	if not _unlit.is_empty() and Engine.get_physics_frames() >= _light_from:
		_light_chunks()
	_update_pushers()


## The colour the area gives its grass, as stored; black where it gives none and the floor's light counts.
func own_colour() -> Color:
	var c: Color = _grass.get("emissive", Color(0, 0, 0))
	return Color(c.r, c.g, c.b)


# ---- placement (pure, static: the smoke calls these) ----

## FNV-1a of a name: a stable seed (String.hash() is not promised to stay).
static func seed_for(area_name: String) -> int:
	var h := 2166136261
	for b in area_name.to_utf8_buffer():
		h = ((h ^ int(b)) * 16777619) & 0xFFFFFFFF
	return h


## A mix of the area seed and a face index into a generator seed.
static func face_seed(area_seed: int, face: int) -> int:
	var x := (area_seed ^ ((face + 1) * 0x9E3779B1)) & 0xFFFFFFFF
	x = ((x ^ (x >> 16)) * 0x85EBCA6B) & 0xFFFFFFFF
	x = ((x ^ (x >> 13)) * 0xC2B2AE35) & 0xFFFFFFFF
	return x ^ (x >> 16)


## The atlas quarter for a draw `u` in [0, 1) by the weights UL, UR, LL, LR (reone
## `getRandomGrassVariant`); equal weights when they sum to nothing.
static func pick_quarter(weights: PackedFloat32Array, u: float) -> int:
	var sum := 0.0
	for w in weights:
		sum += maxf(w, 0.0)
	if sum <= 0.0:
		return clampi(int(u * 4.0), 0, 3)
	var val := u * sum
	var upper := 0.0
	for i in 3:
		upper += maxf(weights[i], 0.0)
		if val < upper:
			return i
	return 3


## Floor faces that take grass: indices into the walkmesh, in order. A face takes it when its
## material is in `grass_materials`, it is not degenerate (class 2) and it faces up.
static func grass_faces(tris: PackedVector3Array, mats: PackedInt32Array, classes: PackedInt32Array,
		grass_materials: PackedInt32Array) -> PackedInt32Array:
	var out := PackedInt32Array()
	var faces := mini(tris.size() / 3, mats.size())
	for f in faces:
		if not grass_materials.has(mats[f]):
			continue
		if f < classes.size() and classes[f] == 2:
			continue
		var a := tris[f * 3]
		var n := (tris[f * 3 + 1] - a).cross(tris[f * 3 + 2] - a)
		var len2 := n.length_squared()
		if len2 < 1e-10:
			continue
		if absf(n.y) / sqrt(len2) < MIN_UP:
			continue
		out.append(f)
	return out


## The tufts of the area at one density: `{positions, quarters, yaws, sizes, phases, faces, area,
## wanted, placed, capped}`. `density` is `Grass_Density`, `share` the tier's share of it, `cap` the
## most tufts. A face's tufts are a prefix of the same sequence at every share, so a lower share
## keeps a subset of a higher one's tufts. Above the cap every face is thinned by the same ratio.
static func place(tris: PackedVector3Array, faces: PackedInt32Array, density: float,
		weights: PackedFloat32Array, area_name: String, share: float, cap: int) -> Dictionary:
	var positions := PackedVector3Array()
	var quarters := PackedInt32Array()
	var yaws := PackedFloat32Array()
	var sizes := PackedFloat32Array()
	var phases := PackedFloat32Array()
	var capped := false
	var area_seed := seed_for(area_name)
	var areas := PackedFloat32Array()
	var total_area := 0.0
	for f in faces:
		var a := tris[f * 3]
		var s := 0.5 * (tris[f * 3 + 1] - a).cross(tris[f * 3 + 2] - a).length()
		areas.append(s)
		total_area += s
	var wanted_total := 0
	var per_m2 := maxf(density, 0.0) * DENSITY_FACTOR * maxf(share, 0.0)
	var wanted := int(round(total_area * per_m2))
	wanted_total = wanted
	var thin := 1.0
	if wanted > cap and wanted > 0:
		thin = float(cap) / float(wanted)
		capped = true
	var rng := RandomNumberGenerator.new()
	for k in faces.size():
		var f := faces[k]
		rng.seed = face_seed(area_seed, f)
		# The first draw rounds the count (so a sparse face still gets tufts now and then);
		# the same draw at every share keeps the sequences prefixes of each other.
		var u0 := rng.randf()
		var count := int(floor(areas[k] * per_m2 * thin + u0))
		var a := tris[f * 3]
		var e1 := tris[f * 3 + 1] - a
		var e2 := tris[f * 3 + 2] - a
		for i in count:
			var r1 := sqrt(rng.randf())
			var r2 := rng.randf()
			var pos := a + e1 * (r1 * (1.0 - r2)) + e2 * (r1 * r2)
			positions.append(pos)
			quarters.append(pick_quarter(weights, rng.randf()))
			yaws.append(rng.randf() * TAU)
			sizes.append(lerpf(SIZE_MIN, SIZE_MAX, rng.randf()))
			phases.append(rng.randf())
	# Stochastic rounding can overshoot the cap by a few; the cap is a promise, so cut the tail.
	var over := positions.size() - cap
	if over > 0:
		positions.resize(cap)
		quarters.resize(cap)
		yaws.resize(cap)
		sizes.resize(cap)
		phases.resize(cap)
		capped = true
	return {
		"positions": positions, "quarters": quarters, "yaws": yaws, "sizes": sizes, "phases": phases,
		"faces": faces.size(), "area": total_area, "wanted": wanted_total, "placed": positions.size(),
		"capped": capped,
	}


## The chunk key of a point.
static func chunk_of(p: Vector3) -> Vector2i:
	return Vector2i(int(floor(p.x / CHUNK)), int(floor(p.z / CHUNK)))


## A tuft mesh: `planes` crossed vertical quads one unit wide and high, `segments` divisions up.
## Vertices are 0..1 in height, UV.y 1 at the root and 0 at the top (the atlas's quarter is picked
## in the shader).
static func tuft_mesh(planes: int, segments: int) -> ArrayMesh:
	var verts := PackedVector3Array()
	var uvs := PackedVector2Array()
	var normals := PackedVector3Array()
	var idx := PackedInt32Array()
	for p in planes:
		var ang := PI * float(p) / float(planes)
		var dir := Vector3(cos(ang), 0.0, sin(ang))
		var base := verts.size()
		for s in segments + 1:
			var y := float(s) / float(segments)
			for side in 2:
				var x := -0.5 if side == 0 else 0.5
				verts.append(dir * x + Vector3(0.0, y, 0.0))
				uvs.append(Vector2(float(side), 1.0 - y))
				normals.append(Vector3.UP)
		for s in segments:
			var i := base + s * 2
			idx.append_array(PackedInt32Array([i, i + 1, i + 3, i, i + 3, i + 2]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_INDEX] = idx
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


## The MultiMesh buffer of one chunk: 12 floats of transform, 4 of colour (the floor's light, white until it is read)
## then 4 of custom data per tuft.
static func chunk_buffer(idx: PackedInt32Array, tufts: Dictionary, quad_size: float) -> PackedFloat32Array:
	var buf := PackedFloat32Array()
	buf.resize(idx.size() * 20)
	var positions: PackedVector3Array = tufts["positions"]
	var quarters: PackedInt32Array = tufts["quarters"]
	var yaws: PackedFloat32Array = tufts["yaws"]
	var sizes: PackedFloat32Array = tufts["sizes"]
	var phases: PackedFloat32Array = tufts["phases"]
	for n in idx.size():
		var i := idx[n]
		var s := sizes[i] * quad_size
		var c := cos(yaws[i]) * s
		var sn := sin(yaws[i]) * s
		var o := n * 20
		var p := positions[i]
		# Rows of the 3x4 transform: basis (yaw about up, uniform scale) and origin.
		buf[o] = c
		buf[o + 1] = 0.0
		buf[o + 2] = sn
		buf[o + 3] = p.x
		buf[o + 4] = 0.0
		buf[o + 5] = s
		buf[o + 6] = 0.0
		buf[o + 7] = p.y
		buf[o + 8] = -sn
		buf[o + 9] = 0.0
		buf[o + 10] = c
		buf[o + 11] = p.z
		buf[o + 12] = 1.0
		buf[o + 13] = 1.0
		buf[o + 14] = 1.0
		buf[o + 15] = 1.0
		buf[o + 16] = float(quarters[i])
		buf[o + 17] = phases[i]
	return buf


## The bend of the tops for an area's WindPower.
static func sway_for(wind: int, tier: int) -> float:
	if tier < MODERN_FX.LOW:
		return 0.0
	return minf(SWAY_BASE + SWAY_PER_WIND * float(maxi(wind, 0)), SWAY_MAX)


## The distances of a tier: x where a tuft starts to shrink, y where it is gone.
static func fade_for(tier: int) -> Vector2:
	var t := clampi(tier, 0, TIER_FADE_START.size() - 1)
	return Vector2(TIER_FADE_START[t], TIER_FADE_END[t])


## How far a chunk is drawn at a tier: the fade end and the size of a chunk (its far corner may
## still be inside the fade when its centre is not).
static func chunk_range_for(tier: int) -> float:
	return fade_for(tier).y + CHUNK * 1.5


## The square a point's light is read for.
static func light_cell(p: Vector3) -> Vector3i:
	return Vector3i((p / LIGHT_CELL).floor())


# ---- building ----

func _free_chunks() -> void:
	if _chunks != null and is_instance_valid(_chunks):
		remove_child(_chunks)
		_chunks.queue_free()
	_chunks = null
	_unlit.clear()
	_cells.clear()
	_tuft_positions = PackedVector3Array()
	if _lighting != null and is_instance_valid(_lighting) and _material != null:
		_lighting.unfollow_mode(_material)
	_material = null


# Gives the nearest chunks that wait for it the light of the floor under each tuft, for a slice of a frame.
func _light_chunks() -> void:
	var from := _camera.global_position if _camera != null and _camera.is_inside_tree() else Vector3.ZERO
	var start := Time.get_ticks_usec()
	if not stats.has("light_usec"):
		stats["light_usec"] = 0
		_unlit.sort_custom(func(a: Array, b: Array) -> bool:
			return (a[0] as MultiMeshInstance3D).get_meta("centre").distance_squared_to(from) > (b[0] as MultiMeshInstance3D).get_meta("centre").distance_squared_to(from))
	while not _unlit.is_empty() and Time.get_ticks_usec() - start < LIGHT_BUDGET_USEC:
		var chunk: Array = _unlit.pop_back()
		_light_chunk(chunk[0], chunk[1], chunk[2])
	stats["light_usec"] += Time.get_ticks_usec() - start
	if _unlit.is_empty():
		print("grass: %d tufts lit from %d squares of floor in %.0f ms" % [_tuft_positions.size(), _cells.size(), stats["light_usec"] / 1000.0])


# Writes the light into the chunk's buffer in one go: a call for each tuft would cost more than reading the floor.
func _light_chunk(inst: MultiMeshInstance3D, idx: PackedInt32Array, buf: PackedFloat32Array) -> void:
	var lights := floor_lights(idx)
	for n in lights.size():
		var o := n * 20 + 12
		buf[o] = lights[n].r
		buf[o + 1] = lights[n].g
		buf[o + 2] = lights[n].b
	inst.multimesh.buffer = buf
	inst.visible = true


## The light (linear) of the floor under each of these tufts of the last build. A tuft with no lightmapped floor under it
## (a gap between two rooms) takes the mean of the others.
func floor_lights(idx: PackedInt32Array) -> PackedColorArray:
	var out := PackedColorArray()
	out.resize(idx.size())
	var sum := Color(0, 0, 0)
	var dark := PackedInt32Array()
	for n in idx.size():
		var p := _tuft_positions[idx[n]]
		var cell := light_cell(p)
		if not _cells.has(cell):
			_cells[cell] = _lighting.floor_light(p)
		var light: Variant = _cells[cell]
		if light == null:
			dark.append(n)
			continue
		out[n] = light
		sum += light
	var count := idx.size() - dark.size()
	var mean := Color(sum.r / count, sum.g / count, sum.b / count) if count > 0 else LIGHT_UNKNOWN
	for n in dark:
		out[n] = mean
	return out


func _load_texture(tex_name: String) -> Texture2D:
	if _texture != null:
		return _texture
	if _texture_dir == "":
		return null
	# A missing texture is reported by the caller (printerr below), so the loader only counts it.
	_texture = CACHE_TEXTURES.texture_in(_texture_dir, tex_name, true, true)
	return _texture


func _rebuild() -> int:
	_free_chunks()
	var tier := MODERN_FX.tier
	_built_tier = tier
	_built_version = MODERN_FX.version
	var prior := int(stats.get("rebuilds", 0))
	reset_stats()
	stats["rebuilds"] = prior + 1
	stats["tier"] = tier
	stats["area"] = _area_name
	if _grass.is_empty() or not enabled:
		return 0
	var tex_name := String(_grass.get("tex_name", ""))
	stats["tex"] = tex_name
	var quad := float(_grass.get("quad_size", 0.0))
	var density := float(_grass.get("density", 0.0))
	if quad <= 0.0 or density <= 0.0:
		printerr("grass: %s names grass with density %.2f and quad size %.2f; nothing drawn" % [_area_name, density, quad])
		return 0
	var tex := atlas_override if atlas_override != null else _load_texture(tex_name)
	stats["tex_found"] = tex != null
	if tex == null:
		printerr("grass: %s: texture '%s' is not in the cache (%s); nothing drawn" % [_area_name, tex_name, _texture_dir])
		return 0
	var faces := grass_faces(_tris, _mats, _classes, _grass.get("materials", PackedInt32Array()))
	stats["faces"] = faces.size()
	if faces.is_empty():
		printerr("grass: %s: no walkmesh face has a grass material; nothing drawn" % _area_name)
		return 0
	var t := clampi(tier, 0, TIER_DENSITY.size() - 1)
	var cap: int = TIER_CAP[t]
	stats["cap"] = cap
	var tufts := place(_tris, faces, density, _grass.get("probabilities", PackedFloat32Array()),
			_area_name, TIER_DENSITY[t], cap)
	stats["area_m2"] = tufts["area"]
	stats["wanted"] = tufts["wanted"]
	stats["placed"] = tufts["placed"]
	stats["capped"] = tufts["capped"]
	if tufts["capped"] and not _logged_cap:
		_logged_cap = true
		printerr("grass: %s: %d tufts wanted at tier %d, thinned to the cap of %d" % [_area_name, tufts["wanted"], tier, cap])
	_material = _make_material(tex, tier)
	_chunks = Node3D.new()
	_chunks.name = "GrassChunks"
	add_child(_chunks)
	var by_chunk := {}
	var positions: PackedVector3Array = tufts["positions"]
	for i in positions.size():
		var key := chunk_of(positions[i])
		var list: PackedInt32Array = by_chunk.get(key, PackedInt32Array())
		list.append(i)
		by_chunk[key] = list
	var mesh := _mesh_for(tier)
	var keys: Array = by_chunk.keys()
	keys.sort()
	for key in keys:
		var idx: PackedInt32Array = by_chunk[key]
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.use_custom_data = true
		mm.mesh = mesh
		mm.instance_count = idx.size()
		var buf := chunk_buffer(idx, tufts, quad)
		mm.buffer = buf
		var inst := MultiMeshInstance3D.new()
		inst.multimesh = mm
		inst.material_override = _material
		inst.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		inst.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
		inst.layers = LAYER_BAKED
		# The shader shrinks a tuft away by the tier's fade end; the chunk is not drawn past that
		# and the size of a chunk.
		inst.visibility_range_end = chunk_range_for(tier)
		# Tufts grow a little above their point: widen the box for the culler.
		inst.extra_cull_margin = quad * SIZE_MAX * 1.6
		_chunks.add_child(inst)
		if _lighting != null and own_colour() == Color(0, 0, 0):
			inst.visible = false
			inst.set_meta("centre", positions[idx[0]])
			_unlit.append([inst, idx, buf])
	_tuft_positions = positions
	_light_from = Engine.get_physics_frames() + 2
	stats["chunks"] = keys.size()
	return int(tufts["placed"])


func _mesh_for(tier: int) -> ArrayMesh:
	var t := clampi(tier, 0, TIER_PLANES.size() - 1)
	var key := "%d/%d" % [TIER_PLANES[t], TIER_SEGMENTS[t]]
	if not _meshes.has(key):
		_meshes[key] = tuft_mesh(TIER_PLANES[t], TIER_SEGMENTS[t])
	return _meshes[key]


func _make_material(tex: Texture2D, tier: int) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = load(SHADER_PATH)
	if tex != null:
		m.set_shader_parameter("atlas", tex)
	if _lighting != null:
		_lighting.follow_mode(m)
	var sway := sway_for(_wind, tier)
	m.set_shader_parameter("sway_amount", sway)
	stats["sway"] = sway
	var fade := fade_for(tier)
	m.set_shader_parameter("fade_start", fade.x)
	m.set_shader_parameter("fade_end", fade.y)
	m.set_shader_parameter("pushers", _push)
	var own := own_colour()
	m.set_shader_parameter("own_colour", Vector3(own.r, own.g, own.b))
	return m


# The party's feet push the grass aside from tier 2.
func _update_pushers() -> void:
	if _material == null:
		return
	for i in PUSH_SLOTS:
		_push[i] = Vector4(0, 0, 0, 0)
	if MODERN_FX.tier >= MODERN_FX.FAST and _actors.is_valid() and _camera != null:
		var nodes: Array = _actors.call()
		var cam := _camera.global_position
		var near: Array = []
		for n in nodes:
			if n is Node3D and (n as Node3D).is_inside_tree():
				near.append(n)
		near.sort_custom(func(a: Node3D, b: Node3D) -> bool:
			return a.global_position.distance_squared_to(cam) < b.global_position.distance_squared_to(cam))
		for i in mini(near.size(), PUSH_SLOTS):
			var p: Vector3 = (near[i] as Node3D).global_position
			_push[i] = Vector4(p.x, p.y, p.z, PUSH_RADIUS)
	_material.set_shader_parameter("pushers", _push)


## One line for the debug text and the logs.
func text() -> String:
	if not enabled:
		return "grass: off"
	if _grass.is_empty():
		return "grass: none in this area"
	return "grass (tier %d): %d of %d tufts in %d chunks on %d faces (%.0f m2)%s, sway %.2f, texture %s%s" % [
		int(stats.tier), int(stats.placed), int(stats.wanted), int(stats.chunks), int(stats.faces),
		float(stats.area_m2), " CAPPED at %d" % int(stats.cap) if stats.capped else "",
		float(stats.sway), String(stats.tex), "" if stats.tex_found else " (not found)"]
