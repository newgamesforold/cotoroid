# SPDX-License-Identifier: GPL-3.0-or-later
#
# Lightning emitters (`update == "lightning"`) of converted KotOR models, drawn as one animated
# bolt per emitter (scripts/fx_lightning_bolt.gd builds and restrikes it). The original's
# lightning emitters were not drawn at all by this frontend.
#
# What the data means (read from the converted models' extras.kotor, checked against the
# reference engines' readings of the same controllers, reone scene/node/emitter.cpp and KotOR.js
# OdysseyEmitter3D.ts, and against the numbers of the five models the gallery picks):
#   target            a child node of the emitter, a `reference` node; its position (in the
#                     emitter's space) is the far end of the bolt (1 m, 4 to 5 m in the models
#                     seen). The bolt runs from the emitter's origin to it.
#   lightningsubdiv   reone: subdiv + 1 straight pieces between the ends (2 in every model seen)
#   lightningzigzag   KotOR.js: the number of vertices of the bolt (3 to 25 in the models seen),
#                     so it sets how fine the jagged line is; 0 or 3 are the straight "ray" beams
#   lightningradius   reone: the sideways random offset of each vertex (+-radius/2 per axis);
#                     KotOR.js scatters the last vertex by it. Metres, not a fraction of length.
#                     Used as the size of the first displacement round (kept between 5 and 15
#                     percent of the length).
#   lightningscale    reone: the ribbon's width in metres (KotOR.js: scatter of the middle
#                     vertices). Used as the width of the halo; 0 falls back to twice sizemid.
#   lightningdelay    reone: seconds between new shapes (the restrike). Clamped 0.04..0.12 s.
#   branch_count      the emitter header's branch count; the cap on forks drawn (at most 8)
#   colour            colormid, else colorstart, else a blue-white
# The data names no look beyond that, so the core/glow/halo layers, the forks, the strands and
# the light are designed, not read from the original.
#
# emitters.gd calls `make` when it builds an emitter, `drive` when a clip keys it, and
# `apply_tier` when the modern-effects tier changes (scripts/modern_fx.gd).
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const BOLT := preload("res://scripts/fx_lightning_bolt.gd")
const SHADER_PATH := "res://shaders/fx_lightning.gdshader"
const BASE_META := &"cotoroid_lightning_base"
const FALLBACK := Color(0.6, 0.75, 1.0, 1.0)
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")

# M8: the palettes of the redesigned lightning. `tint`
# is the bloom colour, `white` how white-hot the core is, `bloom` the wide halo, `width` the
# ribbon's metres. Sith: blue-white (brief 1.2a) (Force Lightning, Storm, Shock); elec: blue-white (droid and
# trap lightning, from a device); ion: teal, the core keeps its colour (the droid powers).
const PALETTES := {
	"sith": {"tint": PALETTE.SITH_LIGHTNING_BLOOM, "white": 0.85, "bloom": 0.6, "width": 0.16},
	"elec": {"tint": PALETTE.ELEC, "white": 0.9, "bloom": 0.45, "width": 0.12},
	"ion": {"tint": PALETTE.ION, "white": 0.3, "bloom": 0.4, "width": 0.1},
}

static var _material: ShaderMaterial = null


static func _value(c: Dictionary, key: String, fallback: float) -> float:
	var v: Variant = c.get(key, null)
	if v is Array and not v.is_empty():
		return float(v[0])
	return fallback


static func _rgb(c: Dictionary, key: String) -> Variant:
	var v: Variant = c.get(key, null)
	if v is Array and v.size() >= 3:
		return Color(float(v[0]), float(v[1]), float(v[2]), 1.0)
	return null


static func _shared_material() -> ShaderMaterial:
	if _material == null:
		_material = ShaderMaterial.new()
		_material.shader = load(SHADER_PATH)
	return _material


# The bolt of one emitter (`e` the emitter dict, `c` its static controllers), or null when
# nothing is drawable (no width or no alpha). `seed` decorrelates the emitters.
static func make(e: Dictionary, c: Dictionary, seed: int, _birthrate_max: float = 0.0) -> MeshInstance3D:
	var sizes := Vector3(_value(c, "sizestart", 0.0), _value(c, "sizemid", 0.0), _value(c, "sizeend", 0.0))
	var scale_w := _value(c, "lightningscale", 0.0)
	if sizes.x <= 0.0 and sizes.y <= 0.0 and sizes.z <= 0.0 and scale_w <= 0.0:
		return null
	var alpha := maxf(_value(c, "alphamid", _value(c, "alphastart", 1.0)), _value(c, "alphastart", 0.0))
	alpha = maxf(alpha, _value(c, "alphaend", 0.0))
	if alpha <= 0.0:
		return null
	var colour: Variant = _rgb(c, "colormid")
	if colour == null:
		colour = _rgb(c, "colorstart")
	var base: Color = colour if colour != null else FALLBACK
	base.a = clampf(alpha, 0.0, 1.0)
	var radius := maxf(_value(c, "lightningradius", 0.0), 0.0)

	var node: MeshInstance3D = BOLT.new()
	node.name = "Lightning"
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.material_override = _shared_material()
	node.set_meta(BASE_META, base)
	node.seed_value = seed
	node.radius = radius
	node.zigzag = maxi(int(_value(c, "lightningzigzag", 0.0)), 0)
	node.subdiv = maxi(int(_value(c, "lightningsubdiv", 2.0)), 0)
	node.delay = _value(c, "lightningdelay", 0.0)
	node.branch_cap = clampi(int(e.get("branch_count", 0)), 0, 8)
	node.halo_width = clampf(0.5 * (scale_w if scale_w > 0.0 else maxf(sizes.y, sizes.x) * 2.0), 0.08, 0.3)
	# No reference child (a synthetic emitter): a bolt as long as four radii, else three metres.
	node.fallback_length = maxf(radius * 4.0, 1.0) if radius > 0.0 else 3.0
	node.base = base
	node.set_instance_shader_parameter("tint", base)
	node.set_instance_shader_parameter("energy", 1.0)
	apply_tier(node, MODERN_FX.tier)
	return node


# A clip keys the emitter: shown when `on` (and the tier draws lightning); `tint` multiplies
# the colour and alpha, `size_scale` the width.
static func drive(view: Node, on: bool, tint: Color, size_scale: float) -> void:
	var node := view as MeshInstance3D
	if node == null or not node.has_method("set_on"):
		return
	node.set_on(on)
	node.visible = on and MODERN_FX.tier >= 1
	if not on:
		return
	var base: Color = node.get_meta(BASE_META, FALLBACK)
	node.set_instance_shader_parameter("tint", base * tint)
	node.wscale = size_scale


# Tier 0: hidden (the original draws none). 1: main bolt only, fewer rounds, no halo. 2: adds
# branches. 3: adds strands, impact spikes and the light. 4: a stronger halo, a third strand.
static func apply_tier(view: Node, tier: int) -> void:
	var node := view as MeshInstance3D
	if node == null or not node.has_method("set_on"):
		return
	node.tier = tier
	node.set_instance_shader_parameter("quality", 0.0 if tier <= 1 else (2.0 if tier >= 4 else 1.0))
	node.visible = tier >= 1 and node._on
	node.set_process(tier >= 1)
	if node.has_method("sync_light"):
		node.sync_light()


## One channel of a designed (redesigned) power: a beam-mode bolt in `palette_name` ("sith",
## "elec" or "ion"), counted against the designed bolt budget, with no light of its own (the
## power's light is the pool's), forks and arcs by `opts`. The caller places it (`top_level`, its
## global position is the channel's start) and points it with `set_target(to_local(end))`.
##   opts: seed (int), width (m, the palette's), via (Vector3 in bolt space, INF: straight),
##         forks (int slots, -1 by tier), crawl (arcs round the end point; 0 none), zigzag (20)
static func make_channel(palette_name: String, opts := {}) -> MeshInstance3D:
	var pal: Dictionary = PALETTES.get(palette_name, PALETTES["sith"])
	var width := float(opts.get("width", pal.width))
	var c := {"sizemid": [width * 0.5], "alphamid": [1.0], "lightningzigzag": [float(opts.get("zigzag", 24))],
		"lightningsubdiv": [2.0], "lightningradius": [float(opts.get("radius", 0.2))], "lightningscale": [width],
		"colormid": [pal.tint.r, pal.tint.g, pal.tint.b]}
	var node: MeshInstance3D = make({"branch_count": 0}, c, int(opts.get("seed", 1)))
	if node == null:
		return null
	node.designed = true
	node.top_level = true
	node.halo_width = width
	node.beam_mode = true
	node.light_tier = 99
	node.core_white = float(pal.white)
	node.bloom_k = float(pal.bloom)
	node.fork_slots = int(opts.get("forks", -1))
	node.crawl_enabled = int(opts.get("crawl", 0)) > 0
	node.crawl_count = int(opts.get("crawl", 0))
	node.via = opts.get("via", Vector3.INF)
	node.remove_from_group("fx_particle_extras")
	node.set_on(true)
	node.set_instance_shader_parameter("tint", Color(pal.tint.r, pal.tint.g, pal.tint.b, 1.0))
	apply_tier(node, maxi(MODERN_FX.tier, 1))
	return node


## The palette `palette_name`'s bloom colour with alpha `a` (a channel's fade).
static func palette_tint(palette_name: String, a: float) -> Color:
	var t: Color = (PALETTES.get(palette_name, PALETTES["sith"]) as Dictionary).tint
	return Color(t.r, t.g, t.b, a)


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_material = null
