# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the six-way smoke path (scripts/fx_smoke_maps.gd, the SIXWAY define of
# shaders/fx_particle.gdshader, scripts/fx_particles.gd `_look_for_tier`). The Rust test
# (crates/cotoroid-godot/tests/smoke_sixway_smoke.rs) writes three folders and passes them:
#   --good=<dir>     a tiny synthetic fx-smoke set (stamp.json, two variants, RGBA8 DDS)
#   --bad=<dir>      the same with an unknown baker_version
#   --missing=<dir>  a folder that does not exist
# Checks:
#   - a missing set and an unknown baker_version are each reported once (error counter 1 however often asked), the
#     reader says why, and no maps are given: the smoke keeps its look
#   - the good set is found, validated (variants, frames, mv_range, light_scale) and loaded through cache_textures.gd
#   - the variant of an emitter is a function of its node name only
#   - smoke at tier 3 and 4 gets the SIXWAY shader with the maps (and no vertex light), at tier 2 the old one; fire
#     and steam never get it; tier 4 steam keeps its vertex light; `allow_sixway` turns it off and on again
#   - with no set, tier 4 smoke keeps the vertex-lit shader and the miss is counted
# Prints FX_SMOKE_SIXWAY_OK. No game content; headless, so it does not compile the shader (the shader-compile smoke and
# the windowed look do).
extends Node

const FX := preload("res://scripts/fx_particles.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const MAPS := preload("res://scripts/fx_smoke_maps.gd")
const PARTICLES := preload("res://smoke/fx_particles.gd")

var _failures := 0
var _good := ""
var _bad := ""
var _missing := ""
var _helper: Node


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--good="):
			_good = arg.substr(7)
		elif arg.begins_with("--bad="):
			_bad = arg.substr(6)
		elif arg.begins_with("--missing="):
			_missing = arg.substr(10)
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_smoke_sixway FAIL: %s" % what)


func _run() -> void:
	_check(_good != "" and _bad != "" and _missing != "", "the three folders were passed")
	_run_reader()
	_run_emitters()
	_run_without_set()
	MAPS.release()
	if _failures == 0:
		print("FX_SMOKE_SIXWAY_OK")
	get_tree().quit(0 if _failures == 0 else 1)


func _run_reader() -> void:
	MAPS.use_dir(_missing)
	_check(not MAPS.available(), "a missing folder is not a set")
	_check(not MAPS.available() and MAPS.maps_for("anything").is_empty(), "no maps from a missing folder")
	var s := MAPS.stats()
	_check(s["state"] == "missing" and int(s["errors"]) == 1, "a missing folder is reported once (%s)" % s)
	_check(int(s["fallbacks"]) == 1, "and the emitter that wanted it is counted (%s)" % s)
	MAPS.use_dir(_bad)
	_check(not MAPS.available(), "an unknown baker_version is not a set")
	s = MAPS.stats()
	_check(s["state"] == "invalid" and int(s["errors"]) == 1 and str(s["reason"]).contains("baker_version"), "and is reported once, with its reason (%s)" % s)
	_check(MAPS.pick("x") == -1 and MAPS.variant_count() == 0, "no variant from it")

	MAPS.use_dir(_good)
	_check(MAPS.available(), "the good set is found")
	_check(MAPS.variant_count() == 2, "it has two variants (%d)" % MAPS.variant_count())
	_check(int(MAPS.stats()["errors"]) == 0, "without an error")
	var seen := {}
	for n in ["puff_a", "puff_b", "puff_c", "x1", "x2", "x3", "x4"]:
		var i := MAPS.pick(n)
		_check(i >= 0 and i < 2, "%s picks a variant in range (%d)" % [n, i])
		_check(i == MAPS.pick(n), "%s picks the same every time" % n)
		seen[i] = true
	var m := MAPS.maps(0)
	_check(not m.is_empty() and m["pos"] is Texture2D and m["neg"] is Texture2D and m["mv"] is Texture2D, "variant 0 loads its three textures")
	_check(is_equal_approx(float(m.get("mv_range", 0.0)), 0.25) and is_equal_approx(float(m.get("light_decode", 0.0)), 0.5), "mv_range 0.25 and light_decode 1 / light_scale (%s)" % m.get("light_decode"))
	_check(m.get("sheet", Vector2.ZERO) == Vector2(8, 8), "the sheet is 8 x 8")
	_check(MAPS.maps(0)["pos"] == m["pos"], "the same texture object the second time")
	_check(MAPS.maps(1)["name"] == "b" and MAPS.maps(5).is_empty(), "a variant out of range gives nothing")


func _emitter_model() -> Node3D:
	_helper = PARTICLES.new()
	_helper._write_textures()
	var smoke_c := {"lifeexp": [3.0], "velocity": [1.0], "randvel": [0.3], "sizestart": [0.5], "sizemid": [1.0], "sizeend": [1.8],
		"birthrate": [6.0], "spread": [0.6], "colormid": [0.45, 0.45, 0.45], "colorstart": [0.45, 0.45, 0.45], "colorend": [0.45, 0.45, 0.45]}
	var steam_c := {"colormid": [1.0, 1.0, 1.0], "colorstart": [1.0, 1.0, 1.0], "colorend": [1.0, 1.0, 1.0], "velocity": [2.0],
		"randvel": [0.5], "lifeexp": [1.5], "sizestart": [0.3], "sizemid": [0.6], "sizeend": [1.0], "birthrate": [14.0], "spread": [0.4]}
	var fire_c := {"lifeexp": [1.0], "sizestart": [0.4], "sizemid": [0.6], "sizeend": [0.2], "velocity": [0.6], "randvel": [0.2],
		"birthrate": [18.0], "colorstart": [1.0, 1.0, 1.0], "colormid": [1.0, 1.0, 1.0], "colorend": [1.0, 1.0, 1.0], "spread": [0.5]}
	var kids := [
		_helper._fountain("puff_a", smoke_c, "normal", "normal", "soft.png"),
		_helper._fountain("puff_b", smoke_c, "normal", "normal", "soft.png", Vector3(2, 0, 0)),
		_helper._fountain("jet", steam_c, "normal", "normal", "soft.png", Vector3(4, 0, 0)),
		_helper._fountain("flame", fire_c, "lighten", "normal", "orange.png", Vector3(6, 0, 0)),
	]
	var root := Node3D.new()
	root.name = "Model"
	for kid in kids:
		root.add_child(kid)
	return root


func _material(root: Node, n: String) -> ShaderMaterial:
	return (root.get_node(n + "/ParticlesGpu") as GPUParticles3D).material_override as ShaderMaterial


func _six(root: Node, n: String) -> bool:
	return _material(root, n).shader.code.contains("#define SIXWAY")


func _lit(root: Node, n: String) -> bool:
	return _material(root, n).shader.code.contains("#define LIT")


func _run_emitters() -> void:
	MAPS.use_dir(_good)
	MODERN_FX.tier = MODERN_FX.FULL
	var root := _emitter_model()
	EMITTERS.apply(root, PARTICLES.MODEL)
	add_child(root)
	var kinds := {}
	for n in ["puff_a", "jet", "flame"]:
		var node := root.get_node(n)
		var kotor: Dictionary = node.get_meta("extras")["kotor"]
		kinds[n] = FX.classify(kotor["emitter"], kotor["static_controllers"], {})["kind"]
	_check(kinds["puff_a"] == FX.SMOKE and kinds["jet"] == FX.STEAM and kinds["flame"] in [FX.FIRE, FX.GLOW], "the emitters are smoke, steam and a fire or glow (%s)" % kinds)
	var tree := get_tree()
	FX.apply_all(tree, 3)
	_check(_six(root, "puff_a") and _six(root, "puff_b") and not _lit(root, "puff_a"), "tier 3: smoke draws the six-way shader, not lit")
	var mat := _material(root, "puff_a")
	var want := MAPS.maps(MAPS.pick("puff_a"))
	_check(mat.get_shader_parameter("map_pos") == want["pos"] and mat.get_shader_parameter("map_neg") == want["neg"] and mat.get_shader_parameter("map_mv") == want["mv"],
		"the smoke has the maps of the variant its node name picks")
	_check(mat.get_shader_parameter("sheet") == Vector2(8, 8) and is_equal_approx(float(mat.get_shader_parameter("mv_range")), 0.25), "and the stamp's sheet and range")
	_check(not _six(root, "jet") and not _six(root, "flame"), "steam and fire never draw it")
	FX.apply_all(tree, 4)
	_check(_six(root, "puff_a") and not _lit(root, "puff_a"), "tier 4: smoke draws the six-way shader instead of the vertex light")
	_check(_lit(root, "jet") and not _six(root, "jet"), "tier 4: steam keeps its vertex light")
	FX.apply_all(tree, 2)
	_check(not _six(root, "puff_a") and not _lit(root, "puff_a"), "tier 2: the old unlit shader")
	FX.apply_all(tree, 3)
	_check(_six(root, "puff_a"), "back at tier 3: six-way again")
	FX.allow_sixway(root.get_node("puff_a"), false)
	_check(not _six(root, "puff_a") and _six(root, "puff_b"), "allow_sixway(false) puts one emitter back on the old look")
	FX.allow_sixway(root.get_node("puff_a"), true)
	_check(_six(root, "puff_a"), "and allow_sixway(true) returns it")
	_check(int(MAPS.stats()["errors"]) == 0 and int(MAPS.stats()["fallbacks"]) == 0, "no error and no fallback with a set (%s)" % MAPS.stats())
	root.free()
	_helper.free()
	_helper = null


func _run_without_set() -> void:
	MAPS.use_dir(_missing)
	MODERN_FX.tier = MODERN_FX.FULL
	var root := _emitter_model()
	EMITTERS.apply(root, PARTICLES.MODEL)
	add_child(root)
	FX.apply_all(get_tree(), 3)
	_check(not _six(root, "puff_a") and not _lit(root, "puff_a"), "no set, tier 3: the old shader")
	FX.apply_all(get_tree(), 4)
	_check(not _six(root, "puff_a") and _lit(root, "puff_a"), "no set, tier 4: the vertex-lit shader it had")
	var s := MAPS.stats()
	_check(int(s["errors"]) == 1 and int(s["fallbacks"]) == 2, "one report, and the two smoke emitters counted once each (%s)" % s)
	root.free()
	_helper.free()
	_helper = null
