# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the lightning and droid families (lightning.gd, droid.gd).
# Not a family (the leading "_" keeps the registry's scan off
# it). Every part is a node a look adds with `look.add_part` and ticks with `tick(dt) -> bool`.
#
#   PARTS.strike(look, caster, victim, palette, hands, per_hand, life_s, opts) -> Strike
#       the two-hand, multi-channel emitter: `per_hand` bolts from each hand place ("rhand",
#       "lhand") that splay 25 degrees off the hand and converge on the victim's body at several
#       points (chest, arms, head), re-aimed every tick, with the first channel's arcs crawling over
#       the target; fades in 0.05 s, ends with a 0.15 s afterglow. opts: glow (hand glow, true),
#       width (m), forks (slots), crawl (arcs round the end, 4), tint (Color: draws the bolt in it in place of the
#       palette bloom), white / bloom (the tint's core whiteness and halo), glow_color (the hand glow),
#       sheath (Color: a normal-blended ink copy of each bolt under it, so its outer glow is dark and
#       only the white core is bright; alpha its strength; tier 2 up)
#       strike.extend_to(seconds), strike.stop()
#   PARTS.sparks(look, caster, hands, gather_s) -> Sparks   small sparks between the fingers while
#       the cast gathers (and a hand glow); sparks.stop() ends them at the release
#   PARTS.crawl(look, entity, palette, count, life_s) -> Crawl   short bolts crawling over a body
#       (a droid's chassis; the target crawl of a strike is the bolt's own)
#   UTIL.take(look, n) -> int     (_lightning_util.gd) the cast's bolt budget (CHANNEL_CAP); what it refuses is counted
#       (`kit.count("lightning_channels_refused")`) and warned about once
# Bolts are fx_lightning_bolt.gd nodes of the designed budget (24 live), without a light of their
# own: the power's one light is the pool's (kit.lights). Nothing here decides an outcome.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FX := preload("res://scripts/fx_lightning.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const UTIL := preload("res://scripts/fx_redesign/families/_lightning_util.gd")
const SHEATH := preload("res://scripts/fx_redesign/shaders/fx_lightning_sheath.gdshader")

## Most bolts one cast may have alive (strikes, sparks and crawls together).
const CHANNEL_CAP := UTIL.CHANNEL_CAP
const SPLAY_DEG := 25.0
const FADE_IN_S := 0.05
const AFTERGLOW_S := 0.15


static func strike(look: Node, caster: int, victim: int, palette: String, hands: Array, per_hand: int, life_s: float, opts := {}) -> Node3D:
	var s := Strike.new()
	look.add_part(s)
	s.setup(look, caster, victim, palette, hands, per_hand, life_s, opts)
	return s


## A faint ink haze on the floor in a cone ahead of `origin` (Force Lightning; 9.9): `reach` m long, `half_deg`
## either side of `dir`, fading in over 0.4 s and out over the last 0.4 s of `life_s`. Returns the part.
static func cone(look: Node, origin: Vector3, dir: Vector3, reach: float, half_deg: float, life_s: float) -> Node3D:
	var c := FloorCone.new()
	look.add_part(c)
	c.setup(origin, dir, reach, half_deg, life_s)
	return c


static func sparks(look: Node, caster: int, hands: Array, gather_s: float) -> Node3D:
	var s := Sparks.new()
	look.add_part(s)
	s.setup(look, caster, hands, gather_s)
	return s


static func crawl(look: Node, entity: int, palette: String, count: int, life_s: float) -> Node3D:
	var c := Crawl.new()
	look.add_part(c)
	c.setup(look, entity, palette, count, life_s)
	return c


# ---------------------------------------------------------------- the two-hand strike

class Strike extends Node3D:
	var kit: Node
	var look: Node
	var caster := -1
	var victim := -1
	var palette := "sith"
	var life := 1.2
	var age := 0.0
	var held := false
	var channels: Array = []
	var glows: Array = []
	var boost := 1.0
	var _glow := true
	var _crawl_s := -1.0
	var _crawl_off := false
	var _tint := Color(0, 0, 0, 0)   # alpha 0: the palette's own bloom
	var _glow_color := Color(0, 0, 0, 0)
	var _sheath := Color(0, 0, 0, 0)   # alpha 0: none
	static var _sheath_mat: ShaderMaterial

	func setup(owner_look: Node, who: int, target: int, pal: String, hands: Array, per_hand: int, life_s: float, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		caster = who
		victim = target
		palette = pal
		life = life_s
		_glow = bool(opts.get("glow", true))
		# A saved victim (9.9): thinner bolts, the crawl at half density (2 arcs) and only for `crawl_s`.
		var resisted := bool(opts.get("resisted", false))
		_crawl_s = float(opts.get("crawl_s", -1.0))
		_tint = opts.get("tint", _tint)
		_glow_color = opts.get("glow_color", _glow_color)
		if MODERN_FX.tier >= MODERN_FX.FAST:
			_sheath = opts.get("sheath", _sheath)
		var crawl_n := int(opts.get("crawl", 4))
		top_level = true
		var width := float(opts.get("width", 0.0))
		var base_seed := hash(Vector3i(who, target, int(look.get("age") * 1000.0)))
		for hi in hands.size():
			for k in per_hand:
				if UTIL.take(look, 1) == 0:
					continue
				var o := {"forks": int(opts.get("forks", -1)), "crawl": (mini(2, crawl_n) if resisted else crawl_n) if (hi == 0 and k == 0) else 0}
				if width > 0.0:
					o["width"] = width
				var b: MeshInstance3D = UTIL.bolt(pal, base_seed + hi * 131 + k * 17, o)
				if b == null:
					continue
				if opts.has("white"):
					b.core_white = float(opts.white)
				if opts.has("bloom"):
					b.bloom_k = float(opts.bloom)
				add_child(b)
				var ch := {"bolt": b, "hand": str(hands[hi]), "hi": hi, "k": k, "n": per_hand, "sheath": null}
				if _sheath.a > 0.0:
					ch["sheath"] = _make_sheath(b)
				channels.append(ch)
		if _glow:
			for hi in hands.size():
				var g := UTIL.glow_mesh(Color(1, 1, 1, 0))
				add_child(g)
				glows.append({"mesh": g, "hand": str(hands[hi])})
		tick(0.0)

	## The ink copy of bolt `b`: a child sharing the bolt's mesh (it follows every restrike), drawn first.
	func _make_sheath(b: MeshInstance3D) -> MeshInstance3D:
		if _sheath_mat == null:
			_sheath_mat = ShaderMaterial.new()
			_sheath_mat.shader = SHEATH
			_sheath_mat.render_priority = -1
		var m := MeshInstance3D.new()
		m.material_override = _sheath_mat
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		m.extra_cull_margin = 4.0
		b.add_child(m)
		m.set_instance_shader_parameter("ink", _sheath)
		return m

	func set_held(h: bool) -> void:
		held = h

	func extend_to(seconds: float) -> void:
		life = maxf(life, seconds)

	func stop() -> void:
		life = minf(life, age)

	func _targets() -> Array:
		var c: Vector3 = kit.point(victim, "chest")
		var side: Vector3 = kit.facing(caster, victim).cross(Vector3.UP)
		side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
		return [c, c + side * 0.35 + Vector3(0, 0.1, 0), kit.point(victim, "head"), c - side * 0.35 + Vector3(0, 0.1, 0)]

	# The middle control point of a channel: it splays up to SPLAY_DEG off the straight line, even
	# channels sideways, odd ones up and down, so the bundle opens like a hand and closes on the body.
	func _via(h: Vector3, t: Vector3, ch: Dictionary) -> Vector3:
		var dir := t - h
		var length := dir.length()
		if length < 0.2:
			return Vector3.INF
		var n := int(ch.n)
		var ang := 0.0
		if n > 1:
			ang = (float(ch.k) - float(n - 1) * 0.5) / (float(n - 1) * 0.5)
		else:
			ang = 0.3 * (1.0 if int(ch.hi) == 0 else -1.0)
		var perp := dir.cross(Vector3.UP)
		perp = perp.normalized() if perp.length() > 0.001 else Vector3.RIGHT
		var other := dir.cross(perp).normalized()
		var axis := perp if int(ch.k) % 2 == 0 else other
		var off := axis * (tan(deg_to_rad(SPLAY_DEG)) * 0.42 * length * 0.6 * ang)
		return dir * 0.42 + off

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life + AFTERGLOW_S:
			_free_bolts()
			return false
		var a := clampf(age / FADE_IN_S, 0.0, 1.0)
		if age > life:
			a *= exp(-(age - life) / 0.06)
		if _crawl_s >= 0.0 and age > _crawl_s and not _crawl_off:
			_crawl_off = true
			for ch in channels:
				if is_instance_valid(ch.bolt):
					(ch.bolt as MeshInstance3D).set("crawl_enabled", false)
		var targets := _targets()
		for ch in channels:
			var b: MeshInstance3D = ch.bolt
			if not is_instance_valid(b):
				continue
			var h: Vector3 = kit.point(caster, str(ch.hand))
			var t: Vector3 = targets[(int(ch.k) + int(ch.hi)) % targets.size()]
			b.global_position = h
			b.set_target(t - h)
			b.via = _via(h, t, ch)
			if _tint.a > 0.0:
				b.set_instance_shader_parameter("tint", Color(_tint.r, _tint.g, _tint.b, a * boost))
			else:
				b.set_instance_shader_parameter("tint", FX.palette_tint(palette, a * boost))
			var sh: Variant = ch.get("sheath")
			if is_instance_valid(sh) and sh is MeshInstance3D:
				var m := sh as MeshInstance3D
				if m.mesh != b.mesh:
					m.mesh = b.mesh
				m.set_instance_shader_parameter("tint", Color(1, 1, 1, clampf(a * boost, 0.0, 1.0)))
				m.set_instance_shader_parameter("energy", b.get_instance_shader_parameter("energy"))
		for g in glows:
			var core: Color = PALETTE.SITH_LIGHTNING_CORE if palette == "sith" else PALETTE.color("elec")
			if _glow_color.a > 0.0:
				core = _glow_color
			UTIL.set_glow(g.mesh, kit.point(caster, str(g.hand)), 0.09, 0.55 * a, Color(core.r * 1.4, core.g * 1.4, core.b * 1.4))
		return true

	func _free_bolts() -> void:
		for ch in channels:
			if is_instance_valid(ch.bolt):
				(ch.bolt as Node).queue_free()
		UTIL.give_back(look, channels.size())
		channels.clear()


# ---------------------------------------------------------------- sparks between the fingers

class Sparks extends Node3D:
	var kit: Node
	var look: Node
	var caster := -1
	var dur := 0.2
	var age := 0.0
	var held := false
	var bolts: Array = []
	var glows: Array = []
	var ending := false
	var _end := 0.0
	var _reroll := 0.0
	var _rng := RandomNumberGenerator.new()

	func setup(owner_look: Node, who: int, hands: Array, gather_s: float) -> void:
		look = owner_look
		kit = look.get("kit")
		caster = who
		dur = maxf(gather_s, 0.05)
		top_level = true
		_rng.seed = hash(Vector2i(who, 7))
		for hand in hands:
			if UTIL.take(look, 1) > 0:
				var b: MeshInstance3D = UTIL.bolt("sith", hash(Vector2i(who, bolts.size() + 3)), {"width": 0.05, "zigzag": 8, "radius": 0.04, "forks": 0})
				if b != null:
					add_child(b)
					bolts.append({"bolt": b, "hand": str(hand), "off": Vector3(0.15, 0.0, 0.0)})
			var g := UTIL.glow_mesh(Color(1, 1, 1, 0))
			add_child(g)
			glows.append({"mesh": g, "hand": str(hand)})
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	func stop() -> void:
		if not ending:
			ending = true
			_end = 0.06

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		var k := 1.0
		if ending:
			_end -= dt
			if _end <= 0.0:
				for b in bolts:
					if is_instance_valid(b.bolt):
						(b.bolt as Node).queue_free()
				UTIL.give_back(look, bolts.size())
				bolts.clear()
				return false
			k = _end / 0.06
		var f := clampf(age / dur, 0.0, 1.0)
		_reroll -= dt
		var roll := _reroll <= 0.0
		if roll:
			_reroll = 0.09
		for b in bolts:
			if roll:
				b.off = Vector3(_rng.randf_range(-1, 1), _rng.randf_range(-0.6, 1), _rng.randf_range(-1, 1)).normalized() * _rng.randf_range(0.12, 0.25)
			var h: Vector3 = kit.point(caster, str(b.hand))
			var bolt: MeshInstance3D = b.bolt
			if is_instance_valid(bolt):
				bolt.global_position = h
				bolt.set_target(b.off)
				bolt.set_instance_shader_parameter("tint", FX.palette_tint("sith", (0.35 + 0.65 * f) * k))
		for g in glows:
			var core := PALETTE.SITH_LIGHTNING_CORE
			UTIL.set_glow(g.mesh, kit.point(caster, str(g.hand)), lerpf(0.03, 0.08, f), (0.25 + 0.5 * f) * k, Color(core.r * 1.4, core.g * 1.4, core.b * 1.4))
		return true


# ---------------------------------------------------------------- the floor cone of Force Lightning

class FloorCone extends MeshInstance3D:
	var life := 1.2
	var age := 0.0
	var held := false
	var _mat: StandardMaterial3D

	func setup(origin: Vector3, dir: Vector3, reach: float, half_deg: float, life_s: float) -> void:
		life = life_s
		top_level = true
		var flat := Vector3(dir.x, 0.0, dir.z)
		flat = flat.normalized() if flat.length() > 0.001 else Vector3.FORWARD
		var verts := PackedVector3Array()
		var cols := PackedColorArray()
		var idx := PackedInt32Array()
		verts.append(Vector3.ZERO)
		cols.append(Color(1, 1, 1, 1.0))
		var steps := 12
		for i in steps + 1:
			var a := deg_to_rad(lerpf(-half_deg, half_deg, float(i) / float(steps)))
			verts.append(flat.rotated(Vector3.UP, a) * reach)
			cols.append(Color(1, 1, 1, 0.0))
		for i in steps:
			idx.append_array(PackedInt32Array([0, i + 2, i + 1]))
		var arr := []
		arr.resize(Mesh.ARRAY_MAX)
		arr[Mesh.ARRAY_VERTEX] = verts
		arr[Mesh.ARRAY_COLOR] = cols
		arr[Mesh.ARRAY_INDEX] = idx
		var am := ArrayMesh.new()
		am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arr)
		mesh = am
		_mat = StandardMaterial3D.new()
		_mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		_mat.cull_mode = BaseMaterial3D.CULL_DISABLED
		_mat.vertex_color_use_as_albedo = true
		_mat.albedo_color = Color(PALETTE.DARK_INK.r, PALETTE.DARK_INK.g, PALETTE.DARK_INK.b, 0.0)
		material_override = _mat
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		global_position = origin + Vector3(0.0, 0.05, 0.0)

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life:
			return false
		var k := smoothstep(0.0, 0.4, age) * (1.0 - smoothstep(maxf(life - 0.4, 0.4), life, age))
		_mat.albedo_color.a = 0.4 * k
		return true


# ---------------------------------------------------------------- crawling over a body

class Crawl extends Node3D:
	var kit: Node
	var look: Node
	var entity := -1
	var palette := "ion"
	var life := 0.4
	var age := 0.0
	var held := false
	var ended := false
	var bolts: Array = []
	var _reroll := 0.0
	var _rng := RandomNumberGenerator.new()

	func setup(owner_look: Node, who: int, pal: String, count: int, life_s: float) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		palette = pal
		life = life_s
		top_level = true
		_rng.seed = hash(Vector2i(who, count))
		var n := UTIL.take(look, count)
		for i in n:
			var b: MeshInstance3D = UTIL.bolt(pal, hash(Vector2i(who, i + 11)), {"width": 0.06, "zigzag": 10, "radius": 0.05, "forks": 0})
			if b != null:
				add_child(b)
				bolts.append({"bolt": b, "a": Vector3.ZERO, "b": Vector3.ZERO})
		_reroll_all()
		tick(0.0)

	## The crawl lasts `seconds` from now (a held creature: until `stop()`, with a huge length).
	func hold(seconds: float) -> void:
		life = age + seconds

	func stop() -> void:
		life = minf(life, age + 0.12)

	func set_held(h: bool) -> void:
		held = h

	# New start and end points on the body, in the creature's own frame (feet origin).
	func _reroll_all() -> void:
		for b in bolts:
			var ang := _rng.randf() * TAU
			var start := Vector3(cos(ang) * 0.3, _rng.randf_range(0.2, 1.5), sin(ang) * 0.3)
			var ang2 := ang + _rng.randf_range(-0.9, 0.9)
			var end := Vector3(cos(ang2) * 0.3, clampf(start.y + _rng.randf_range(-0.35, 0.35), 0.1, 1.7), sin(ang2) * 0.3)
			b.a = start
			b.b = end

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life:
			for b in bolts:
				if is_instance_valid(b.bolt):
					(b.bolt as Node).queue_free()
			UTIL.give_back(look, bolts.size())
			bolts.clear()
			ended = true
			return false
		_reroll -= dt
		if _reroll <= 0.0:
			_reroll = 0.07
			_reroll_all()
		var feet: Vector3 = kit.feet(entity)
		var a := clampf(age / 0.04, 0.0, 1.0) * clampf((life - age) / 0.12, 0.0, 1.0)
		for b in bolts:
			var bolt: MeshInstance3D = b.bolt
			if not is_instance_valid(bolt):
				continue
			bolt.global_position = feet + b.a
			bolt.set_target(b.b - b.a)
			bolt.set_instance_shader_parameter("tint", FX.palette_tint(palette, a))
		return true
