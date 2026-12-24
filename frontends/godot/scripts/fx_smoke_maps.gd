# SPDX-License-Identifier: GPL-3.0-or-later
#
# The baked smoke flipbooks (ADR-0004 section 30, `<cache_root>/fx-smoke/`) for the six-way lit smoke of
# fx_particle.gdshader (the SIXWAY define): per variant a pair of lightmaps (`pos`, `neg`) and a motion map (`mv`),
# 8 x 8 frames each, written by `cotoroid-cli assets smoke-bake`. This script reads `stamp.json` once, checks it, and
# loads each variant's three DDS files through cache_textures.gd (the one place DDS textures are read), the first
# time an emitter asks for that variant.
#
# A set that is missing, unreadable or of an unknown baker version is reported once (`push_error`, counted in
# `stats()`) and `available()` stays false: the smoke then keeps the content-texture look it had. It is never
# replaced silently, and it never stops play. Static, no autoload; `release()` lets go of it (fx_caches.gd).
#
# Where the folder is: `use_dir` (tests, the gallery), else `--fx-smoke=<dir>` on the command line, else the
# configured `cache_root` (the Rust `CotoroidMods.cache_root()`, which reads the lab configuration) plus `fx-smoke`
# when it holds a set, else the set the installer ships beside Cotoroid.exe (an exported build only).
# Presentation only: nothing here reaches the core.
extends RefCounted

const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")

## The baker versions this reader understands (`SMOKE_BAKER_VERSION` in the baker). A newer one needs a newer reader.
const KNOWN_VERSIONS := [1]
const FOLDER := "fx-smoke"

static var _dir_override := ""
static var _state := 0              # 0 not looked at yet, 1 usable, 2 reported unusable
static var _dir := ""
static var _reason := ""
static var _info := {}              # what stamp.json says: frames, mv_range, light_scale, variants (names), baker_version
static var _variants := {}          # index -> {"pos", "neg", "mv"} (Texture2D), or {} when a file would not load
static var _errors := 0
static var _fallbacks := 0


## Points the reader at the folder `dir` (the one with `stamp.json`) instead of looking for the configured one; "" goes
## back to looking. Forgets what was loaded.
static func use_dir(dir: String) -> void:
	release()
	_dir_override = dir.replace("\\", "/")


## True when a usable set is there (looks the first time).
static func available() -> bool:
	_look()
	return _state == 1


## How many variants the set has (0 when there is none).
static func variant_count() -> int:
	_look()
	return (_info.get("variants", []) as Array).size() if _state == 1 else 0


## The variant of the emitter node called `node_name`: a hash of its name modulo the number of variants, so the same
## emitter has the same smoke every run. Never a content name that decides anything else. -1 when there is no set.
static func pick(node_name: String) -> int:
	var n := variant_count()
	return -1 if n == 0 else int(absi(node_name.hash()) % n)


## What the shader needs for variant `index`: {"pos", "neg", "mv": Texture2D, "mv_range", "light_decode", "sheet"
## (Vector2), "name"}, or {} when there is no set or a file of this variant would not load (reported once).
static func maps(index: int) -> Dictionary:
	if not available() or index < 0 or index >= variant_count():
		return {}
	if not _variants.has(index):
		_variants[index] = _load_variant(index)
	var v: Dictionary = _variants[index]
	if v.is_empty():
		return {}
	var frames: Array = _info["frames"]
	return {
		"pos": v["pos"], "neg": v["neg"], "mv": v["mv"],
		"mv_range": float(_info["mv_range"]),
		# The maps hold the light times `light_scale`; the shader multiplies it back out.
		"light_decode": 1.0 / float(_info["light_scale"]),
		"sheet": Vector2(float(frames[0]), float(frames[1])),
		"name": str((_info["variants"] as Array)[index]),
	}


## The maps for the emitter called `node_name`, or {} (the caller keeps the look it had). Counts the emitters that
## wanted the set and did not get it.
static func maps_for(node_name: String) -> Dictionary:
	var m := maps(pick(node_name))
	if m.is_empty():
		_fallbacks += 1
	return m


## {"state": "ok"|"missing"|"invalid"|"unread", "dir", "reason", "variants", "errors", "fallbacks"}: for tests, the gallery's
## label and the one-line report.
static func stats() -> Dictionary:
	var state := "unread"
	if _state == 1:
		state = "ok"
	elif _state == 2:
		state = "missing" if _reason.begins_with("no ") else "invalid"
	return {"state": state, "dir": _dir, "reason": _reason,
		"variants": (_info.get("variants", []) as Array).size() if _state == 1 else 0,
		"errors": _errors, "fallbacks": _fallbacks}


## Lets go of the textures and forgets the folder (the game is quitting, or a test starts again). The directory given to
## `use_dir` stays; `use_dir("")` clears it.
static func release() -> void:
	_state = 0
	_dir = ""
	_reason = ""
	_info = {}
	_variants = {}
	_errors = 0
	_fallbacks = 0


static func _fail(reason: String, missing := false) -> void:
	_state = 2
	_reason = ("no " if missing else "") + reason
	_errors += 1
	push_error("fx_smoke_maps: %s: smoke keeps the content-texture look (%s)" % [_dir if _dir != "" else "no folder", reason])


# The folder to read: the override, `--fx-smoke=`, else the configured cache root plus FOLDER ("" when unknown).
static func _find_dir() -> String:
	if _dir_override != "":
		return _dir_override
	var config := ""
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--fx-smoke="):
			return arg.substr(11).replace("\\", "/")
		if arg.begins_with("--config="):
			config = arg.substr(9)
	if ClassDB.class_exists("CotoroidMods"):
		var mods: Object = ClassDB.instantiate("CotoroidMods")
		if mods != null:
			if config != "":
				mods.set("config_file", config)
			var root := str(mods.call("cache_root"))
			if root != "":
				var cached := root.replace("\\", "/").path_join(FOLDER)
				if FileAccess.file_exists(cached.path_join("stamp.json")):
					return cached
				var shipped := _shipped_dir()
				if shipped != "" and FileAccess.file_exists(shipped.path_join("stamp.json")):
					return shipped
				return cached
	var beside := _shipped_dir()
	if beside != "" and FileAccess.file_exists(beside.path_join("stamp.json")):
		return beside
	return ""


# The set the installer ships beside Cotoroid.exe (`tooling/package-windows.ps1`); "" in the editor, whose exe
# folder holds no game files.
static func _shipped_dir() -> String:
	if OS.has_feature("editor"):
		return ""
	return OS.get_executable_path().get_base_dir().replace("\\", "/").path_join(FOLDER)


static func _look() -> void:
	if _state != 0:
		return
	_dir = _find_dir()
	if _dir == "":
		_fail("the cache root is not known (no lab configuration found); run `cotoroid-cli assets smoke-bake`", true)
		return
	var stamp_path := _dir.path_join("stamp.json")
	if not FileAccess.file_exists(stamp_path):
		_fail("no %s; run `cotoroid-cli assets smoke-bake`" % stamp_path.get_file(), true)
		return
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(stamp_path))
	if not (parsed is Dictionary):
		_fail("stamp.json is not a JSON object")
		return
	var stamp: Dictionary = parsed
	var version: Variant = stamp.get("baker_version", null)
	if not (version is float or version is int) or not KNOWN_VERSIONS.has(int(version)):
		_fail("baker_version %s is not one this build reads (known: %s); rebuild with `cotoroid-cli assets smoke-bake`" % [str(version).trim_suffix(".0"), str(KNOWN_VERSIONS)])
		return
	var frames: Variant = stamp.get("frames", null)
	if not (frames is Array) or (frames as Array).size() != 2 or not _positive((frames as Array)[0]) or not _positive((frames as Array)[1]):
		_fail("stamp.json `frames` is not [columns, rows]")
		return
	if not _positive(stamp.get("mv_range", null)) or not _positive(stamp.get("light_scale", null)):
		_fail("stamp.json `mv_range` or `light_scale` is missing or not above zero")
		return
	var names: Variant = stamp.get("variants", null)
	if not (names is Array) or (names as Array).is_empty():
		_fail("stamp.json has no variants")
		return
	for entry in names:
		# A name becomes a file name: letters, digits, `_` and `-` only, never a path.
		var text := str(entry)
		if not (entry is String) or text == "" or not text.is_valid_filename() or text.contains(".") or text.contains("/"):
			_fail("stamp.json has a variant name that is not a plain name")
			return
	_info = {"frames": [int(frames[0]), int(frames[1])], "mv_range": float(stamp["mv_range"]),
		"light_scale": float(stamp["light_scale"]), "variants": names, "baker_version": int(version)}
	_state = 1


static func _positive(v: Variant) -> bool:
	return (v is float or v is int) and float(v) > 0.0


static func _load_variant(index: int) -> Dictionary:
	var name := str((_info["variants"] as Array)[index])
	var out := {}
	for part in ["pos", "neg", "mv"]:
		var tex := CACHE_TEXTURES.texture(_dir.path_join("%s.%s.dds" % [name, part]), false)
		if tex == null:
			_errors += 1
			push_error("fx_smoke_maps: variant %s: %s.%s.dds would not load; its smoke keeps the content-texture look" % [name, name, part])
			return {}
		out[part] = tex
	return out
