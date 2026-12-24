# SPDX-License-Identifier: GPL-3.0-or-later
#
# A Godot-made explosion for the explosion-class script effects (it replaced a look that showed
# a square plane). Presentation only: the core
# decides nothing about the look.
#
# Why this exists. The content's grenade and droid-explosion models have no meshes;
# their look is a dozen particle emitters (flipbook sprites of a fire texture, a
# flare, smoke, sparks, chunks) that the original engine animates as a particle
# system. scripts/emitters.gd draws an `explosion` emitter as one still quad
# (`fx_attach`: the birth-rate particles fired once and held, no growth, no fade, no
# flipbook), so a flare or chunk sheet shows as a flat square. Here the effect is
# rebuilt from Godot's own particles, light and shaders, and only the *data* of the
# model is read: how big it is, its colour, whether it has smoke, sparks or chunks.
#
# Classification (generic, `classify`), from the model alone, never a row number or
# a resref:
#   explosion  no meshes, at least one `explosion`-update emitter with `lighten`
#              (additive) blend whose largest size controller is >= EXPLOSION_MIN_SIZE
#              or, below that size, a cluster: additive `explosion` emitters of at least
#              CLUSTER_MIN_SIZE together with a `chunk` (debris) emitter, a body blown
#              apart by several small fire sprites set about it (a creature's death burst)
#   scorch     no meshes, only `explosion` emitters, none additive, all starting
#              black, largest size >= EXPLOSION_MIN_SIZE (a burn mark on the ground)
# Anything else is not ours (a blaster impact, a muzzle flash, a heal) and keeps the
# content model path.
#
# What is taken from the content: the size (largest size controller -> radius in
# metres; a cluster at least reaches its farthest fire sprite, CLUSTER_REACH), the fire colour (colormid of the additive emitters, skipping white), the
# smoke tint (non-additive emitters), whether it has sparks (a `motion_blur` render),
# chunks (an emitter with a `chunk` model), a light (a light node), and the life
# (the longest `lifeexp` of the non-chunk emitters, clamped).
#
# Build (all under one Node3D, `build(spec)`, then `advance(dt)` every frame). The timeline,
# readable at the game camera, about 1.5 to 2.5 s in all:
#   0 to 0.05 s    Flash (OmniLight3D, a hard burst) and Glare (an HDR point the scene glow blooms)
#   0 to 0.35 s    the core inside the Fire volume: white-yellow, swells fast and slows
#   0.05 to 0.9 s  Fire: one raymarched volume (shaders/fx_explosion_volume.gdshader) driven by a
#                  temperature ramp (white, yellow, orange, deep red, dark): it swells, boils slowly
#                  and cools from the outside in, ending as glowing patches inside dark smoke
#   0.15 s on      the same volume's smoke grows out of the fireball, rises, spreads and thins
#   throughout     Sparks (thin streaks that fall), Debris (irregular dark shards, glowing while hot),
#                  Dust (a low ragged ring of dust that spreads along the floor, a second volume)
# Nothing steps from frame to frame: the volume's noise depends on the place in the cloud and on the
# age only; the puff shader (wisps, bursts) takes its seed from the particle's own random lifetime factor (PUFF_LIFE_SPREAD).
#   Scorch     (scorch class, or when the spec asks) a soft dark burn on the ground
# Tiers (scripts/modern_fx.gd): from tier 3 the full volume (30 steps, 3 octaves, more sparks and
# dust); below it a cheaper one (14 steps, 2 octaves, about half the particles); tier 4 adds a
# screen-space shockwave (shaders/fx_combat_shockwave.gdshader); from tier 2 a scorch is a real Decal,
# not a flat plane.
# `classify_small` (below `classify`) reads the smaller effect classes (burst, aura, spiral) that
# scripts/fx_combat_vfx.gd draws.
# `advance(dt)` is the clock: it drives the light, glare, volume, wave and scorch, and the
# particles run at `speed_scale` 1; `set_held(true)` freezes everything (the game is
# paused: the particles' speed_scale is 0 and `advance` ignores dt).
extends Node3D

const EXPLOSION_MIN_SIZE := 3.0     # content size units: a muzzle flash or impact is below, a grenade is 14+
const CLUSTER_MIN_SIZE := 1.0       # a cluster's fire sprites (with debris): an impact's sparks are below
const CLUSTER_REACH := 0.25         # a cluster's radius: the farthest sprite's distance plus this much of its size
const MIN_RADIUS := 0.7             # metres
const MAX_RADIUS := 3.2
const MIN_LIFE := 2.2               # seconds the effect lasts
const MAX_LIFE := 3.0
const SCORCH_LIFE := 8.0
const SMALL_MAX_SIZE := 6.0         # classify_small: a bigger emitter is a cloud, not a pop or an aura
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const SHOCKWAVE := preload("res://shaders/fx_combat_shockwave.gdshader")
const VOLUME := preload("res://shaders/fx_explosion_volume.gdshader")
const GLARE := preload("res://shaders/fx_explosion_glare.gdshader")
const SPARK := preload("res://shaders/fx_explosion_spark.gdshader")
const SHARD := preload("res://shaders/fx_explosion_shard.gdshader")
const DUST := preload("res://shaders/fx_explosion_dust.gdshader")
const FAMILIES := preload("res://scripts/fx_grenade_families.gd")
const DEFAULT_FIRE := Color(1.0, 0.55, 0.16)
const DEFAULT_SMOKE := Color(0.22, 0.21, 0.2)

var life := MIN_LIFE
var age := 0.0
var held := false
var spec: Dictionary = {}

var _light: OmniLight3D
var _glare: MeshInstance3D
var _fire: MeshInstance3D
var _fire_mat: ShaderMaterial
var _dust: MeshInstance3D
var _dust_mat: ShaderMaterial
var _cheap := false
var _seed := 0.0
var _scorch: Node3D
var _wave: MeshInstance3D
var _particles: Array[GPUParticles3D] = []
var _radius := 1.0
var _hot := true
var _energy := 6.0
# The grenade family (scripts/fx_grenade_families.gd): its rig, and the tints and weights it changes.
var _fam = null
var _lights: Array = [Color(1.0, 0.92, 0.75), Color(1.0, 0.42, 0.1), Color(0.8, 0.12, 0.02)]
var _glare_cols: Array = [Color(1.0, 0.95, 0.8), Color(1.0, 0.75, 0.35)]
var _glare_k := 1.0
var _smoke_k := 1.0

static var _shaders := {}
static var _shard: ArrayMesh
static var _serial := 0


# ---- classification ----

## The explosion spec of a converted model, or {} when the model is not an
## explosion-class effect. `model` is an instance from the asset cache (its emitter
## nodes carry `extras.kotor`).
static func classify(model: Node) -> Dictionary:
	if model == null or not model.find_children("*", "MeshInstance3D", true, false).is_empty():
		return {}
	var emitters: Array[Dictionary] = []
	var counts := {"lights": 0}
	_collect(model, emitters, counts)
	var lights := int(counts.lights)
	if emitters.is_empty():
		return {}
	var peak := 0.0
	var additive_burst := false
	var all_explosion := true
	var all_dark_normal := true
	var fire := Color(0, 0, 0, 0)
	var fire_weight := 0.0
	var smoke := Color(0, 0, 0, 0)
	var smoke_weight := 0.0
	var life_seconds := 0.0
	var sparks := false
	var chunks := false
	var cluster_peak := 0.0       # the largest additive explosion sprite below EXPLOSION_MIN_SIZE
	var reach := 0.0              # the farthest additive explosion emitter from the model's axis, metres
	for e in emitters:
		var kind := str(e.update)
		var size := float(e.size)
		if kind != "explosion":
			all_explosion = false
		if kind == "explosion":
			peak = maxf(peak, size)
		if str(e.blend) == "lighten":
			if kind == "explosion" and size >= EXPLOSION_MIN_SIZE:
				additive_burst = true
			elif kind == "explosion" and size >= CLUSTER_MIN_SIZE and str(e.chunk) == "":
				cluster_peak = maxf(cluster_peak, size)
				reach = maxf(reach, float(e.reach))
			all_dark_normal = false
			var c: Color = e.colour
			# The white cores say nothing; the tinted ones give the fire its colour.
			if minf(c.r, minf(c.g, c.b)) < 0.9 and maxf(c.r, maxf(c.g, c.b)) > 0.05:
				fire += c * maxf(size, 0.5)
				fire_weight += maxf(size, 0.5)
		else:
			var start: Color = e.start_colour
			if maxf(start.r, maxf(start.g, start.b)) > 0.1 or kind != "explosion":
				all_dark_normal = false
			var mc: Color = e.colour
			if maxf(mc.r, maxf(mc.g, mc.b)) > 0.05 and str(e.chunk) == "":
				smoke += mc
				smoke_weight += 1.0
		if str(e.render) == "motion_blur":
			sparks = true
		if str(e.chunk) != "":
			chunks = true
		elif float(e.lifeexp) > 0.0:
			life_seconds = maxf(life_seconds, float(e.lifeexp))
	var out := {}
	var cluster := not additive_burst and chunks and cluster_peak > 0.0
	if additive_burst or cluster:
		out["kind"] = "explosion"
	elif all_explosion and all_dark_normal and peak >= EXPLOSION_MIN_SIZE:
		out["kind"] = "scorch"
	else:
		return {}
	out["peak"] = peak
	out["radius"] = clampf(0.5 + 0.1 * peak, MIN_RADIUS, MAX_RADIUS)
	if out.kind == "scorch":
		out["radius"] = clampf(0.4 + 0.15 * peak, 0.5, 3.0)
	elif cluster:
		out["radius"] = clampf(maxf(float(out.radius), reach + CLUSTER_REACH * cluster_peak), MIN_RADIUS, MAX_RADIUS)
	out["cluster"] = cluster
	out["fire"] = _warm(fire / fire_weight) if fire_weight > 0.0 else DEFAULT_FIRE
	out["smoke"] = _smoke_tint(smoke / smoke_weight) if smoke_weight > 0.0 else DEFAULT_SMOKE
	out["smoke_amount"] = 1.0 if smoke_weight > 0.0 else 0.45
	out["sparks"] = sparks
	out["chunks"] = chunks
	out["light"] = lights > 0
	out["life"] = SCORCH_LIFE if out.kind == "scorch" else clampf(life_seconds, MIN_LIFE, MAX_LIFE)
	out["scorch"] = out.kind == "scorch"
	return out


## The class of a small script effect (impact, heal, buff, Force power), from the model alone, or
## {} when the model is not one (a mesh, no additive emitter, a size beyond SMALL_MAX_SIZE, chunks
## only): that model keeps the content path. scripts/fx_combat_vfx.gd draws the result.
##   burst    only `single`/`explosion` emitters, or a moving fountain that sprays wide (a cone of
##            SPIRAL_MAX_CONE degrees or more)
##   aura     a fountain that hardly moves (|velocity| < AURA_SPEED)
##   spiral   a fountain that is fast and narrow (every moving fountain's cone under SPIRAL_MAX_CONE)
## The content stores `spread` as the whole cone in radians (6.28 is all round, as scripts/emitters.gd
## reads it); only the moving fountains count, so a still glow beside a narrow stream keeps it a stream.
## `one_shot` (an effect played once, with no duration: Force Push, a heal, a feat's flash) is always a
## burst: an aura or a spiral lasts, and an instant effect drawn as one showed as a shell held round
## the body.
## The colour is the tinted `colormid` of the additive emitters (white says nothing), the radius
## grows with the largest size, the particle count follows the birth rates, a light node is noted.
const AURA_SPEED := 0.4             # classify_small: a fountain slower than this hardly moves
const SPIRAL_MAX_CONE := 45.0       # classify_small: degrees, the whole cone of a narrow fountain


static func classify_small(model: Node, one_shot := false) -> Dictionary:
	if model == null or not model.find_children("*", "MeshInstance3D", true, false).is_empty():
		return {}
	var emitters: Array[Dictionary] = []
	var counts := {"lights": 0}
	_collect(model, emitters, counts)
	var peak := 0.0
	var additive := false
	var drawn := 0
	var count := 0
	var life_seconds := 0.0
	var fountain := false
	var speed := 0.0
	var spread := 0.0
	var tint := Color(0, 0, 0, 0)
	var weight := 0.0
	for e in emitters:
		var update := str(e.update)
		if (update != "fountain" and update != "explosion" and update != "single") or str(e.chunk) != "":
			continue
		drawn += 1
		var size := float(e.size)
		peak = maxf(peak, size)
		count += clampi(ceili(float(e.birthrate)), 1, 12)
		life_seconds = maxf(life_seconds, float(e.lifeexp))
		if update == "fountain":
			fountain = true
			speed = maxf(speed, absf(float(e.velocity)))
			if absf(float(e.velocity)) >= AURA_SPEED:
				spread = maxf(spread, rad_to_deg(absf(float(e.spread))))
		if str(e.blend) == "lighten":
			additive = true
			var c: Color = e.colour
			if minf(c.r, minf(c.g, c.b)) < 0.9 and maxf(c.r, maxf(c.g, c.b)) > 0.05:
				var m := maxf(c.r, maxf(c.g, c.b))
				tint += Color(c.r / m, c.g / m, c.b / m) * maxf(size, 0.3)
				weight += maxf(size, 0.3)
	if drawn == 0 or not additive or peak > SMALL_MAX_SIZE:
		return {}
	var kind := "burst"
	if fountain and not one_shot:
		if speed < AURA_SPEED:
			kind = "aura"
		elif spread < SPIRAL_MAX_CONE:
			kind = "spiral"
	return {
		"kind": kind, "peak": peak, "radius": clampf(0.35 + 0.09 * peak, 0.3, 1.1),
		"colour": Color(tint.r / weight, tint.g / weight, tint.b / weight) if weight > 0.0 else Color(0.7, 0.85, 1.0),
		"count": count, "light": int(counts.lights) > 0,
		"life": clampf(life_seconds, 0.5, 1.4) if kind == "burst" else 2.0,
		"loops": kind != "burst",
	}


## The grenade family of an effect, from its `VFX_*` constant name in the profile's nwscript.nss ("" when
## unknown): "frag", "stun", "thermal", "gas", "sonic", "adhesive", "cryo", "plasma" or "ion" for a name
## with `GRENADE_` and the family word, "" for anything else (a non-grenade explosion keeps its look).
static func family_of(effect_name: String) -> String:
	var n := effect_name.to_upper()
	if not n.contains("GRENADE_"):
		return ""
	for pair in [["FRAGMENTATION", "frag"], ["STUN", "stun"], ["THERMAL", "thermal"], ["POISON", "gas"],
			["SONIC", "sonic"], ["ADHESIVE", "adhesive"], ["CRYOBAN", "cryo"], ["PLASMA", "plasma"], ["ION", "ion"]]:
		if n.contains(pair[0]):     # "ION" is last: FRAGMENTATION holds it
			return pair[1]
	return ""


## The spec of a generic explosion with no content behind it (a fallback and the
## smoke test).
static func default_spec(radius := 2.0) -> Dictionary:
	return {
		"kind": "explosion", "peak": 15.0, "radius": radius, "fire": DEFAULT_FIRE,
		"smoke": DEFAULT_SMOKE, "smoke_amount": 1.0, "sparks": true, "chunks": true,
		"light": true, "life": 2.6, "scorch": false,
	}


## `at` is the node's place relative to the model's root (the root itself counts as the origin).
static func _collect(node: Node, out: Array[Dictionary], counts: Dictionary, at := Vector3.ZERO) -> void:
	var kotor := _kotor(node)
	var kind := str(kotor.get("type", ""))
	if kind == "light":
		counts["lights"] = int(counts.lights) + 1
	elif kind == "emitter" and kotor.get("emitter") is Dictionary:
		var em: Dictionary = kotor.emitter
		var c: Dictionary = kotor.get("static_controllers", {}) if kotor.get("static_controllers") is Dictionary else {}
		var size := maxf(_v(c, "sizestart"), maxf(_v(c, "sizemid"), _v(c, "sizeend")))
		var mid := _col(c, "colormid", Color(1, 1, 1))
		out.append({
			"update": str(em.get("update", "")), "blend": str(em.get("blend", "")),
			"render": str(em.get("render", "")), "chunk": str(em.get("chunk", "")),
			"size": size, "lifeexp": _v(c, "lifeexp"), "colour": mid,
			"start_colour": _col(c, "colorstart", mid),
			"velocity": _v(c, "velocity"), "spread": _v(c, "spread"), "birthrate": _v(c, "birthrate"),
			"reach": Vector2(at.x, at.z).length(),
		})
	for child in node.get_children():
		_collect(child, out, counts, at + (child.position if child is Node3D else Vector3.ZERO))


static func _kotor(node: Node) -> Dictionary:
	if not node.has_meta("extras"):
		return {}
	var extras: Variant = node.get_meta("extras", null)
	if not (extras is Dictionary):
		return {}
	var kotor: Variant = extras.get("kotor", null)
	return kotor if kotor is Dictionary else {}


static func _v(c: Dictionary, key: String) -> float:
	var v: Variant = c.get(key, null)
	return float(v[0]) if v is Array and not v.is_empty() else 0.0


static func _col(c: Dictionary, key: String, fallback: Color) -> Color:
	var v: Variant = c.get(key, null)
	if v is Array and v.size() >= 3:
		return Color(float(v[0]), float(v[1]), float(v[2]))
	return fallback


# A fire colour normalised so its brightest channel is 1 (the ramp adds the heat).
static func _warm(c: Color) -> Color:
	var m := maxf(c.r, maxf(c.g, c.b))
	return Color(c.r / m, c.g / m, c.b / m) if m > 0.001 else DEFAULT_FIRE


# Smoke is never bright: its brightest channel is held to 0.45.
static func _smoke_tint(c: Color) -> Color:
	var m := maxf(c.r, maxf(c.g, c.b))
	return c * (0.45 / m) if m > 0.45 else c



# ---- shaders ----

# The soft camera-facing puff (the dust ring here, the wisps of scripts/fx_combat.gd, the pop of
# scripts/fx_combat_vfx.gd). Its noise seed must stay with the particle for its whole life: a seed taken
# from the particle's world position changes every frame as it moves (the puff vibrates), and
# INSTANCE_ID does not work either, because view-depth sorting renumbers the particles. The process
# material therefore sets `lifetime_randomness` (PUFF_LIFE_SPREAD), and each particle's random lifetime
# factor, which Godot hands on in INSTANCE_CUSTOM.w, is the seed.
const PUFF_LIFE_SPREAD := 0.2

const _PUFF := """
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, fog_disabled, %s;

uniform float softness = 0.55;
uniform float churn = 0.5;
uniform float depth_fade = 0.7;
uniform float heat = 0.0;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
varying vec4 col;
varying float seed;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float vnoise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}

void vertex() {
	// A camera-facing quad that keeps the particle's scale and its roll (custom.x).
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	float a = INSTANCE_CUSTOM.x;
	mat4 world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	world = world * mat4(vec4(cos(a), -sin(a), 0.0, 0.0), vec4(sin(a), cos(a), 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	VERTEX.xy *= vec2(sx, sy);
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
	col = COLOR;
	// The particle's own number: the random share of its lifetime it lost (0 to 1), constant for its life.
	seed = clamp((1.0 - INSTANCE_CUSTOM.w) / %s, 0.0, 1.0) * 40.0;
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float n = vnoise(p * 2.6 + seed) * 0.65 + vnoise(vec2(p.y, -p.x) * 5.3 - seed) * 0.35;
	float body = smoothstep(1.0, 1.0 - softness, r + (n - 0.5) * churn * (0.3 + r));
	// The puff is gone well before the quad's edge (and its corners): no card outline shows.
	float inside = 1.0 - smoothstep(0.55, 0.96, r);
	float shape = body * inside;
	// Soft particles: fade where the puff meets a surface, so the ground and walls
	// never cut it with a hard line.
	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 scene = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	scene.xyz /= scene.w;
	float gap = smoothstep(0.0, 1.0, clamp((-scene.z - (-VERTEX.z)) / depth_fade, 0.0, 1.0));
	// A fire is not one flat colour: its hearts burn bright yellow and its ragged edge falls to
	// dark red, with the brightness varying inside.
	float heart = smoothstep(0.35, 0.95, body * (0.45 + 0.9 * n)) * heat;
	vec3 rim = mix(vec3(1.0), vec3(0.55, 0.22, 0.16), heat * (1.0 - smoothstep(0.2, 0.9, body)));
	ALBEDO = col.rgb * rim * (1.0 + 0.5 * heart) + vec3(1.0, 0.8, 0.3) * heart * 0.6 * col.a;
	ALPHA = clamp(shape * col.a * gap, 0.0, 1.0);
}
"""

const _RING := """
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0);
uniform float progress = 0.0;
uniform float thickness = 0.16;

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float inner = 1.0 - thickness;
	float band = smoothstep(inner - thickness, inner, r) * (1.0 - smoothstep(inner, 1.0, r));
	float fade = pow(clamp(1.0 - progress, 0.0, 1.0), 1.6);
	ALBEDO = tint.rgb;
	ALPHA = clamp(band * fade * tint.a, 0.0, 1.0);
}
"""

const _SCORCH := """
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix;

uniform float opacity = 0.7;
uniform float seed = 1.0;

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float vnoise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float n = vnoise(p * 3.0 + seed) * 0.6 + vnoise(p * 7.0 - seed) * 0.4;
	float disc = smoothstep(1.0, 0.25, r + (n - 0.5) * 0.55);
	ALBEDO = vec3(0.02, 0.018, 0.016);
	ALPHA = clamp(disc * opacity, 0.0, 1.0);
}
"""

static func _shader(key: String, code: String) -> Shader:
	if not _shaders.has(key):
		var s := Shader.new()
		s.code = code
		_shaders[key] = s
	return _shaders[key]


static func _ramp(offsets: Array, colours: Array) -> GradientTexture1D:
	var g := Gradient.new()
	g.offsets = PackedFloat32Array(offsets)
	g.colors = PackedColorArray(colours)
	var t := GradientTexture1D.new()
	t.gradient = g
	t.use_hdr = true
	t.width = 64
	return t


static func _curve(points: Array) -> CurveTexture:
	var c := Curve.new()
	for p in points:
		c.add_point(p)
	var t := CurveTexture.new()
	t.curve = c
	return t




static func _puff_material(additive: bool, softness: float, churn: float, heat := 0.0) -> ShaderMaterial:
	var m := ShaderMaterial.new()
	var mode := "blend_add" if additive else "blend_mix"
	m.shader = _shader("puff_" + mode, _PUFF % [mode, str(PUFF_LIFE_SPREAD)])
	m.set_shader_parameter("softness", softness)
	m.set_shader_parameter("churn", churn)
	m.set_shader_parameter("heat", heat)
	return m


# ---- build ----

## Builds the effect from `spec` (`classify`'s result, or `default_spec`).
func build(new_spec: Dictionary) -> void:
	spec = new_spec
	name = "ExplosionFx"
	_radius = float(spec.get("radius", 2.0))
	life = float(spec.get("life", MIN_LIFE))
	var fire: Color = spec.get("fire", DEFAULT_FIRE)
	if bool(spec.get("scorch", false)):
		_build_scorch()
	if str(spec.get("kind", "explosion")) == "scorch":
		return
	_cheap = not MODERN_FX.at_least(MODERN_FX.FULL)
	_serial += 1
	_seed = fmod(float(_serial) * 7.31, 50.0) + 1.3
	_energy = 6.0 if bool(spec.get("light", true)) else 4.0
	var family := str(spec.get("family", ""))
	if FAMILIES.is_special(family):
		# A grenade that is not a fire (cryoban, ion, stun, sonic, poison gas, adhesive): its own parts, no
		# fireball, and no burn mark (`spec.no_scorch`, read by visual_fx.gd).
		_hot = false
		FAMILIES.prepare(self, family)
		spec["no_scorch"] = true
		_fam = FAMILIES.make(self, family, _radius, _cheap)
		advance(0.0)
		return
	if FAMILIES.is_fire_based(family):
		FAMILIES.prepare(self, family)
		fire = spec.get("fire", DEFAULT_FIRE)
	# `parts` leaves pieces out (scripts/fx_blast.gd: a machine's emitters throw their own).
	var parts: Dictionary = spec.get("parts", {})
	_hot = bool(parts.get("fire", true))
	if _hot:
		_build_flash(fire)
		_build_glare()
	_build_volume()
	# A detonation throws sparks and debris whatever the model's emitters say.
	if bool(parts.get("sparks", true)):
		_build_sparks(fire)
	if bool(parts.get("debris", true)):
		_build_debris()
	if bool(parts.get("dust", true)):
		_build_dust()
	if bool(parts.get("wave", true)):
		_build_ring(fire)
	if FAMILIES.is_fire_based(family):
		_fam = FAMILIES.make(self, family, _radius, _cheap)
	advance(0.0)


func _centre() -> Vector3:
	return Vector3(0.0, _radius * 0.6, 0.0)


func _build_flash(fire: Color) -> void:
	_light = OmniLight3D.new()
	_light.name = "Flash"
	_light.light_color = Color(1.0, 0.92, 0.75)
	_light.omni_range = _radius * 5.0
	_light.omni_attenuation = 1.3
	_light.shadow_enabled = false
	_light.light_volumetric_fog_energy = 0.0   # the flash must not light the fog into a pale cloud
	_light.position = _centre()
	_light.light_energy = _energy
	add_child(_light)


# The detonation flash: a blinding HDR point the scene glow blooms, for a tenth of a second.
func _build_glare() -> void:
	_glare = MeshInstance3D.new()
	_glare.name = "Glare"
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	_glare.mesh = quad
	var m := ShaderMaterial.new()
	m.shader = GLARE
	m.set_shader_parameter("clear_m", _radius * 1.2)
	_glare.material_override = m
	_glare.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_glare.position = _centre()
	_glare.scale = Vector3.ONE * _radius * 5.0
	_glare.extra_cull_margin = _radius * 4.0
	add_child(_glare)


# The fireball and the smoke that rises from it: one raymarched volume (shaders/fx_explosion_volume.gdshader)
# on a bounding sphere that `advance` sizes and moves each frame.
func _build_volume() -> void:
	_fire = MeshInstance3D.new()
	_fire.name = "Fire"
	var sphere := SphereMesh.new()
	sphere.radius = 1.0
	sphere.height = 2.0
	sphere.radial_segments = 24
	sphere.rings = 12
	_fire.mesh = sphere
	_fire_mat = ShaderMaterial.new()
	_fire_mat.shader = VOLUME
	_fire_mat.set_shader_parameter("steps", 16 if _cheap else 48)
	_fire_mat.set_shader_parameter("octaves", 2 if _cheap else 3)
	_fire_mat.set_shader_parameter("seed", _seed)
	var smoke: Color = spec.get("smoke", DEFAULT_SMOKE)
	# Dark smoke, never lighter than a warm charcoal.
	var tint: Color = spec.get("smoke_tint", Color(0.13, 0.12, 0.11).lerp(smoke * 0.4, 0.4))
	_fire_mat.set_shader_parameter("smoke_tint", tint)
	_fire.material_override = _fire_mat
	_fire.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_fire.extra_cull_margin = _radius * 4.0
	_fire.position = _centre()
	add_child(_fire)


func _particles_node(node_name: String, amount: int, lifetime: float) -> GPUParticles3D:
	var p := GPUParticles3D.new()
	p.name = node_name
	p.amount = amount
	p.lifetime = lifetime
	p.one_shot = true
	p.explosiveness = 1.0
	p.emitting = true
	p.local_coords = false
	p.fixed_fps = 0
	p.position = _centre()
	p.visibility_aabb = AABB(Vector3(-1, -1, -1) * _radius * 6.0, Vector3(1, 1, 1) * _radius * 12.0)
	p.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_particles.append(p)
	add_child(p, true)   # a readable, unique name (Puffs, Puffs2) for a second emitter of the same kind
	return p


func _build_sparks(fire: Color) -> void:
	var p := _particles_node("Sparks", 28 if _cheap else 56, 1.0)
	p.randomness = 0.6
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = _radius * 0.12
	m.direction = Vector3.UP
	m.spread = 100.0
	m.initial_velocity_min = _radius * 1.5
	m.initial_velocity_max = _radius * 11.0
	m.gravity = Vector3(0, -9.8, 0)
	m.damping_min = 0.2
	m.damping_max = 1.8
	m.particle_flag_align_y = true
	m.scale_min = 0.3
	m.scale_max = 1.7
	m.scale_curve = _curve([Vector2(0.0, 1.0), Vector2(0.7, 0.85), Vector2(1.0, 0.0)])
	# Bright white-yellow at the burst, orange, then a dying red.
	m.color_ramp = _ramp([0.0, 0.18, 0.55, 1.0], [
		Color(6.0, 4.8, 2.4, 1.0), Color(4.2, 1.6, 0.25, 1.0),
		Color(2.2, 0.4, 0.04, 0.85), Color(0.6, 0.06, 0.0, 0.0)])
	p.process_material = m
	var quad := QuadMesh.new()
	quad.size = Vector2(0.07, 0.85)
	var sm := ShaderMaterial.new()
	sm.shader = SPARK
	quad.material = sm
	p.draw_pass_1 = quad
	# A few low skimmers, thrown flat along the ground.
	var low := _particles_node("SparksLow", 6 if _cheap else 14, 0.8)
	low.randomness = 0.6
	var lm := m.duplicate() as ParticleProcessMaterial
	lm.spread = 90.0
	lm.flatness = 0.9
	low.process_material = lm
	low.draw_pass_1 = quad


# One irregular, flat-ish shard: four points that are not a regular tetrahedron, flat-shaded. Tumbling
# in the air it never reads as a box. (Presentation only; built once.)
static func _shard_mesh() -> ArrayMesh:
	if _shard != null:
		return _shard
	var a := Vector3(0.55, 0.02, 0.06)
	var b := Vector3(-0.28, 0.10, 0.34)
	var c := Vector3(-0.22, -0.09, -0.30)
	var d := Vector3(0.02, 0.16, -0.06)
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for tri in [[a, b, c], [a, d, b], [a, c, d], [b, d, c]]:
		for v in tri:
			st.add_vertex((v as Vector3) * 0.2)
	st.generate_normals()
	_shard = st.commit()
	return _shard


# Debris in three throws, so no two pieces fly alike ("the fragments are
# all the same size and direction, looks artificial"):
#   Debris      many small pieces, all round the upper hemisphere, fast, light (damped, tumbling)
#   DebrisBig   a few large chunks, slow, heavy: they fall sooner (stronger gravity) and spin slowly
#   DebrisSkim  low skimmers thrown flat along the ground
# Each particle also draws its own size and stretch in the shard shader (a skewed spread: many small,
# a few large).
func _build_debris() -> void:
	var colours := [
		Color(2.2, 0.55, 0.08, 1.0), Color(0.9, 0.12, 0.02, 1.0), Color(0.12, 0.015, 0.0, 1.0), Color(0, 0, 0, 1.0)]
	_debris_emitter("Debris", 16 if _cheap else 30, 1.3, _radius * 1.2, _radius * 5.2, 90.0, 0.0, -9.8,
		0.4, 1.4, 900.0, 0.5, 1.8, 0.3, 1.2, 0.5, 1.0, colours)
	_debris_emitter("DebrisBig", 3 if _cheap else 5, 1.2, _radius * 0.6, _radius * 2.0, 75.0, 0.0, -17.0,
		2.0, 3.4, 300.0, 0.1, 0.4, 1.8, 3.2, 1.0, 0.0, colours)
	_debris_emitter("DebrisSkim", 4 if _cheap else 8, 1.0, _radius * 2.0, _radius * 6.0, 90.0, 0.9, -9.8,
		0.4, 1.2, 600.0, 0.6, 1.4, 0.4, 1.2, 0.4, 1.0, colours)


func _debris_emitter(node_name: String, amount: int, lifetime: float, v0: float, v1: float, spread: float, flatness: float, gravity: float, s0: float, s1: float, spin: float, damp0: float, damp1: float, size_lo: float, size_hi: float, randomness: float, burst_k: float, colours: Array) -> void:
	var p := _particles_node(node_name, amount, lifetime)
	p.randomness = randomness
	var m := ParticleProcessMaterial.new()
	m.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
	m.emission_sphere_radius = _radius * 0.2
	m.direction = Vector3.UP
	m.spread = spread
	m.flatness = flatness
	m.initial_velocity_min = v0
	m.initial_velocity_max = v1
	m.gravity = Vector3(0, gravity, 0)
	m.damping_min = damp0
	m.damping_max = damp1
	m.angle_min = -180.0
	m.angle_max = 180.0
	m.angular_velocity_min = -spin
	m.angular_velocity_max = spin
	m.scale_min = s0
	m.scale_max = s1
	m.scale_curve = _curve([Vector2(0.0, 1.0), Vector2(0.85, 1.0), Vector2(1.0, 0.0)])
	# Glowing red-orange as it leaves the fireball, dark in a few tenths of a second.
	m.color_ramp = _ramp([0.0, 0.2, 0.45, 1.0], colours)
	p.process_material = m
	var mat := ShaderMaterial.new()
	mat.shader = SHARD
	mat.set_shader_parameter("size_lo", size_lo)
	mat.set_shader_parameter("size_hi", size_hi)
	mat.set_shader_parameter("seed", fmod(_seed * 1.9 + burst_k, 31.0))
	var mesh := _shard_mesh().duplicate() as ArrayMesh
	mesh.surface_set_material(0, mat)
	p.draw_pass_1 = mesh


# The low ring of dust the blast pushes out along the floor: a thin ragged torus of dust, raymarched on
# a flattened bounding sphere (shaders/fx_explosion_dust.gdshader), not a flat disc and not a ring of
# round puffs. `_drive_dust` spreads and thins it.
func _build_dust() -> void:
	_dust = MeshInstance3D.new()
	_dust.name = "Dust"
	var sphere := SphereMesh.new()
	sphere.radius = 1.0
	sphere.height = 2.0
	sphere.radial_segments = 24
	sphere.rings = 12
	_dust.mesh = sphere
	_dust_mat = ShaderMaterial.new()
	_dust_mat.shader = DUST
	_dust_mat.set_shader_parameter("steps", 12 if _cheap else 24)
	_dust_mat.set_shader_parameter("octaves", 2 if _cheap else 3)
	_dust_mat.set_shader_parameter("seed", _seed * 0.7)
	if spec.has("smoke_tint"):
		_dust_mat.set_shader_parameter("tint", spec["smoke_tint"])
	_dust.material_override = _dust_mat
	_dust.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_dust.extra_cull_margin = _radius * 4.0
	add_child(_dust)


func _drive_dust(t: float) -> void:
	var r := _radius
	var spread := 1.0 - pow(1.0 - clampf(t / 1.0, 0.0, 1.0), 2.2)
	var ring_r := r * (0.35 + 1.25 * spread)
	var half_w := r * (0.2 + 0.14 * clampf(t, 0.0, 1.5))
	var height := r * 0.42
	var amount := smoothstep(0.04, 0.2, t) * (1.0 - smoothstep(0.5, 1.7, t)) * 0.7
	var bound := ring_r + half_w * 1.8
	_dust.visible = amount > 0.001
	_dust.scale = Vector3(bound, height * 1.6, bound)
	_dust_mat.set_shader_parameter("ring", Vector4(ring_r, half_w, height, amount))
	_dust_mat.set_shader_parameter("radii", Vector3(bound, height * 1.6, bound))
	_dust_mat.set_shader_parameter("age", t)
	_dust_mat.set_shader_parameter("glow", maxf(0.0, 1.0 - t * 1.4) if _hot else 0.0)


func _flat(node_name: String, shader_key: String, code: String, diameter: float, y: float) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	mi.name = node_name
	var plane := PlaneMesh.new()
	plane.size = Vector2.ONE
	mi.mesh = plane
	var m := ShaderMaterial.new()
	m.shader = _shader(shader_key, code)
	mi.material_override = m
	mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	mi.position = Vector3(0.0, y, 0.0)
	mi.scale = Vector3(diameter, 1.0, diameter)
	add_child(mi)
	return mi




# The ground ring is the Dust particles; tier 4 adds a screen-space shockwave over it.
func _build_ring(fire: Color) -> void:
	if MODERN_FX.at_least(MODERN_FX.ULTRA):
		_build_wave(fire)


# Tier 4: in place of the flat ring, a screen-space shockwave (shaders/fx_combat_shockwave.gdshader)
# that bends the picture behind it in a ring spreading from the middle.
func _build_wave(fire: Color) -> void:
	_wave = MeshInstance3D.new()
	_wave.name = "Shockwave"
	var quad := QuadMesh.new()
	quad.size = Vector2.ONE
	_wave.mesh = quad
	var m := ShaderMaterial.new()
	m.shader = SHOCKWAVE
	m.set_shader_parameter("rim", Color(fire.r, fire.g, fire.b, 1.0).lerp(Color(1, 1, 1, 1), 0.3))
	m.set_shader_parameter("strength", clampf(0.02 + 0.008 * _radius, 0.02, 0.045))
	_wave.material_override = m
	_wave.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_wave.extra_cull_margin = _radius * 8.0
	_wave.position = _centre()
	_wave.scale = Vector3.ONE * _radius * 8.0
	add_child(_wave)


func _build_scorch() -> void:
	if MODERN_FX.at_least(MODERN_FX.FAST):
		# A real decal: it lies on whatever surface is under the burn, not on a flat plane.
		var d := Decal.new()
		d.name = "Scorch"
		d.size = Vector3(_radius * 2.0, 1.6, _radius * 2.0)
		d.texture_albedo = FX_COMBAT.scorch_texture(false)
		d.albedo_mix = 1.0
		d.upper_fade = 0.4
		d.lower_fade = 0.4
		d.position = Vector3(0.0, 0.6, 0.0)
		d.rotation.y = float(roundi(_radius * 1000.0) % 97)
		add_child(d)
		_scorch = d
		return
	_scorch = _flat("Scorch", "scorch", _SCORCH, _radius * 2.0, 0.035)
	var m := (_scorch as MeshInstance3D).material_override as ShaderMaterial
	m.set_shader_parameter("seed", float(roundi(_radius * 1000.0) % 97))




# ---- clock ----

## Freezes (or releases) the effect: the particles stop, and `advance` ignores dt.
func set_held(on: bool) -> void:
	held = on
	for p in _particles:
		p.speed_scale = 0.0 if on else 1.0


# The smallest sphere that holds two (a radius of 0 means there is nothing there).
static func _enclose(c1: Vector3, r1: float, c2: Vector3, r2: float) -> Array:
	if r2 <= 0.0:
		return [c1, r1]
	if r1 <= 0.0:
		return [c2, r2]
	var d := c1.distance_to(c2)
	if d + r2 <= r1:
		return [c1, r1]
	if d + r1 <= r2:
		return [c2, r2]
	var rr := (d + r1 + r2) * 0.5
	return [c1 + (c2 - c1).normalized() * (rr - r1), rr]


# The fireball and its smoke at age `t`, handed to the volume shader. Everything is a smooth function of
# `t`, so nothing steps from one frame to the next.
#   0 to 0.05 s   the flash (light and glare, in advance); the core is born in the middle
#   0 to 0.35 s   the core: white-yellow, swells fast and slows (`core`)
#   0.05 to 0.9 s the fireball swells and cools from the outside in (the shader's temperature)
#   0.15 s on     the smoke grows out of it, rises, spreads and thins to the end of the life
func _drive_volume(t: float) -> void:
	var r := _radius
	var swell := 1.0 - pow(1.0 - clampf(t / 0.7, 0.0, 1.0), 2.6)
	var fr := r * (0.3 + 0.65 * swell + 0.1 * smoothstep(0.7, 1.8, t))
	var fc := Vector3(0.0, r * (0.55 + 0.3 * smoothstep(0.0, 1.5, t)), 0.0)
	var fire_amount := 1.0 - smoothstep(0.8, 1.35, t) if _hot else 0.0
	var core_k := 1.0 - smoothstep(0.1, 0.38, t) if _hot else 0.0
	var core_r := fr * 0.55
	var grow := 1.0 - pow(1.0 - clampf((t - 0.12) / 2.0, 0.0, 1.0), 2.0)
	var sr := r * (0.45 + 0.95 * grow)
	var rise := 1.0 - pow(1.0 - clampf(t / maxf(life, 0.5), 0.0, 1.0), 1.7)
	var sc := Vector3(0.0, r * (0.6 + 1.1 * rise), 0.0)
	var smoke_amount := _smoke_k * smoothstep(0.2, 0.6, t) * (1.0 - smoothstep(0.6 * life, life, t))
	var fr_on := fr if fire_amount > 0.001 else 0.0
	var sr_on := sr if smoke_amount > 0.001 else 0.0
	var bound := _enclose(fc, fr_on, sc, sr_on)
	var bc: Vector3 = bound[0]
	var br: float = bound[1]
	_fire.visible = br > 0.0
	_fire.position = bc
	_fire.scale = Vector3.ONE * maxf(br, 0.01) * 1.12
	_fire_mat.set_shader_parameter("bound_c", bc)
	_fire_mat.set_shader_parameter("age", t)
	_fire_mat.set_shader_parameter("fire", Vector4(fc.x, fc.y, fc.z, fr))
	_fire_mat.set_shader_parameter("smoke", Vector4(sc.x, sc.y, sc.z, sr))
	_fire_mat.set_shader_parameter("amount", Vector4(fire_amount, smoke_amount, core_k, core_r))
	_fire_mat.set_shader_parameter("thin", smoothstep(0.35 * life, life, t))


## Moves the effect on by `dt` seconds. Returns false once it is over (the caller
## frees the node). A held effect does not move.
func advance(dt: float) -> bool:
	if not held:
		age += maxf(dt, 0.0)
	var t := age
	if _fam != null:
		_fam.drive(t, life)
		if _fire == null:
			return t < life
	if _light != null:
		# A hard, bright burst, then the glow of the fire for about a second as it cools.
		var burst := clampf(t / 0.02, 0.0, 1.0) * exp(-t * 11.0)
		var glow := 0.3 * (1.0 - smoothstep(0.1, 1.2, t))
		_light.light_energy = _energy * (burst + glow)
		_light.light_color = (_lights[0] as Color).lerp(_lights[1], smoothstep(0.05, 0.6, t)).lerp(_lights[2], smoothstep(0.6, 1.3, t))
		_light.visible = _light.light_energy > 0.01
	if _glare != null:
		# The flash: gone in a few frames, with the glow of the core behind it.
		var strength := _glare_k * (1.4 * exp(-t * 26.0) + 0.05 * (1.0 - smoothstep(0.0, 0.3, t)))
		var m := _glare.material_override as ShaderMaterial
		m.set_shader_parameter("strength", strength)
		m.set_shader_parameter("tint", (_glare_cols[0] as Color).lerp(_glare_cols[1], smoothstep(0.0, 0.3, t)))
		_glare.visible = strength > 0.01
	if _fire != null:
		_drive_volume(t)
	if _dust != null:
		_drive_dust(t)
	if _wave != null:
		var f := clampf(t / 0.9, 0.0, 1.0)
		(_wave.material_override as ShaderMaterial).set_shader_parameter("progress", f)
		_wave.visible = f < 1.0
	if _scorch != null:
		var grow := clampf(t / 0.25, 0.0, 1.0)
		var fade := 1.0 - smoothstep(0.7, 1.0, t / maxf(life, 0.01))
		if _scorch is Decal:
			(_scorch as Decal).modulate = Color(1, 1, 1, grow * fade)
		else:
			var d2 := _radius * 2.0 * (0.6 + 0.4 * grow)
			_scorch.scale = Vector3(d2, 1.0, d2)
			((_scorch as MeshInstance3D).material_override as ShaderMaterial).set_shader_parameter("opacity", 0.72 * grow * fade)
	return t < life


## What the smoke test counts.
func stats() -> Dictionary:
	return {
		"particles": _particles.size(), "has_light": _light != null, "has_core": _fire != null, "has_glare": _glare != null,
		"has_ring": _dust != null, "has_wave": _wave != null, "scorch_is_decal": _scorch is Decal, "has_scorch": _scorch != null, "life": life, "age": age,
		"children": get_child_count(), "cheap": _cheap,
	}


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_shaders.clear()
	_shard = null
