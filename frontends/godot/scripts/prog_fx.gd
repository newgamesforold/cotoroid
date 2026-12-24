# SPDX-License-Identifier: GPL-3.0-or-later
#
# A procedural effect of a visualeffects.2da row that draws the target's own body again, a hair
# larger, in an effect texture: the force
# shield and stealth looks. A row's `progfx_impact` or `progfx_duration` of 1401 to 1499 names the
# texture (`fx_tex_NN`; the number-to-texture rule is `combat_fx.rs` `progfx_shell_texture`, after
# KotOR.js `EffectVisualEffect.ts`). Provisional until checked against the original game:
# the reference grows the mesh by one centimetre along its normals and draws it unlit;
# the additive blend and the slow scroll are this build's own look (Godot's `grow` and a UV offset).
# A flipbook texture (`proceduretype cycle` in its TXI, as the content's shells are) plays its frames
# in place instead ("additive cycling texture overlays"; shaders/prog_shell.gdshader).
#
# Each visible mesh of the body but the weapons it holds gets a twin beside it
# (same mesh, skin and skeleton, so a skinned body moves it) with the shell material; the originals
# are not touched, so nothing else that uses their overlays is disturbed. visual_fx.gd owns the node: it ends when the effect does, and takes
# its twins with it.
extends Node3D

const BODY_TWINS := preload("res://scripts/body_twins.gd")
const CYCLE_SHADER := preload("res://shaders/prog_shell.gdshader")
const GROW := 0.01          # metres along the normals (the reference's value)
const SCROLL := Vector2(0.0, 0.35)    # texture units a second
const ALPHA := 0.85

var material: Material      # a StandardMaterial3D that scrolls, or the ShaderMaterial of a flipbook
var _twins: Array = []      # [original MeshInstance3D, twin MeshInstance3D]
var _body: Node3D
var _t := 0.0


## Draws the shell on `body` with `texture`. `grid` (columns, rows, frames a second) says it is a
## flipbook; none scrolls it. Returns how many meshes got a twin (0 when the body has nothing to draw,
## which the caller counts).
func attach(body: Node3D, texture: Texture2D, grid := Vector3.ZERO) -> int:
	_body = body
	material = _scrolling(texture) if grid.x * grid.y < 2.0 else _cycling(texture, grid)
	for found in body.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi == null or mi.mesh == null or not (mi.mesh is ArrayMesh) or mi.get_parent() == null:
			continue
		if not mi.is_visible_in_tree() or BODY_TWINS.in_held_weapon(mi, body):
			continue
		var twin := MeshInstance3D.new()
		twin.name = "ShellTwin"
		twin.set_meta("shell_twin", true)
		twin.mesh = mi.mesh
		twin.skin = mi.skin
		twin.skeleton = mi.skeleton
		twin.transform = mi.transform
		twin.layers = mi.layers
		twin.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		twin.material_override = material
		mi.get_parent().add_child(twin)
		_twins.append([mi, twin])
	return _twins.size()


static func _scrolling(texture: Texture2D) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	m.disable_fog = true
	m.albedo_texture = texture
	m.albedo_color = Color(1.0, 1.0, 1.0, ALPHA)
	m.cull_mode = BaseMaterial3D.CULL_BACK
	m.grow = true
	m.grow_amount = GROW
	m.texture_repeat = true
	return m


static func _cycling(texture: Texture2D, grid: Vector3) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = CYCLE_SHADER
	m.set_shader_parameter("frames_tex", texture)
	m.set_shader_parameter("grid", grid)
	m.set_shader_parameter("grow", GROW)
	m.set_shader_parameter("level", ALPHA)
	m.set_shader_parameter("t", 0.0)
	return m


func twin_count() -> int:
	return _twins.size()


## One frame: the shell scrolls, and a twin follows its original's visibility. False when the
## body is gone (the effect then ends).
func advance(delta: float) -> bool:
	if _body == null or not is_instance_valid(_body) or not _body.is_inside_tree():
		return false
	_t += delta
	if material is StandardMaterial3D:
		material.uv1_offset = Vector3(SCROLL.x * _t, SCROLL.y * _t, 0.0)
	else:
		material.set_shader_parameter("t", _t)
	# Untyped first: a typed assignment of a freed mesh is itself an error, before any check
	# (a body rebuilt under the effect frees its meshes; the cast bench's world reset does).
	for pair in _twins:
		var original: Variant = pair[0]
		var twin: Variant = pair[1]
		if is_instance_valid(original) and is_instance_valid(twin):
			(twin as MeshInstance3D).visible = (original as MeshInstance3D).is_visible_in_tree()
	return true


func _exit_tree() -> void:
	for pair in _twins:
		var twin: Variant = pair[1]
		if is_instance_valid(twin):
			if twin.get_parent() != null:
				twin.get_parent().remove_child(twin)
			twin.free()
	_twins.clear()
