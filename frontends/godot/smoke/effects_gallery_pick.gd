# SPDX-License-Identifier: GPL-3.0-or-later
#
# The content picker of the effects gallery (smoke/effects_gallery.gd). Not a test. It finds the
# converted effect models in the configured asset cache at run time and ranks them for each station
# by the classifiers the game uses (FxParticles.classify, ExplosionFx.classify and classify_small,
# the converter's report, the glTF's own materials and bounds), so the repository names no model.
#
# Cache: <cache_root>/<profile>/assets/LATEST names the folder (cache_root of the configuration); or
# --cache=<that folder>. The output folder is --out=<dir>, else `effects-gallery` in user://. A first scan
# reads every model's glTF header (about two minutes for the k1cp cache) and loads a few dozen
# candidates to check them; the result (resrefs only) is kept in
# <output folder>/picks-<fingerprint>-v<VERSION>.json, never in the repository.
# With no cache, or no --profile, `found` is false and every station is synthetic.
extends RefCounted

const VERSION := 10
const TOP := 6
const HUGE := 300.0
## An effect whose particles fly further than this is at a scale no close-up shows (a model of a
## whole sky or a minigame lane): it is not offered for a station.
const REACH_MAX := 40.0
# The classes that may stand with a station's own without spoiling it, and how much of a model's
# picture its own and kindred classes must be.
const RELATED := {
	"smoke": ["smoke", "steam", "cloud"], "smoke_still": ["smoke", "steam", "cloud"],
	"steam": ["smoke", "steam", "cloud"], "cloud": ["smoke", "steam", "cloud"],
	"fire": ["fire", "glow", "smoke", "steam", "cloud", "sparks"], "sparks": ["sparks", "glow", "fire"],
	"chunks": ["chunk", "smoke", "cloud"],
}
const SHARE := {"smoke": 0.85, "smoke_still": 0.85, "steam": 0.7, "cloud": 0.5}
const SURFACES := preload("res://scripts/surface_materials.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const FX := preload("res://scripts/fx_particles.gd")
const EXPLOSION := preload("res://scripts/explosion_fx.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const ATMOSPHERE := preload("res://scripts/fx_atmosphere.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const FX_DISSOLVE := preload("res://scripts/fx_surface_dissolve.gd")

var out_arg := ""
var assets := ""
var fingerprint := ""
var found := false
var scanned := false
## station id -> Array of {"resref": String, "focus": Array, "note": String}
var candidates := {}

var _index: Dictionary = {}
var _file := ""
var _sky_pre: Array = []
var _traits := {}


static func lab_root(arg := "") -> String:
	if arg != "":
		return arg
	return CotoroidWorld.lab_root()


## The configured asset cache root (`cache_root` of the lab configuration); empty when it cannot be read.
static func cache_root() -> String:
	if ClassDB.class_exists("CotoroidMods"):
		var mods: Object = ClassDB.instantiate("CotoroidMods")
		if mods != null:
			return str(mods.call("cache_root")).replace("\\", "/")
	return ""


## The folder where captures and the picks file go: `out_arg`, else `effects-gallery` in the user data folder.
static func log_dir(out_arg := "") -> String:
	if out_arg != "":
		return out_arg
	return OS.get_user_data_dir().path_join("effects-gallery")


## Opens the cache of `profile` (or the folder `cache_arg`). False when there is none.
func open(profile: String, cache_arg: String, out_dir_arg: String) -> bool:
	found = false
	if profile == "" and cache_arg == "":
		return false
	out_arg = out_dir_arg
	var dir := cache_arg
	if dir == "":
		var root := cache_root()
		if root == "":
			return false
		var base := root.path_join(profile).path_join("assets")
		var id := FileAccess.get_file_as_string(base.path_join("LATEST")).strip_edges()
		if id == "":
			return false
		dir = base.path_join(id)
	elif FileAccess.file_exists(dir.path_join("LATEST")):
		dir = dir.path_join(FileAccess.get_file_as_string(dir.path_join("LATEST")).strip_edges())
	if not FileAccess.file_exists(dir.path_join("index.json")):
		return false
	assets = dir
	fingerprint = dir.get_file()
	found = true
	return true


func glb_path(resref: String) -> String:
	var rec: Variant = _index.get("models", {}).get(resref, null)
	if rec is Dictionary:
		return assets.path_join(str(rec.get("file", "")))
	return assets.path_join("models").path_join(resref + ".glb")


func list_for(id: String) -> Array:
	return candidates.get(id, [])


## Takes a source that drew nothing out of the picks (and out of the picks file, so it stays out).
func drop(id: String, resref: String) -> void:
	var list: Array = candidates.get(id, [])
	for i in range(list.size() - 1, -1, -1):
		if str(list[i].resref) == resref:
			list.remove_at(i)
	candidates[id] = list
	if _file != "" and FileAccess.file_exists(_file):
		var out := FileAccess.open(_file, FileAccess.WRITE)
		if out != null:
			out.store_string(JSON.stringify({"version": VERSION, "fingerprint": fingerprint, "candidates": candidates}))


## Reads the picks file when there is one for this cache, else scans (and writes it).
func load_or_scan(rescan := false) -> void:
	if not found:
		return
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(assets.path_join("index.json")))
	if not (parsed is Dictionary):
		found = false
		return
	_index = parsed
	var file := log_dir(out_arg).path_join("picks-%s-v%d.json" % [fingerprint, VERSION])
	_file = file
	if not rescan and FileAccess.file_exists(file):
		var saved: Variant = JSON.parse_string(FileAccess.get_file_as_string(file))
		if saved is Dictionary and saved.get("candidates") is Dictionary:
			candidates = saved.candidates
			return
	print("effects_gallery: scanning the cache (first run only; the result is kept in %s)" % file)
	scanned = true
	_scan()
	DirAccess.make_dir_recursive_absolute(log_dir(out_arg))
	var out := FileAccess.open(file, FileAccess.WRITE)
	if out != null:
		out.store_string(JSON.stringify({"version": VERSION, "fingerprint": fingerprint, "candidates": candidates}))


# ---- the glTF header ----

static func read_json(path: String) -> Dictionary:
	var f := FileAccess.open(path, FileAccess.READ)
	if f == null:
		return {}
	f.get_buffer(12)
	var length := f.get_32()
	f.get_32()
	var parsed: Variant = JSON.parse_string(f.get_buffer(length).get_string_from_utf8())
	f.close()
	return parsed if parsed is Dictionary else {}


static func _kotor_of(extras: Variant) -> Dictionary:
	if extras is Dictionary:
		var k: Variant = extras.get("kotor", null)
		if k is Dictionary:
			return k
	return {}


static func _first(c: Dictionary, key: String, fallback := 0.0) -> float:
	var v: Variant = c.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


# The glTF node's own transform (a `matrix`, else translation, rotation and scale).
static func _local_of(n: Dictionary) -> Transform3D:
	if n.has("matrix") and n.matrix is Array and n.matrix.size() == 16:
		var m: Array = n.matrix
		return Transform3D(Basis(Vector3(m[0], m[1], m[2]), Vector3(m[4], m[5], m[6]), Vector3(m[8], m[9], m[10])), Vector3(m[12], m[13], m[14]))
	var p: Array = n.get("translation", [0, 0, 0])
	var r: Array = n.get("rotation", [0, 0, 0, 1])
	var s: Array = n.get("scale", [1, 1, 1])
	var basis := Basis(Quaternion(float(r[0]), float(r[1]), float(r[2]), float(r[3])).normalized()) * Basis.from_scale(Vector3(float(s[0]), float(s[1]), float(s[2])))
	return Transform3D(basis, Vector3(float(p[0]), float(p[1]), float(p[2])))


# The model-space transform of every node (parents composed down the tree).
static func _world_of(nodes: Array) -> Array:
	var parent := PackedInt32Array()
	parent.resize(nodes.size())
	parent.fill(-1)
	for i in nodes.size():
		for c in nodes[i].get("children", []):
			if int(c) >= 0 and int(c) < nodes.size():
				parent[int(c)] = i
	var out: Array = []
	out.resize(nodes.size())
	for i in nodes.size():
		var t := _local_of(nodes[i])
		var at := parent[i]
		var guard := 0
		while at >= 0 and guard < 64:
			t = _local_of(nodes[at]) * t
			at = parent[at]
			guard += 1
		out[i] = t
	return out


# The box of a POSITION accessor under `t`.
static func _box_under(acc: Dictionary, t: Transform3D) -> AABB:
	var lo := Vector3(float(acc.min[0]), float(acc.min[1]), float(acc.min[2]))
	var hi := Vector3(float(acc.max[0]), float(acc.max[1]), float(acc.max[2]))
	return t * AABB(lo, hi - lo)


# What the gallery needs to know of one model, from its glTF JSON and the converter's report.
func _facts(resref: String, rec: Dictionary, js: Dictionary) -> Dictionary:
	var report: Dictionary = rec.get("report", {}) if rec.get("report") is Dictionary else {}
	var nodes: Array = js.get("nodes", [])
	var meshes: Array = js.get("meshes", [])
	var materials: Array = js.get("materials", [])
	var accessors: Array = js.get("accessors", [])
	var textures: Array = js.get("textures", [])
	var images: Array = js.get("images", [])
	var world := _world_of(nodes)
	var force: Array = []
	var water: Array = []
	var cycle: Array = []
	var decal: Array = []
	var lightmap: Array = []
	var sky_uris: Array = []
	var mat_flags: Array = []
	for m in materials:
		var k := _kotor_of(m.get("extras", null))
		var surface: Dictionary = k.get("surface", {}) if k.get("surface") is Dictionary else {}
		var cyc: Dictionary = surface.get("cycle", {}) if surface.get("cycle") is Dictionary else {}
		var uri := ""
		var tex_index := int(m.get("pbrMetallicRoughness", {}).get("baseColorTexture", {}).get("index", -1))
		if tex_index >= 0 and tex_index < textures.size():
			var src := int(textures[tex_index].get("source", -1))
			if src >= 0 and src < images.size():
				uri = str(images[src].get("uri", ""))
		mat_flags.append({
			"force": SURFACES.is_force_field(k),
			"water": SURFACES.is_real_water(k),
			"cycle": int(cyc.get("numx", 1)) * int(cyc.get("numy", 1)) > 1,
			"decal": bool(m.get("doubleSided", false)) and str(m.get("alphaMode", "")) == "BLEND" and str(k.get("blending", "")) != "additive",
			"lightmap": k.get("lightmap") != null,
			# A sky draws opaque, unlit by a lightmap, with no environment map of its own.
			"skyish": str(m.get("alphaMode", "OPAQUE")) != "BLEND" and str(k.get("blending", "")) != "additive" and k.get("lightmap") == null and not surface.has("envmap"),
			"uri": uri,
		})
	var extent := 0.0
	var has_mesh := false
	var water_box := AABB()
	var water_any := false
	var water_flat := false
	var emitters: Array = []
	var fake := Node3D.new()
	for ni in nodes.size():
		var n: Dictionary = nodes[ni]
		var name := str(n.get("name", ""))
		var kotor := _kotor_of(n.get("extras", null))
		if n.has("mesh") and int(n.mesh) < meshes.size():
			has_mesh = true
			for p in meshes[int(n.mesh)].get("primitives", []):
				var mi := int(p.get("material", -1))
				var ai := int(p.get("attributes", {}).get("POSITION", -1))
				var ext := 0.0
				var have_box: bool = ai >= 0 and ai < accessors.size() and accessors[ai].has("min") and accessors[ai].has("max")
				if have_box:
					for i in 3:
						ext = maxf(ext, float(accessors[ai].max[i]) - float(accessors[ai].min[i]))
					extent = maxf(extent, ext)
				if mi >= 0 and mi < mat_flags.size():
					var flags: Dictionary = mat_flags[mi]
					for key in ["force", "water", "cycle", "decal", "lightmap"]:
						if bool(flags[key]):
							var list: Array = {"force": force, "water": water, "cycle": cycle, "decal": decal, "lightmap": lightmap}[key]
							if not list.has(name):
								list.append(name)
					if bool(flags.water) and have_box:
						var b := _box_under(accessors[ai], world[ni])
						water_box = b if not water_any else water_box.merge(b)
						water_any = true
						water_flat = water_flat or b.size.y <= 0.25 * maxf(b.size.x, b.size.z) + 0.05
					if ext > HUGE and bool(flags.skyish) and str(flags.uri) != "" and not sky_uris.has(flags.uri):
						sky_uris.append(flags.uri)
		if str(kotor.get("type", "")) in ["emitter", "light"]:
			var holder := Node3D.new()
			holder.name = name
			holder.set_meta("extras", n.get("extras"))
			fake.add_child(holder)
		if str(kotor.get("type", "")) == "emitter" and kotor.get("emitter") is Dictionary:
			emitters.append(_emitter_facts(kotor.emitter, kotor.get("static_controllers", {}) if kotor.get("static_controllers") is Dictionary else {}, rec, world[ni]))
	var small := {}
	var big := {}
	if not has_mesh and not emitters.is_empty():
		small = EXPLOSION.classify_small(fake)
		big = EXPLOSION.classify(fake)
	fake.free()
	return {
		"resref": resref, "bytes": int(rec.get("bytes", 0)), "verts": int(report.get("vertices", 0)),
		"has_mesh": has_mesh, "emitters": emitters, "small": str(small.get("kind", "")), "big": str(big.get("kind", "")),
		"force": force, "water": water, "cycle": cycle, "decal": decal, "lightmap": lightmap, "extent": extent,
		"water_box": water_box, "water_any": water_any, "water_flat": water_flat, "sky_uris": sky_uris,
		"skinned": js.get("skins", []).size() > 0, "saber": int(report.get("saber_nodes_exported", 0)) > 0,
		"tracks": int(report.get("mesh_tracks", 0)),
	}


# The share of its life in which a particle shows: its alpha (start, mid at half way, end) is a
# fifth of the peak or more. 1 for a particle that is opaque to the end.
static func visible_phase(c: Dictionary) -> float:
	var a0 := _first(c, "alphastart", 1.0)
	var a1 := _first(c, "alphamid", 1.0)
	var a2 := _first(c, "alphaend", 1.0)
	var floor_a := 0.2 * maxf(a0, maxf(a1, a2))
	if a2 >= floor_a:
		return 1.0
	if a1 < floor_a:
		return 0.5 * clampf((a0 - floor_a) / maxf(a0 - a1, 0.0001), 0.0, 1.0) if a0 > floor_a else 0.1
	return 0.5 + 0.5 * clampf((a1 - floor_a) / maxf(a1 - a2, 0.0001), 0.0, 1.0)


# The length of a lightning emitter's bolt (as scripts/fx_lightning.gd draws it).
static func lightning_length(c: Dictionary) -> float:
	var radius := _first(c, "lightningradius")
	return maxf(radius * 4.0, 0.6) if radius > 0.0 else 1.0


## The box an emitter's particles fill (world space when `origin` and `dir` are): its origin, how
## far they fly along `dir` in their life (at most `cap` metres), the spread of the cone and the
## size of a particle. From the controllers alone, the way the gallery frames a source.
static func emitter_reach(e: Dictionary, c: Dictionary, origin: Vector3, dir: Vector3, cap := 400.0) -> AABB:
	var update := str(e.get("update", ""))
	var life := _first(c, "lifeexp")
	var size := maxf(_first(c, "sizestart"), maxf(_first(c, "sizemid"), _first(c, "sizeend")))
	var length := 0.0
	var spread := 0.0
	if update == "fountain" or update == "explosion":
		var speed := absf(_first(c, "velocity")) + 0.5 * maxf(_first(c, "randvel"), 0.0)
		# The particles are seen while their alpha is a fifth of the peak or more.
		length = speed * maxf(life, 0.0) * visible_phase(c)
		spread = minf(_first(c, "spread") * 0.5, 1.2)
	elif update == "lightning":
		length = lightning_length(c)
		size = clampf(_first(c, "sizestart", 0.05), 0.02, 0.5)
	length = minf(length, cap)
	var half := maxf(size * 0.75, 0.05) + length * sin(spread) + 0.005 * maxf(_first(c, "xsize"), _first(c, "ysize"))
	var tip := origin + dir * length
	var lo := Vector3(minf(origin.x, tip.x), minf(origin.y, tip.y), minf(origin.z, tip.z)) - Vector3.ONE * half
	var hi := Vector3(maxf(origin.x, tip.x), maxf(origin.y, tip.y), maxf(origin.z, tip.z)) + Vector3.ONE * half
	return AABB(lo, hi - lo)


# What the ranking needs of one emitter: its class, how many particles are alive at once, how big
# they are, where they go, and the box they fill (in the model's space). All from the data.
func _emitter_facts(e: Dictionary, c: Dictionary, rec: Dictionary, world: Transform3D) -> Dictionary:
	var cls := FX.classify(e, c, _traits_of(rec, str(e.get("texture_uri", ""))))
	var update := str(e.get("update", ""))
	var life := _first(c, "lifeexp")
	var size := maxf(_first(c, "sizestart"), maxf(_first(c, "sizemid"), _first(c, "sizeend")))
	var rate := _first(c, "birthrate")
	var amount := 1.0 if update != "fountain" else float(clampi(ceili(rate * life), 0, 256))
	var travel: float = cls.travel
	var alpha := maxf(_first(c, "alphastart", 1.0), maxf(_first(c, "alphamid", 1.0), _first(c, "alphaend", 1.0)))
	if update == "single":
		# A single sprite is drawn as it starts (a clip may key it up later).
		alpha = _first(c, "alphastart", 1.0)
	var dir := world.basis.y.normalized()
	var box := emitter_reach(e, c, world.origin, dir)
	var length := 0.0
	if update == "fountain":
		length = travel
	elif update == "lightning":
		length = lightning_length(c)
		size = clampf(_first(c, "sizestart", 0.05), 0.02, 0.5)
	return {
		"kind": cls.kind, "stationary": cls.stationary, "update": update,
		"additive": str(e.get("blend", "")) == "lighten", "render": str(e.get("render", "")), "velocity": _first(c, "velocity"), "rate": _first(c, "birthrate"),
		"speed": absf(_first(c, "velocity")) + 0.5 * maxf(_first(c, "randvel"), 0.0),
		# An emitter with no texture draws nothing (emitters.gd skips it); a chunk has a model instead.
		"textured": str(e.get("texture_uri", "")) != "" or str(e.get("chunk", "")) != "", "life": life, "size": size, "travel": travel,
		"rate_up": _first(c, "birthrate") > 0.0,
		# A chunk emitter whose model has no mesh throws nothing (a few name another effect).
		"chunk_mesh": _chunk_has_mesh(rec, str(e.get("chunk", ""))),
		# How far one emitter's rectangle spreads, in metres (xsize and ysize are centimetres).
		"area": 0.01 * maxf(_first(c, "xsize"), _first(c, "ysize")),
		"amount": amount, "alpha": clampf(alpha, 0.0, 1.0), "length": length, "reach": [box.position.x, box.position.y, box.position.z, box.size.x, box.size.y, box.size.z],
	}


func _chunk_has_mesh(rec: Dictionary, chunk: String) -> bool:
	if chunk == "":
		return false
	var path := assets.path_join(str(rec.get("file", ""))).get_base_dir().path_join(chunk.to_lower() + ".glb")
	var key := "chunk|" + path
	if not _traits.has(key):
		_traits[key] = FileAccess.file_exists(path) and not (read_json(path).get("meshes", []) as Array).is_empty()
	return _traits[key]


func _traits_of(rec: Dictionary, uri: String) -> Dictionary:
	if uri == "":
		return {}
	var path := assets.path_join(str(rec.get("file", ""))).get_base_dir().path_join(uri).simplify_path()
	if not _traits.has(path):
		var img: Image = Image.load_from_file(path) if FileAccess.file_exists(path) else null
		_traits[path] = FX.texture_traits(img) if img != null else {}
	return _traits[path]


# The mean and spread of a texture's brightness on a 32 x 32 grid (an unreadable one: zeros).
func _image_stats(rec: Dictionary, uri: String) -> Dictionary:
	var path := assets.path_join(str(rec.get("file", ""))).get_base_dir().path_join(uri).simplify_path()
	var key := "stats|" + path
	if not _traits.has(key):
		var out := {"mean": 0.0, "sd": 0.0}
		var img: Image = Image.load_from_file(path) if FileAccess.file_exists(path) else null
		if img != null and not img.is_empty() and not img.is_compressed():
			var sum := 0.0
			var sum2 := 0.0
			var n := 32 * 32
			for j in 32:
				for i in 32:
					var px := img.get_pixel(i * img.get_width() / 32, j * img.get_height() / 32)
					var l := px.r * 0.2126 + px.g * 0.7152 + px.b * 0.0722
					sum += l
					sum2 += l * l
			out["mean"] = sum / n
			out["sd"] = sqrt(maxf(sum2 / n - (sum / n) * (sum / n), 0.0))
		_traits[key] = out
	return _traits[key]


# ---- ranking ----

func _put(id: String, rows: Array) -> void:
	# rows: [score, resref, focus, note]
	rows.sort_custom(func(a: Array, b: Array) -> bool: return a[0] < b[0] or (a[0] == b[0] and str(a[1]) < str(b[1])))
	var list: Array = []
	for r in rows:
		if list.size() >= TOP:
			break
		list.append({"resref": r[1], "focus": r[2], "note": r[3]})
	candidates[id] = list


func _scan() -> void:
	candidates = {}
	var rows: Array = []
	var names: Array = _index.get("models", {}).keys()
	names.sort()
	var done := 0
	for resref in names:
		var rec: Dictionary = _index.models[resref]
		var js := read_json(assets.path_join(str(rec.get("file", ""))))
		if not js.is_empty():
			var facts := _facts(str(resref), rec, js)
			facts["rec"] = rec
			rows.append(facts)
		done += 1
		if done % 500 == 0:
			print("effects_gallery: scanned %d of %d" % [done, names.size()])
	_rank_emitters(rows)
	_rank_other(rows)
	_verify(rows)


# How much of the picture an emitter fills: the particles alive at once times the area of one,
# times how opaque they get.
# Sparks are streaks (six widths long), lightning is a ribbon.
static func _presence(e: Dictionary) -> float:
	if not bool(e.textured):
		return 0.0
	if e.kind == FX.CHUNK:
		# Debris is flung and keeps coming: a bubble that drifts at 0.1 m/s is no debris, and an emitter
		# with no birth rate is fired by an animation clip (a rockfall): the gallery plays the clips, and
		# the emitter counts as a burst of a few.
		if float(e.speed) < 2.0 or not bool(e.chunk_mesh):
			return 0.0
		return float(e.amount) * float(e.speed) if bool(e.rate_up) else 4.0 * float(e.speed)
	var size := minf(float(e.size), 3.0)
	if e.kind == FX.SPARKS:
		return float(e.amount) * size * size * FX.STREAK * float(e.alpha)
	if e.kind == FX.LIGHTNING:
		return maxf(float(e.length), 0.6) * maxf(size, 0.05) * 6.0
	return float(e.amount) * size * size * float(e.alpha)


# How long the longest side of the box all emitters of a model fill is.
static func _reach_of(r: Dictionary) -> float:
	var box := AABB()
	var first := true
	for e in r.emitters:
		if str(e.update) not in ["fountain", "single", "lightning"]:
			continue
		var a: Array = e.reach
		var b := AABB(Vector3(a[0], a[1], a[2]), Vector3(a[3], a[4], a[5]))
		box = b if first else box.merge(b)
		first = false
	return 0.0 if first else maxf(box.size.x, maxf(box.size.y, box.size.z))


# The scale penalty of a model: a whole room is no close-up of a vent in it, a field of emitters
# sprawling over 40 m is no single effect. 1 for a small clean model, going down.
static func _scale_factor(r: Dictionary) -> float:
	var f := 1.0
	if r.has_mesh:
		f *= 1.0 if r.extent <= 8.0 else (0.4 if r.extent <= 30.0 else 0.1)
	var reach := _reach_of(r)
	return f * (1.0 if reach <= 15.0 else (0.4 if reach <= REACH_MAX else 0.05))


func _rank_emitters(rows: Array) -> void:
	var table := {
		"smoke": ["smoke", "fountain", false], "smoke_still": ["smoke", "fountain", true],
		"steam": ["steam", "fountain", false], "cloud": ["cloud", "fountain", false],
		"fire": ["fire", "fountain", false], "sparks": ["sparks", "fountain", false],
		"glow": ["glow", "single", false], "cards": ["foliage", "single", false],
		"lightning": ["lightning", "", false], "chunks": ["chunk", "fountain", false],
	}
	for id in table:
		var want: Array = table[id]
		var related: Array = RELATED.get(id, [want[0]])
		var out: Array = []
		for r in rows:
			var hits := 0
			var here := 0.0
			var other := 0.0
			var kin := 0.0
			var far := false
			var projectile := false
			for e in r.emitters:
				# A weapon's bolt (one additive streak that flies with the model) is no fire, glow or spark.
				if e.update == "explosion" and bool(e.additive) and e.render == "motion_blur" and float(e.velocity) == 0.0 and float(e.rate) <= 2.0:
					projectile = true
			for e in r.emitters:
				var is_match: bool = e.kind == want[0] and (want[1] == "" or e.update == want[1]) and (e.kind != "smoke" or bool(e.stationary) == bool(want[2]))
				# A glow is a sprite facing the camera; one laid on a fixed axis is a projection.
				if id == "glow" and e.render != "normal":
					is_match = false
				if is_match:
					hits += 1
					here += _presence(e)
					far = far or (float(e.travel) > REACH_MAX and e.kind != FX.CHUNK)
					# A flame comes from a point or a small bed; a rectangle of many metres is a wall of light.
					far = far or (id in ["fire", "sparks"] and float(e.area) > 4.0)
				elif e.kind in related:
					kin += _presence(e)
				else:
					other += _presence(e)
			# A fire that is only a sliver of the picture (a few embers on a weapon) is no example.
			if id == "fire" and here < 3.0:
				continue
			if hits == 0 or far or here <= 0.0 or projectile:
				continue
			# A model whose other emitters dominate the picture is not an example of this one: the
			# matching ones must be its main emitters (at least 70 percent of what it draws), and a
			# model sprawling over more than 40 m is no close-up. Lightning keeps the plain ranking.
			# Emitters of a kindred class (smoke with fire, sparks with glow) do not count against it.
			var share := (here + kin) / (here + kin + other)
			var sprawl: bool = _reach_of(r) > REACH_MAX and id not in ["cards", "glow", "chunks"]
			if id not in ["lightning", "chunks"] and (share < float(SHARE.get(id, 0.7)) or sprawl):
				continue
			var score := here * share * _scale_factor(r)
			out.append([-score, r.resref, [], "%d of %d emitters, presence %.1f" % [hits, r.emitters.size(), here]])
		_put(id, out)
	for pair in [["force_burst", "burst"], ["force_aura", "aura"], ["force_spiral", "spiral"]]:
		var out: Array = []
		for r in rows:
			if r.small == pair[1]:
				out.append([r.emitters.size(), r.resref, [], "classify_small"])
		_put(pair[0], out)
	var boom: Array = []
	for r in rows:
		if r.big == "explosion":
			boom.append([r.emitters.size(), r.resref, [], "classify"])
	_put("grenade", boom)

	# Debris and bursts: models whose `explosion` emitters a clip fires (placeables, wrecks), not a weapon's bolt
	# and not the grenade class above.
	var bursts: Array = []
	for r in rows:
		if r.big != "" or r.small != "" or r.emitters.is_empty() or (r.has_mesh and r.extent > 8.0):
			continue
		var drawable := 0
		var thrown := 0
		var bolt := false
		for e in r.emitters:
			if e.update != "explosion":
				continue
			if bool(e.additive) and e.render == "motion_blur" and float(e.velocity) == 0.0 and float(e.rate) <= 2.0:
				bolt = true
			if bool(e.textured) and bool(e.rate_up) and float(e.life) > 0.0 and (e.chunk_mesh or str(e.render) != "") and (e.chunk_mesh or float(e.size) > 0.0):
				drawable += 1
				thrown += 1 if bool(e.chunk_mesh) else 0
		if drawable > 0 and not bolt:
			bursts.append([-float(drawable + 2 * thrown) - (50.0 if r.has_mesh else 0.0), r.resref, [], "%d explosion emitters, %d throw chunks" % [drawable, thrown]])
	_put("burst", bursts)


func _rank_other(rows: Array) -> void:
	var saber: Array = []
	var sky: Array = []
	var room: Array = []
	var water: Array = []
	var cycle: Array = []
	var decal: Array = []
	for r in rows:
		if r.saber and r.has_mesh:
			saber.append([r.bytes, r.resref, [], "saber node"])
		if r.has_mesh and r.extent > HUGE:
			# A sky box is a huge mesh that shows a texture with something in it: not a black or
			# flat-grey box (a GUI backdrop, a wall), not an environment-mapped sea.
			var best := 0.0
			for uri in r.sky_uris:
				var st := _image_stats(r.rec, str(uri))
				if float(st.mean) >= 0.08 and float(st.sd) >= 0.08:
					best = maxf(best, float(st.sd))
			if best > 0.0:
				sky.append([-best, r.resref, [], "sky-like mesh over %d m, texture spread %.2f" % [int(HUGE), best]])
		if r.has_mesh and r.extent <= HUGE:
			if not r.lightmap.is_empty() and r.verts >= 800 and r.verts <= 9000:
				room.append([absf(float(r.verts) - 3000.0), r.resref, [], "lightmapped room"])
			if not r.water.is_empty() and r.water_any and r.water_flat:
				var box: AABB = r.water_box
				var area := minf(box.size.x * box.size.z, 1500.0)
				var aspect := maxf(box.size.x, box.size.z) / maxf(minf(box.size.x, box.size.z), 1.0)
				# A pool you can look across, not a long channel.
				area *= minf(1.0, 3.0 / aspect)
				if area >= 12.0:
					water.append([-area, r.resref, r.water.slice(0, 8), "real water, %d x %d m" % [int(box.size.x), int(box.size.z)]])
			if not r.cycle.is_empty():
				cycle.append([r.bytes, r.resref, r.cycle.slice(0, 8), "flipbook surface"])
			if not r.decal.is_empty():
				decal.append([r.bytes, r.resref, r.decal.slice(0, 8), "blended double-sided surface"])
	_put("saber", saber)
	# The sky rule of the game (fx_atmosphere.gd `is_sky_surface`) needs the loaded materials: `_verify`.
	_sky_pre = sky
	_put("lightmap", room)
	_put("water", water)
	_put("flipbook", cycle)
	_put("decal", decal)


# Candidates that need a load to be told: force fields, holograms, creature bodies, bolts and flashes.
func _verify(rows: Array) -> void:
	var holo: Array = []
	var forced: Array = []
	var body: Array = []
	var bolts: Array = []
	var flashes: Array = []
	var tracked: Array = []
	var skinned: Array = []
	for r in rows:
		if r.has_mesh and r.tracks > 0:
			tracked.append(r)
		if r.has_mesh and r.skinned and r.extent >= 1.4 and r.extent <= 2.6 and r.verts >= 1500:
			skinned.append(r)
	tracked.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.verts < b.verts)
	skinned.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return a.verts > b.verts)
	for r in tracked.slice(0, 160):
		if holo.size() >= TOP * 2 and forced.size() >= TOP * 2:
			break
		var before := int(MESH_FX.stats.holo)
		var model := _load(r.resref)
		if model != null:
			if int(MESH_FX.stats.holo) > before:
				# The content's "water" procedure is a force field's distortion; a keyed surface
				# without it is a hologram. Emitters count against both: they hide the surface.
				if not r.force.is_empty():
					forced.append([r.emitters.size() * 1000 + r.verts, r.resref, r.force.slice(0, 8), "force cage, %d emitters" % r.emitters.size()])
				elif r.skinned:
					# A hologram is a figure (a skinned model) drawn translucent by a clip's keys; a field of light or a
					# screen (no skin) is not one.
					var flicker := 0 if not r.cycle.is_empty() else 6000
					holo.append([r.emitters.size() * 1000 + flicker + r.verts, r.resref, [], "a character drawn as a hologram: translucent, keyed by a clip, %d emitters" % r.emitters.size()])
			model.free()
	# Skies: of the huge-mesh candidates, those the game itself gives a sky pass (opaque, unlit, a
	# gradient texture, a mesh of sky-box size), by loading each and asking `is_sky_surface`.
	_sky_pre.sort_custom(func(a: Array, b: Array) -> bool: return a[0] < b[0])
	var skies: Array = []
	for row in _sky_pre.slice(0, 60):
		var model := _load(str(row[1]))
		if model == null:
			continue
		var is_sky := false
		for mi in model.find_children("*", "MeshInstance3D", true, false):
			var mesh := (mi as MeshInstance3D).mesh
			if mesh == null or mesh.get_aabb().size.length() <= HUGE:
				continue
			for s in mesh.get_surface_count():
				if ATMOSPHERE.is_sky_surface(mesh.surface_get_material(s), mesh.get_aabb().size, false):
					is_sky = true
		if is_sky:
			skies.append(row)
		model.free()
	_put("sky", skies)
	for r in skinned.slice(0, 40):
		if body.size() >= TOP:
			break
		var model := _load(r.resref)
		if model != null:
			var ok := true
			var meshes := model.find_children("*", "MeshInstance3D", true, false)
			for mi in meshes:
				ok = ok and FX_DISSOLVE.apply(mi as MeshInstance3D)
			if ok and not meshes.is_empty():
				body.append([-r.verts, r.resref, [], "skinned body, plain materials"])
			model.free()
	# Bolts and flashes come from what the data says, with no load. A projectile is a model of no
	# mesh whose emitter is one additive `explosion` streak (render motion_blur) that is born in
	# place and flies with the model (velocity 0, at most 2 a second): the shape of the content's
	# five bolt models, which the converted cache does not link to ammunitiontypes.2da (that table
	# is read by the Rust adapter from the game's resources, and the gallery has no way to read it).
	# A muzzle flash is a model of no mesh whose emitters are all additive `explosion` flares that
	# live a tenth of a second or less. Dust or a sparkle of another kind is neither.
	for r in rows:
		if r.has_mesh or r.emitters.is_empty() or r.big != "":
			continue
		var streaks := 0
		var flares := 0
		for e in r.emitters:
			var explosion: bool = e.update == "explosion" and bool(e.additive)
			if explosion and e.render == "motion_blur" and float(e.velocity) == 0.0 and float(e.rate) <= 2.0:
				streaks += 1
			if explosion and float(e.life) <= 0.1 and float(e.velocity) == 0.0:
				flares += 1
		if streaks > 0:
			bolts.append([0, r.resref, [], "projectile: %d streak, %d other emitters" % [streaks, r.emitters.size() - streaks]])
		if flares == r.emitters.size() and flares >= 2:
			flashes.append([-flares, r.resref, [], "flash of %d flares" % flares])
	# The bolt models of the content come in two families that data does not tell apart (the
	# plain ones and a second set for another use); the list is by name, five of them.
	bolts.sort_custom(func(a: Array, b: Array) -> bool: return str(a[1]) < str(b[1]))
	bolts = bolts.slice(0, 5)
	_put("hologram", holo)
	_put("forcefield", forced)
	_put("creature", body)
	_put("bolt", bolts)
	_put("muzzle", flashes)


func _load(resref: String) -> Node3D:
	var path := glb_path(resref)
	if not FileAccess.file_exists(path):
		return null
	var loaded: Dictionary = CREATURE_MODEL.load_template(path, null, false, null)
	return loaded.get("node")


## What kind of thing a model is, from the file-name convention of the content (a prefix and, for
## effects, a suffix): "" when the name says nothing. Only for the gallery's note, never a rule.
static func model_type(resref: String) -> String:
	var prefixes := {
		"plc_": "a placeable (an object standing in a room)", "dor_": "a door", "w_": "a weapon's own effect",
		"fx_": "a part used by another effect", "c_": "a creature", "n_": "a character", "p_": "the player's body",
		"i_": "an item", "mgf_": "a minigame model",
	}
	for p in prefixes:
		if resref.begins_with(p):
			return prefixes[p]
	if resref.begins_with("v_"):
		var kind := "a visual effect played on a target"
		if resref.ends_with("_imp"):
			kind += " when something hits it (an impact)"
		elif resref.ends_with("_fnf"):
			kind += ", started once and left to run"
		return kind
	if resref.length() > 3 and resref[0] == "m" and resref.substr(1, 2).is_valid_int():
		return "a piece of an area (a room or its set dressing)"
	return ""
