# SPDX-License-Identifier: GPL-3.0-or-later
#
# M3 hand gather of the effects redesign:
# the caster's beat from CastStarted to the release, on the casting hand(s) or at the chest.
# Inward motes from a 0.6 m sphere (tier 2+), a small blob at the palm growing over the gather
# (a refraction blob with a Force-blue edge, M2, edge-only at tier 1, for every preset; G-light adds
# gold motes and a warm glow, G-dark ink motes and an ink core, normal blend), and a palette glint in
# the last 0.1 s (warm white for light, crimson for dark). The gather always ends at the
# release (1.5: a creature with something on its hands is casting).
#
# API (static):
#   var g := GATHER.start(look, entity, preset, hands, gather_s, opts) -> Gather   (a part)
#       preset: "blue" (G-blue) | "light" (G-light) | "dark" (G-dark)
#       hands: "right" | "left" | "both" | "chest" (both hands drawn in to the chest)
#       opts: blob_from (m, 0.15), blob_to (m, 0.25), motes (count at tier 3, 12; halved at
#             tier 2, none at tier 1), circle (m: the blob traces a circle of this radius; 0),
#             glint (true)
#   g.points() -> Array[Vector3]   where the blobs are now (the release snaps from here)
#   g.release()                    snap out in 0.06 s (call from on_release)
#   g.cancel()                     fade out in 0.2 s (a failed cast)
#   GATHER.PRESETS                 each preset's colours, for families that add to a gather
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")

const PRESETS := {
	"blue": {"edge": PALETTE.FORCE_CORE, "glint": PALETTE.FORCE_RIM, "mote": PALETTE.FORCE_RIM, "blend": "add"},
	# Every gather is Force blue; the side adds its accent. Light:
	# gold sparks drawn in and a warm-white glint. Dark: ink wisps drawn in, an ink core inside the
	# blue blob and a crimson glint.
	"light": {"edge": PALETTE.FORCE_CORE, "glint": PALETTE.LIGHT_WHITE, "mote": PALETTE.LIGHT_HEART, "blend": "add"},
	"dark": {"edge": PALETTE.FORCE_CORE, "glint": PALETTE.DARK_CRIMSON, "mote": PALETTE.DARK_INK, "blend": "mix"},
}
const MOTE_SPHERE := 0.6
const GLINT_LEAD := 0.1


static func start(look: Node, entity: int, preset: String, hands: String, gather_s: float, opts := {}) -> Node3D:
	var g := Gather.new()
	look.add_part(g)
	g.setup(look, entity, preset if PRESETS.has(preset) else "blue", hands, gather_s, opts)
	return g


class Gather extends Node3D:
	var look: Node
	var kit: Node
	var entity := -1
	var preset := "blue"
	var parts_of: Array = []   # per hand: {part, blob, glint, motes}
	var duration := 0.25
	var age := 0.0
	var held := false
	var circle := 0.0
	var blob_from := 0.15
	var blob_to := 0.25
	var _end := -1.0   # seconds left of the snap / fade out
	var _ending := false
	var _end_len := 0.06

	func setup(owner_look: Node, who: int, which: String, hands: String, gather_s: float, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		preset = which
		duration = maxf(gather_s, 0.05)
		circle = float(opts.get("circle", 0.0))
		blob_from = float(opts.get("blob_from", 0.15))
		blob_to = float(opts.get("blob_to", 0.25))
		top_level = true
		var p: Dictionary = PRESETS[preset]
		var places: Array = ["chest"] if hands == "chest" else (["rhand", "lhand"] if hands == "both" else (["lhand"] if hands == "left" else ["rhand"]))
		var mote_n := 0
		if kit != null:
			var n := int(opts.get("motes", 12))
			mote_n = int(kit.particles(look, {2: n / 2, 3: n, 4: n})) / places.size()
		for place in places:
			var h := {"place": place}
			var d: MeshInstance3D = DISTORT.make(look, "sphere", {"radius": 1.0, "edge": p.edge, "edge_alpha": 0.0, "strength": 0.02, "body_glow": 0.03 if preset != "light" else 0.08})
			h["blob"] = d
			if preset == "dark":
				h["ink"] = _ink_blob()
			if bool(opts.get("glint", true)):
				h["glint"] = _glint(p.glint)
			h["motes"] = DUST.burst(look, _point(place), mote_n, {"shape": "sphere", "radius": MOTE_SPHERE, "speed": Vector2(0.0, 0.0),
				"gravity": 0.0, "inward": 1.2 / (minf(duration, 0.6) * minf(duration, 0.6)), "life_s": minf(duration, 0.6), "emit_s": duration,
				"size": Vector2(0.015, 0.035), "color": p.mote, "blend": p.blend, "local": true})
			parts_of.append(h)
		tick(0.0)

	func points() -> Array:
		var out: Array = []
		for h in parts_of:
			out.append(_point(str(h.place)))
		return out

	func release() -> void:
		if not _ending:
			_ending = true
			_end_len = 0.06
			_end = _end_len
			_stop_motes()
			_give_back()

	func cancel() -> void:
		if not _ending:
			_ending = true
			_end_len = 0.2
			_end = _end_len
			_stop_motes()
			_give_back()

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		var f := clampf(age / duration, 0.0, 1.0)
		var k := 1.0
		if _ending:
			_end -= dt
			k = clampf(_end / _end_len, 0.0, 1.0)
		for h in parts_of:
			var at := _point(str(h.place))
			if circle > 0.0:
				var ang := age / duration * TAU
				at += Vector3(cos(ang), sin(ang), 0.0) * circle
			var blob: Variant = h.get("blob")
			if is_instance_valid(blob) and blob is Node3D:
				(blob as Node3D).global_position = at
				var r := lerpf(blob_from, blob_to, f)
				(blob as Node3D).scale = Vector3.ONE * r
				if blob.has_method("set_fade"):
					blob.set_fade(k * smoothstep(0.0, 0.3, f))
					# the Force-blue rim shows only in the last 0.1 s (2.1 family motion)
					blob.set_param("edge_alpha", 0.5 * clampf(1.0 - (duration - age) / GLINT_LEAD, 0.0, 1.0) * k)
				else:
					var m := (blob as MeshInstance3D).material_override as StandardMaterial3D
					m.albedo_color.a = 0.6 * k * smoothstep(0.0, 0.3, f)
			var ink: Variant = h.get("ink")
			if is_instance_valid(ink) and ink is MeshInstance3D:
				(ink as Node3D).global_position = at
				(ink as Node3D).scale = Vector3.ONE * lerpf(blob_from, blob_to, f) * 0.7
				var im := (ink as MeshInstance3D).material_override as StandardMaterial3D
				im.albedo_color.a = 0.6 * k * smoothstep(0.0, 0.3, f)
			var glint: Variant = h.get("glint")
			if is_instance_valid(glint) and glint is MeshInstance3D:
				(glint as Node3D).global_position = at
				var g := clampf(1.0 - (duration - age) / GLINT_LEAD, 0.0, 1.0) * k
				var gm := (glint as MeshInstance3D).material_override as StandardMaterial3D
				gm.albedo_color.a = g
				(glint as Node3D).scale = Vector3.ONE * (0.08 + 0.06 * g)
			var motes: Variant = h.get("motes")
			if is_instance_valid(motes) and motes is Node3D:
				(motes as Node3D).global_position = at
		if _ending and _end <= 0.0:
			for h in parts_of:
				for key in ["blob", "ink", "glint"]:
					var n: Variant = h.get(key)
					if is_instance_valid(n) and n is Node:
						if n.has_method("done"):
							n.done()
						else:
							(n as Node).queue_free()
			return false
		return true

	func _point(place: String) -> Vector3:
		if kit == null or not is_instance_valid(kit):
			return global_position
		return kit.point(entity, place)

	func _give_back() -> void:
		for h in parts_of:
			var b: Variant = h.get("blob")
			if is_instance_valid(b) and b is Node and b.has_method("give_back"):
				b.give_back()

	func _stop_motes() -> void:
		for h in parts_of:
			var m: Variant = h.get("motes")
			if is_instance_valid(m) and m is Node and m.has_method("stop"):
				m.stop()

	func _ink_blob() -> MeshInstance3D:
		var m := MeshInstance3D.new()
		var s := SphereMesh.new()
		s.radius = 1.0
		s.height = 2.0
		s.radial_segments = 16
		s.rings = 8
		m.mesh = s
		var mat := StandardMaterial3D.new()
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		mat.albedo_color = Color(PALETTE.DARK_INK.r, PALETTE.DARK_INK.g, PALETTE.DARK_INK.b, 0.0)
		mat.albedo_texture = DUST.soft_texture()
		mat.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
		m.material_override = mat
		m.top_level = true
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(m)
		return m

	func _glint(c: Color) -> MeshInstance3D:
		var m := MeshInstance3D.new()
		var q := QuadMesh.new()
		q.size = Vector2.ONE
		m.mesh = q
		var mat := StandardMaterial3D.new()
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		mat.albedo_color = Color(c.r, c.g, c.b, 0.0)
		mat.albedo_texture = DUST.soft_texture()
		mat.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
		mat.no_depth_test = false
		m.material_override = mat
		m.top_level = true
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(m)
		return m
