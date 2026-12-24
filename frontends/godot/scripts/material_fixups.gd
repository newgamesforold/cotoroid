# SPDX-License-Identifier: GPL-3.0-or-later
#
# Presentation fix-ups for the materials of converted KotOR models (ADR-0004).
# glTF cannot say "additive blending", so the converter marks such materials
# with `extras.kotor.blending == "additive"` (TXI `blending additive`: dust,
# nebulae, glows, which are drawn with the colour added to what is behind and
# whose alpha is not an opacity). Godot's importer keeps the extras as
# material metadata. `apply` sets the additive blend mode and drops lighting
# on those materials; without it they are drawn as opaque dark panels, for
# example the dust layers over the windows of the end_m01aa star room.
#
# An ordinary blended material (alpha is opacity, no TXI blending) gets a depth pre-pass
# (`blend_writes_depth`), as the original writes depth for it.
#
# Call it once on the node that holds the instantiated glTF scenes, after
# they are built. Nothing here decides an outcome; it only changes how a
# surface is drawn.
#
# The additive materials of flat sheets (a pane of dust over a window is one) are
# also listed in `sheets`, as weak references, for scripts/fx_atmosphere.gd, which gives
# them a soft edge at the modern effects tiers. `sheet_serial` goes up when the list grows.
extends RefCounted

# A sheet: its thinnest side is at most this share of its middle side, which is at least
# SHEET_MIN_SIDE metres.
const SHEET_FLATNESS := 0.12
const SHEET_MIN_SIDE := 1.0

const MODERN_FX := preload("res://scripts/modern_fx.gd")

## Alpha to coverage on a cut-out surface at the modern tiers: the edge band, in alpha.
const A2C_EDGE := 0.3

## The scissored materials seen so far (weak references) and the tier version they follow.
static var scissored: Array = []
static var _scissor_version := -1
static var sheets: Array = []
static var sheet_serial := 0


# Applies the fix-ups to every MeshInstance3D below `root`. Returns the number
# of materials changed.
static func apply(root: Node) -> int:
	var changed := 0
	_follow_tier()
	var done := {}
	for mesh_instance in _mesh_instances(root):
		var mesh: Mesh = mesh_instance.mesh
		if mesh == null:
			continue
		for s in mesh.get_surface_count():
			var material := mesh.surface_get_material(s)
			if not (material is StandardMaterial3D) or done.has(material):
				continue
			done[material] = true
			if _fix(material):
				changed += 1
				if _is_additive(material) and is_sheet(mesh.get_aabb().size):
					_note_sheet(material)
	return changed


# Whether a mesh of this size is a flat sheet.
static func is_sheet(size: Vector3) -> bool:
	var s := [size.x, size.y, size.z]
	s.sort()
	return s[1] >= SHEET_MIN_SIDE and s[0] <= s[1] * SHEET_FLATNESS


static func _note_sheet(material: StandardMaterial3D) -> void:
	sheets = sheets.filter(func(w): return w.get_ref() != null)
	for w in sheets:
		if w.get_ref() == material:
			return
	sheets.append(weakref(material))
	sheet_serial += 1


static func _mesh_instances(node: Node) -> Array:
	var out := []
	if node is MeshInstance3D:
		out.append(node)
	for child in node.get_children():
		out.append_array(_mesh_instances(child))
	return out


## Whether `material` is an ordinary blended surface that should still write depth: blended
## (`TRANSPARENCY_ALPHA`), mixed, not additive and not a double-sided decal. The original draws
## such a surface with depth writes on (blend SRC_ALPHA, ONE_MINUS_SRC_ALPHA,
## depth writes enabled); Godot's blended pass writes none, so the parts of one model (a
## head and its hair) drew over each other in the wrong order. A depth pre-pass writes
## depth where the surface is opaque (alpha >= 0.99) and leaves see-through texels alone.
static func blend_writes_depth(material: StandardMaterial3D) -> bool:
	if material.transparency != BaseMaterial3D.TRANSPARENCY_ALPHA:
		return false
	if material.blend_mode != BaseMaterial3D.BLEND_MODE_MIX or material.cull_mode == BaseMaterial3D.CULL_DISABLED:
		return false
	return not _is_additive(material)


static func _is_additive(material: StandardMaterial3D) -> bool:
	var extras: Variant = material.get_meta("extras") if material.has_meta("extras") else null
	if not (extras is Dictionary):
		return false
	var kotor: Variant = extras.get("kotor", null)
	return kotor is Dictionary and kotor.get("blending", "") == "additive"


static func _fix(material: StandardMaterial3D) -> bool:
	if material.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		if not material.has_meta(&"cot_scissor_seen"):
			material.set_meta(&"cot_scissor_seen", true)
			scissored.append(weakref(material))
		set_scissor_antialiasing(material, MODERN_FX.at_least(1))
	if blend_writes_depth(material):
		material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS
		return true
	if not _is_additive(material):
		return false
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	material.disable_fog = true
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	return true


## Alpha to coverage (with MSAA; Godot falls back to the plain cut without it) for a scissored
## material at the modern tiers, the original's hard cut at tier 0. The Godot setting is on the
## material, so the edge is smooth for grates, rails, foliage and hair cards alike.
static func set_scissor_antialiasing(material: StandardMaterial3D, on: bool) -> void:
	if on:
		material.alpha_antialiasing_mode = BaseMaterial3D.ALPHA_ANTIALIASING_ALPHA_TO_COVERAGE
		material.alpha_antialiasing_edge = A2C_EDGE
	else:
		material.alpha_antialiasing_mode = BaseMaterial3D.ALPHA_ANTIALIASING_OFF


## Brings the scissored materials seen so far to the current tier; called by `apply`, so a tier
## change reaches them when the next model is prepared (not instantly).
static func _follow_tier() -> void:
	if _scissor_version == MODERN_FX.version:
		return
	_scissor_version = MODERN_FX.version
	var live: Array = []
	for ref in scissored:
		var m: Variant = (ref as WeakRef).get_ref()
		if m is StandardMaterial3D:
			live.append(ref)
			set_scissor_antialiasing(m, MODERN_FX.at_least(1))
	scissored = live
