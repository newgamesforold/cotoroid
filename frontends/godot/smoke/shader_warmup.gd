# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the shader warm-up (scripts/shader_warmup.gd): the list of materials is built
# without errors at each tier, classic (tier 0) leaves out the modern-effects shaders, every entry
# is a ShaderMaterial with a compiled-able spatial shader, and `begin` does nothing headless.
# Prints SHADER_WARMUP_OK.
extends Node

const WARMUP := preload("res://scripts/shader_warmup.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("shader_warmup FAIL: %s" % what)


func _ready() -> void:
	var full := WARMUP.entries(MODERN_FX.FULL)
	var classic := WARMUP.entries(MODERN_FX.OFF)
	print("shader_warmup: %d materials at tier full, %d at classic" % [full.size(), classic.size()])
	_check(full.size() >= 20, "tier full warms at least 20 materials")
	_check(classic.size() < full.size(), "classic warms fewer than full")
	_check(classic.size() >= 4, "classic still warms the plain shaders and the halo")
	var names := {}
	for e in full:
		var m: Material = e["material"]
		_check(m is ShaderMaterial and (m as ShaderMaterial).shader != null, "%s is a shader material" % e["name"])
		_check(not names.has(e["name"]), "%s listed once" % e["name"])
		names[e["name"]] = true
	for e in classic:
		_check(not String(e["name"]).begins_with("fx_"), "classic has no %s" % e["name"])
	_check(names.has("fx_combat_bolt_core") and names.has("surface") and names.has("pick_halo"), "known shaders present")
	_check(WARMUP.begin(get_viewport()) == null, "begin is a no-op headless")
	if _failures == 0:
		print("SHADER_WARMUP_OK")
	get_tree().quit(1 if _failures > 0 else 0)
