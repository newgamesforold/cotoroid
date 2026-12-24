# SPDX-License-Identifier: GPL-3.0-or-later
#
# M0 keys of the effects redesign: which family draws a power or a script visual, by the
# profile's constant name. The families are the .gd
# files of FAMILY_DIR (each extends fx_family.gd), found by scanning the folder once: a new family
# is a new file there and edits nothing else. Files whose name starts with "_" and sub-folders are
# not scanned (a family's helpers live there).
#
# API (static):
#   REGISTRY.power_look_of("FORCE_POWER_FORCE_PUSH") -> {"family": <fx_family>, "look": "push"}
#                                                    or {} (unknown: today's drawing stays)
#   REGISTRY.visual_look_of("VFX_...")              -> the same for a script visual with no cast
#   REGISTRY.families()                              -> the family instances, by file name
#   REGISTRY.stats()                                 -> {families, powers, conflicts, bad_files}
#   REGISTRY.prepare_step()                          -> load the families in the background
#   REGISTRY.release_prepared()                      -> drop them (a scene that quits)
#   REGISTRY.reload()                                -> scan again (the smoke; a hot reload)
extends RefCounted

const FAMILY_DIR := "res://scripts/fx_redesign/families"
const FAMILY_BASE := preload("res://scripts/fx_redesign/fx_family.gd")

static var _families: Array = []
static var _powers := {}       # FORCE_POWER_* -> {family, look}
static var _visuals := {}      # VFX_* -> {family, look} or {} (cached misses too)
static var _rows := {}         # (ADR-0062 V4) VFX_* -> {family, look, power, causes}
static var _scanned := false
static var _asked := false     # `prepare_step` has asked for the family scripts
static var _pending: Array = []  # the ones still loading
static var _ahead: Array = []  # what it loaded, held until the scan has taken the families
static var _stats := {"families": 0, "powers": 0, "conflicts": 0, "bad_files": 0}


## Loads the family scripts ahead, in the engine's background loader: call every frame (the title does
## once the game scene is in, then the module scene under its loading screen). The first call asks for
## them all, the others collect what is done. Compiling them took 0.6 s in the frame that asked first
## (the first Force power of a session, or the load of a save with one running). Never
## waits: the scan loads what is not ready. Nothing headless.
static func prepare_step() -> void:
	if _scanned or DisplayServer.get_name() == "headless":
		return
	if not _asked:
		_asked = true
		for path in family_paths():
			if ResourceLoader.load_threaded_request(path) == OK:
				_pending.append(path)
	for path in _pending.duplicate():
		var status := ResourceLoader.load_threaded_get_status(path)
		if status == ResourceLoader.THREAD_LOAD_IN_PROGRESS:
			continue
		if status == ResourceLoader.THREAD_LOAD_LOADED:
			_ahead.append(ResourceLoader.load_threaded_get(path))
		_pending.erase(path)


## Lets go of the scripts loaded ahead that no scan took. A scene that quits must call it: scripts
## still held here when the engine shuts down crashed every quit from the title.
static func release_prepared() -> void:
	_ahead.clear()


static func reload() -> void:
	_scanned = false
	_scan()


static func families() -> Array:
	_scan()
	return _families


static func power_look_of(power_name: String) -> Dictionary:
	_scan()
	return _powers.get(power_name, {})


## (ADR-0062 V4) The row look of a VFX_* name: {family, look, power, causes}, or {} (see fx_family.row_looks).
static func row_look_of(vfx_name: String) -> Dictionary:
	_scan()
	return _rows.get(vfx_name, {})


static func visual_look_of(vfx_name: String) -> Dictionary:
	_scan()
	if vfx_name.is_empty():
		return {}
	if _visuals.has(vfx_name):
		return _visuals[vfx_name]
	var found := {}
	for f in _families:
		var look := str(f.visual_look(vfx_name))
		if not look.is_empty():
			found = {"family": f, "look": look}
			break
	_visuals[vfx_name] = found
	return found


static func stats() -> Dictionary:
	_scan()
	return _stats.duplicate()


## The family scripts' paths, sorted. In an exported build a script shows twice, as `name.gd.remap` and as the
## compiled `name.gdc`: only the first counts. Loaded as `.gdc` too, it was a second copy of the family, and one
## whose classes extend each other (dark_affliction.gd) did not compile.
static func family_paths() -> PackedStringArray:
	var out := PackedStringArray()
	for f in DirAccess.get_files_at(FAMILY_DIR):
		var file := String(f)
		if file.ends_with(".remap"):
			file = file.trim_suffix(".remap")
		if file.begins_with("_") or not file.ends_with(".gd"):
			continue
		var path := FAMILY_DIR.path_join(file)
		if not out.has(path):
			out.append(path)
	out.sort()
	return out


static func _scan() -> void:
	if _scanned:
		return
	_scanned = true
	_families = []
	_powers = {}
	_visuals = {}
	_rows = {}
	_stats = {"families": 0, "powers": 0, "conflicts": 0, "bad_files": 0, "rows": 0, "bad_rows": 0}
	for path in family_paths():
		var script: Variant = load(path)
		var inst: Variant = script.new() if script is Script and (script as Script).can_instantiate() else null
		if not (inst is RefCounted and (inst as Object).get_script() != null and _is_family(inst)):
			_stats["bad_files"] += 1
			push_warning("fx_registry: %s is not a family (it must extend fx_family.gd); skipped" % path)
			continue
		_families.append(inst)
		_stats["families"] += 1
		var looks: Dictionary = inst.power_looks()
		for name in looks:
			if _powers.has(name):
				_stats["conflicts"] += 1
				push_warning("fx_registry: %s is claimed by %s and %s; the first keeps it" % [name, _powers[name].family.id(), inst.id()])
				continue
			_powers[name] = {"family": inst, "look": str(looks[name])}
			_stats["powers"] += 1
		var rows: Dictionary = inst.row_looks()
		for name in rows:
			var r: Variant = rows[name]
			if not r is Dictionary or str(r.get("look", "")).is_empty():
				_stats["bad_rows"] = int(_stats.get("bad_rows", 0)) + 1
				push_warning("fx_registry: %s row %s has no look; skipped" % [inst.id(), name])
				continue
			if _rows.has(name):
				_stats["conflicts"] += 1
				push_warning("fx_registry: row %s is claimed by %s and %s; the first keeps it" % [name, _rows[name].family.id(), inst.id()])
				continue
			_rows[name] = {"family": inst, "look": str(r.look), "power": str(r.get("power", "")), "causes": r.get("causes", [])}
			_stats["rows"] = int(_stats.get("rows", 0)) + 1
	release_prepared()


static func _is_family(inst: Object) -> bool:
	var s: Script = inst.get_script()
	while s != null:
		if s == FAMILY_BASE:
			return true
		s = s.get_base_script()
	return false
