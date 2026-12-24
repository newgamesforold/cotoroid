# SPDX-License-Identifier: GPL-3.0-or-later
#
# Helpers of the lightning parts (_lightning_parts.gd): the cast's bolt budget, a designed bolt and
# the additive hand glow. Not a family (the leading "_" keeps the registry's scan off it).
extends RefCounted

const FX := preload("res://scripts/fx_lightning.gd")

## Most bolts one cast may have alive (strikes, sparks and crawls together).
const CHANNEL_CAP := 12

static var _warned := false
static var _serial := 0


## Bolts a look may still make: `n` asked, the number granted (the rest is counted, never dropped silently).
static func take(look: Node, n: int) -> int:
	var used := int(look.get_meta("fx_channels", 0))
	var give := clampi(n, 0, maxi(CHANNEL_CAP - used, 0))
	look.set_meta("fx_channels", used + give)
	if give < n:
		var kit: Node = look.get("kit")
		if kit != null:
			kit.count("lightning_channels_refused", n - give)
		if not _warned:
			_warned = true
			push_warning("fx_lightning: a cast's bolt cap (%d) refused channels; counted in stats().lightning_channels_refused" % CHANNEL_CAP)
	return give


## Bolts of a look that ended: its budget gets them back.
static func give_back(look: Node, n: int) -> void:
	if look != null and is_instance_valid(look) and n > 0:
		look.set_meta("fx_channels", maxi(int(look.get_meta("fx_channels", 0)) - n, 0))


## A soft additive sphere (a hand glow).
static func glow_mesh(color: Color) -> MeshInstance3D:
	var m := MeshInstance3D.new()
	var s := SphereMesh.new()
	s.radius = 1.0
	s.height = 2.0
	s.radial_segments = 12
	s.rings = 6
	m.mesh = s
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	mat.cull_mode = BaseMaterial3D.CULL_DISABLED
	mat.albedo_color = color
	m.material_override = mat
	m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	m.top_level = true
	return m


static func set_glow(m: MeshInstance3D, at: Vector3, radius: float, a: float, base: Color) -> void:
	m.global_position = at
	m.scale = Vector3.ONE * radius
	(m.material_override as StandardMaterial3D).albedo_color = Color(base.r, base.g, base.b, clampf(a, 0.0, 1.0))
	m.visible = a > 0.01


static func bolt(palette: String, seed: int, opts: Dictionary) -> MeshInstance3D:
	var b: MeshInstance3D = FX.make_channel(palette, opts.merged({"seed": seed}))
	if b != null:
		_serial += 1
		b.name = "Channel%d" % _serial   # not "Lightning": the scene's bolts dim each other by that name
	return b


