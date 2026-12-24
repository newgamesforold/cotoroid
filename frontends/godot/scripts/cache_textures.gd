# SPDX-License-Identifier: GPL-3.0-or-later
#
# The one place the frontend loads the asset cache's textures (ADR-0004 §24, converter v19).
#
# Two cache layouts, one switch. `<fingerprint>/stamp.json` says `converter_version`:
#   * >= 19 : `textures/<resref>.dds`, GPU-ready (BC1/BC3/BC7 or RGBA8, full mip chain, a cube map
#             is one file with six faces in Godot's order). Loaded with `ResourceLoader.load`, which
#             keeps one instance per path, so every model and script that asks gets the same
#             texture (and the same video memory).
#   * <  19 : `textures/<resref>.png` (and `<resref>.face0..5.png` for a cube map), decoded with
#             `Image.load_from_file`, mipmaps generated here.
# Item icons, portraits and other GUI pictures (`icons/<stem>.png`, ADR-0004 §21) are PNG in both
# layouts: any `.png` that is not inside a `textures/` folder is loaded as a picture.
#
# No silent fallbacks. A file whose kind does not match its cache's version (a `.dds` in a v18 cache,
# a `.png` in `textures/` of a v19 cache), a missing file, a DDS or PNG whose Image format is not one
# the converter writes, or a DDS of the wrong shape is `push_error`-ed once per path, counted in
# `stats()` (`missing`, `unknown_formats`, `mismatched`; `errors` is their sum) and answered with
# null. `probe := true` is for callers that look for a file that may legitimately be absent (the
# "01" texture fallback, a sky that may be a 2D map): the miss is counted as `probed_missing` and not
# reported.
#
# A directory with no `stamp.json` (a hand-made test cache) is read by the file's extension (`.dds`
# as v19, `.png` as v18) and counted in `no_stamp`.
#
# Presentation only; nothing here decides an outcome. Static, so tools and smokes need no autoload.
extends RefCounted

const VERSION_DDS := 19

## `Image.Format` values the converter writes in a v19 DDS: DXT1 (BC1), DXT5 (BC3), BPTC_RGBA (BC7), RGBA8.
const DDS_FORMATS: Array[int] = [17, 19, 22, 5]
## `Image.Format` values `Image.load_from_file` gives for a PNG: L8, LA8, RGB8, RGBA8.
const PNG_FORMATS: Array[int] = [0, 1, 4, 5]

static var _versions := {}     # cache dir -> converter_version (0: no readable stamp)
static var _resources := {}    # normalised path -> Resource (v19 DDS: ImageTexture or Cubemap) or null
static var _textures := {}     # "<path>|<mipmaps>" -> Texture2D or null (v18 PNG, and v19 type-checked)
static var _images := {}       # normalised path -> Image (RGBA8, shared: do not change) or null
static var _reported := {}     # "<kind>|<path>" -> true
static var _counted := {}      # path -> true (VRAM counted)
static var _stats := {}


static func _fresh_stats() -> Dictionary:
	return {
		"loaded": 0,            # distinct files turned into a texture or an image
		"loaded_dds": 0, "loaded_png": 0, "loaded_cubes": 0, "loaded_images": 0,
		"cache_hits": 0,        # answered from this loader's own cache
		"missing": 0, "unknown_formats": 0, "mismatched": 0, "errors": 0,
		"probed_missing": 0, "no_stamp": 0,
		"vram_bytes": 0,        # see vram_estimate
		"vram_bytes_dds": 0, "vram_bytes_png": 0,
	}


static func _s() -> Dictionary:
	if _stats.is_empty():
		_stats = _fresh_stats()
	return _stats


## Counters since the start (or `release()`): see `_fresh_stats`. `vram_bytes` is an ESTIMATE of the
## video memory the textures this loader created or checked hold: for a DDS the size of its blocks
## (BC1 8 bytes and BC3/BC7 16 bytes per 4 x 4 block, RGBA8 4 bytes a texel) over the mip count in
## its header, times 6 for a cube; for a PNG the `Image.get_data_size()` of the uploaded image with
## its mips, where RGB8 counts as RGBA8 because the renderer uploads RGB8 as RGBA8. The driver's
## padding of small mips is not counted, and a DDS that Godot loaded for a glTF without passing
## through this loader is not in it.
static func stats() -> Dictionary:
	return _s().duplicate()


## Lets go of every cached texture, image and counter (static variables outlive the renderer
## otherwise; called from `fx_caches.gd` when the game quits, and by tests).
static func release() -> void:
	_versions.clear()
	_resources.clear()
	_textures.clear()
	_images.clear()
	_reported.clear()
	_counted.clear()
	_stats = _fresh_stats()


# ------------------------------------------------------------------ the switch

static func _norm(path: String) -> String:
	return path.replace("\\", "/").simplify_path()


## `converter_version` of the cache directory `cache_dir` (the folder with `stamp.json`), read once;
## 0 when it has no readable stamp.
static func version_of_dir(cache_dir: String) -> int:
	var dir := _norm(cache_dir)
	if _versions.has(dir):
		return _versions[dir]
	var version := 0
	var stamp := dir.path_join("stamp.json")
	if FileAccess.file_exists(stamp):
		var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(stamp))
		if parsed is Dictionary:
			var v: Variant = parsed.get("converter_version", 0)
			if v is float or v is int:
				version = int(v)
	_versions[dir] = version
	return version


## The converter version of the cache that holds `path` (a file in `textures/`, `icons/` or
## `models/`, or a `textures/` folder itself is passed to `version_of_dir`): the nearest stamp up to
## three folders above it; 0 when there is none.
static func version_of_path(path: String) -> int:
	var dir := _norm(path).get_base_dir()
	for _i in 3:
		var v := version_of_dir(dir)
		if v > 0:
			return v
		var up := dir.get_base_dir()
		if up == dir:
			break
		dir = up
	return 0


## True when `cache_dir` (the folder with `stamp.json`) is a v19 cache.
static func is_dds_cache(cache_dir: String) -> bool:
	return version_of_dir(cache_dir) >= VERSION_DDS


## The file of texture `resref` in the cache's `textures_dir`: `<resref>.dds` in a v19 cache,
## `<resref>.png` otherwise. Does not look at the disk.
static func path_in(textures_dir: String, resref: String) -> String:
	var ext := "dds" if version_of_dir(_norm(textures_dir).get_base_dir()) >= VERSION_DDS else "png"
	return _norm(textures_dir).path_join("%s.%s" % [resref.to_lower(), ext])


static func _is_texture_folder(path: String) -> bool:
	return _norm(path).get_base_dir().get_file() == "textures"


# A message once per kind and path.
static func _report(kind: String, path: String, message: String, probe := false) -> void:
	var s := _s()
	if kind == "missing" and probe:
		s["probed_missing"] += 1
		return
	var key := "%s|%s" % [kind, path]
	if _reported.has(key):
		return
	_reported[key] = true
	s[kind] += 1
	s["errors"] += 1
	push_error("cache_textures: %s: %s" % [path.get_file(), message])


## What mode a path is read in: "dds", "png" (a texture of a v18 cache or a stamp-less folder),
## "picture" (a PNG outside `textures/`), or "" (mismatch, already reported).
static func _kind_of(path: String) -> String:
	var ext := path.get_extension().to_lower()
	var version := version_of_path(path)
	if ext == "dds":
		if version > 0 and version < VERSION_DDS:
			_report("mismatched", path, "a .dds file in a converter v%d cache (PNG layout)" % version)
			return ""
		return "dds"
	if ext == "png":
		if _is_texture_folder(path) and version >= VERSION_DDS:
			_report("mismatched", path, "a .png file in the textures folder of a converter v%d cache (DDS layout)" % version)
			return ""
		return "png" if _is_texture_folder(path) else "picture"
	_report("mismatched", path, "unknown texture file type .%s" % ext)
	return ""


# ------------------------------------------------------------------ video memory estimate

static func _block_bytes(format: int) -> int:
	match format:
		17:  # DXT1
			return 8
		19, 22:  # DXT5, BPTC_RGBA
			return 16
	return 0


## Bytes of one face of `width` x `height` in `format` over `mips` levels (top included).
static func vram_estimate(format: int, width: int, height: int, mips: int, layers := 1) -> int:
	var total := 0
	var w := maxi(1, width)
	var h := maxi(1, height)
	var block := _block_bytes(format)
	for _i in maxi(1, mips):
		if block > 0:
			total += ((w + 3) / 4) * ((h + 3) / 4) * block
		else:
			total += w * h * 4
		w = maxi(1, w >> 1)
		h = maxi(1, h >> 1)
	return total * layers


static func _count_vram(path: String, bytes: int, mode: String) -> void:
	if _counted.has(path):
		return
	_counted[path] = true
	var s := _s()
	s["vram_bytes"] += bytes
	s["vram_bytes_" + mode] += bytes


# Mip count in a DDS header (dwMipMapCount at byte 28); 1 when unreadable.
static func _dds_mips(path: String) -> int:
	var f := FileAccess.open(path, FileAccess.READ)
	if f == null or f.get_length() < 32:
		return 1
	f.seek(28)
	return maxi(1, int(f.get_32()))


# ------------------------------------------------------------------ DDS (v19)

# The Resource Godot makes of the DDS at `path`, checked: ImageTexture (2D) or Cubemap with six
# square layers, in one of DDS_FORMATS. Cached, misses too.
static func _dds(path: String, probe: bool) -> Resource:
	var key := _norm(path)
	var s := _s()
	if _resources.has(key):
		s["cache_hits"] += 1
		return _resources[key]
	var res: Resource = null
	if not FileAccess.file_exists(key):
		_report("missing", key, "file is not in the cache", probe)
	else:
		if version_of_path(key) == 0:
			s["no_stamp"] += 1
		var loaded: Resource = ResourceLoader.load(key)
		if loaded is Cubemap:
			var cube := loaded as Cubemap
			if cube.get_layers() != 6 or cube.get_width() != cube.get_height():
				_report("unknown_formats", key, "cube map is not six equal squares (%d layers, %d x %d)" % [cube.get_layers(), cube.get_width(), cube.get_height()])
			elif not DDS_FORMATS.has(int(cube.get_format())):
				_report("unknown_formats", key, "Image format %d is not one the converter writes" % int(cube.get_format()))
			else:
				res = cube
				_count_vram(key, vram_estimate(int(cube.get_format()), cube.get_width(), cube.get_height(), _dds_mips(key), 6), "dds")
				s["loaded"] += 1
				s["loaded_dds"] += 1
				s["loaded_cubes"] += 1
		elif loaded is Texture2D:
			var tex := loaded as Texture2D
			var format := -1
			if tex is ImageTexture:
				format = int((tex as ImageTexture).get_format())
			if not DDS_FORMATS.has(format):
				_report("unknown_formats", key, "Image format %d is not one the converter writes" % format)
			else:
				res = tex
				_count_vram(key, vram_estimate(format, tex.get_width(), tex.get_height(), _dds_mips(key)), "dds")
				s["loaded"] += 1
				s["loaded_dds"] += 1
		else:
			_report("unknown_formats", key, "Godot could not load the DDS")
	_resources[key] = res
	return res


# ------------------------------------------------------------------ textures

## The texture in the file `path` (`.dds` of a v19 cache, `.png` of a v18 one, or a picture),
## or null. Loaded once per path; the same instance is returned afterwards (for a DDS it is also
## the instance every glTF that names the file got). `mipmaps` applies to a PNG only (a v19 DDS
## always carries its full chain): true generates mipmaps as the v18 callers did, false uploads the
## image as it is.
static func texture(path: String, mipmaps := true, probe := false) -> Texture2D:
	if path == "":
		return null
	var key := _norm(path)
	var kind := _kind_of(key)
	if kind == "":
		return null
	if kind == "dds":
		var res := _dds(key, probe)
		if res == null:
			return null
		if res is Cubemap:
			_report("mismatched", key, "is a cube map; ask for it with cubemap()")
			return null
		return res as Texture2D
	var tkey := "%s|%s" % [key, mipmaps]
	var s := _s()
	if _textures.has(tkey):
		s["cache_hits"] += 1
		return _textures[tkey]
	var tex: Texture2D = null
	var image := _png(key, probe)
	if image != null:
		var copy := image
		if mipmaps and not copy.has_mipmaps():
			copy = image.duplicate() as Image
			copy.generate_mipmaps()
		tex = ImageTexture.create_from_image(copy)
		if not _counted.has(tkey):
			_counted[tkey] = true
			var bytes := copy.get_data_size()
			if copy.get_format() == Image.FORMAT_RGB8:
				bytes = bytes / 3 * 4
			s["vram_bytes"] += bytes
			s["vram_bytes_png"] += bytes
	_textures[tkey] = tex
	return tex


# The PNG at `key` as loaded (any of PNG_FORMATS), a shared copy: do not change it.
static func _png(key: String, probe: bool) -> Image:
	var pkey := "png|" + key
	if _images.has(pkey):
		return _images[pkey]
	var image: Image = null
	if not FileAccess.file_exists(key):
		_report("missing", key, "file is not in the cache", probe)
	else:
		if version_of_path(key) == 0:
			_s()["no_stamp"] += 1
		var loaded := Image.load_from_file(key)
		if loaded == null or loaded.is_empty():
			_report("unknown_formats", key, "the PNG could not be decoded")
		elif not PNG_FORMATS.has(int(loaded.get_format())):
			_report("unknown_formats", key, "Image format %d is not one a PNG gives" % int(loaded.get_format()))
		else:
			image = loaded
			var s := _s()
			s["loaded"] += 1
			s["loaded_png"] += 1
	_images[pkey] = image
	return image


## The texture `resref` of the cache whose `textures/` folder is `textures_dir` (the right extension
## for the cache's version), or null. See `texture`.
static func texture_in(textures_dir: String, resref: String, mipmaps := true, probe := false) -> Texture2D:
	if textures_dir == "" or resref == "":
		return null
	return texture(path_in(textures_dir, resref), mipmaps, probe)


## The cube map in the DDS file `path` (v19: faces already in Godot's order, at most 512 a side), or
## null. Same instance on every call. A v18 cache has no such file: its six face PNGs are put
## together by `surface_materials.gd`.
static func cubemap(path: String, probe := false) -> Cubemap:
	if path == "":
		return null
	var key := _norm(path)
	if _kind_of(key) != "dds":
		if key.get_extension().to_lower() != "dds":
			_report("mismatched", key, "a cube map is a .dds file in a v19 cache")
		return null
	var res := _dds(key, probe)
	if res == null:
		return null
	if not (res is Cubemap):
		_report("mismatched", key, "is a 2D texture, not a cube map")
		return null
	return res as Cubemap


## Whichever of 2D texture and cube map the DDS at `path` holds, or null.
static func dds_resource(path: String, probe := false) -> Resource:
	if path == "" or _kind_of(_norm(path)) != "dds":
		return null
	return _dds(path, probe)


# ------------------------------------------------------------------ CPU images

## The picture in `path` as an RGBA8 `Image` for code that reads or changes texels (the bump map to
## normal map conversion, texture traits, bolt profiles): a v19 DDS is decoded (BC to RGBA8, only
## the top level kept), a PNG is converted. The same Image is returned every time: duplicate it
## before changing it. Null for a missing file, a cube map or an unknown format.
static func image(path: String, probe := false) -> Image:
	if path == "":
		return null
	var key := _norm(path)
	var kind := _kind_of(key)
	if kind == "":
		return null
	var ikey := "rgba|" + key
	var s := _s()
	if _images.has(ikey):
		s["cache_hits"] += 1
		return _images[ikey]
	var out: Image = null
	if kind == "dds":
		if not FileAccess.file_exists(key):
			_report("missing", key, "file is not in the cache", probe)
		else:
			if version_of_path(key) == 0:
				s["no_stamp"] += 1
			var img := Image.new()
			var err := img.load_dds_from_buffer(FileAccess.get_file_as_bytes(key))
			if err != OK or img.is_empty():
				_report("unknown_formats", key, "the DDS could not be decoded on the CPU (error %d; a cube map has no single image)" % err)
			elif not DDS_FORMATS.has(int(img.get_format())):
				_report("unknown_formats", key, "Image format %d is not one the converter writes" % int(img.get_format()))
			else:
				if img.is_compressed():
					img.decompress()
				img.clear_mipmaps()
				img.convert(Image.FORMAT_RGBA8)
				out = img
				s["loaded_images"] += 1
	else:
		var png := _png(key, probe)
		if png != null:
			out = png.duplicate() as Image
			out.convert(Image.FORMAT_RGBA8)
			s["loaded_images"] += 1
	_images[ikey] = out
	return out


## `image` of the texture `resref` of the cache whose `textures/` folder is `textures_dir`.
static func image_in(textures_dir: String, resref: String, probe := false) -> Image:
	if textures_dir == "" or resref == "":
		return null
	return image(path_in(textures_dir, resref), probe)
