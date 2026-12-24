# SPDX-License-Identifier: GPL-3.0-or-later
#
# Modern particles and sprites for the emitters of converted models (scripts/emitters.gd calls
# `attach`, `sprite_material`, `drive` and `ensure_watch`; this file never reads a resource name,
# every choice comes from the emitter's own data). The original look (CPUParticles3D quads and
# MultiMesh sprites) stays built and is what tier 0 draws; from tier 1 up the modern view takes
# over. scripts/modern_fx.gd names the tiers; the classes and thresholds come from a survey of
# the content.
#
# Classes (`classify`, pure, from the data alone: blend, render mode, colour and its texture's
# tint, size, life, speed, mass and the texture's coverage):
#   smoke   not additive, soft, greyish, 0.25 m or bigger; `stationary` smoke stays where it
#           is (it travels 3 m or less in its life, its mass included) and is drawn as the original at every tier
#           (`keeps_original`)
#   steam   not additive, bright, fast and short-lived: a vent
#   cloud   not additive, 3.5 m or bigger, slow, long-lived: haze, dust
#   fire    additive, warm, 0.1 to 5 m, short-lived
#   sparks  0.15 m or smaller, 2.5 s or less, falling (mass) or streaked (render motion_blur)
#   glow    any other additive emitter
#   chunk   the emitter names a model; lightning: update kind lightning (fx_particles_chunks.gd,
#           fx_lightning.gd draw those)
#   foliage a `single` emitter with an alpha-cut texture: a card (crowd, bird, leaf)
#   other   anything else; keeps the original and only gets soft edges
# What each tier draws (a view is chosen when the tier changes, `apply_tier`):
#   0  the original, unchanged
#   1  the original with soft edges (proximity fade) and the sprites' modern shader
#   2  GPU particles for smoke, steam, cloud, fire, sparks and glow (fx_particle.gdshader):
#      soft, flipbook-blended, HDR; fire gets a flickering light (no shadows, at most
#      MAX_FIRE_LIGHTS near the camera). Smoke, steam and cloud are drawn as PUFFS: more and
#      smaller particles than the original's (`PUFF`, the same coverage), each with its own size
#      and turn, a slow curl, a lookup bent by noise, an alpha envelope that reaches zero before
#      the quad's edge, a fade in and out of life and a smooth fade where it meets a surface, so
#      no puff reads as a round sprite with a hard edge
#   3  fill smoke (`is_fill`) also gets a haze body, a box FogVolume (fx_particle_fog.gdshader) that the puffs
#      ride on (fewer of them, `SETTINGS_GFX.haze_puffs`), while volumetric fog runs (the Forward+ renderer, and
#      fx_atmosphere.gd turns it on wherever a body stands); with no body the puffs stay as they were; puffs erode
#      harder into wisps
#   4  smoke, steam and cloud particles are lit by the scene's lights
# Keyed emitters (a clip switches them) forward their switch, colour and size to whichever view
# is showing (`drive`). Presentation only: nothing here decides an outcome.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const LIGHTNING_FX := preload("res://scripts/fx_lightning.gd")
const CHUNKS_FX := preload("res://scripts/fx_particles_chunks.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")
const SETTINGS_GFX := preload("res://scripts/settings_graphics.gd")
const EMITTER_FLAGS := preload("res://scripts/emitter_flags.gd")
const SMOKE_MAPS := preload("res://scripts/fx_smoke_maps.gd")
const PARTICLE_SHADER := "res://shaders/fx_particle.gdshader"
const FOG_SHADER := "res://shaders/fx_particle_fog.gdshader"
const SPRITE_SHADER := "res://shaders/fx_particle_sprite.gdshader"

const SMOKE := "smoke"
const STEAM := "steam"
const CLOUD := "cloud"
const FIRE := "fire"
const SPARKS := "sparks"
const GLOW := "glow"
const CHUNK := "chunk"
const LIGHTNING := "lightning"
const FOLIAGE := "foliage"
const OTHER := "other"
const KINDS := [SMOKE, STEAM, CLOUD, FIRE, SPARKS, GLOW, CHUNK, LIGHTNING, FOLIAGE, OTHER]
# The classes that get a GPU particle view at tier 2 and up.
const GPU_KINDS := [SMOKE, STEAM, CLOUD, FIRE, SPARKS, GLOW]

const GPU_NAME := "ParticlesGpu"
const FOG_NAME := "ParticlesFog"   # the haze body of a fill smoke emitter
const LIGHT_NAME := "ParticlesLight"
const GROUP := "fx_particle_emitters"      # the original particle node of every emitter with a modern view
const EXTRA_GROUP := "fx_particle_extras"  # lightning and chunk nodes (they carry their own apply_tier)
const FOG_GROUP := "fx_particle_fog"
const LIGHT_GROUP := "fx_fire_lights"
const STATE_META := "cotoroid_sprite_state"
const KIND_META := &"cotoroid_fx_kind"
const LEGACY_META := &"cotoroid_sprite_legacy"
const MODERN_META := &"cotoroid_sprite_modern"

const MAX_AMOUNT := 256          # GPU particles of one emitter (sparks, fire, glow: the puffs' are SETTINGS_GFX.smoke_cap)
# The most particles a puff view is built with (the CPU view's own limit): the effects tier picks how many it draws (`tier_ratio`).
const HARD_AMOUNT := 1024
# Fill smoke (`is_fill`): puffs this big and this long-lived fill a volume; so does stationary smoke.
const FILL_SIZE := 2.0
const FILL_LIFE := 3.0
# Nor faint smoke: an emitter whose puffs are never more opaque than this is a wisp (a vent's steam), drawn as it is,
# never thickened into a room's haze. Ahto City's vents peak at 0.15 and Taris's at 0.1; the sewer and title hazes at 0.4 and up.
const FILL_ALPHA_MIN := 0.2
const FILL_SOFT_MAX := 0.6      # metres: how far from a wall a fill puff fades out (shader `soft_max`)
# Each GPU particle lives 1 - LIFE_SPREAD * random of its life, and the random number (CUSTOM.w) is the
# only number the draw shader has that stays with one particle (the sort renumbers INSTANCE_ID). The
# amount is raised by the mean loss. The shader holds the same constant.
const LIFE_SPREAD := 0.2
# Smoke, steam and cloud are drawn as more, smaller, overlapping particles than the emitter's own:
# [how many times as many, how much smaller each], so that the area they cover stays about the same.
const PUFF := {SMOKE: [2.4, 0.7], STEAM: [1.6, 0.75], CLOUD: [1.5, 0.75]}
# The random size of one puff, as a share of its size.
const PUFF_SCALE := Vector2(0.7, 1.3)
# The fastest a puff's flipbook turns, in frames a second.
const FLIP_FPS_MAX := 4.0
const MAX_TOTAL := 3200          # drawn GPU particles in the scene; `enforce_budget` thins the rest
const MAX_FOG_PER_MODEL := 6
# The optical depth a haze body gets across its width, and what the fog shader's billows, sides and foot take away of it
# (they average about a third, so the gain makes it up).
const FOG_DEPTH_MIN := 0.3
const FOG_DEPTH_MAX := 2.2
const FOG_GAIN := 1.8
const MAX_FOG_TOTAL := 24
# The haze body's box: round the emission rectangle, as far as the puffs travel sideways, and a size of puff on each side
# (the shader fades the outer half of it, so the box is made bigger than the haze), never smaller than this or bigger than that.
const HAZE_FADE_GROW := 1.3
const HAZE_MIN := Vector3(3.0, 2.5, 3.0)
const HAZE_MAX := Vector3(28.0, 12.0, 28.0)
# The noise cells of a haze: the texture's period in metres. A froxel is about a metre, so no feature is finer than two.
const HAZE_PERIOD := 7.0
# How much of its square an ordinary soft smoke puff texture covers (`texture_traits` coverage: `fx_smoke` about 0.2). The haze
# estimate counts each puff as that opaque; a sparser texture (sand grit, `fx_sand` about 0.04) makes a thinner haze in
# proportion. Without it an Anchorhead cantina dust emitter's haze was a wall.
const PUFF_COVERAGE := 0.2
# Below this coverage a texture is grit or specks, not a puff: at tiers 3 and 4 it keeps its own texture instead of the baked
# six-way smoke, which would turn every speck into a solid billow.
const SPARSE_COVERAGE := 0.1
# Set by a test to say whether the renderer can draw volumetric fog (1 yes, 0 no); -1 asks the renderer (Forward+ only).
static var renderer_override := -1
const MAX_FIRE_LIGHTS := 8
const LIGHTS_PER_MODEL := 3
const SOFT_DISTANCE := 0.6       # tier 1: proximity fade of the original quads (metres)
const STREAK := 6.0              # a spark's length over its width

# Thresholds of `classify` (the survey).
const SPARK_SIZE := 0.15
const SPARK_LIFE := 2.5
const SPARK_MASS := 0.2
const FIRE_LIFE := 3.5
const FIRE_SIZE_MIN := 0.15
# A flame rises; a warm additive puff that stays where it is is a glow (an aura, an ember bed).
const FIRE_SPEED_MIN := 0.1
# The render modes that lay a sheet along a fixed axis instead of facing the camera.
const SHEET_RENDERS := ["billboard_to_world_z", "billboard_to_local_z", "aligned_to_world_z"]
# The render modes the quads of a fountain or explosion take, as the `single` sprites (emitters.gd `_MODES`,
# the update mode changes motion, not orientation); any other value faces the camera.
const RENDER_MODES := {
	"normal": 0, "billboard_to_local_z": 1, "billboard_to_world_z": 2, "aligned_to_world_z": 3, "aligned_to_particle_dir": 4,
}
const HEIGHT_KEYS := ["sizestart_y", "sizemid_y", "sizeend_y"]
# The render priority of every content emitter's particles (the sheet particles, the modern views and the `single`
# sprites; a sprite adds its emitter's `render_order`): one above real water's. surface_materials.gd draws water one
# step after the other blended layers, and water writes depth, so particles drawn after it are hidden
# where they are under the water and drawn where they are over it. At the water's own priority or below, water
# painted them out wherever it lay behind them: Ahto City's waves 1.4 m above the sea, and smoke
# seen against the sea below the horizon.
const OVER_WATER_PRIORITY := 2
const FIRE_SIZE_MAX := 5.0
const CLOUD_SIZE := 3.5
const CLOUD_SPEED := 1.5
const CLOUD_LIFE := 3.0
const STEAM_LUMA := 0.7
const STEAM_SPEED := 1.0
const STEAM_LIFE := 3.0
const SMOKE_SIZE := 0.25
const SMOKE_SATURATION := 0.5
const STATIONARY_TRAVEL := 3.0
const STATIONARY_LIFE := 1.5
# A non-additive emitter whose particles live less than this many seconds is a spurt (a splash, a spray of
# droplets), not smoke: it is no puff, and keeps its original sprites at every tier.
const SPURT_LIFE := 0.5
const CARD_COVERAGE := 0.7

static var _shaders := {}
static var _sprite_shaders := {}
static var _sprite_materials := {}
static var _noise_2d: NoiseTexture2D
static var _noise_3d: NoiseTexture3D
static var _watch: Node
static var _disabled := OS.get_cmdline_user_args().has("--no-modern-particles")   # for comparing


# ---- classification ----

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


# The traits of a particle texture that the classes use, from its image: luma-weighted
# mean colour (`tint`, scaled to a maximum of 1), mean brightness (`luma`), mean alpha
# (`coverage`, 1 without an alpha channel) and whether it has alpha. Sampled on a 24 x 24 grid.
static func texture_traits(image: Image) -> Dictionary:
	var out := {"tint": Color.WHITE, "luma": 1.0, "coverage": 1.0, "alpha": false}
	if image == null or image.is_empty() or image.is_compressed():
		return out
	var has_alpha := image.detect_alpha() != Image.ALPHA_NONE
	var w := image.get_width()
	var h := image.get_height()
	var steps := 24
	var sum := Vector3.ZERO
	var weight := 0.0
	var luma := 0.0
	var alpha := 0.0
	for j in steps:
		for i in steps:
			var px := image.get_pixel(mini(w - 1, i * w / steps), mini(h - 1, j * h / steps))
			var l := px.r * 0.2126 + px.g * 0.7152 + px.b * 0.0722
			var a := px.a if has_alpha else 1.0
			sum += Vector3(px.r, px.g, px.b) * (l * a)
			weight += l * a
			luma += l * a
			alpha += a
	var n := float(steps * steps)
	if weight > 0.0001:
		var mean := sum / weight
		var peak := maxf(mean.x, maxf(mean.y, mean.z))
		if peak > 0.0001:
			out["tint"] = Color(mean.x / peak, mean.y / peak, mean.z / peak, 1.0)
	out["luma"] = luma / n
	out["coverage"] = alpha / n
	out["alpha"] = has_alpha
	return out


static func _luma(c: Color) -> float:
	return c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722


static func _saturation(c: Color) -> float:
	var hi := maxf(c.r, maxf(c.g, c.b))
	# A colour that dark has no hue to speak of (the soot of a flame is dark brown, not a red smoke).
	return (hi - minf(c.r, minf(c.g, c.b))) / hi if hi > 0.15 else 0.0


# The class of an emitter and what its motion says: {"kind", "stationary", "travel", "life",
# "size" (largest), "alpha" (most opaque), "luma", "saturation"}. Pure; `traits` is `texture_traits`' result (an
# empty dictionary reads as a white opaque texture).
static func classify(e: Dictionary, c: Dictionary, traits: Dictionary) -> Dictionary:
	var update := str(e.get("update", ""))
	var blend := str(e.get("blend", ""))
	var additive := blend == "lighten"
	var life := _value(c, "lifeexp", 0.0)
	var size := maxf(_value(c, "sizestart", 0.0), maxf(_value(c, "sizemid", 0.0), _value(c, "sizeend", 0.0)))
	var speed := absf(_value(c, "velocity", 0.0)) + 0.5 * maxf(_value(c, "randvel", 0.0), 0.0)
	var travel := speed * maxf(life, 0.0)
	var mass := _value(c, "mass", 0.0)
	var base: Color = _rgb(c, "colormid") if _rgb(c, "colormid") != null else (_rgb(c, "colorstart") if _rgb(c, "colorstart") != null else Color.WHITE)
	var tint: Color = traits.get("tint", Color.WHITE)
	var colour := Color(base.r * tint.r, base.g * tint.g, base.b * tint.b, 1.0)
	var luma := _luma(colour)
	var sat := _saturation(colour)
	var alpha := maxf(_value(c, "alphastart", 1.0), maxf(_value(c, "alphamid", 0.0), _value(c, "alphaend", 0.0)))
	var out := {"kind": OTHER, "stationary": false, "travel": travel, "life": life, "size": size,
		"alpha": alpha, "luma": luma, "saturation": sat}
	if update == "lightning":
		out["kind"] = LIGHTNING
		return out
	if str(e.get("chunk", "")) != "":
		out["kind"] = CHUNK
		return out
	if update == "single":
		if not additive and bool(traits.get("alpha", false)) and float(traits.get("coverage", 1.0)) < CARD_COVERAGE:
			out["kind"] = FOLIAGE
		elif additive:
			out["kind"] = GLOW
		return out
	if update != "fountain":
		return out
	var render := str(e.get("render", ""))
	if render == "aligned_to_particle_dir":
		# A sheet laid along its own travel (a wave, a wake): not a puff.
		out["kind"] = GLOW if additive else OTHER
		return out
	if additive and render in SHEET_RENDERS:
		# An additive sheet turned to a fixed axis (a ripple, a shockwave ring, a beam of mist): it
		# is no flame and no spark, whatever its colour.
		out["kind"] = GLOW
		return out
	var punch := blend.begins_with("punch")
	# A short jet whose sheet plays through its frames and that nothing pulls down (a vent, a puff of dust) is a
	# puff that lives briefly; one that falls or holds a single frame (a droplet, a ring) is spray.
	var plays_sheet := int(e.get("x_grid", 1)) * int(e.get("y_grid", 1)) > 1 and _value(c, "frameend", 0.0) > _value(c, "framestart", 0.0)
	var spurt := life > 0.0 and life < SPURT_LIFE and not (plays_sheet and mass < SPARK_MASS and render == "normal")
	if not additive and not punch and (render in SHEET_RENDERS or spurt):
		# A sheet turned about a fixed axis (a splash ring, a bank of mist at a waterfall's foot) or a spurt that
		# lives under half a second (spray): neither is a puff of smoke, and a puff would smear what they are.
		return out
	if size <= SPARK_SIZE and life <= SPARK_LIFE and (render == "motion_blur" or mass >= SPARK_MASS or (additive and speed >= 2.0)):
		out["kind"] = SPARKS
	elif additive and render == "normal" and speed >= FIRE_SPEED_MIN and colour.r >= colour.b * 1.3 and sat >= 0.3 and life <= FIRE_LIFE and size >= FIRE_SIZE_MIN and size <= FIRE_SIZE_MAX:
		out["kind"] = FIRE
	elif not additive and not punch and size >= CLOUD_SIZE and speed <= CLOUD_SPEED and life >= CLOUD_LIFE:
		out["kind"] = CLOUD
	elif not additive and not punch and luma >= STEAM_LUMA and speed >= STEAM_SPEED and life <= STEAM_LIFE and size >= SMOKE_SIZE:
		out["kind"] = STEAM
	elif not additive and not punch and size >= SMOKE_SIZE and sat < SMOKE_SATURATION:
		out["kind"] = SMOKE
		# What `mass` adds over the life (a buoyant puff, negative mass, speeds upward) counts too: a column that
		# rises by buoyancy is not smoke that stands.
		var drift := travel + 0.5 * absf(mass) * GRAVITY * life * life
		out["stationary"] = drift <= STATIONARY_TRAVEL and life >= STATIONARY_LIFE
	elif additive:
		out["kind"] = GLOW
	return out


## How many particles a puff view of `kind` needs for the emitter's own birth rate and life: the same coverage as the
## original quads (`PUFF`: more, smaller puffs), plus the share that the random lifetime takes away. What the data asks for.
static func puff_demand(kind: String, birthrate: float, life: float) -> int:
	var puff: Array = PUFF.get(kind, [1.0, 1.0])
	return maxi(ceili(birthrate * life * float(puff[0]) / (1.0 - 0.5 * LIFE_SPREAD)), 1) if birthrate > 0.0 and life > 0.0 else 0


## Whether an emitter of class `kind` keeps the original quads at every tier (with soft edges from tier 1) instead
## of a modern view: stationary smoke (`classify`). Its puffs stand where they are born, turn and fade, and each plays
## the content's own flipbook, which is where its look comes from; puffs, baked six-way smoke, drift and a haze body
## turned it into a bright rolling plume that the content never asks for. From the classification alone.
static func keeps_original(kind: String, info: Dictionary) -> bool:
	return kind == SMOKE and bool(info.get("stationary", false))


## A still puff whose sheet would step through its frames over its life (no `fps`) from a random start keeps that
## one random frame for its whole life. The frames of such a smoke sheet are separate puffs, not a sequence: stepped
## through four times a second, each puff jumped between unrelated shapes. Its variety comes from the random frame and
## its turn. A sheet with a frame rate, or one every puff starts on the same frame, plays as before.
static func hold_frame(p: CPUParticles3D) -> void:
	var mesh := p.mesh as PrimitiveMesh
	var material := mesh.material as BaseMaterial3D if mesh != null else null
	if material == null or material.particles_anim_loop or p.anim_offset_max <= p.anim_offset_min:
		return
	p.anim_speed_min = 0.0
	p.anim_speed_max = 0.0


## How steeply a still puff's opacity is bent (`fade_evenly`): the display's gamma.
const EVEN_FADE_POWER := 2.2
const EVEN_FADE_STEPS := 16


## Bends the opacity of a still puff's colour ramp so its fade in and out looks even on screen: alpha becomes
## `peak * (alpha / peak) ^ EVEN_FADE_POWER`, sampled at EVEN_FADE_STEPS + 1 points. Blending in linear light kept a puff
## at most of its brightness until its last few frames, so it vanished in a fifth of a second; blending in screen space,
## an even fall in opacity reads as an even fade. The peak, the colours and the timing stay the content's.
static func fade_evenly(p: CPUParticles3D) -> void:
	var ramp := p.color_ramp
	if ramp == null:
		return
	var peak := 0.0
	for c in ramp.colors:
		peak = maxf(peak, c.a)
	if peak <= 0.0:
		return
	var offsets := PackedFloat32Array()
	var colours := PackedColorArray()
	for i in EVEN_FADE_STEPS + 1:
		var t := float(i) / EVEN_FADE_STEPS
		var c := ramp.sample(t)
		c.a = peak * pow(clampf(c.a / peak, 0.0, 1.0), EVEN_FADE_POWER)
		offsets.append(t)
		colours.append(c)
	var even := Gradient.new()
	even.offsets = offsets
	even.colors = colours
	p.color_ramp = even

## Whether a smoke or cloud emitter fills a volume instead of leaving a trail: puffs of `FILL_SIZE` or more that live
## `FILL_LIFE` or longer (a haze, the smoke of a burning room, a corridor full of fumes), or stationary smoke. From the
## classification alone (`info` is `classify`'s result), never a name; faint smoke (under `FILL_ALPHA_MIN`) never fills. These draw `SETTINGS_GFX.fill_density` times as many.
static func is_fill(kind: String, info: Dictionary) -> bool:
	if kind != SMOKE and kind != CLOUD:
		return false
	if float(info.get("alpha", 1.0)) < FILL_ALPHA_MIN:
		return false
	return bool(info.get("stationary", false)) or (float(info.get("size", 0.0)) >= FILL_SIZE and float(info.get("life", 0.0)) >= FILL_LIFE)


## The most particles one view of `kind` draws at `tier`.
static func cap_for(kind: String, tier := 3) -> int:
	if not PUFF.has(kind):
		return MAX_AMOUNT
	return SETTINGS_GFX.smoke_cap(tier)


## The share of a GPU view's built particles that `tier` draws. A puff view (smoke, steam, cloud) draws what its data asks
## for, thickened for fill smoke, up to the tier's cap; tier 2 draws 70 percent of that. The other views draw 70 percent at
## tier 2 and all of them above. While a haze body shows (`fx_haze_on`, set by `apply_tier`) a fill view draws only
## `SETTINGS_GFX.haze_puffs` of that: the body is the air and the puffs are the billows in it.
static func tier_ratio(view: GPUParticles3D, tier: int) -> float:
	var thin := 0.7 if tier == 2 else 1.0
	if not view.has_meta("fx_demand") or not PUFF.has(str(view.get_meta("fx_kind", OTHER))):
		return thin
	var kind := str(view.get_meta("fx_kind"))
	var want := float(view.get_meta("fx_demand"))
	# Grit (a sparse texture: sand) is not thickened: more of it would only turn specks into fog.
	if bool(view.get_meta("fx_fill", false)) and not bool(view.get_meta("fx_sparse", false)):
		want *= SETTINGS_GFX.fill_density(tier)
	want = minf(want, float(SETTINGS_GFX.fill_cap(tier) if bool(view.get_meta("fx_fill", false)) else cap_for(kind, tier)))
	if bool(view.get_meta("fx_haze_on", false)):
		want *= SETTINGS_GFX.haze_puffs(tier)
	return clampf(want * thin / float(maxi(view.amount, 1)), 0.02, 1.0)

# ---- the watcher (tier changes, fire lights, the particle budget) ----

## Makes sure one watcher node exists in the scene tree (it compares the tier's `version`
## each frame and applies the tier to every modern view). Does nothing without a tree.
static func ensure_watch() -> void:
	CLOCK.ensure_driver()
	if is_instance_valid(_watch):
		return
	var tree := Engine.get_main_loop() as SceneTree
	if tree == null or tree.root == null:
		return
	_watch = (load("res://scripts/fx_particles_watch.gd") as GDScript).new()
	_watch.name = "FxParticlesWatch"
	tree.root.add_child.call_deferred(_watch)


## Applies `tier` to every modern view in `tree`: particles, fog volumes, lights, sprites,
## lightning and chunks.
static func apply_all(tree: SceneTree, tier: int) -> void:
	for p in tree.get_nodes_in_group(GROUP):
		apply_tier(p as CPUParticles3D, tier)
	for n in tree.get_nodes_in_group(EXTRA_GROUP):
		match str(n.get_meta(KIND_META, "")):
			LIGHTNING:
				LIGHTNING_FX.apply_tier(n, tier)
			CHUNK:
				CHUNKS_FX.apply_tier(n, tier)
	for s in tree.get_nodes_in_group("model_sprites"):
		apply_sprite_tier(s, tier)


## Registers a lightning or chunk node (`kind` LIGHTNING or CHUNK) so tier changes reach it.
static func register_extra(view: Node, kind: String) -> void:
	view.set_meta(KIND_META, kind)
	view.add_to_group(EXTRA_GROUP)
	ensure_watch()


# ---- tiers of one emitter ----

## Whether the area's Environment has volumetric fog on (a fog volume draws only then).
static func fog_ready(p: Node) -> bool:
	var env := _environment(p)
	return env != null and env.volumetric_fog_enabled


## Whether the renderer can draw volumetric fog: only Forward+ can (Mobile and Compatibility ignore a fog volume). Reported
## nowhere: the haze body is then simply never shown and the puffs stay as they were.
static func haze_supported() -> bool:
	if renderer_override >= 0:
		return renderer_override == 1
	return RenderingServer.get_current_rendering_method() == "forward_plus"


## How many haze bodies stand in `tree` (shown or not), 0 when the renderer cannot draw them or `tier` is below 3.
## fx_atmosphere.gd turns volumetric fog on for them where the area has none of its own.
static func haze_bodies(tree: SceneTree, tier: int) -> int:
	if tree == null or tier < 3 or not haze_supported():
		return 0
	return tree.get_node_count_in_group(FOG_GROUP)   # only nodes in the tree are in a group


static var _env_cache: Environment


static func _environment(p: Node) -> Environment:
	if not p.is_inside_tree():
		return null
	if is_instance_valid(_env_cache):
		return _env_cache
	var tree := p.get_tree()
	if tree == null:
		return null
	var world := p.get_viewport().find_world_3d() if p.get_viewport() != null else null
	if world != null and world.environment != null:
		_env_cache = world.environment
		return _env_cache
	var scene := tree.current_scene
	if scene != null:
		for found in scene.find_children("*", "WorldEnvironment", true, false):
			var we := found as WorldEnvironment
			if we.environment != null:
				_env_cache = we.environment
				return _env_cache
	return null


static func _sibling(p: Node, node_name: String) -> Node:
	var parent := p.get_parent()
	return parent.get_node_or_null(node_name) if parent != null else null


## Shows the right view of the emitter whose original particles are `p` at `tier`.
static func apply_tier(p: CPUParticles3D, tier: int) -> void:
	if p == null or not is_instance_valid(p):
		return
	var state: Dictionary = p.get_meta(STATE_META, {})
	var on: bool = state.get("on", true)
	var view := _sibling(p, GPU_NAME) as GPUParticles3D
	var fog := _sibling(p, FOG_NAME) as FogVolume
	var light := _sibling(p, LIGHT_NAME) as OmniLight3D
	var use_gpu := tier >= 2 and view != null
	# A haze body shows where the emitter is on and volumetric fog runs; the puffs then ride on it, fewer of them.
	var use_fog := use_gpu and tier >= 3 and on and fog != null and not bool(p.get_meta("fx_haze_off", false)) \
		and haze_supported() and fog_ready(p)
	var original := not use_gpu
	# The original, with soft edges from tier 1.
	set_soft(p.mesh as QuadMesh, tier >= 1)
	if original:
		p.visible = true
		if p.emitting != on:
			p.emitting = on
	else:
		p.emitting = false
		p.visible = false
	if view != null:
		view.visible = use_gpu
		view.emitting = use_gpu and on
		view.set_meta("fx_haze_on", use_fog)
		_look_for_tier(view, p.get_meta(KIND_META, OTHER), tier)
	if fog != null:
		fog.visible = use_fog
	if light != null:
		light.set_meta("fx_on", use_gpu and on)
		if not (use_gpu and on):
			light.visible = false


# The baked smoke maps of the emitter `view` belongs to, or {} (asked once per view: a miss is counted once). The variant
# is chosen from the emitter node's name, so it is the same every run.
## Whether a texture is grit or specks rather than a puff (`texture_traits` with an alpha channel and little coverage).
static func is_sparse(traits: Dictionary) -> bool:
	return bool(traits.get("alpha", false)) and float(traits.get("coverage", 1.0)) < SPARSE_COVERAGE


## The share of an ordinary puff's opacity that a texture with `traits` has: 1 for a puff or anything denser, less for grit.
static func coverage_share(traits: Dictionary) -> float:
	if not bool(traits.get("alpha", false)):
		return 1.0
	return clampf(float(traits.get("coverage", 1.0)) / PUFF_COVERAGE, 0.0, 1.0)


static func _six_maps(view: GPUParticles3D) -> Dictionary:
	if view.get_meta("fx_six_off", false) or view.get_meta("fx_sparse", false):
		return {}
	if not view.has_meta("fx_six"):
		view.set_meta("fx_six", SMOKE_MAPS.maps_for(str(view.get_meta("fx_six_name", view.name))))
	return view.get_meta("fx_six")


## Lets the smoke and cloud views under `root` draw the baked six-way smoke (the default) or keeps them on today's look: the
## effects gallery shows the two side by side, and a test uses it. Applies at once, at the current tier.
static func allow_sixway(root: Node, allowed: bool) -> void:
	for found in root.find_children("*", "GPUParticles3D", true, false):
		var view := found as GPUParticles3D
		view.set_meta("fx_six_off", not allowed)
		_look_for_tier(view, str(view.get_meta("fx_kind", OTHER)), MODERN_FX.tier)


## Lets the fill smoke under `root` show its haze body (the default) or keeps it to puffs: the effects gallery shows the two
## side by side. Applies at once, at the current tier.
static func allow_haze(root: Node, allowed: bool) -> void:
	for found in root.find_children("*", "CPUParticles3D", true, false):
		if found.has_meta(KIND_META):
			found.set_meta("fx_haze_off", not allowed)
			apply_tier(found as CPUParticles3D, MODERN_FX.tier)


static func _material_of(view: GPUParticles3D) -> ShaderMaterial:
	return view.material_override as ShaderMaterial


# What a tier changes in a GPU view: tier 4 lights smoke, steam and cloud; tier 3 erodes them
# harder (the shader reads the global tier); tier 2 curls them and draws 70 percent of the particles. At tiers 3 and 4 smoke
# and cloud draw the baked six-way lit smoke instead when its set is there (SIXWAY in the shader), and then take no vertex light.
static func _look_for_tier(view: GPUParticles3D, kind: String, tier: int) -> void:
	var material := _material_of(view)
	var soft_kind := kind == SMOKE or kind == STEAM or kind == CLOUD
	if material != null and soft_kind:
		var additive: bool = material.get_meta("fx_additive", false)
		var streak: bool = material.get_meta("fx_streak", false)
		# Tiers 3 and 4: smoke and cloud draw the baked, six-way lit smoke when its set is there (fx_smoke_maps.gd). With no
		# set (reported once) they keep what they had: nothing at 3, the vertex-lit puffs at 4.
		var six := {}
		if tier >= 3 and (kind == SMOKE or kind == CLOUD) and not additive and not streak:
			six = _six_maps(view)
		var lit := tier >= 4 and six.is_empty()
		var want := _particle_shader(additive, streak, lit, not six.is_empty())
		if material.shader != want:
			material.shader = want
		material.set_meta("fx_sixway", not six.is_empty())
		if not six.is_empty():
			material.set_shader_parameter("map_pos", six["pos"])
			material.set_shader_parameter("map_neg", six["neg"])
			material.set_shader_parameter("map_mv", six["mv"])
			material.set_shader_parameter("sheet", six["sheet"])
			material.set_shader_parameter("mv_range", float(six["mv_range"]))
			material.set_shader_parameter("light_decode", float(six["light_decode"]))
	var pm := view.process_material as ParticleProcessMaterial
	if pm != null and soft_kind and pm.turbulence_enabled != (tier >= 2):
		pm.turbulence_enabled = tier >= 2
	if material != null and bool(view.get_meta("fx_fill", false)):
		# Fill smoke is drawn bigger and thicker to cover a corridor; grit (a sparse texture) keeps its own size and alpha.
		var grit: bool = view.get_meta("fx_sparse", false)
		material.set_shader_parameter("gain", 1.0 if grit else SETTINGS_GFX.fill_gain(tier))
		material.set_shader_parameter("soft_max", FILL_SOFT_MAX)
		view.set_meta("fx_scale_k", 1.0 if grit else SETTINGS_GFX.fill_scale(tier))
		apply_size(view)
	view.amount_ratio = tier_ratio(view, tier)


## Writes the puff scale of `view`: the clip's size multiplier (`fx_size_scale`), the tier's fill scale (`fx_scale_k`) and
## the random spread of each puff.
static func apply_size(view: GPUParticles3D) -> void:
	var pm := view.process_material as ParticleProcessMaterial
	if pm == null:
		return
	var spread: Vector2 = view.get_meta("fx_scale_spread", Vector2.ONE)
	var k := float(view.get_meta("fx_size_scale", 1.0)) * float(view.get_meta("fx_scale_k", 1.0))
	pm.scale_min = k * spread.x
	pm.scale_max = k * spread.y

# ---- the clips' switches ----

## Forwards what a clip says about a keyed emitter to the views of `p` (the original particles):
## `on`, a colour and alpha multiplier, and a size multiplier. Only writes what changed.
static func drive(p: CPUParticles3D, on: bool, colour: Color, size_scale: float) -> void:
	if not p.has_meta(KIND_META):
		return
	var changed: bool = bool(p.get_meta("fx_on", true)) != on
	p.set_meta("fx_on", on)
	var view := _sibling(p, GPU_NAME) as GPUParticles3D
	if view != null:
		var material := _material_of(view)
		if material != null and (colour != material.get_meta("fx_tint", Color.WHITE)):
			material.set_shader_parameter("tint_mul", colour)
			material.set_meta("fx_tint", colour)
		if not is_equal_approx(float(view.get_meta("fx_size_scale", 1.0)), size_scale):
			view.set_meta("fx_size_scale", size_scale)
			apply_size(view)
	var fog := _sibling(p, FOG_NAME) as FogVolume
	if fog != null and fog.material is ShaderMaterial:
		(fog.material as ShaderMaterial).set_shader_parameter("level", clampf(colour.a * size_scale, 0.0, 1.0))
	if changed:
		# The caller stores the new state (STATE_META) before it forwards; apply_tier reads it.
		apply_tier(p, MODERN_FX.tier)


# ---- building ----

## Review switch (a dev aid for the effects board's before/after key). True: gravity from `mass`
## in every render mode and update kind with its sign, `drag` only on point-to-point attraction emitters and as
## `pow(drag, dt)`, `particlerot` as radians per second, `linked` emitters as ribbons and the
## motion-blur streak growing from the muzzle. False: the earlier behaviour of each (a sheet-only pull clamped to
## 0..3, an even linear slowdown on every emitter with `drag`, no spin, camera-facing quads for `linked`, a fixed
## streak). Read when an emitter is BUILT, so flip it before the model loads.
static var research_v04 := true

const GRAVITY := 9.81         # m/s² per unit of `mass` (`vel.z -= dt * mass * 9.81`; KotOR Z is glTF +Y)
const MASS_LIMIT := 50.0      # a sanity clamp on `mass` only: no stock emitter is near it
static var mass_clamps := 0   # emitters built whose `mass` was cut to the limit

## The pull (m/s², positive downward) of `mass` with its sign: positive falls, negative lifts, 0 none.
static func mass_pull(c: Dictionary) -> float:
	var mass := _value(c, "mass", 0.0)
	if absf(mass) > MASS_LIMIT:
		mass_clamps += 1
		mass = clampf(mass, -MASS_LIMIT, MASS_LIMIT)
	return mass * GRAVITY


## The pull (m/s², downward, negative lifts) on the particles of an emitter drawn from its original data. With
## `research_v04` it is `mass_pull` in every render mode (standard, point-to-point and bezier emitters, every
## update kind alike); without it, a sheet (render mode 1-3) fell with `mass` clamped to 0..3 and every other mode had
## none (only their orientation was settled).
static func sheet_pull(e: Dictionary, c: Dictionary) -> float:
	if research_v04:
		return mass_pull(c)
	var mode := render_mode(e)
	if mode == 0 or mode == 4:
		return 0.0
	return clampf(_value(c, "mass", 0.0), 0.0, 3.0) * 9.81


## The slowing (m/s², against the motion) of an emitter's particles from its `drag` before v0.4.0: a particle loses
## `drag` (0 to 1) of its launch speed, at an even rate, over its life; 0 with no drag. Kept for `research_v04` false.
static func drag_damping(c: Dictionary, life: float) -> float:
	var drag := clampf(_value(c, "drag", 0.0), 0.0, 1.0)
	if drag <= 0.0 or life <= 0.0:
		return 0.0
	var speed := absf(_value(c, "velocity", 0.0)) + 0.5 * maxf(0.0, _value(c, "randvel", 0.0))
	return drag * speed / life


## The velocity left after `dt` seconds of drag `drag`: `v * pow(drag, dt)` (applied each step, so exponential;
## `drag` is the factor kept per second). A `drag` of 0 (the default, "none set") or 1 or more leaves `v` as it is: a
## literal 0 would freeze every particle, and no stock emitter has more than 1.
static func drag_velocity(v: float, drag: float, dt: float) -> float:
	if drag <= 0.0 or drag >= 1.0:
		return v
	return v * pow(drag, dt)


## Whether `drag` acts on emitter `e`: a point-to-point attraction ("gravity") emitter with 0 < drag < 1 and a
## launch speed. Standard emitters and bezier point-to-point ones ignore it.
static func drag_applies(e: Dictionary, c: Dictionary) -> bool:
	var drag := _value(c, "drag", 0.0)
	if not research_v04 or drag <= 0.0 or drag >= 1.0 or not EMITTER_FLAGS.p2p_gravity(e):
		return false
	return _value(c, "velocity", 0.0) != 0.0 or _value(c, "randvel", 0.0) != 0.0


## How to give Godot's particles the exponential drag. Godot's `damping` slows a particle by a fixed amount per
## second, not by a fraction of its speed, so the exact `v * pow(drag, dt)` is made with `damping` times a curve over
## the life: for a particle launched at `speed`, v(t) = speed * e^(-k t) needs the slowing k * speed * e^(-k t) with
## k = -ln(drag), which is `damping` = k * speed and a curve of e^(-k t). That is exact for one launch speed, and
## the deceleration does not depend on a particle's own speed, so a spread of speeds would drift apart: a drag
## emitter's particles are launched at the MEAN speed (velocity + randvel / 2) and keep their spread of direction,
## position, size and life (the speed scatter of a drag emitter is lost: 9 percent either way for Manaan's waves).
## Returns {} when `drag` does not act on `e`, else {"speed", "damping", "curve" (a Curve over 0..1 of the life),
## "texture" (the same as a CurveTexture)}.
static func drag_profile(e: Dictionary, c: Dictionary, life: float) -> Dictionary:
	if life <= 0.0 or not drag_applies(e, c):
		return {}
	var k := -log(_value(c, "drag", 0.0))
	var speed := _value(c, "velocity", 0.0) + 0.5 * maxf(0.0, _value(c, "randvel", 0.0))
	var curve := Curve.new()
	curve.min_value = 0.0
	curve.max_value = 1.0
	var kl := k * life
	var steps := 12
	for i in steps + 1:
		var x := float(i) / steps
		var y := exp(-kl * x)
		curve.add_point(Vector2(x, y), -kl * y, -kl * y)
	var texture := CurveTexture.new()
	texture.curve = curve
	return {"speed": speed, "damping": k * absf(speed), "curve": curve, "texture": texture}


## The spin (degrees a second, Godot's unit) of an emitter's particles from `particlerot`, which is radians a second
## (`angle += dt * particlerot`, wrapped to +-2 pi, which Godot's angle does by being an angle). Every mode but
## `aligned_to_particle_dir`, which keeps the orientation it was born with. 0 without `research_v04`.
static func spin_degrees(e: Dictionary, c: Dictionary) -> float:
	if not research_v04 or render_mode(e) == 4:
		return 0.0
	return rad_to_deg(_value(c, "particlerot", 0.0))


## Whether render `mode` lays its quads in a plane (1 the emitter's, 2 the world's horizontal): such a sheet is often
## on a floor or wall, so it gets no soft fade and is drawn a little nearer the camera (SHEET_LIFT in the shaders).
static func lies_flat(mode: int) -> bool:
	return mode == 1 or mode == 2


## The render mode (RENDER_MODES) of emitter `e`.
static func render_mode(e: Dictionary) -> int:
	return int(RENDER_MODES.get(str(e.get("render", "")), 0))


## The start, mid and end heights of a sheet emitter's quads (render mode 1-4) that sets any (`sizestart_y` ...; each
## 0 takes that point's width); [] for one that sets none or a camera-facing one (whose
## quads stay square, as the owner has reviewed them).
static func sheet_heights(e: Dictionary, c: Dictionary) -> Array:
	if render_mode(e) == 0:
		return []
	var widths := [_value(c, "sizestart", 0.0), _value(c, "sizemid", 0.0), _value(c, "sizeend", 0.0)]
	var out := []
	var any := false
	for i in 3:
		var h := _value(c, HEIGHT_KEYS[i], 0.0)
		any = any or h > 0.0
		out.append(h if h > 0.0 else widths[i])
	return out if any else []


## A start -> mid -> end curve of `points` over the life, as shares of `top`.
static func size_curve(points: Array, top: float) -> Curve:
	var curve := Curve.new()
	for i in 3:
		curve.add_point(Vector2(0.5 * i, float(points[i]) / top if top > 0.0 else 0.0), 0.0, 0.0,
			Curve.TANGENT_LINEAR, Curve.TANGENT_LINEAR)
	return curve


## Sets the soft edge of the original particles' material (StandardMaterial3D, or the sheet shader of emitters.gd).
static func set_soft(mesh: QuadMesh, soft: bool) -> void:
	if mesh == null:
		return
	if mesh.material is StandardMaterial3D:
		var material := mesh.material as StandardMaterial3D
		if material.proximity_fade_enabled != soft:
			material.proximity_fade_enabled = soft
			material.proximity_fade_distance = SOFT_DISTANCE
	elif mesh.material is ShaderMaterial:
		var material := mesh.material as ShaderMaterial
		var lying := lies_flat(int(material.get_shader_parameter("mode")))
		material.set_shader_parameter("soft_distance", SOFT_DISTANCE if soft and not lying else 0.0)


static func _particle_shader(additive: bool, streak: bool, lit: bool, sixway := false) -> Shader:
	var key := "%s:%s:%s:%s" % [additive, streak, lit, sixway]
	if not _shaders.has(key):
		var shader := Shader.new()
		var base: Shader = load(PARTICLE_SHADER)
		var defines := ""
		if additive and not lit and not sixway:
			defines += "#define ADDITIVE\n"
		if streak:
			defines += "#define STREAK\n"
		if lit and not sixway:
			defines += "#define LIT\n"
		if sixway:
			defines += "#define SIXWAY\n"
		shader.code = defines + base.code
		_shaders[key] = shader
	return _shaders[key]


static func _noise_texture_2d() -> NoiseTexture2D:
	if _noise_2d == null:
		var noise := FastNoiseLite.new()
		noise.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
		noise.frequency = 0.02
		noise.fractal_octaves = 3
		_noise_2d = NoiseTexture2D.new()
		_noise_2d.width = 128
		_noise_2d.height = 128
		_noise_2d.seamless = true
		_noise_2d.noise = noise
	return _noise_2d


static func _noise_texture_3d() -> NoiseTexture3D:
	if _noise_3d == null:
		var noise := FastNoiseLite.new()
		noise.noise_type = FastNoiseLite.TYPE_PERLIN
		# About 2.5 cells across the texture and two octaves: a feature is HAZE_PERIOD / 2.5 metres and the finer layer half
		# that, nothing a froxel cannot show.
		noise.frequency = 0.05
		noise.fractal_octaves = 2
		_noise_3d = NoiseTexture3D.new()
		_noise_3d.width = 32
		_noise_3d.height = 32
		_noise_3d.depth = 32
		_noise_3d.seamless = true
		_noise_3d.noise = noise
	return _noise_3d


# The look of each class's GPU view: [soft distance (m), camera-inside fade (sizes), HDR at
# birth, HDR at death, flicker, erosion].
const _LOOK := {
	SMOKE: [0.35, 0.9, 1.0, 1.0, 0.0, 0.45],
	STEAM: [0.35, 0.7, 1.0, 1.0, 0.0, 0.4],
	CLOUD: [0.5, 0.15, 1.0, 1.0, 0.0, 0.35],
	FIRE: [0.25, 0.5, 1.1, 0.6, 0.18, 0.0],
	SPARKS: [0.0, 0.2, 3.5, 0.6, 0.25, 0.0],
	# A glow is steady: nothing in the data asks it to pulse (a clip that keys it still drives it).
	GLOW: [0.3, 0.5, 1.5, 1.0, 0.0, 0.0],
}


## Adds the modern views to `node`, an emitter whose original particles `p` (a CPUParticles3D
## named "Particles", already a child) were just built from `e` and `c`: a GPU particle view for
## the classes that have one, a haze body (fog volume) for fill smoke, a light for fire. `stats` counts
## ("fog", "lights", and "kinds": class -> number). Returns the class.
static func attach(node: Node3D, p: CPUParticles3D, e: Dictionary, c: Dictionary, texture: Texture2D,
		traits: Dictionary, birthrate: float, stats: Dictionary) -> String:
	if _disabled:
		return OTHER
	var info := classify(e, c, traits)
	var kind: String = info["kind"]
	stats["kind_" + kind] = int(stats.get("kind_" + kind, 0)) + 1
	p.set_meta(KIND_META, kind)
	p.add_to_group(GROUP)
	if keeps_original(kind, info):
		hold_frame(p)
		fade_evenly(p)
	if kind in GPU_KINDS and not keeps_original(kind, info):
		var view := _make_gpu(node, e, c, kind, texture, birthrate, info)
		if view != null:
			view.set_meta("fx_sparse", is_sparse(traits))
			node.add_child(view)
			if is_fill(kind, info) and int(stats.get("fog", 0)) < MAX_FOG_PER_MODEL:
				var tree := Engine.get_main_loop() as SceneTree
				if tree == null or tree.get_node_count_in_group(FOG_GROUP) < MAX_FOG_TOTAL:
					node.add_child(_make_haze(e, c, info, birthrate, traits))
					stats["fog"] = int(stats.get("fog", 0)) + 1
			if kind == FIRE and int(stats.get("lights", 0)) < LIGHTS_PER_MODEL and birthrate * float(info["life"]) >= 3.0:
				node.add_child(_make_light(e, c, info, traits))
				stats["lights"] = int(stats.get("lights", 0)) + 1
	ensure_watch()
	apply_tier(p, MODERN_FX.tier)
	return kind


static func _make_gpu(node: Node3D, e: Dictionary, c: Dictionary, kind: String, texture: Texture2D,
		birthrate: float, info: Dictionary) -> GPUParticles3D:
	var life := float(info["life"])
	var sizes := [_value(c, "sizestart", 0.0), _value(c, "sizemid", 0.0), _value(c, "sizeend", 0.0)]
	var size_max: float = sizes.max()
	if life <= 0.0 or size_max <= 0.0 or birthrate <= 0.0:
		return null
	var additive := str(e.get("blend", "")) == "lighten"
	var streak := kind == SPARKS
	var mass := _value(c, "mass", 0.0)
	var look: Array = _LOOK[kind]
	var xsize := _value(c, "xsize", 0.0)
	var ysize := _value(c, "ysize", 0.0)

	var g := GPUParticles3D.new()
	g.name = GPU_NAME
	var puff: Array = PUFF.get(kind, [1.0, 1.0])
	var demand := puff_demand(kind, birthrate, life)
	var fill := is_fill(kind, info)
	# A puff view is built with room for the densest tier; `tier_ratio` says how many of them a tier draws.
	g.amount = clampi(ceili(float(demand) * (SETTINGS_GFX.fill_density_max() if fill else 1.0)), 1, HARD_AMOUNT if PUFF.has(kind) else MAX_AMOUNT)
	g.set_meta("fx_demand", demand)
	g.set_meta("fx_fill", fill)
	g.set_meta("fx_kind", kind)
	g.set_meta("fx_six_name", String(node.name))
	g.lifetime = life
	g.preprocess = life
	# INHERIT: the particles ride the emitter (emitter_flags.gd); every other emitter keeps its world.
	g.local_coords = EMITTER_FLAGS.rides(e)
	g.draw_order = GPUParticles3D.DRAW_ORDER_VIEW_DEPTH
	g.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# Every frame: at 30 steps a second the puffs moved every other frame (judder), and the engine's
	# interpolation does not reach the billboards drawn by our shader.
	g.fixed_fps = 0
	g.emitting = false
	if "use_fixed_seed" in g:
		g.use_fixed_seed = true
		g.seed = hash(String(node.name)) & 0x7fffffff

	var pm := ParticleProcessMaterial.new()
	pm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	pm.emission_box_extents = Vector3(0.005 * xsize, 0.001, 0.005 * ysize)
	pm.lifetime_randomness = LIFE_SPREAD
	pm.direction = Vector3.UP
	pm.spread = clampf(rad_to_deg(0.5 * _value(c, "spread", 0.0)), 0.0, 180.0)
	var velocity := _value(c, "velocity", 0.0)
	pm.initial_velocity_min = velocity
	pm.initial_velocity_max = velocity + maxf(0.0, _value(c, "randvel", 0.0))
	# `drag`: only a point-to-point attraction emitter has it, as `pow(drag, dt)` (`drag_profile`: launched at
	# the mean speed, damping times an exponential curve); with research_v04 off, the even slowing of every emitter.
	var drag := drag_profile(e, c, life)
	if not drag.is_empty():
		pm.initial_velocity_min = float(drag["speed"])
		pm.initial_velocity_max = pm.initial_velocity_min
		pm.damping_min = float(drag["damping"])
		pm.damping_max = pm.damping_min
		pm.damping_curve = drag["texture"]
	elif not research_v04:
		pm.damping_min = drag_damping(c, life)
		pm.damping_max = pm.damping_min
	# Sparks and sheets fall with their mass, signed (1 is the earth's pull, below 0 lifts); smoke, steam and
	# cloud only feel the weak lift or sink they were tuned with.
	var pull := 0.0
	if kind == SPARKS:
		pull = mass_pull(c) if research_v04 else clampf(mass, 0.0, 3.0) * 9.81
	elif kind == SMOKE or kind == STEAM or kind == CLOUD:
		pull = clampf(mass, -0.2, 0.2) * 2.0
	elif render_mode(e) != 0 or not research_v04:
		pull = sheet_pull(e, c)
	pm.gravity = Vector3(0.0, -pull, 0.0)
	if kind == SPARKS:
		pm.particle_flag_align_y = true
	elif kind == SMOKE or kind == STEAM or kind == CLOUD:
		pm.angle_min = -180.0
		pm.angle_max = 180.0
		var spin := clampf(absf(_value(c, "particlerot", 0.3)), 0.1, 1.0) * 20.0
		pm.angular_velocity_min = -spin
		pm.angular_velocity_max = spin
		# A slow curl: the noise moves slowly and each puff feels it differently.
		pm.turbulence_noise_strength = 0.45 if kind != CLOUD else 0.2
		pm.turbulence_noise_scale = 2.0
		pm.turbulence_noise_speed = Vector3(0.04, 0.1, 0.04)
		pm.turbulence_noise_speed_random = 0.4
		pm.turbulence_influence_min = 0.01
		pm.turbulence_influence_max = 0.04
		pm.scale_min = PUFF_SCALE.x
		pm.scale_max = PUFF_SCALE.y
		g.set_meta("fx_scale_spread", PUFF_SCALE)
	# `particlerot`, radians a second: the other kinds spin their quad about its normal (the puffs keep their own
	# tuned turn above); `aligned_to_particle_dir` keeps its birth orientation.
	if not PUFF.has(kind) and kind != SPARKS:
		var turn := spin_degrees(e, c)
		pm.angular_velocity_min = turn
		pm.angular_velocity_max = turn
	var mode := 0 if streak else render_mode(e)
	var heights := [] if PUFF.has(kind) or streak else sheet_heights(e, c)
	if not heights.is_empty():
		# A sheet with its own height: the particle's Y scale is the height, X and Z the width.
		size_max = maxf(size_max, float(heights.max()))
		var xyz := CurveXYZTexture.new()
		xyz.curve_x = size_curve(sizes, size_max)
		xyz.curve_y = size_curve(heights, size_max)
		xyz.curve_z = size_curve(sizes, size_max)
		pm.scale_curve = xyz
	else:
		var curve_texture := CurveTexture.new()
		curve_texture.curve = size_curve(sizes, size_max)
		pm.scale_curve = curve_texture
	var ramp := Gradient.new()
	ramp.offsets = PackedFloat32Array([0.0, 0.5, 1.0])
	var alpha0 := _value(c, "alphastart", 1.0)
	ramp.colors = PackedColorArray([
		_ramp_colour(c, "colorstart", alpha0),
		_ramp_colour(c, "colormid", _value(c, "alphamid", 1.0)),
		_ramp_colour(c, "colorend", _value(c, "alphaend", 1.0)),
	])
	var ramp_texture := GradientTexture1D.new()
	ramp_texture.gradient = ramp
	ramp_texture.width = 64
	pm.color_ramp = ramp_texture
	var h := maxi(int(e.get("x_grid", 1)), 1)
	var v := maxi(int(e.get("y_grid", 1)), 1)
	var frames := h * v
	var fps := _value(c, "fps", 0.0)
	var last := 0
	if frames > 1:
		var first := clampi(int(_value(c, "framestart", 0.0)), 0, frames - 1)
		last = clampi(int(_value(c, "frameend", float(frames - 1))), first, frames - 1)
		var per_life := fps * life if fps > 0.0 else float(last - first + 1)
		# A puff that lives a fraction of a second would play the whole sheet at 40 frames a second and shimmer: the
		# sheet turns no faster than FLIP_FPS_MAX (a long-lived smoke's own rate, about 3, is untouched).
		if PUFF.has(kind):
			per_life = minf(per_life, FLIP_FPS_MAX * life)
		pm.anim_offset_min = float(first) / frames
		pm.anim_offset_max = pm.anim_offset_min
		if EMITTER_FLAGS.random_start(e) and last > first:
			pm.anim_offset_max = clampf(float(last + 1) / frames, pm.anim_offset_min, 1.0)
		pm.anim_speed_min = per_life / frames
		pm.anim_speed_max = pm.anim_speed_min
	g.process_material = pm

	var material := ShaderMaterial.new()
	material.shader = _particle_shader(additive, streak, false)
	material.set_meta("fx_additive", additive)
	material.set_meta("fx_streak", streak)
	material.set_shader_parameter("tex", texture)
	material.set_shader_parameter("noise_tex", _noise_texture_2d())
	material.set_shader_parameter("grid", Vector2(h, v))
	material.set_shader_parameter("frame_last", float(last))
	material.set_shader_parameter("frame_loop", fps > 0.0)
	# A sheet lying in a plane (mode 1 or 2) has no soft fade: it lies on the surface the fade measures to.
	material.set_shader_parameter("soft", 0.0 if lies_flat(mode) else float(look[0]))
	material.set_shader_parameter("near_sizes", float(look[1]))
	material.set_shader_parameter("hdr", float(look[2]) if additive or kind == SPARKS else 1.0)
	material.set_shader_parameter("hdr_end", float(look[3]) if additive or kind == SPARKS else 1.0)
	material.set_shader_parameter("flicker", float(look[4]))
	material.set_shader_parameter("erode", float(look[5]))
	material.set_shader_parameter("puff", 1.0 if PUFF.has(kind) else 0.0)
	material.set_shader_parameter("mode", mode)
	material.render_priority = OVER_WATER_PRIORITY
	var quad_size := size_max * float(puff[1])
	if PUFF.has(kind) and not streak:
		g.draw_pass_1 = puff_mesh(quad_size)
	else:
		var quad := QuadMesh.new()
		quad.size = Vector2(quad_size, quad_size * STREAK) if streak else Vector2(quad_size, quad_size)
		g.draw_pass_1 = quad
	g.material_override = material

	# The box that culls it: the emitter's rectangle plus how far its particles fly.
	var reach := absf(velocity) * life + maxf(0.0, _value(c, "randvel", 0.0)) * life + 0.5 * absf(pull) * life * life + size_max * (2.5 if fill else 1.5)
	var ext := Vector3(0.005 * xsize + reach, reach, 0.005 * ysize + reach)
	g.visibility_aabb = AABB(-ext, ext * 2.0)
	if kind != CLOUD:
		g.visibility_range_end = clampf(size_max * 60.0 + 25.0, 30.0, 140.0)
	return g


## The mesh a puff is drawn on: the octagon round the circle inscribed in a `size` square, as a fan about its centre,
## with the square's UVs. A puff's alpha is zero outside that circle (the shader's edge envelope), so the square's
## corners only cost pixels: the octagon covers 83 percent of the square and still holds the whole circle.
static func puff_mesh(size: float) -> ArrayMesh:
	var r := 0.5 * size / cos(PI / 8.0)
	var verts := PackedVector3Array([Vector3.ZERO])
	var normals := PackedVector3Array([Vector3.BACK])
	var uvs := PackedVector2Array([Vector2(0.5, 0.5)])
	for k in 8:
		var angle := PI / 8.0 + float(k) * PI / 4.0
		var p := Vector2(cos(angle), sin(angle)) * r
		verts.append(Vector3(p.x, p.y, 0.0))
		normals.append(Vector3.BACK)
		uvs.append(Vector2(0.5 + p.x / size, 0.5 - p.y / size))
	var indices := PackedInt32Array()
	for k in 8:
		indices.append_array([0, 1 + (k + 1) % 8, 1 + k])
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


# A ramp colour: the controller's RGB with alpha `a` (a missing colour is white).
static func _ramp_colour(c: Dictionary, key: String, a: float) -> Color:
	var rgb: Variant = _rgb(c, key)
	var col: Color = rgb if rgb != null else Color.WHITE
	return Color(col.r, col.g, col.b, clampf(a, 0.0, 1.0))


## The haze body of a fill smoke emitter: a box FogVolume (fx_particle_fog.gdshader) sized from the emitter's data, which
## `apply_tier` shows at tiers 3 and 4 while volumetric fog runs. Round the emission rectangle, as far to the side as the
## puffs travel and a puff's size on each side, the box a little bigger than that because the shader fades its outer
## half; its density is the emitter's own cover (alpha, how many puffs are alive, how big each, how much of its square the
## texture covers) spread over that box.
static func _make_haze(e: Dictionary, c: Dictionary, info: Dictionary, birthrate: float, traits := {}) -> FogVolume:
	var size_max := float(info["size"])
	var travel := float(info["travel"])
	var life := float(info["life"])
	var xsize := 0.01 * _value(c, "xsize", 0.0)
	var ysize := 0.01 * _value(c, "ysize", 0.0)
	# How far to the side a puff goes: the cone's half angle, up to straight out.
	var half := clampf(0.5 * _value(c, "spread", 0.0), 0.0, 0.5 * PI)
	var side := travel * sin(half)
	var cover := 2.0 * size_max
	var box := Vector3(
		clampf(HAZE_FADE_GROW * (xsize + 2.0 * side + cover), HAZE_MIN.x, HAZE_MAX.x),
		clampf(HAZE_FADE_GROW * (travel + cover), HAZE_MIN.y, HAZE_MAX.y),
		clampf(HAZE_FADE_GROW * (ysize + 2.0 * side + cover), HAZE_MIN.z, HAZE_MAX.z))
	# How much of the picture the puffs cover along a line of sight: as many as are alive, each its own area, each as opaque
	# as the emitter makes it, over the box's footprint and height; then thinned for a texture sparser than a puff.
	var alpha := clampf(maxf(_value(c, "alphamid", 0.5), maxf(_value(c, "alphastart", 0.5), _value(c, "alphaend", 0.0))), 0.03, 1.0)
	var mid := maxf(_value(c, "sizemid", size_max), 0.5 * size_max)
	var across := sqrt(box.x * box.z)
	var tau := clampf(alpha * birthrate * life * mid * mid / (across * box.y), FOG_DEPTH_MIN, FOG_DEPTH_MAX) * coverage_share(traits)
	var volume := FogVolume.new()
	volume.name = FOG_NAME
	volume.shape = RenderingServer.FOG_VOLUME_SHAPE_BOX
	volume.size = box
	# The foot a little under the emitter, so the haze is thick at the floor it stands on.
	volume.position = Vector3(0.0, 0.5 * box.y - 0.15 * box.y, 0.0)
	var material := ShaderMaterial.new()
	material.shader = load(FOG_SHADER)
	material.set_shader_parameter("noise", _noise_texture_3d())
	material.set_shader_parameter("scale", 1.0 / HAZE_PERIOD)
	material.set_shader_parameter("density", FOG_GAIN * tau / across)
	var base: Variant = _rgb(c, "colormid")
	var col: Color = base if base != null else Color(0.7, 0.7, 0.72)
	material.set_shader_parameter("albedo", Color(col.r, col.g, col.b, 1.0).lerp(Color.WHITE, 0.25))
	# The emitter's own rise is the main layer's flow; the shader's churn comes on top of it whatever it is.
	var rise := travel / life if life > 0.0 else 0.0
	material.set_shader_parameter("flow", Vector3(0.04, clampf(rise, 0.1, 0.5), 0.03))
	volume.material = material
	volume.visible = false
	volume.add_to_group(FOG_GROUP)
	return volume


static func _make_light(e: Dictionary, c: Dictionary, info: Dictionary, traits: Dictionary) -> OmniLight3D:
	var base: Variant = _rgb(c, "colorstart")
	var col: Color = base if base != null else Color.WHITE
	var tint: Color = traits.get("tint", Color.WHITE)
	var colour := Color(col.r * tint.r, col.g * tint.g, col.b * tint.b, 1.0)
	var light := OmniLight3D.new()
	light.name = LIGHT_NAME
	light.light_color = colour
	light.light_energy = 0.9
	light.set_meta("fx_energy", 0.9)
	light.omni_range = clampf(float(info["size"]) * 4.0, 2.0, 5.0)
	light.omni_attenuation = 1.6
	light.shadow_enabled = false
	light.light_specular = 0.0
	light.light_bake_mode = Light3D.BAKE_DISABLED
	light.position = Vector3(0.0, 0.5 * float(info["size"]), 0.0)
	light.visible = false
	light.add_to_group(LIGHT_GROUP)
	return light


# ---- sprites of `single` emitters ----

## The modern material of a `single` emitter's sprite: same inputs as the original's, `card`
## for an alpha-cut card. Shared by key.
static func sprite_material(tex_path: String, texture: Texture2D, mode: int, additive: bool,
		card: bool, frame: Vector4, batched: bool, flip := Vector2(1.0, 0.0)) -> ShaderMaterial:
	var key := "%s|%d|%s|%s|%s|%s|%s" % [tex_path, mode, additive, card, frame, batched, flip]
	if not _sprite_materials.has(key):
		var variant := "%s:%s:%s" % [additive, card, batched]
		if not _sprite_shaders.has(variant):
			var shader := Shader.new()
			var base: Shader = load(SPRITE_SHADER)
			var defines := ""
			if batched:
				defines += "#define BATCHED\n"
			if additive:
				defines += "#define ADDITIVE\n"
			elif card:
				defines += "#define CARD\n"
			shader.code = defines + base.code
			_sprite_shaders[variant] = shader
		var material := ShaderMaterial.new()
		material.shader = _sprite_shaders[variant]
		material.set_shader_parameter("tex", texture)
		material.set_shader_parameter("mode", mode)
		material.set_shader_parameter("frame", frame)
		material.set_shader_parameter("flip", flip)
		material.render_priority = OVER_WATER_PRIORITY
		_sprite_materials[key] = material
	return _sprite_materials[key]


## Whether a `single` emitter is an alpha-cut card (a class FOLIAGE emitter).
static func is_card(e: Dictionary, c: Dictionary, traits: Dictionary) -> bool:
	return str(classify(e, c, traits)["kind"]) == FOLIAGE


## Records both materials of a sprite node and shows the one `MODERN_FX.tier` wants.
static func tag_sprite(sprite: GeometryInstance3D, legacy: Material, modern: Material) -> void:
	if _disabled:
		return
	sprite.set_meta(LEGACY_META, legacy)
	sprite.set_meta(MODERN_META, modern)
	apply_sprite_tier(sprite, MODERN_FX.tier)
	ensure_watch()


static func apply_sprite_tier(sprite: Node, tier: int) -> void:
	if not (sprite is GeometryInstance3D) or not sprite.has_meta(MODERN_META):
		return
	var want: Material = sprite.get_meta(MODERN_META) if tier >= 1 else sprite.get_meta(LEGACY_META)
	if (sprite as GeometryInstance3D).material_override != want:
		(sprite as GeometryInstance3D).material_override = want


# ---- the particle budget ----

## Thins the visible GPU particle views when together they draw more than MAX_TOTAL particles:
## each gets the same share of its amount (not below 30 percent). Returns the total drawn.
static func enforce_budget(tree: SceneTree) -> int:
	var total := 0
	var views := []
	for p in tree.get_nodes_in_group(GROUP):
		var view := _sibling(p, GPU_NAME) as GPUParticles3D
		if view != null and view.is_visible_in_tree() and view.emitting:
			views.append(view)
			total += ceili(float(view.amount) * tier_ratio(view, MODERN_FX.tier))
	var share := 1.0 if total <= MAX_TOTAL else maxf(0.3, float(MAX_TOTAL) / float(total))
	for view in views:
		var want := share * tier_ratio(view, MODERN_FX.tier)
		if not is_equal_approx(view.amount_ratio, want):
			view.amount_ratio = want
	return mini(total, MAX_TOTAL)


## Forgets the Environment that `fog_ready` found (the watcher does this once a second, so a
## new area's environment is found).
static func forget_environment() -> void:
	_env_cache = null


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	CLOCK.release_caches()
	_shaders.clear()
	_sprite_shaders.clear()
	_sprite_materials.clear()
	_noise_2d = null
	_noise_3d = null
	_env_cache = null
	# The watcher node is the tree's: it is freed with it, and a scene change must not lose it.
