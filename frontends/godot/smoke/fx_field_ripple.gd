# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the force-field hit ripples (scripts/fx_field_ripple.gd, the instance
# uniforms of shaders/fx_forcefield.gdshaderinc): synthetic meshes, no game content. Checks that
# `hit` ripples only marked meshes whose box (grown by the reach) holds the point, writes the
# point and an age of 0 to the mesh's first free slot and the other slot for the second hit,
# that `advance` ages the ripples and clears them after their life, that tier 0 ripples nothing,
# and that the force-field look declares the ripple and both shaders that need it include it
# (compiling is the renderer's: the windowed gallery run shows that). Prints FX_FIELD_RIPPLE_SMOKE_OK.
extends Node

const RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_field_ripple_smoke FAIL: %s" % what)


func _panel(at: Vector3, marked := true) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(2.0, 2.0)
	mi.mesh = quad
	mi.position = at
	add_child(mi)
	if marked:
		RIPPLE.mark(mi)
	return mi


func _run() -> void:
	MODERN_FX.tier = 3
	var field := _panel(Vector3(0, 1, 0))
	var other := _panel(Vector3(10, 1, 0))
	var plain := _panel(Vector3(0, 1, 5), false)
	_check(field.is_in_group(RIPPLE.FIELD_GROUP) and not plain.is_in_group(RIPPLE.FIELD_GROUP), "only marked meshes are in the group")
	_check(RIPPLE.hit(get_tree(), Vector3(0.3, 1.2, 0.0)) == 1, "a hit on the field ripples one mesh")
	var a: Vector4 = field.get_instance_shader_parameter(RIPPLE.A) if field.get_instance_shader_parameter(RIPPLE.A) is Vector4 else Vector4(0, 0, 0, -9)
	var b: Vector4 = field.get_instance_shader_parameter(RIPPLE.B) if field.get_instance_shader_parameter(RIPPLE.B) is Vector4 else Vector4(0, 0, 0, -9)
	_check((is_equal_approx(a.w, 0.0) and is_equal_approx(a.x, 0.3)) or (is_equal_approx(b.w, 0.0) and is_equal_approx(b.x, 0.3)), "the point and an age of 0 reach one slot: %s %s" % [a, b])
	_check(RIPPLE.hit(get_tree(), Vector3(50, 1, 0)) == 0, "a hit far from every field ripples nothing")
	_check(RIPPLE.hit(get_tree(), Vector3(0.0, 1.0, 5.0)) == 0, "an unmarked mesh is not a field")
	_check(RIPPLE.hit(get_tree(), Vector3(-0.4, 0.8, 0.0)) == 1, "a second hit ripples again")
	var live_before := RIPPLE.live_count()
	_check(live_before == 2, "two ripples live on the mesh (%d)" % live_before)
	RIPPLE.hit(get_tree(), Vector3(0.1, 1.0, 0.0))
	_check(RIPPLE.live_count() == 2, "a third hit replaces one: two at most per mesh (%d)" % RIPPLE.live_count())
	RIPPLE.advance(0.5)
	var aged: Vector4 = field.get_instance_shader_parameter(RIPPLE.A) if field.get_instance_shader_parameter(RIPPLE.A) is Vector4 else Vector4(0, 0, 0, -9)
	var aged_b: Vector4 = field.get_instance_shader_parameter(RIPPLE.B) if field.get_instance_shader_parameter(RIPPLE.B) is Vector4 else Vector4(0, 0, 0, -9)
	_check(is_equal_approx(maxf(aged.w, aged_b.w), 0.5 * RIPPLE.SHADER_LIFE / RIPPLE.LIFE), "ages advance at the shader's pace (%f, %f)" % [aged.w, aged_b.w])
	RIPPLE.advance(RIPPLE.LIFE)
	_check(RIPPLE.live_count() == 0, "ripples end after their life")
	var done: Vector4 = field.get_instance_shader_parameter(RIPPLE.A) if field.get_instance_shader_parameter(RIPPLE.A) is Vector4 else Vector4(0, 0, 0, 9)
	_check(done.w < 0.0, "an ended ripple's slot is cleared")
	MODERN_FX.tier = 0
	_check(RIPPLE.hit(get_tree(), Vector3(0.3, 1.2, 0.0)) == 0, "tier 0 draws the original: no ripple")
	MODERN_FX.tier = 3
	other.queue_free()
	await get_tree().process_frame
	RIPPLE.hit(get_tree(), Vector3(0.3, 1.2, 0.0))
	field.queue_free()
	await get_tree().process_frame
	RIPPLE.advance(0.1)
	_check(RIPPLE.live_count() == 0, "a freed mesh's ripples go")

	# The field look carries the ripple uniforms and both shaders that need it include the file (a
	# shader is compiled only by a renderer: the windowed gallery run is what shows it compiles).
	var include_code := FileAccess.get_file_as_string("res://shaders/fx_forcefield.gdshaderinc")
	_check(include_code.contains("instance uniform vec4 " + RIPPLE.A) and include_code.contains("instance uniform vec4 " + RIPPLE.B), "the field look declares the ripple uniforms")
	_check(include_code.contains("fx_ripple(wp, fx_hit_a)"), "and uses them")
	for shader_file in ["surface.gdshader", "model_fx.gdshader"]:
		_check(FileAccess.get_file_as_string("res://shaders/" + shader_file).contains("fx_forcefield.gdshaderinc"), shader_file + " includes the field look")
	if _failures == 0:
		print("FX_FIELD_RIPPLE_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)
