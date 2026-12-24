# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the shared texture loader (scripts/cache_textures.gd, converter v19).
#
#   godot --headless --path frontends/godot res://smoke/cache_textures.tscn -- --fixture=<dir>
#
# <dir> is what cotoroid_assets::fixture::write_texture_fixture writes: v19/assets/<fp>/ (DDS) and
# v18/assets/<fp>/ (PNG) caches of the same synthetic textures, and expect.json (per version and
# resref: kind, width, height, mips (levels, top included), godot_format, and for the cube the texel
# every face slot starts with). For both versions it checks, through the loader:
#   - the Image format, size and mip count of every texture, and that a cube map is a Cubemap with
#     six layers whose slots hold the expected colours (read back from the layers);
#   - that asking again returns the same instance, and that a glTF that names the same .dds gets
#     that very instance, whichever loaded first;
#   - image() gives an RGBA8 CPU image of the stored size;
#   - the switch: a .dds in a v18 cache, a .png in the textures folder of a v19 cache, a missing
#     file and an Image format the converter does not write are errors, counted, and answer null;
#     a probe of a file that may be absent is counted apart and is not an error;
#   - the sky of the surface materials loads the cube map in both layouts.
# Prints CACHE_TEXTURES_OK, else the failed checks and exit code 1. The renderer is the dummy one:
# what it cannot answer is said in a line starting "note:" and is not counted as a pass.
extends Node

const CT := preload("res://scripts/cache_textures.gd")
const SURFACES := preload("res://scripts/surface_materials.gd")

var _failures := 0
var _checks := 0


func _check(ok: bool, what: String) -> void:
	_checks += 1
	if not ok:
		_failures += 1
		printerr("cache_textures FAIL: %s" % what)


func _arg(name: String) -> String:
	for a in OS.get_cmdline_user_args():
		if a.begins_with("--%s=" % name):
			return a.substr(name.length() + 3)
	return ""


# The cache directory <fixture>/<version>/assets/<LATEST>.
func _cache(fixture: String, version: String) -> String:
	var assets := fixture.path_join(version).path_join("assets")
	var latest := FileAccess.get_file_as_string(assets.path_join("LATEST")).strip_edges()
	return assets.path_join(latest)


# expect.json entry for a resref and a version, in either nesting.
func _entry(expect: Dictionary, version: String, resref: String) -> Dictionary:
	for key in [version, version.trim_prefix("v")]:
		var by_version: Variant = expect.get(key, null)
		if by_version is Dictionary and by_version.has(resref):
			return by_version[resref]
	var by_resref: Variant = expect.get(resref, null)
	if by_resref is Dictionary:
		for key in [version, version.trim_prefix("v")]:
			if by_resref.has(key):
				return by_resref[key]
	return {}


# The expected texel (r, g, b, a bytes) of each of the six Godot slots (+X -X +Y -Y +Z -Z):
# `slot_colours` of the fixture's expect.json (`file_face_colours` are by file face, not slot).
func _slot_texels(entry: Dictionary) -> Array:
	var v: Variant = entry.get("slot_colours", [])
	if v is Array and v.size() == 6 and v[0] is Array and (v[0] as Array).size() == 4:
		return v
	return []


func _near(c: Color, rgba: Array, tolerance := 6) -> bool:
	return absi(c.r8 - int(rgba[0])) <= tolerance and absi(c.g8 - int(rgba[1])) <= tolerance \
			and absi(c.b8 - int(rgba[2])) <= tolerance and absi(c.a8 - int(rgba[3])) <= tolerance


func _ready() -> void:
	var fixture := _arg("fixture")
	if fixture == "" or not DirAccess.dir_exists_absolute(fixture):
		printerr("cache_textures FAIL: --fixture=<dir> is missing or not a directory")
		get_tree().quit(1)
		return
	var expect: Variant = JSON.parse_string(FileAccess.get_file_as_string(fixture.path_join("expect.json")))
	if not (expect is Dictionary):
		printerr("cache_textures FAIL: expect.json is missing or not an object")
		get_tree().quit(1)
		return
	CT.release()
	var dds_dir := _cache(fixture, "v19")
	var png_dir := _cache(fixture, "v18")
	_check(CT.version_of_dir(dds_dir) >= 19 and CT.is_dds_cache(dds_dir), "v19 stamp read: %d" % CT.version_of_dir(dds_dir))
	_check(CT.version_of_dir(png_dir) < 19 and CT.version_of_dir(png_dir) > 0 and not CT.is_dds_cache(png_dir), "v18 stamp read: %d" % CT.version_of_dir(png_dir))
	_check(CT.path_in(dds_dir.path_join("textures"), "FX_BC1").ends_with("textures/fx_bc1.dds"), "v19 path is .dds, lower-cased")
	_check(CT.path_in(png_dir.path_join("textures"), "fx_bc1").ends_with("textures/fx_bc1.png"), "v18 path is .png")

	_gltf_shares_texture(dds_dir)
	var kinds := {}
	for version in ["v19", "v18"]:
		kinds[version] = _textures(version, _cache(fixture, version), expect)
	_sky(dds_dir, "v19")
	_sky(png_dir, "v18")
	_switch(fixture, dds_dir, png_dir)

	var stats := CT.stats()
	print("cache_textures: stats %s" % JSON.stringify(stats))
	_check(int(stats["loaded_dds"]) >= 6 and int(stats["loaded_png"]) >= 6, "both layouts were loaded (%d dds, %d png)" % [stats["loaded_dds"], stats["loaded_png"]])
	_check(int(stats["vram_bytes_dds"]) > 0 and int(stats["vram_bytes_png"]) > 0, "video memory estimated for both")
	_check(int(stats["cache_hits"]) > 0, "second requests were cache hits")
	CT.release()
	_check(int(CT.stats()["loaded"]) == 0, "release() resets the counters")

	if _failures == 0:
		print("CACHE_TEXTURES_OK: %d checks; v19 and v18 caches load through one loader" % _checks)
		get_tree().quit(0)
	else:
		printerr("cache_textures: %d of %d checks failed" % [_failures, _checks])
		get_tree().quit(1)


# ---- every fixture texture of one cache ----

func _textures(version: String, cache_dir: String, expect: Dictionary) -> int:
	var tex_dir := cache_dir.path_join("textures")
	var seen := 0
	for resref in ["fx_bc1", "fx_bc3", "fx_bc7", "fx_grey", "fx_odd", "fx_cube"]:
		var e := _entry(expect, version, resref)
		if e.is_empty():
			_check(false, "%s %s: no expect.json entry" % [version, resref])
			continue
		seen += 1
		var label := "%s %s" % [version, resref]
		var path := CT.path_in(tex_dir, resref)
		if str(e.get("kind", "2d")) == "cube":
			_cube(version, label, cache_dir, path, e)
			continue
		var tex := CT.texture_in(tex_dir, resref)
		_check(tex != null and tex is Texture2D, "%s: loads as a Texture2D" % label)
		if tex == null:
			continue
		_check(tex.get_width() == int(e.width) and tex.get_height() == int(e.height), "%s: size %dx%d" % [label, tex.get_width(), tex.get_height()])
		_check(CT.texture_in(tex_dir, resref) == tex and CT.texture(path) == tex, "%s: the same instance every time" % label)
		var format := int((tex as ImageTexture).get_format()) if tex is ImageTexture else -1
		_check(format == int(e.godot_format), "%s: Image format %d, expected %d" % [label, format, int(e.godot_format)])
		# A v18 PNG has one level; the loader generates the chain down to 1x1 (the v18 behaviour).
		_mips(label, tex, int(e.mips) if version == "v19" else _full_chain(int(e.width), int(e.height)), version == "v19")
		var img := CT.image_in(tex_dir, resref)
		_check(img != null and img.get_format() == Image.FORMAT_RGBA8, "%s: image() is RGBA8" % label)
		if img != null:
			_check(img.get_width() == int(e.width) and img.get_height() == int(e.height) and not img.has_mipmaps(), "%s: image() has the stored size, no mips" % label)
			_check(CT.image_in(tex_dir, resref) == img, "%s: image() is cached" % label)
	_check(seen == 6, "%s: all six fixture textures were in expect.json" % version)
	if version == "v18":
		# A caller that asks for no mipmaps gets none from a PNG.
		var flat := CT.texture_in(tex_dir, "fx_bc1", false)
		_check(flat != null and flat != CT.texture_in(tex_dir, "fx_bc1", true), "v18: mipmaps true and false are different textures")
		var flat_image := flat.get_image() if flat != null else null
		if flat_image != null:
			_check(not flat_image.has_mipmaps(), "v18: no mipmaps when not asked for")
	return seen


static func _full_chain(w: int, h: int) -> int:
	var n := 1
	while w > 1 or h > 1:
		w = maxi(1, w >> 1)
		h = maxi(1, h >> 1)
		n += 1
	return n


# Mip count: through the texture's Image where the renderer gives it back, else the file.
func _mips(label: String, tex: Texture2D, expected: int, is_dds: bool) -> void:
	var image := tex.get_image()
	if image != null and not image.is_empty():
		var levels := image.get_mipmap_count() + 1   # Godot's count leaves out the top level
		_check(levels == expected, "%s: %d mip levels (top included), expected %d" % [label, levels, expected])
	else:
		print("note: %s: the renderer returned no image; mip count not checked through the texture" % label)
		if is_dds:
			var f := FileAccess.open(tex.resource_path, FileAccess.READ)
			if f != null:
				f.seek(28)
				_check(int(f.get_32()) == expected, "%s: mip count in the DDS header" % label)


func _cube(version: String, label: String, cache_dir: String, path: String, e: Dictionary) -> void:
	var texels := _slot_texels(e)
	var cube: Cubemap = null
	if version == "v19":
		cube = CT.cubemap(path)
		_check(cube != null and CT.cubemap(path) == cube, "%s: a Cubemap, the same instance every time" % label)
		_check(CT.texture(path) == null, "%s: asking for it as a 2D texture is refused" % label)
		_check(CT.stats()["mismatched"] >= 1, "%s: ...and counted" % label)
	else:
		# v18: the six face PNGs, put together by the surface materials (the sky path).
		var surfaces := SURFACES.new()
		surfaces.texture_dir = cache_dir.path_join("textures")
		var sky := surfaces.sky_for("fx_cube")
		if sky != null:
			cube = (sky.sky_material as ShaderMaterial).get_shader_parameter("env_cube") as Cubemap
	_check(cube != null, "%s: cube map built" % label)
	if cube == null:
		return
	_check(cube.get_layers() == 6, "%s: six layers" % label)
	_check(cube.get_width() == int(e.width) and cube.get_height() == int(e.height), "%s: size %dx%d" % [label, cube.get_width(), cube.get_height()])
	# A v18 cube is built from RGBA8 copies of the face PNGs (surface_materials.gd `cube_faces`),
	# whatever the PNGs hold; a v19 cube keeps the DDS's own format.
	var want_format := int(e.godot_format) if version == "v19" else Image.FORMAT_RGBA8
	_check(int(cube.get_format()) == want_format, "%s: Image format %d, expected %d" % [label, int(cube.get_format()), want_format])
	if texels.is_empty():
		print("note: %s: expect.json has no face texels; slot colours not checked" % label)
		return
	if version == "v19":
		_check_file_faces(label, path, cube, texels)
	else:
		# v18: the slot images the surface materials build from the face PNGs, read on the CPU.
		var faces: Array = []
		for i in 6:
			faces.append(CT.image(cache_dir.path_join("textures/fx_cube.face%d.png" % i)))
		var slots := SURFACES.new().cube_faces(faces)
		_check(slots.size() == 6, "%s: six slot images from the face PNGs" % label)
		for slot in slots.size():
			var c: Color = (slots[slot] as Image).get_pixel(0, 0)
			_check(_near(c, texels[slot]), "%s: slot %d top-left is %s, expected %s" % [label, slot, c.to_html(true), str(texels[slot])])
	var checked := 0
	for slot in 6:
		var layer := cube.get_layer_data(slot)
		if layer == null or layer.is_empty():
			continue
		if layer.is_compressed():
			layer.decompress()
		checked += 1
		_check(_near(layer.get_pixel(0, 0), texels[slot]), "%s: slot %d top-left is %s, expected %s" % [label, slot, layer.get_pixel(0, 0).to_html(true), str(texels[slot])])
	if checked == 0:
		print("note: %s: the dummy renderer returns no layer data from the Cubemap itself; the colours were read from the file / face images instead" % label)
	else:
		_check(checked == 6, "%s: all six layers were readable (%d)" % [label, checked])


# The faces as stored in the file, decoded on the CPU (the renderer cannot hand a layer back):
# header 148 bytes (magic, header, DX10 header), then face 0..5, each with its whole mip chain.
func _check_file_faces(label: String, path: String, cube: Cubemap, texels: Array) -> void:
	var bytes := FileAccess.get_file_as_bytes(path)
	var w := cube.get_width()
	var h := cube.get_height()
	var format := int(cube.get_format())
	var mips := bytes.decode_u32(28)
	var face_bytes := CT.vram_estimate(format, w, h, mips)
	_check(bytes.size() == 148 + 6 * face_bytes, "%s: file size is header + 6 faces x %d bytes (%d)" % [label, face_bytes, bytes.size()])
	if texels.is_empty() or bytes.size() != 148 + 6 * face_bytes:
		return
	for slot in 6:
		var face := Image.create_from_data(w, h, true, format, bytes.slice(148 + slot * face_bytes, 148 + (slot + 1) * face_bytes))
		if face == null or face.is_empty():
			_check(false, "%s: face %d of the file cannot be read" % [label, slot])
			continue
		if face.is_compressed():
			face.decompress()
		_check(_near(face.get_pixel(0, 0), texels[slot]), "%s: file face %d top-left is %s, expected %s" % [label, slot, face.get_pixel(0, 0).to_html(true), str(texels[slot])])


# ---- the surface materials' sky: cube map in both layouts ----

func _sky(cache_dir: String, version: String) -> void:
	var surfaces := SURFACES.new()
	surfaces.texture_dir = cache_dir.path_join("textures")
	var sky := surfaces.sky_for("fx_cube")
	_check(sky != null and surfaces.stats.sky_envmaps == 1, "%s: sky_for builds a sky from the cube map" % version)
	_check(surfaces.sky_for("fx_cube") == sky, "%s: sky_for is cached" % version)
	var before := int(CT.stats()["errors"])
	_check(surfaces.sky_for("fx_not_there") == null, "%s: sky_for of a map the cache lacks is null" % version)
	_check(int(CT.stats()["errors"]) == before, "%s: ...without an error (it is a probe)" % version)
	# A 2D map: the flat texture is the sky.
	var flat := surfaces.sky_for("fx_bc7")
	_check(flat != null and (flat.sky_material as ShaderMaterial).get_shader_parameter("env_tex") is Texture2D, "%s: sky_for of a 2D map" % version)


# ---- a glTF gets the loader's texture ----

func _gltf_shares_texture(dds_dir: String) -> void:
	var models := dds_dir.path_join("models")
	DirAccess.make_dir_recursive_absolute(models)
	var tex_dir := dds_dir.path_join("textures")
	# Loader first, then the glTF.
	var first := CT.texture_in(tex_dir, "fx_bc1")
	var from_gltf := _gltf_albedo(models, "fx_bc1")
	_check(first != null and from_gltf == first, "glTF after the loader: the same texture instance")
	# glTF first, then the loader.
	var from_gltf2 := _gltf_albedo(models, "fx_grey")
	var second := CT.texture_in(tex_dir, "fx_grey")
	_check(second != null and from_gltf2 == second, "glTF before the loader: the same texture instance")
	if from_gltf2 is ImageTexture:
		_check(DDS_OK.has(int((from_gltf2 as ImageTexture).get_format())), "glTF's texture is in a converter format")


const DDS_OK := [17, 19, 22, 5]


# Loads a one-triangle glTF in `models/` whose material uses ../textures/<resref>.dds; returns its
# albedo texture (null when it could not be loaded).
func _gltf_albedo(models: String, resref: String) -> Texture2D:
	var positions := PackedFloat32Array([0, 0, 0, 1, 0, 0, 0, 1, 0])
	var uvs := PackedFloat32Array([0, 0, 1, 0, 0, 1])
	var bytes := positions.to_byte_array()
	bytes.append_array(uvs.to_byte_array())
	var doc := {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
		"meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
		"materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
		"textures": [{"source": 0}],
		"images": [{"uri": "../textures/%s.dds" % resref}],
		"buffers": [{"byteLength": bytes.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(bytes)}],
		"bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}],
		"accessors": [
			{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
			{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
		],
	}
	var path := models.path_join("tri_%s.gltf" % resref)
	var f := FileAccess.open(path, FileAccess.WRITE)
	f.store_string(JSON.stringify(doc))
	f.close()
	var gltf := GLTFDocument.new()
	var state := GLTFState.new()
	if gltf.append_from_file(path, state) != OK:
		_check(false, "glTF %s: append_from_file" % resref)
		return null
	var scene := gltf.generate_scene(state)
	if scene == null:
		_check(false, "glTF %s: generate_scene" % resref)
		return null
	var tex: Texture2D = null
	for node in scene.find_children("*", "MeshInstance3D", true, false):
		var mesh := (node as MeshInstance3D).mesh
		var material := mesh.surface_get_material(0) as BaseMaterial3D if mesh != null else null
		if material != null:
			tex = material.albedo_texture
	scene.free()
	_check(tex != null, "glTF %s: the material has an albedo texture" % resref)
	return tex


# ---- the switch: wrong layout, missing, unknown format ----

func _switch(fixture: String, dds_dir: String, png_dir: String) -> void:
	var root := fixture.path_join("switch")
	var old_cache := root.path_join("old")      # stamp 18, with a .dds in it
	var new_cache := root.path_join("new")      # stamp 19, with a .png in textures/
	for dir in [old_cache, new_cache]:
		DirAccess.make_dir_recursive_absolute(dir.path_join("textures"))
	_write(old_cache.path_join("stamp.json"), JSON.stringify({"converter_version": 18}).to_utf8_buffer())
	_write(new_cache.path_join("stamp.json"), JSON.stringify({"converter_version": 19}).to_utf8_buffer())
	_write(old_cache.path_join("textures/wrong.dds"), FileAccess.get_file_as_bytes(dds_dir.path_join("textures/fx_bc1.dds")))
	_write(new_cache.path_join("textures/wrong.png"), FileAccess.get_file_as_bytes(png_dir.path_join("textures/fx_bc1.png")))
	# A DDS in a format the converter never writes (half-float RGBA).
	var odd := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	odd.convert(Image.FORMAT_RGBAH)
	_write(new_cache.path_join("textures/halffloat.dds"), odd.save_dds_to_buffer())

	var bad := func(what: String, got: Variant, key: String, before: Dictionary) -> void:
		_check(got == null, "%s: answers null" % what)
		_check(int(CT.stats()[key]) == int(before[key]) + 1, "%s: counted in %s" % [what, key])
		_check(int(CT.stats()["errors"]) == int(before["errors"]) + 1, "%s: counted as an error" % what)
	var before := CT.stats()
	bad.call("a .dds in a v18 cache", CT.texture(old_cache.path_join("textures/wrong.dds")), "mismatched", before)
	_check(CT.texture(old_cache.path_join("textures/wrong.dds")) == null, "the same again")
	_check(int(CT.stats()["errors"]) == int(before["errors"]) + 1, "an error is counted once per path")
	before = CT.stats()
	bad.call("a .png in the textures folder of a v19 cache", CT.texture(new_cache.path_join("textures/wrong.png")), "mismatched", before)
	_check(CT.image(new_cache.path_join("textures/wrong.png")) == null, "image() refuses it too")
	before = CT.stats()
	bad.call("a missing file", CT.texture_in(dds_dir.path_join("textures"), "fx_nothing"), "missing", before)
	before = CT.stats()
	_check(CT.texture_in(dds_dir.path_join("textures"), "fx_nothing_either", true, true) == null, "a probe of a missing file is null")
	_check(int(CT.stats()["probed_missing"]) == int(before["probed_missing"]) + 1 and int(CT.stats()["errors"]) == int(before["errors"]), "a probe is counted apart, not an error")
	before = CT.stats()
	bad.call("a DDS in an unknown Image format", CT.texture_in(new_cache.path_join("textures"), "halffloat"), "unknown_formats", before)
	# A picture (a PNG outside textures/) is fine in both layouts.
	var pictures := root.path_join("icons")
	DirAccess.make_dir_recursive_absolute(pictures)
	_write(pictures.path_join("i_x.png"), FileAccess.get_file_as_bytes(png_dir.path_join("textures/fx_bc1.png")))
	before = CT.stats()
	_check(CT.texture(pictures.path_join("i_x.png"), false) != null, "a PNG outside textures/ is a picture and loads")
	_check(int(CT.stats()["errors"]) == int(before["errors"]), "...without an error")


func _write(path: String, bytes: PackedByteArray) -> void:
	var f := FileAccess.open(path, FileAccess.WRITE)
	if f == null:
		_check(false, "cannot write %s" % path)
		return
	f.store_buffer(bytes)
	f.close()
