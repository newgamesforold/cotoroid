# SPDX-License-Identifier: GPL-3.0-or-later
#
# How an area is lit and how its air looks. Presentation only: the
# core reports the area's colours (`CotoroidWorld.area_lighting()`, from the
# ARE) and the converter keeps each model's light nodes, lightmaps and "fogged"
# byte in the glTF extras; nothing here decides an outcome.
#
# The design is not the old engines' simple shading. The content data is the
# input, Godot's Forward+ renderer is how it is shown:
#
# * Rooms are shown by their lightmaps. The lightmap is the authored look of an
#   area (the room lights are baked into it), so a lightmapped surface becomes a
#   ShaderMaterial (shaders/room_lightmap.gdshader) whose emission is diffuse x
#   lightmap. It takes no ambient light (the lightmap holds it), but its
#   diffuse colour still takes real-time light on top. Because the emission is
#   in linear HDR, the tonemapper, glow and fog treat baked light as light.
# * Creatures, placeables and doors are lit by the area's ambient colour (with a
#   floor so nothing goes black), a fill light that lights only them (not
#   the baked rooms), and the real-time lights: model light nodes that the
#   content marks as lighting moving objects (OmniLight3D, a budgeted few
#   nearest the camera, a smaller few with shadows), and flashes.
# * Light nodes of room models whose lightmaps already hold them are skipped
#   (`baked`): the lights the content says affect no moving object. The others
#   in a lightmapped model light only the actors' visual layer, so they do not
#   double-light the baked surfaces. This holds for the shadowed ones too: their
#   shadow keeps the light from reaching an actor through a wall. They once also
#   lit the rooms, but only the few nearest the camera have a shadow, so a hot spot
#   and hard shadows snapped on and off the walls in steps as the camera walked
# What falls on the floor comes from fx_shadow.gd.
# * The non-lightmapped meshes of a room cast no shadow unless their MDL "shadow" byte
#   says so (`settle_room_casters`). They are on the actors' layer, so they would be in
#   fx_shadow.gd's actor shadow map, which holds no walls for them to be stopped by.
# * Open ground with no lightmap (the Dune Sea) is lit by suns: lamps of the area's sky model with a
#   radius of a kilometre or more that the content marks as lighting the rooms too
#   (`settle_sunlit_rooms`). That ground takes the suns and the area's ambient, not the actors' fill.
# * Many outdoor areas hold their sun as a far lamp that lights moving things only (`settle_far_lamps`). It
#   lights the actors with the original's falloff, and the fill light gives way to it.
# * Research on the original's lights shaped the lamps that light the actors (the
#   lights of a lightmapped model, which light only LAYER_ACTORS). Their falloff is
#   fitted to the original's, 1 / (1 + 9 d^2 / (2 R^2)), within what Godot's fixed omni curve
#   allows (`fitted_energy`, ACTOR_LAMP_DECAY). Which of them are lit is chosen by
#   priority, then distance / radius from the nearest actor, not the camera (`_choose`); the
#   research's capacity of three per receiver is not copied. An ambient-only lamp is no
#   Godot light there; its colour x multiplier x the falloff adds to the ambient of a probed actor
#   (lightmap_probes.gd, `ambient_lamp_colour`). Other lights of models with no lightmap (props, the
#   rooms of an area with none) keep the old curve and the camera's order. Not changed: the
#   brightness option (the original's default is 57, its mapping to a display ramp is
#   unknown, so Cotoroid has no equivalent) and the room loops (room_loops.gd).
# * The Environment: AgX tonemapping, glow for emission and sprites, SSAO (and
#   with `ultra` SSIL; volumetric fog only for fill smoke), the area's linear fog in its colour
#   (only on models whose MDL "fogged" byte is set; the others get no fog).
#
# Two switches (module.gd): `--lighting=modern|classic` (F7) and
# `--lighting-fx=off|low|fast|full|ultra` (F8). classic is unshaded diffuse x
# lightmap with the area's ambient and fog and nothing else, for comparing.
# low (for slow PCs) is fast with only a few lights; fast keeps
# the lights but no shadows, SSAO, SSIL or volumetric fog; off is the tonemapped
# lightmaps and ambient only.
#
# Settings: the Graphics page (settings_graphics.gd) sets the mode, the
# effects level, the surface cap and the actors' probes (`apply_graphics`, found in group
# GRAPHICS_GROUP; also the module's emitter sprites and dangly meshes), live. A
# command-line flag (--lighting=, --lighting-fx=, --lighting-probes=, --surfaces=,
# --no-model-sprites, --dangly=) wins over its setting, and the debug keys still work
# (a setting is applied only when it changes).
#
# Surface materials (scripts/surface_materials.gd): environment
# maps, bump, cycling and scrolling textures, water, self-illumination and skies
# come from the same place. A material with such a feature becomes a ShaderMaterial of
# shaders/surface.gdshader (a lightmapped one keeps the look above), the others are
# unchanged. They follow the same switches: `surf_level` is 0 with `--surfaces=0`
# (F10), 1 in classic or with effects off or low, 2/3/4 for fast/full/ultra (full adds
# refracted water, ultra screen-space reflections), and never above `surface_cap`
# (the Graphics page's "Surface effects"). The Environment reflects the
# area's default env map as a Sky where a material wants Godot's reflection.
extends Node3D

const SHADER_PATH := "res://shaders/room_lightmap.gdshader"
const SURFACE_MATERIALS := preload("res://scripts/surface_materials.gd")
const FIELD_RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const ATMOSPHERE := preload("res://scripts/fx_atmosphere.gd")
const ROOM_PROBES := preload("res://scripts/fx_atmosphere_probes.gd")
const SHADOWS := preload("res://scripts/fx_shadow.gd")
const GLB_PATH_META := "cotoroid_glb_path"   # set by module.gd on a loaded model (emitters.gd FX_META)
# Visual layers (VisualInstance3D.layers, Light3D.light_cull_mask).
const LAYER_ACTORS := 1
const LAYER_BAKED := 2
const LAYER_ALL := 3
## Room meshes with no lightmap that the area's suns light; they are on LAYER_BAKED too.
const LAYER_SUNLIT := 4
const GROUP := "cotoroid_model_lights"
## The node is in this group, so the settings can find the module's lighting.
const GRAPHICS_GROUP := "cotoroid_area_lighting"
const FLASH_GROUP := "cotoroid_flash_lights"
## Meshes far larger than a room (a sky box: faces about 1 km wide and 500 m or more from the
## model, seen through a window or over a roof) are in this group, so `fit_camera_far` keeps
## the camera's far plane beyond them. Without it the module camera's 500 m far plane cuts
## the faces and the clear colour (black) shows wherever the skyline billboards are cut out
## (`tar_m02af`).
const HUGE_GROUP := "cotoroid_huge_meshes"
## A mesh whose bounding box is longer than this (metres) is in HUGE_GROUP.
const HUGE_MESH_SIZE := 300.0
## The far plane never goes beyond this (depth precision, culling cost).
const MAX_CAMERA_FAR := 6000.0

const MODES := ["modern", "classic"]
const FX_LEVELS := ["off", "low", "fast", "full", "ultra"]
## What each level enables, as the old ladder's rank: 0 nothing, 1 lights and glow, 2 adds
## SSAO and shadows, 3 adds SSIL. low is rank 1 with fewer lights.
const FX_RANK := {"off": 0, "low": 1, "fast": 1, "full": 2, "ultra": 3}

# Ambient light of the actors: the area's colour with a floor, and what is used
# when the area has none.
const AMBIENT_FLOOR := 0.30
const DEFAULT_AMBIENT := Color(0.52, 0.52, 0.56)
const DEFAULT_CLEAR := Color(0.03, 0.035, 0.05)
# The lightmaps are authored dim (they were drawn for a 2002 monitor); modern mode
# lifts them a little before the tonemapper.
const DEFAULT_LIGHTMAP_GAIN := 1.1
# The contrast of the AgX curve (Godot's default is 1.25). With the lightmap gain this keeps the dark parts of a room as
# bright as the original shows them.
const AGX_CONTRAST := 1.1
# Toward the sun of an area file, in the world. The file has no direction: this one fits what the original shows on
# floors, walls and ceilings of the areas that have one (provisional, to about 15 degrees).
const AREA_SUN_DIRECTION := Vector3(0.3, 0.71, -0.64)
# 0.5 (was 0.3), so a creature in a dim room still has shape.
const FILL_ENERGY := 0.5
const FILL_COLOR := Color(1.0, 0.97, 0.92)
# The key light of the six-way smoke (fx_particle.gdshader, SIXWAY): the one light the
# smoke's lit side, dense core and glow-from-behind follow. The area gives no direction (an ARE has colours only), so it is
# the fill light's, the way the actors are lit: from above and to one side, which the camera sees from its own side in
# most views. Where the area has a sun (a diffuse colour that is not near black) the key is that colour; indoors, where
# the diffuse is black, a soft key over the room in the hue of the area's ambient, at KEY_INDOOR of its strength.
const KEY_SUN_MIN := 0.12
const KEY_INDOOR := 0.6
const KEY_TINT := 0.35
const KEY_OVERHEAD := Vector3(0.2, 1.0, 0.25)
# Energy of a model light = multiplier x this.
const LIGHT_ENERGY_SCALE := 1.0
# A lamp's light on a point d from it, radius R,
# is 1 / (1 + 9 d^2 / (2 max(R, 0.1)^2)): 0.4706 at R/2, 0.1818 at R, never zero. Godot's omni
# curve is fixed, E x (1 - (d/R)^4)^2 x d^-decay, so a lamp that lights the actors is fitted to
# it (`fitted_energy`): decay ACTOR_LAMP_DECAY and an energy that makes the two equal at R/2.
# 0.35 is the decay with the least RMS error over d = 0.05 R .. 0.85 R (0.072; 0.5 gives 0.139,
# 0.4 gives 0.080, the old 1.4 gives 0.955, all of the research value, which is 1 at d = 0).
# From about 0.9 R Godot's curve has gone to zero and the original's stays near 0.2: not
# reproduced. The fit is the same shape for every R, so one decay serves all radii.
const ACTOR_LAMP_DECAY := 0.35
# The one knob that scales every actor lamp after the fit, to tune the look of the characters
# against the original's.
const ACTOR_LAMP_GAIN := 1.0
# The most a content multiplier counts for in a lamp that lights the actors. Nearly every such lamp
# is 1 to 3; a few rooms hold 20 to 50 (five ceiling lamps of 50 in `m11aa_03a`). There the
# light cannot go past full bright on a 2002 renderer, but Godot's is HDR and adds up, so a
# creature or door under them turned white with a halo. 3 is the
# largest ordinary value, so those lamps do not change.
const ACTOR_LAMP_MAX_MULTIPLIER := 3.0
# An ambient-only lamp adds colour x multiplier x the attenuation to the ambient of a
# probed actor (lightmap_probes.gd) instead of being a Godot light. This scales that sum.
const AMBIENT_LAMP_GAIN := 1.0
# `lightpriority` is 1..5 in the content (one model holds 0xFFFFFFF9); the
# HIGHER number wins. A missing value or one outside 1..5 counts as the default, so every lamp is
# equal on a cache that lacks the field.
const DEFAULT_LAMP_PRIORITY := 5
const AMBIENT_LAMP_GROUP := "cotoroid_ambient_lamps"
const AMBIENT_ONLY_ENERGY := 0.5
## A lamp with at least this radius (metres) that lights the rooms (`dynamic_type` SUN_DYNAMIC_TYPE; 2 is
## moving things only) is a sun of the area (`settle_sunlit_rooms`).
const SUN_RADIUS := 1000.0
const SUN_DYNAMIC_TYPE := 1
## A lamp of a room model with no lightmap with at least this radius (metres) that lights moving things only
## (`dynamic_type` ACTOR_DYNAMIC_TYPE) is a far lamp (`settle_far_lamps`): the sun of most outdoor areas.
const FAR_LAMP_RADIUS := 100.0
const ACTOR_DYNAMIC_TYPE := 2
## Nearer than this share of its radius to the middle of the rooms, a far lamp has no decay: the original's
## falloff is above 0.95 there, and the fitted curve would rise past it.
const FAR_LAMP_FLAT := 0.1
## The least of the actors' fill light that stays where the area's own suns and far lamps light them. Matched to
## the original on the same character from behind: with none left the side turned from the sun is too dark.
const FILL_SHARE_MIN := 0.25
## How fast the fill light gives way or comes back when they are shown or hidden (per second).
const FILL_SHARE_RATE := 2.0
# Every light fades in over 0.3 s and out over 0.15 s (the original steps +dt/0.3
# and -2 dt/0.3), whatever its `fading` flag says.
const FADE_IN_SECONDS := 0.3
const FADE_OUT_SECONDS := 0.15
const RESELECT_SECONDS := 0.1
# The original's display brightness is 0..100, default 57, gamma = 2.0 - b x 0.01 x 1.77
# (2.0 at 0, 0.9911 at 57, 0.23 at 100) through a hardware ramp. Ours is a lookup curve applied after the
# AgX tonemapper, with the exponent taken relative to the default's gamma, so BRIGHTNESS_DEFAULT is the
# identity (no curve at all) and the image of every existing setup is unchanged.
const BRIGHTNESS_DEFAULT := 57
const BRIGHTNESS_MAX_GAMMA := 2.0
const BRIGHTNESS_MIN_GAMMA := 0.23
# Lights further than this from the camera (beyond their own radius) are off.
const MAX_LIGHT_DISTANCE := 45.0
# How much nearer another sun must be to take over the actors' shadow from the one in use (`shadow_lamp`).
const SHADOW_LAMP_KEEP := 0.8
# How far a scene's camera moves in a frame when it cuts (metres).
const CUT_DISTANCE := 1.5
# Per effects level: lights lit at once, and lights with shadows.
const LIGHT_BUDGET := {"off": 0, "low": 4, "fast": 10, "full": 20, "ultra": 32}
const SHADOW_BUDGET := {"off": 0, "low": 0, "fast": 0, "full": 2, "ultra": 4}
const MAX_FLASHES := 6
# A model light that lights the actors stays at least this far (metres, across the floor)
# from a creature's axis while it is at the creature's height, ACTOR_LIGHT_HEIGHT above its
# feet. Content can put a light inside a creature: a console's screen
# light 0.54 m in front of the screen sits in the chest of whoever stands at it. The
# old omni falloff grew as the distance shrank (d^-1.4; the fitted falloff grows
# less, d^-0.35, but still rises), so a light a few centimetres
# from the skin is ten to twenty-five times as bright as at 1 m and blows the skin out
# to white; a fixed-function light of the old engines never exceeds its colour. Moving
# the light out to the gap keeps the tint it gives and caps its strength; it goes back
# when the creature leaves.
const ACTOR_LIGHT_GAP := 0.6
const ACTOR_LIGHT_HEIGHT := 2.2

var mode := "modern"
var fx := "full"
# `--lighting-probes=0` turns off the actors' lightmap ambient probes (lightmap_probes.gd).
var probes_on := true
# `--lighting-room-probes=0` turns off the rooms' reflection probes (fx_atmosphere_probes.gd), to compare.
var room_probes_on := true
## The "Modern effects" setting (scripts/modern_fx.gd).
var modern_fx_on := true
## The most that the surface materials may do (0 off .. 4); the Graphics page's setting.
var surface_cap := 4
# Brightness of the baked light in modern mode (classic is 1). `--lighting-gain=<n>`.
var lightmap_gain := DEFAULT_LIGHTMAP_GAIN
# Test aids: `--lighting-ambient=r,g,b` and `--lighting-fog=near,far,r,g,b` override
# what the core reports (until the area reports its own).
var _override_ambient: Variant = null
var _override_fog: Variant = null
# The area's lighting as the core reports it (see `set_area`): ambient, fog_on,
# fog_near, fog_far, fog_color (Color or null); sun_ambient and sun_diffuse are the area's sun (`_set_area_sun`), sun_diffuse is also the six-way smoke's key colour
# (where it is not near black).
var area := {}
var stats := {
	"materials": 0,   # lightmapped materials replaced by the room shader
	"baked_meshes": 0, # meshes moved to the baked visual layer
	"fog_off": 0,     # materials set to take no fog (MDL "fogged" byte 0)
	"lights": 0,      # OmniLight3D made from model light nodes
	"lights_shadow": 0, # of those, allowed to cast shadows
	"skip_no_values": 0, # light nodes of a cache without colour or radius (v12)
	"skip_baked": 0,  # light nodes already in a lightmap (affect no moving object)
	"ambient_lamps": 0, # ambient-only lights of lightmapped models: ambient colour of probed actors, no light
	"room_casters_off": 0, # non-lightmapped room meshes the MDL does not let cast
	"suns": 0,        # far lamps that light rooms with no lightmap
	"sunlit_meshes": 0, # room meshes with no lightmap lit by them
	"far_lamps": 0,   # lamps of the sky that light moving things only (`settle_far_lamps`)
	"lightmap_missing": 0, # materials whose named lightmap the content lacks: shown as baked and unlit
}
var _env: Environment
# The display brightness setting, 0..100 (`graphics/brightness`).
var brightness := BRIGHTNESS_DEFAULT
static var _curve_cache := {}
var _camera: Camera3D
# The camera's far plane as the scene set it; `fit_camera_far` never goes below it.
var _base_far := 0.0
## The ceiling of the camera's far plane: MAX_CAMERA_FAR, or what a minigame stage declares (its `Far_Clip`),
## set by minigame_view.gd while a session is open. A race's sky box has faces about 9 km from the start; at
## the ordinary ceiling its far face is cut and the clear colour shows in its place (race look).
var far_limit := MAX_CAMERA_FAR
var _world: Object
var _fill: DirectionalLight3D
# How much of the fill is left beside the area's own suns and far lamps, and what it is moving to (`_reselect`).
var _fill_share := 1.0
var _fill_wanted := 1.0
# What the ambient-only far lamps add to the area's ambient (`settle_far_lamps`).
var _far_ambient := Color(0, 0, 0)
var _shaders := {}
# The lightmap of a surface whose own is missing (`_darken_missing_lightmap`).
var _black_lightmap: ImageTexture
# [{material: ShaderMaterial}] of the replaced materials, for the switch.
var _lit_materials: Array = []
var _timer := 0.0
var _active := 0
var _shadowed := 0
var _flashes: Array = []
var _probes: Node
var _atmosphere: Node
var _room_probes: Node
var _shadows: Node
# What the actors' real shadow comes from: under open sky the sun that reaches them (`shadow_lamp`), or else the near
# lamps marked as casting shadows ([position, range, light, brightness]), null in an area with no such light.
var _shadow_lamp: OmniLight3D
var _shadow_lamps: Variant
# Where the camera was last frame, and whether a scene held it (`_watch_for_cut`).
var _eye := Vector3.INF
var _scene_camera := false
var _state := {}
# The lights `_ramp` and `_keep_clear_of_actors` look at until the next reselect (instance id -> light).
var _live := {}
# Returns the creature nodes the model lights keep clear of (module.gd), or nothing.
var _actors_fn := Callable()
# Returns the node of the character the player controls (module.gd), or nothing.
var _leader_fn := Callable()
var _actors: Array = []
# The surface materials (env maps, bump, water, ...), and the ones built:
# [{material: ShaderMaterial, opts: Dictionary}].
var surfaces := SURFACE_MATERIALS.new()
var _surface_entries: Array = []
# Whether the Environment reflects the area's default env map (a Sky).
var _sky_reflecting := false
## Which settings the command line fixed (key of `apply_graphics` -> true), and the
## values `apply_graphics` last put to work (key -> value), per module.
var _cli := {}
var _graphics_applied := {}


# ---- setup ----

# Reads the options of the user args after `--`: --lighting=modern|classic,
# --lighting-fx=off|low|fast|full|ultra, --lighting-room-probes=0|1 and --surfaces=0|1. Returns the unknown values
# (for the log).
func parse_args(args: PackedStringArray) -> PackedStringArray:
	var bad := PackedStringArray()
	bad.append_array(surfaces.parse_args(args))
	for arg in args:
		# A flag fixes its setting even when its value is refused.
		if arg.begins_with("--lighting-fx="):
			_cli["effects"] = true
		elif arg.begins_with("--lighting-probes="):
			_cli["probes"] = true
		elif arg.begins_with("--surfaces="):
			_cli["surfaces"] = true
		elif arg.begins_with("--lighting-ambient=") or arg.begins_with("--lighting-fog=") or arg.begins_with("--lighting-gain="):
			pass
		elif arg.begins_with("--lighting="):
			_cli["lighting_mode"] = true
		elif arg == "--no-model-sprites":
			_cli["emitter_sprites"] = true
		elif arg.begins_with("--dangly="):
			_cli["dangly"] = true
	for arg in args:
		if arg.begins_with("--lighting-fx="):
			var v := arg.substr(14)
			if FX_LEVELS.has(v):
				fx = v
			else:
				bad.append(arg)
		elif arg.begins_with("--lighting-gain="):
			var g := arg.substr(16)
			if g.is_valid_float() and g.to_float() > 0.0:
				lightmap_gain = g.to_float()
			else:
				bad.append(arg)
		elif arg.begins_with("--lighting-probes="):
			probes_on = arg.substr(18) != "0"
		elif arg.begins_with("--lighting-room-probes="):
			room_probes_on = arg.substr(23) != "0"
		elif arg.begins_with("--lighting-ambient="):
			var p := arg.substr(19).split_floats(",")
			if p.size() == 3:
				_override_ambient = Color(p[0], p[1], p[2])
			else:
				bad.append(arg)
		elif arg.begins_with("--lighting-fog="):
			var p := arg.substr(15).split_floats(",")
			if p.size() == 5:
				_override_fog = p
			else:
				bad.append(arg)
		elif arg.begins_with("--lighting="):
			var v := arg.substr(11)
			if MODES.has(v):
				mode = v
			else:
				bad.append(arg)
	return bad


# `world` is the CotoroidWorld (or null), `camera` the module's camera and
# `world_env` the WorldEnvironment node whose Environment is configured.
func setup(world: Object, camera: Camera3D, world_env: WorldEnvironment) -> void:
	_world = world
	_camera = camera
	_base_far = camera.far if camera != null else 0.0
	_env = world_env.environment
	if _env == null:
		_env = Environment.new()
		world_env.environment = _env
	# Not REFLECTION_SOURCE_BG: the background is a plain colour, which Godot 4.7 reflected as black and 4.8
	# reflects as itself. The actors' light was matched to the original without it.
	_env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	_fill = DirectionalLight3D.new()
	_fill.name = "ActorFill"
	_fill.light_cull_mask = LAYER_ACTORS
	_fill.shadow_enabled = false
	_fill.light_specular = 0.0
	_fill.rotation_degrees = Vector3(-58.0, 35.0, 0.0)
	add_child(_fill)
	_atmosphere = ATMOSPHERE.new()
	_atmosphere.name = "Atmosphere"
	_atmosphere.setup(_env, _camera)
	add_child(_atmosphere)
	_room_probes = ROOM_PROBES.new()
	_room_probes.name = "RoomProbes"
	_room_probes.setup(get_parent(), _camera)
	_room_probes.enabled = room_probes_on
	add_child(_room_probes)
	_shadows = SHADOWS.new()
	_shadows.name = "ActorShadows"
	_shadows.setup(_camera, get_parent())
	add_child(_shadows)
	add_to_group(GRAPHICS_GROUP)
	apply()


# Reads the core's area lighting again (a new module) and applies everything.
func refresh_area() -> void:
	var d := {}
	# Defensive: an older extension has no area_lighting().
	if _world != null and _world.has_method("area_lighting"):
		var v: Variant = _world.call("area_lighting")
		if v is Dictionary:
			d = v
	set_area(d)


# `d` as CotoroidWorld.area_lighting() returns it; missing keys and null colours
# are the defaults.
func set_area(d: Dictionary) -> void:
	area = d.duplicate()
	if _override_ambient != null:
		area["ambient"] = _override_ambient
	if _override_fog != null:
		var f: PackedFloat64Array = _override_fog
		area["fog_on"] = true
		area["fog_near"] = f[0]
		area["fog_far"] = f[1]
		area["fog_color"] = Color(f[2], f[3], f[4])
	apply()


static func _colour_or_null(v: Variant) -> Variant:
	return v if v is Color else null


# The sun of an area's own file (`SunAmbientColor`, `SunDiffuseColor`): it lights every lightmapped surface on top of its
# lightmap, by the surface's normal (shaders/lightmap_light.gdshaderinc). Fourteen areas of KotOR II have one.
func _set_area_sun() -> void:
	var ambient: Variant = _colour_or_null(area.get("sun_ambient", null))
	var diffuse: Variant = _colour_or_null(area.get("sun_diffuse", null))
	RenderingServer.global_shader_parameter_set(&"cot_sun_ambient", stored_rgb(ambient))
	RenderingServer.global_shader_parameter_set(&"cot_sun_diffuse", stored_rgb(diffuse))
	RenderingServer.global_shader_parameter_set(&"cot_sun_dir", AREA_SUN_DIRECTION.normalized())


## A colour of an area file as the plain numbers it holds (black for none).
static func stored_rgb(c: Variant) -> Vector3:
	return Vector3(c.r, c.g, c.b) if c is Color else Vector3.ZERO


# Sets the key light of the six-way smoke (see KEY_SUN_MIN): `cot_fx_key_dir` toward the light, in the world, and its colour.
func _set_fx_key() -> void:
	var sun: Variant = _colour_or_null(area.get("sun_diffuse", null))
	var direction := Basis.from_euler(Vector3(deg_to_rad(-58.0), deg_to_rad(35.0), 0.0)).z
	var colour := Color.BLACK
	if sun != null and (sun as Color).get_luminance() >= KEY_SUN_MIN:
		colour = sun
	else:
		# Indoors: the ambient's hue, scaled up so its brightest channel is 1, at a modest strength, from overhead.
		var amb := actor_ambient()
		var peak := maxf(amb.r, maxf(amb.g, amb.b))
		# Only KEY_TINT of the hue: a full blue ambient's hue turned grey smoke blue (title look check).
		colour = Color.WHITE.lerp(Color(amb.r / peak, amb.g / peak, amb.b / peak), KEY_TINT) * KEY_INDOOR
		direction = KEY_OVERHEAD.normalized()
	colour.a = 1.0
	RenderingServer.global_shader_parameter_set(&"cot_fx_key_dir", direction)
	RenderingServer.global_shader_parameter_set(&"cot_fx_key_color", colour)


# The ambient colour of the actors.
func actor_ambient() -> Color:
	var a: Variant = _colour_or_null(area.get("ambient", null))
	var c: Color = a if a != null else DEFAULT_AMBIENT
	c += _far_ambient
	return Color(maxf(c.r, AMBIENT_FLOOR), maxf(c.g, AMBIENT_FLOOR), maxf(c.b, AMBIENT_FLOOR))


## The actors' fill light as it reaches a surface facing it, in linear light (colour x energy), or
## black when it is off (classic lighting): what scripts/lightmap_probes.gd turns from a fixed
## direction to the room's.
func fill_light() -> Color:
	if _fill == null or not _fill.visible:
		return Color(0, 0, 0)
	var c := _fill.light_color.srgb_to_linear()
	var e := _fill.light_energy
	return Color(c.r * e, c.g * e, c.b * e)


func fog_on() -> bool:
	return bool(area.get("fog_on", false)) and float(area.get("fog_far", 0.0)) > 0.0


func fog_colour() -> Color:
	var c: Variant = _colour_or_null(area.get("fog_color", null))
	return c if c != null else DEFAULT_CLEAR


func is_modern() -> bool:
	return mode == "modern"


func _fx_rank() -> int:
	return int(FX_RANK.get(fx, 0))


func set_mode(m: String) -> void:
	if MODES.has(m) and m != mode:
		mode = m
		apply()


func toggle_mode() -> void:
	set_mode("classic" if is_modern() else "modern")


func set_fx(level: String) -> void:
	if FX_LEVELS.has(level) and level != fx:
		fx = level
		apply()


func cycle_fx() -> void:
	set_fx(FX_LEVELS[(_fx_rank() + 1) % FX_LEVELS.size()])


# Applies the mode, the effects level and the area's colours to the
# Environment, the fill light and the replaced materials.
func apply() -> void:
	if _env == null:
		return
	var modern := is_modern()
	var rank := _fx_rank()
	MODERN_FX.sync(fx, modern, modern_fx_on)
	# Ambient: the area's colour for everything that is not baked.
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	_env.ambient_light_color = actor_ambient()
	_env.ambient_light_energy = 1.0
	# Lit smoke (fx_particle.gdshader, tier 4) takes no engine ambient: it adds this colour itself (see the shader).
	RenderingServer.global_shader_parameter_set(&"cot_fx_ambient", _env.ambient_light_color)
	_set_fx_key()
	_set_area_sun()
	# Background and fog.
	var fogging := fog_on()
	var fog := fog_colour()
	_env.background_mode = Environment.BG_COLOR
	# The original clears to the fog colour, so a gap in a room reads as more fog
	# (smoke/fog_background_look.gd measures it). Godot 4.7 drew it one sRGB-to-linear step too
	# dark in fog and it was brightened here to match; 4.8 draws it right.
	_env.background_color = Color(fog.r, fog.g, fog.b, 1.0) if fogging else DEFAULT_CLEAR
	_env.fog_enabled = fogging
	if fogging:
		var near := maxf(0.0, float(area.get("fog_near", 0.0)))
		var far := maxf(near + 0.5, float(area.get("fog_far", 100.0)))
		_env.fog_mode = Environment.FOG_MODE_DEPTH
		_env.fog_depth_begin = near
		_env.fog_depth_end = far
		_env.fog_depth_curve = 1.0
		_env.fog_density = 1.0
		_env.fog_light_color = fog
		_env.fog_light_energy = 1.0
		_env.fog_sun_scatter = 0.0
		_env.fog_aerial_perspective = 0.0
		_env.fog_sky_affect = 0.0
	# Tonemapping and adjustments.
	set_tone(_env, modern)
	# Display brightness (see `brightness_exponent`): a final-pass curve after the tonemapper,
	# like the original's display gamma ramp. At the default (BRIGHTNESS_DEFAULT) there is no curve and the
	# picture is what it was; classic mode takes it too.
	var curved := brightness != BRIGHTNESS_DEFAULT
	_env.adjustment_enabled = modern or curved
	_env.adjustment_color_correction = brightness_curve(brightness) if curved else null
	# Glow for emission, sprites and saber blades.
	_env.glow_enabled = modern and rank >= 1
	_env.glow_hdr_threshold = 0.95
	_env.glow_intensity = 0.55
	_env.glow_strength = 1.0
	_env.glow_bloom = 0.04
	_env.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN
	# Contact shadows and bounce light.
	_env.ssao_enabled = modern and rank >= 2
	_env.ssao_radius = 1.2
	_env.ssao_intensity = 2.0
	_env.ssao_power = 1.6
	_env.ssao_detail = 0.6
	_env.ssao_light_affect = 0.25
	_env.ssao_ao_channel_affect = 0.0
	_env.ssil_enabled = modern and rank >= 3
	_env.ssil_radius = 4.0
	_env.ssil_intensity = 0.8
	# Volumetric fog, the sky, the additive sheets: scripts/fx_atmosphere.gd, by tier.
	_atmosphere.apply(fogging, fog, float(area.get("fog_far", 96.0)))
	_room_probes.apply_tier()
	if rank >= 2 and modern:
		RenderingServer.environment_set_ssao_quality(RenderingServer.ENV_SSAO_QUALITY_MEDIUM, true, 0.5, 2, 50.0, 300.0)
		if rank >= 3:
			RenderingServer.environment_set_ssil_quality(RenderingServer.ENV_SSIL_QUALITY_LOW, true, 0.5, 4, 50.0, 300.0)
	# The fill lights only the actors (and surfaces with no lightmap).
	_fill.visible = modern
	_fill.light_energy = FILL_ENERGY * _fill_share
	_fill.light_color = FILL_COLOR
	_apply_surfaces()
	for entry in _lit_materials:
		_set_material_mode(entry.material)
	_timer = 0.0
	if _probes != null:
		_probes.enabled = probes_on
		_probes.apply_mode(modern and rank >= 1)


# The tone curve of a view: AgX with a little more colour when modern, else the original's plain picture. Every
# view that shows the world's look uses it (the inventory's figure, the title). There is no contrast adjustment: it
# subtracts, so it takes the dark parts of a picture to black (ADR-0039 amendment 8).
static func set_tone(env: Environment, modern: bool) -> void:
	env.tonemap_mode = Environment.TONE_MAPPER_AGX if modern else Environment.TONE_MAPPER_LINEAR
	env.tonemap_exposure = 1.0
	env.tonemap_agx_contrast = AGX_CONTRAST
	env.adjustment_enabled = modern
	env.adjustment_contrast = 1.0
	env.adjustment_saturation = 1.08 if modern else 1.0


func _set_material_mode(material: ShaderMaterial) -> void:
	material.set_shader_parameter("classic", 0.0 if is_modern() else 1.0)
	material.set_shader_parameter("lightmap_gain", lightmap_gain if is_modern() else 1.0)


## The baked light (linear) of the floor at `at`, or null (scripts/grass.gd).
func floor_light(at: Vector3) -> Variant:
	return _probes.floor_light(at) if _probes != null else null


## Whether a room's surface is overhead at `at` (the feet): the sky lamp of an area with both streets and houses reaches
## into the houses too.
func under_roof(at: Vector3) -> bool:
	return _probes != null and _probes.under_roof(at)


## A material made elsewhere that draws baked light (`classic`, `lightmap_gain`) follows the lighting mode from now on.
func follow_mode(material: ShaderMaterial) -> void:
	_lit_materials.append({"material": material})
	_set_material_mode(material)


func unfollow_mode(material: ShaderMaterial) -> void:
	_lit_materials = _lit_materials.filter(func(e): return e.material != material)


# A copy of a material built here (an armour body's own texture,
# scripts/armour_bodies.gd) follows the lighting mode and the surface level like
# its original does. A copy of a material this did not build is left alone.
func adopt_material(copy: ShaderMaterial, original: ShaderMaterial) -> void:
	for entry in _surface_entries:
		if entry.material == original:
			var adopted := {"material": copy, "opts": entry.get("opts", {}).duplicate()}
			_surface_entries.append(adopted)
			_lit_materials.append(adopted)
			_set_material_mode(copy)
			_configure_surface(adopted)
			return
	for entry in _lit_materials:
		if entry.material == original:
			_lit_materials.append({"material": copy})
			_set_material_mode(copy)
			return


# Forgets copies made by `adopt_material` (their body went away).
func release_materials(copies: Array) -> void:
	_surface_entries = _surface_entries.filter(func(e): return not copies.has(e.material))
	_lit_materials = _lit_materials.filter(func(e): return not copies.has(e.material))


# ---- settings ----

## Puts the Graphics page's lighting-side settings to work: `values` is the settings
## table (key -> value, settings_graphics.gd). Each is applied only when it differs from
## what this node last applied (so a debug key is not undone by an unrelated change), and
## never when the command line fixed it. Also the module's emitter sprites and dangly
## meshes, through the node this one is a child of.
func apply_graphics(values: Dictionary) -> void:
	var wanted := {
		"lighting_mode": String(values.get("graphics/lighting_mode", "modern")),
		"effects": String(values.get("graphics/effects", "full")),
		"probes": bool(values.get("graphics/probes", true)),
		"surfaces": String(values.get("graphics/surfaces", "auto")),
		"emitter_sprites": bool(values.get("graphics/emitter_sprites", true)),
		"dangly": bool(values.get("graphics/dangly", true)),
		"modern_fx": bool(values.get("graphics/modern_fx", true)),
		"brightness": int(values.get("graphics/brightness", BRIGHTNESS_DEFAULT)),
	}
	var changed := {}
	for key in wanted:
		if not _cli.has(key) and (not _graphics_applied.has(key) or _graphics_applied[key] != wanted[key]):
			changed[key] = wanted[key]
		_graphics_applied[key] = wanted[key]
	if changed.is_empty():
		return
	if changed.has("lighting_mode") and MODES.has(changed.lighting_mode):
		mode = changed.lighting_mode
	if changed.has("effects") and FX_LEVELS.has(changed.effects):
		fx = changed.effects
	if changed.has("modern_fx"):
		modern_fx_on = changed.modern_fx
	if changed.has("brightness"):
		brightness = clampi(int(changed.brightness), 0, 100)
	if changed.has("probes"):
		probes_on = changed.probes
	if changed.has("surfaces"):
		var cap: String = changed.surfaces
		surface_cap = 4 if cap == "auto" else clampi(cap.to_int(), 0, 4)
	apply()
	if changed.has("emitter_sprites"):
		var host := get_parent()
		# The module keeps its own copy of the switch (Ctrl+8 flips it).
		if host != null and host.get("_model_sprites") != null:
			host.set("_model_sprites", changed.emitter_sprites)
		if is_inside_tree():
			EMITTERS.set_sprites_visible(get_tree(), changed.emitter_sprites)
		else:
			EMITTERS.sprites_visible = changed.emitter_sprites
	if changed.has("dangly"):
		var owner_node := get_parent()
		var dangly: Variant = owner_node.get("_dangly") if owner_node != null else null
		if dangly != null and dangly.has_method("set_enabled"):
			dangly.call("set_enabled", changed.dangly, get_tree() if is_inside_tree() else null)


# ---- surfaces ----

# The surface level (see the header): 0 off, 1 classic or effects off, 2 fast, 3 full,
# 4 ultra.
func surface_level() -> int:
	if not surfaces.enabled or surface_cap <= 0:
		return 0
	if not is_modern() or fx == "off" or fx == "low":
		return mini(1, surface_cap)
	return mini(1 + _fx_rank(), surface_cap)


func toggle_surfaces() -> void:
	surfaces.enabled = not surfaces.enabled
	apply()


func set_surfaces(on: bool) -> void:
	if surfaces.enabled != on:
		toggle_surfaces()


# The area's default env map (ARE DefaultEnvMap), "" when it has none.
func default_envmap() -> String:
	var v: Variant = area.get("default_envmap", "")
	return String(v) if (v is String or v is StringName) else ""


# Whether something drawn wants Godot's own reflection: water, or a material whose
# own env map the cache lacks.
func _wants_sky_reflection() -> bool:
	return int(surfaces.stats.env_sky) + int(surfaces.stats.water) > 0


# Configures the built surface materials and the parts of the Environment they use:
# the default env map as the reflection Sky, and SSR at ultra.
func _apply_surfaces() -> void:
	_update_surface_environment()
	for entry in _surface_entries:
		_configure_surface(entry)


# The Environment's side of the surfaces: the reflection Sky and SSR.
func _update_surface_environment() -> void:
	var level := surface_level()
	var reflective := int(surfaces.stats.env_sky) + int(surfaces.stats.water) \
			+ int(surfaces.stats.env_cube) + int(surfaces.stats.env_2d)
	var sky: Sky = null
	if level >= 2 and _wants_sky_reflection():
		sky = surfaces.sky_for(default_envmap())
	var was_reflecting := _sky_reflecting
	_sky_reflecting = sky != null
	if was_reflecting != _sky_reflecting:
		for entry in _surface_entries:
			_configure_surface(entry)
	if sky != null:
		_env.sky = sky
		_env.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	else:
		_env.sky = null
		_env.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	# Screen-space reflections for the polished and wet surfaces, ultra only.
	_env.ssr_enabled = level >= 4 and reflective > 0
	if _env.ssr_enabled:
		_env.ssr_max_steps = 48
		_env.ssr_fade_in = 0.15
		_env.ssr_fade_out = 2.0
		_env.ssr_depth_tolerance = 0.2


func _configure_surface(entry: Dictionary) -> void:
	var a := actor_ambient()
	surfaces.configure(entry, surface_level(), (a.r + a.g + a.b) / 3.0, _sky_reflecting)


# ---- models ----

# Called once for each converted model as it is loaded (the template that later
# copies are duplicated from): replaces lightmapped materials, applies the
# model's fog setting and makes OmniLight3D nodes of its light nodes. `extras`
# is the glTF document's `extras.kotor` (model level; may be empty).
# Returns the counts for this model.
#
# The materials with a surface feature (env map, bump, cycle, water, glow, sky;
# scripts/surface_materials.gd) are built from the old materials at the same
# time. `base_dir` is the folder of the glb (its relative image URIs start
# there); by default the `cotoroid_glb_path` metadata module.gd sets on the model.
func process_model(root: Node3D, extras: Dictionary, base_dir := "") -> Dictionary:
	var out := {"materials": 0, "lights": 0}
	var fogged := true
	if extras.has("fogged"):
		fogged = bool(extras["fogged"])
	if base_dir == "" and root.has_meta(GLB_PATH_META):
		base_dir = String(root.get_meta(GLB_PATH_META)).get_base_dir()
	_learn_texture_dir(base_dir)
	var replaced := {}
	var featured := {}
	var mesh_params := {}
	var built_any := false
	var lightmapped := false
	var meshes: Array = root.find_children("*", "MeshInstance3D", true, false)
	# Whether the model holds a sky box: then its other huge faces are the same box (the lid may be
	# one flat colour), see `sky_box` below.
	var model_has_sky := false
	for found in meshes:
		var m := (found as MeshInstance3D).mesh
		if m == null or m.get_aabb().size.length() <= HUGE_MESH_SIZE:
			continue
		for s in m.get_surface_count():
			if ATMOSPHERE.is_sky_surface(m.surface_get_material(s), m.get_aabb().size, false) \
					and ATMOSPHERE.uvs_within_unit(m, s):
				model_has_sky = true
	for found in meshes:
		var mesh_instance := found as MeshInstance3D
		var mesh := mesh_instance.mesh
		if mesh == null:
			continue
		var mesh_kotor := _kotor(mesh_instance)
		# Two nodes that share one Mesh resource and want different scrolling or glow
		# cannot both have it: the first wins.
		var params_key := SURFACE_MATERIALS.mesh_key(surfaces.spec_for_mesh(mesh_kotor))
		var mesh_id := mesh.get_instance_id()
		var shared_other: bool = mesh_params.has(mesh_id) and mesh_params[mesh_id] != params_key
		mesh_params[mesh_id] = mesh_params.get(mesh_id, params_key)
		if shared_other and params_key != "":
			surfaces.stats.skip_shared_mesh += 1
		var baked_mesh := false
		for s in mesh.get_surface_count():
			var material := mesh.surface_get_material(s)
			if not (material is StandardMaterial3D):
				continue
			var std := material as StandardMaterial3D
			_darken_missing_lightmap(std)
			# A sky box face (far larger than a room; an opaque gradient with no lightmap: fx_atmosphere.gd
			# is_sky_surface; showing its texture once, not tiling it as a race track's ground does) is
			# drawn as a sky: unlit, as the content paints it.
			var sky_box: bool = mesh.get_aabb().size.length() > HUGE_MESH_SIZE \
					and ATMOSPHERE.is_sky_surface(std, mesh.get_aabb().size, false, model_has_sky) \
					and ATMOSPHERE.uvs_within_unit(mesh, s)
			var spec: Dictionary = {} if shared_other else surfaces.spec_for(material, mesh_kotor, mesh, s, sky_box)
			var lit_surface := _is_lightmapped(std)
			var shown: Material = null
			if not spec.is_empty() and std.albedo_texture != null:
				var key := "%d|%s" % [std.get_instance_id(), SURFACE_MATERIALS.mesh_key(spec)]
				if not featured.has(key):
					_apply_fog_flag(std, fogged)
					var entry: Dictionary = surfaces.build(std, spec, {
						"base_dir": base_dir, "lightmapped": lit_surface, "fog_off": not fogged,
						"uv1": not std.ao_on_uv2,
					})
					if not entry.is_empty():
						_set_material_mode(entry.material)
						_lit_materials.append(entry)
						_surface_entries.append(entry)
						_configure_surface(entry)
						if bool(entry.opts.get("sky", false)):
							_atmosphere.note_sky(entry.material, mesh.get_aabb().size, true, model_has_sky)
						built_any = true
						if lit_surface:
							out.materials += 1
					featured[key] = entry.get("material", null)
				shown = featured[key]
				if shown is ShaderMaterial and bool(shown.get_meta("cotoroid_field", false)):
					FIELD_RIPPLE.mark(mesh_instance)
			if shown == null:
				if not replaced.has(material):
					replaced[material] = _replace(std, fogged)
					if replaced[material] != material:
						out.materials += 1
				shown = replaced[material]
				if shown != material:
					mesh.surface_set_material(s, shown)
					baked_mesh = true
			else:
				mesh.surface_set_material(s, shown)
				baked_mesh = baked_mesh or lit_surface
		if mesh.get_aabb().size.length() > HUGE_MESH_SIZE:
			mesh_instance.add_to_group(HUGE_GROUP)
			# A sky box: the atmosphere gives it clouds and stars (fx_atmosphere.gd), when the material and the
			# texture say it is a sky (an opaque, unlit, uncut gradient on a box about a kilometre wide); a huge
			# mesh of any other kind only counts for the camera's far plane.
			for s in mesh.get_surface_count():
				var sky_material := mesh.surface_get_material(s)
				if sky_material != null:
					# Its faces meet edge to edge: a texture that wraps blends each edge with the opposite one
					# in the far mip levels, and the joins of the box show (ATMOSPHERE.clamp_sky_edges).
					if ATMOSPHERE.is_sky_surface(sky_material, mesh.get_aabb().size, false) \
							and ATMOSPHERE.uvs_within_unit(mesh, s):
						ATMOSPHERE.clamp_sky_edges(sky_material)
					_atmosphere.note_sky(sky_material, mesh.get_aabb().size, false, model_has_sky and ATMOSPHERE.uvs_within_unit(mesh, s))
		if baked_mesh:
			lightmapped = true
			if mesh_instance.layers != LAYER_BAKED:
				mesh_instance.layers = LAYER_BAKED
				stats.baked_meshes += 1
	stats.materials += out.materials
	if built_any:
		_update_surface_environment()
	out.lights = _make_lights(root, lightmapped)
	return out


func _apply_fog_flag(material: StandardMaterial3D, fogged: bool) -> void:
	if not fogged and not material.disable_fog:
		material.disable_fog = true
		stats.fog_off += 1


# Whether `material` is a lightmapped surface (the lightmap is its AO texture; an
# additive glow is never one).
static func _is_lightmapped(material: StandardMaterial3D) -> bool:
	var extras: Variant = material.get_meta("extras") if material.has_meta("extras") else null
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	if kotor is Dictionary and kotor.get("blending", "") == "additive":
		return false
	return material.ao_texture != null and material.albedo_texture != null


# A surface the model marks as lightmapped whose lightmap is in no provider (the converter writes no
# occlusion texture and `extras.kotor.lightmap_missing`, ADR-0004 section 20) is still a baked surface:
# it gets a black lightmap, so it shows only its own glow and real-time light. Treated as a surface
# with no lightmap it took the actors' ambient and fill light and stood out bright in a dark room (the
# inside of a hut in `m04aa_04a`). What the original draws there is not known.
func _darken_missing_lightmap(material: StandardMaterial3D) -> void:
	if material.ao_texture != null or material.albedo_texture == null:
		return
	var extras: Variant = material.get_meta("extras") if material.has_meta("extras") else null
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	if not (kotor is Dictionary) or not bool(kotor.get("lightmap_missing", false)):
		return
	if _black_lightmap == null:
		var image := Image.create(1, 1, false, Image.FORMAT_RGB8)
		image.fill(Color.BLACK)
		_black_lightmap = ImageTexture.create_from_image(image)
	material.ao_enabled = true
	material.ao_texture = _black_lightmap
	material.ao_on_uv2 = true
	stats.lightmap_missing += 1


# Remembers where the cache's textures are (the folder next to the models'), for
# the default env map, when the core does not say.
func _learn_texture_dir(base_dir: String) -> void:
	if surfaces.texture_dir != "" or base_dir == "":
		return
	var dir := base_dir.get_base_dir().path_join("textures")
	if DirAccess.dir_exists_absolute(dir):
		surfaces.texture_dir = dir
		if default_envmap() != "" and _env != null:
			apply()


# The ShaderMaterial for a lightmapped `material`, else the material itself
# (with the fog setting applied).
func _replace(material: StandardMaterial3D, fogged: bool) -> Material:
	_apply_fog_flag(material, fogged)
	if not _is_lightmapped(material):
		return material
	var alpha := 0
	if material.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		alpha = 1
	elif material.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
		alpha = 2
	var shader := _shader(alpha, material.cull_mode == BaseMaterial3D.CULL_DISABLED, not fogged,
			not material.ao_on_uv2)
	var lit := ShaderMaterial.new()
	lit.shader = shader
	lit.set_shader_parameter("albedo_tex", material.albedo_texture)
	lit.set_shader_parameter("lightmap_tex", material.ao_texture)
	lit.set_shader_parameter("albedo_color", material.albedo_color)
	lit.set_shader_parameter("scissor_threshold", material.alpha_scissor_threshold)
	lit.render_priority = material.render_priority
	# Keep the metadata (the camera collision tells additive glows by it).
	for key in material.get_meta_list():
		lit.set_meta(key, material.get_meta(key))
	_set_material_mode(lit)
	_lit_materials.append({"material": lit})
	return lit


# The room shader variant: alpha 0 opaque, 1 scissor, 2 blend; cull off; fog
# off; lightmap on the first UV set.
func _shader(alpha: int, cull_off: bool, fog_off: bool, uv1: bool) -> Shader:
	# Alpha to coverage for scissored surfaces at modern tiers (a compile-time render mode).
	var a2c := alpha == 1 and MODERN_FX.at_least(1)
	var key := "%d%d%d%d%d" % [alpha, int(cull_off), int(fog_off), int(uv1), int(a2c)]
	if _shaders.has(key):
		return _shaders[key]
	var base: Shader = load(SHADER_PATH)
	var code := base.code
	var modes := "diffuse_lambert"
	if fog_off:
		modes += ", fog_disabled"
	if cull_off:
		modes += ", cull_disabled"
	if a2c:
		modes += ", alpha_to_coverage"
	code = code.replace("diffuse_lambert;", modes + ";")
	var defines := ""
	if alpha == 1:
		defines += "#define ALPHA_SCISSOR\n"
		if a2c:
			defines += "#define ALPHA_A2C\n"
	elif alpha == 2:
		defines += "#define ALPHA_BLEND\n"
	if uv1:
		defines += "#define LIGHTMAP_UV1\n"
	var shader := Shader.new()
	shader.code = defines + code
	_shaders[key] = shader
	return shader


# ---- room casters ----

# A placed room: its meshes on the actors' layer (those with no lightmap, such as the fighters a
# room flies past its windows) cast no shadow unless their MDL "shadow" byte is set. The lightmapped
# walls stay casters, on their own layer, so a shadowed light stops at them. Returns the number
# turned off. Per instance: copies of a model share its Mesh, not this setting.
func settle_room_casters(room: Node3D) -> int:
	var off := 0
	for found in room.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if (mi.layers & LAYER_BAKED) != 0 or mi.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF:
			continue
		var mesh_data: Variant = _kotor(mi).get("mesh", null)
		if mesh_data is Dictionary and bool(mesh_data.get("shadow", false)):
			continue
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		off += 1
	stats.room_casters_off += off
	return off


# ---- suns ----

## The placed rooms of an area: where the sky model holds suns, they light the room meshes that have no
## lightmap, in place of the actors' fill light. (The original gives such a mesh no ambient either; it is kept
## here so that a side turned from the suns is not black.) A sun is hundreds of metres off, where the omni curve of the other
## lamps leaves nothing of it, so it gets no decay and the energy the original's falloff has at the
## middle of the rooms. It casts no Godot shadow (its range is far beyond a shadow map's precision).
## Returns the number of suns.
func settle_sunlit_rooms(rooms: Array) -> int:
	var suns: Array = []
	var ground: Array = []
	var box := AABB()
	for found in rooms:
		var room := found as Node3D
		if room == null:
			continue
		for l in room.find_children("*", "OmniLight3D", true, false):
			if (l as Node).is_in_group(GROUP) and is_sun(l.get_meta("lit")):
				suns.append(l)
		for m in room.find_children("*", "MeshInstance3D", true, false):
			var mi := m as MeshInstance3D
			# A mesh that glows by itself is the sky or a painted backdrop.
			if mi.mesh == null or (mi.layers & LAYER_BAKED) != 0 or _kotor(mi).get("mesh", {}).has("self_illum"):
				continue
			var at := mi.global_transform * mi.mesh.get_aabb()
			box = at if ground.is_empty() else box.merge(at)
			ground.append(mi)
	if suns.is_empty() or ground.is_empty():
		return 0
	for sun: OmniLight3D in suns:
		var distance := (sun.get_parent() as Node3D).global_position.distance_to(box.get_center())
		# Copies of a model share the dictionary: this light gets its own.
		var spec: Dictionary = (sun.get_meta("lit") as Dictionary).duplicate()
		spec.scale = research_attenuation(distance, spec.range) * LIGHT_ENERGY_SCALE
		spec.energy = float(spec.multiplier) * float(spec.scale)
		spec.casts = spec.shadow # what the content says, for the direction of the actors' shadow (`shadow_lamp`)
		spec.shadow = false
		spec.sun = true
		sun.set_meta("lit", spec)
		sun.omni_attenuation = 0.0
		sun.light_specular = 0.0
		sun.light_cull_mask = LAYER_ACTORS | LAYER_SUNLIT
	for mi: MeshInstance3D in ground:
		mi.layers = LAYER_BAKED | LAYER_SUNLIT
	stats.suns += suns.size()
	stats.sunlit_meshes += ground.size()
	return suns.size()


## The placed rooms of an area, after `settle_sunlit_rooms`: the far lamps that light moving things only, which is
## how most outdoor areas hold their sun. Each gets the original's falloff, lights the actors in every modern
## level and outside the light budget, and casts no Godot shadow. The ambient-only ones add to the area's ambient,
## under its floor. The fill light stands in for an area's main light, so it gives way by as much light as arrives
## from the suns and the far lamps that are shown (`_reselect`). Returns the number of far lamps.
func settle_far_lamps(rooms: Array) -> int:
	var suns: Array = []
	var lamps: Array = []
	var box := AABB()
	for found in rooms:
		var room := found as Node3D
		if room == null:
			continue
		for l in room.find_children("*", "OmniLight3D", true, false):
			if not (l as Node).is_in_group(GROUP):
				continue
			if l.get_meta("lit").get("sun", false):
				suns.append(l)
			elif is_far_lamp(l.get_meta("lit")):
				lamps.append(l)
		for m in room.find_children("*", "MeshInstance3D", true, false):
			var mi := m as MeshInstance3D
			if mi.mesh != null and (mi.layers & LAYER_BAKED) != 0:
				var at := mi.global_transform * mi.mesh.get_aabb()
				box = at if box.size == Vector3.ZERO else box.merge(at)
	_far_ambient = Color(0, 0, 0)
	for sun: OmniLight3D in suns:
		var spec: Dictionary = sun.get_meta("lit")
		spec.arrives = _luminance_of(spec.color) * float(spec.energy)
	for lamp: OmniLight3D in lamps:
		var spec: Dictionary = (lamp.get_meta("lit") as Dictionary).duplicate()
		var distance := (lamp.get_parent() as Node3D).global_position.distance_to(box.get_center())
		var multiplier := minf(spec.multiplier, ACTOR_LAMP_MAX_MULTIPLIER)
		var arrives := research_attenuation(distance, spec.range) if distance < float(spec.range) else 0.0
		if spec.ambient_only:
			_far_ambient += (spec.color as Color) * multiplier * arrives
			lamp.remove_from_group(GROUP)
			lamp.queue_free()
			continue
		if distance < float(spec.range) * FAR_LAMP_FLAT:
			lamp.omni_attenuation = 0.0
			spec.scale = arrives * LIGHT_ENERGY_SCALE
			spec.energy = multiplier * float(spec.scale)
		else:
			lamp.omni_attenuation = ACTOR_LAMP_DECAY
			spec.fit = true
			spec.energy = fitted_energy(spec.range, spec.multiplier)
		spec.arrives = _luminance_of(spec.color) * multiplier * arrives
		spec.casts = spec.shadow
		spec.shadow = false
		spec.far = true
		lamp.set_meta("lit", spec)
		lamp.light_cull_mask = LAYER_ACTORS
	stats.far_lamps += lamps.size()
	apply()
	return lamps.size()


static func _luminance_of(colour: Color) -> float:
	return colour.srgb_to_linear().get_luminance()


## Whether a model light (its `lit` values) is a far lamp: see FAR_LAMP_RADIUS.
static func is_far_lamp(spec: Dictionary) -> bool:
	return float(spec.range) >= FAR_LAMP_RADIUS and int(spec.dynamic_type) == ACTOR_DYNAMIC_TYPE \
			and not bool(spec.fit) and (spec.color as Color).get_luminance() > 0.0


## Whether a model light (its `lit` values) is a sun: far-reaching, not black, not ambient-only, of a model
## with no lightmap and marked as lighting the rooms.
static func is_sun(spec: Dictionary) -> bool:
	return float(spec.range) >= SUN_RADIUS and int(spec.dynamic_type) == SUN_DYNAMIC_TYPE \
			and not bool(spec.fit) and not bool(spec.get("ambient_only", false)) \
			and (spec.color as Color).get_luminance() > 0.0


# ---- light nodes ----

static func _kotor(node: Node) -> Dictionary:
	if not node.has_meta("extras"):
		return {}
	var extras: Variant = node.get_meta("extras", null)
	if not (extras is Dictionary):
		return {}
	var kotor: Variant = extras.get("kotor", null)
	return kotor if kotor is Dictionary else {}


static func _num(v: Variant, fallback: float) -> float:
	return float(v) if (v is float or v is int) else fallback


# The original's light from a lamp of radius `radius` on a point `distance` from it (research):
# 1 / (1 + 9 d^2 / (2 max(R, 0.1)^2)). 0.4706 at R/2, 0.1818 at R, no cut-off.
static func research_attenuation(distance: float, radius: float) -> float:
	var r := maxf(radius, 0.1)
	return 1.0 / (1.0 + 9.0 * distance * distance / (2.0 * r * r))


# What Godot's omni curve gives at `distance` for a light of `energy`, range `radius` and
# attenuation exponent `decay` (the renderer's formula; fixed by the engine).
static func godot_attenuation(distance: float, radius: float, energy: float, decay: float) -> float:
	var nd := distance / maxf(radius, 0.0001)
	nd *= nd
	nd *= nd
	nd = maxf(1.0 - nd, 0.0)
	return energy * nd * nd * pow(maxf(distance, 0.0001), -decay)


# The Godot energy that makes an omni light of `radius` and ACTOR_LAMP_DECAY equal the
# research attenuation at half the radius, times the content's `multiplier` and
# ACTOR_LAMP_GAIN (and the engine's own LIGHT_ENERGY_SCALE); the multiplier stops at
# ACTOR_LAMP_MAX_MULTIPLIER.
static func fitted_energy(radius: float, multiplier: float) -> float:
	var r := maxf(radius, 0.1)
	var at_half := pow(1.0 - pow(0.5, 4.0), 2.0) * pow(r * 0.5, -ACTOR_LAMP_DECAY)
	return research_attenuation(r * 0.5, r) / at_half * minf(multiplier, ACTOR_LAMP_MAX_MULTIPLIER) * LIGHT_ENERGY_SCALE * ACTOR_LAMP_GAIN


# The original's display gamma for a brightness setting `b` in 0..100: 2.0 - b x 0.01 x (2.0 - 0.23).
static func brightness_gamma(b: int) -> float:
	return BRIGHTNESS_MAX_GAMMA - float(clampi(b, 0, 100)) * 0.01 * (BRIGHTNESS_MAX_GAMMA - BRIGHTNESS_MIN_GAMMA)


# The exponent our final curve uses for `b`: the original's gamma over the gamma of the default, so the
# default is 1.0 (identity). Above 1 darkens, below 1 brightens (out = in ^ exponent).
static func brightness_exponent(b: int) -> float:
	return brightness_gamma(b) / brightness_gamma(BRIGHTNESS_DEFAULT)


# The 256 x 1 colour-correction strip of `b`: entry i is floor(pow(i / 255, exponent) x 255) / 255, the
# original's ramp formula, on the same value in all three channels. Null at the default.
static func brightness_curve(b: int) -> ImageTexture:
	if b == BRIGHTNESS_DEFAULT:
		return null
	if _curve_cache.has(b):
		return _curve_cache[b]
	var e := brightness_exponent(b)
	var img := Image.create(256, 1, false, Image.FORMAT_RGB8)
	for i in 256:
		var v := floorf(pow(float(i) / 255.0, e) * 255.0) / 255.0
		img.set_pixel(i, 0, Color(v, v, v))
	var tex := ImageTexture.create_from_image(img)
	_curve_cache[b] = tex
	return tex


# A light's `priority` (1..5, the higher wins). Missing, not a number or outside 1..5 is
# DEFAULT_LAMP_PRIORITY (never an error).
static func lamp_priority(raw: Variant) -> int:
	var p := DEFAULT_LAMP_PRIORITY
	if raw is int or raw is float:
		var v := int(raw)
		if v >= 1 and v <= 5:
			p = v
	return p


# The rank of `affectdynamic` in the ordering: 1 first, then 2, then 0 (and anything else last).
static func affect_rank(dynamic_type: int) -> int:
	match dynamic_type:
		1:
			return 0
		2:
			return 1
		0:
			return 2
	return 3


# The ranking key of a lamp, smaller sorts first: [black (0 for a non-black colour), -priority,
# affect_rank, distance / radius, instance id].
static func lamp_key(color: Color, priority: int, dynamic_type: int, norm: float, id: int) -> Array:
	var black := 1 if (color.r <= 0.0 and color.g <= 0.0 and color.b <= 0.0) else 0
	return [black, -priority, affect_rank(dynamic_type), norm, id]


# Whether `a` ranks before `b`: lamp keys from `lamp_key` (non-black colour, priority
# descending, affectdynamic 1/2/0, distance / radius, identity).
static func lamp_before(a: Array, b: Array) -> bool:
	for i in 3:
		if a[i] != b[i]:
			return a[i] < b[i]
	if not is_equal_approx(a[3], b[3]):
		return a[3] < b[3]
	return a[4] < b[4]


# Makes an OmniLight3D under each light node of `root`. `lightmapped` says the
# model's surfaces hold baked light. Returns the number made.
func _make_lights(root: Node3D, lightmapped: bool) -> int:
	var made := 0
	for found in root.find_children("*", "Node3D", true, false):
		var node := found as Node3D
		var kotor := _kotor(node)
		if kotor.get("type", "") != "light":
			continue
		var spec: Variant = kotor.get("light", null)
		if not (spec is Dictionary):
			stats.skip_no_values += 1
			continue
		var color: Variant = spec.get("color", null)
		var radius := _num(spec.get("radius", null), 0.0)
		if not (color is Array) or color.size() < 3 or radius <= 0.0:
			stats.skip_no_values += 1
			continue
		var affects := int(_num(spec.get("dynamic_type", 0), 0.0)) != 0 or bool(spec.get("affect_dynamic", false))
		var shadow := bool(spec.get("shadow", false))
		if lightmapped and not affects:
			stats.skip_baked += 1
			continue
		var multiplier := maxf(0.0, _num(spec.get("multiplier", null), 1.0))
		var tint := Color(_num(color[0], 1.0), _num(color[1], 1.0), _num(color[2], 1.0))
		var ambient_only := bool(spec.get("ambient_only", false))
		if ambient_only and lightmapped:
			# No diffuse, no specular; it only adds to the ambient of a probed actor
			# (`ambient_lamp_colour`). A node clip cannot key it (it has no ModelLight).
			var lamp := Node3D.new()
			lamp.name = "AmbientLamp"
			lamp.set_meta("lamp", {"color": tint, "multiplier": multiplier, "range": radius})
			lamp.add_to_group(AMBIENT_LAMP_GROUP)
			node.add_child(lamp)
			stats.ambient_lamps += 1
			continue
		var light := OmniLight3D.new()
		light.name = "ModelLight"
		light.light_color = tint
		light.omni_range = radius
		light.omni_attenuation = 1.4
		light.omni_shadow_mode = OmniLight3D.SHADOW_DUAL_PARABOLOID
		light.shadow_bias = 0.05
		var base_scale := LIGHT_ENERGY_SCALE
		var base := multiplier * LIGHT_ENERGY_SCALE
		# Baked-class lights light the actors' layer only: the lightmap holds them already.
		# Those follow the original's falloff; the others keep the old curve, for the rooms.
		var fit := lightmapped
		if ambient_only:
			base *= AMBIENT_ONLY_ENERGY
			base_scale *= AMBIENT_ONLY_ENERGY
			light.light_specular = 0.0
			light.omni_attenuation = 0.8
			fit = false
		elif fit:
			light.omni_attenuation = ACTOR_LAMP_DECAY
			base = fitted_energy(radius, multiplier)
			base_scale = LIGHT_ENERGY_SCALE
		light.light_energy = 0.0
		light.visible = false
		light.light_cull_mask = LAYER_ACTORS if lightmapped else LAYER_ALL
		# Immutable: copies of the model share this dictionary; their changing state is
		# in `_state`.
		light.set_meta("lit", {
			"energy": base,
			"scale": base_scale,
			"color": light.light_color,
			"range": radius,
			"multiplier": multiplier,
			"fit": fit,
			"priority": lamp_priority(spec.get("priority", null)),
			"dynamic_type": int(_num(spec.get("dynamic_type", 0), 0.0)),
			"shadow": shadow,
			"ambient_only": ambient_only,
			"fading": bool(spec.get("fading", false)),
		})
		light.add_to_group(GROUP)
		node.add_child(light)
		made += 1
		stats.lights += 1
		if shadow:
			stats.lights_shadow += 1
	return made


# ---- per-frame ----

func update(delta: float) -> void:
	if _env == null or _camera == null or not is_inside_tree():
		return
	var rank := _fx_rank()
	var lit_mode := is_modern() and rank >= 1
	_watch_for_cut()
	_timer -= delta
	if _timer <= 0.0:
		_timer = RESELECT_SECONDS
		_reselect(lit_mode)
	if _fill_share != _fill_wanted:
		_fill_share = move_toward(_fill_share, _fill_wanted, delta * FILL_SHARE_RATE)
		_fill.light_energy = FILL_ENERGY * _fill_share
	_ramp(delta)
	fit_camera_far()
	_keep_clear_of_actors()
	_update_flashes(delta)
	_atmosphere.update(delta, _actors)
	_room_probes.update()
	_shadows.update(delta, _actors, _fill, _shadow_lamp if is_instance_valid(_shadow_lamp) else null, _shadow_lamps)
	if _probes != null:
		_probes.update(delta)


# A scene's camera that moves CUT_DISTANCE in a frame has cut to another shot. The player's own never cuts: a wall pushes
# it that far too, and so does a quick turn.
func _watch_for_cut() -> void:
	var held: bool = _world != null and _world.has_method("camera_is_content") and _world.call("camera_is_content")
	var eye := _camera.global_position
	_shadows.leader = _leader_fn.call() if not held and _leader_fn.is_valid() else null
	if (held or _scene_camera) and eye.distance_squared_to(_eye) > CUT_DISTANCE * CUT_DISTANCE:
		_timer = 0.0
		_shadows.cut(_actors_fn.call() if _actors_fn.is_valid() else [])
	_scene_camera = held
	_eye = eye


# The camera's far plane reaches the farthest corner of every HUGE_GROUP mesh in the tree
# (and is never below the scene's own), so a sky box is not cut by it.
func fit_camera_far() -> void:
	if _camera == null or not is_inside_tree():
		return
	var far := _base_far
	var eye := _camera.global_position
	for node in get_tree().get_nodes_in_group(HUGE_GROUP):
		var mi := node as MeshInstance3D
		if mi == null or mi.mesh == null or not mi.is_inside_tree() or not mi.visible:
			continue
		var box: AABB = mi.mesh.get_aabb()
		for i in 8:
			far = maxf(far, eye.distance_to(mi.global_transform * box.get_endpoint(i)) * 1.02)
	far = minf(far, far_limit)
	if not is_equal_approx(_camera.far, far):
		_camera.far = far


# `fn` returns the creature nodes (Node3D, feet at the origin) that the model lights
# keep ACTOR_LIGHT_GAP from; read again at each reselect.
func set_actor_source(fn: Callable) -> void:
	_actors_fn = fn


# `fn` returns the node of the character the player controls, or null: the actors' shadow is aimed for it.
func set_leader_source(fn: Callable) -> void:
	_leader_fn = fn


# Every lit model light that lights the actors goes back to its node, then out to
# ACTOR_LIGHT_GAP from the nearest creature whose axis is closer (see the constant).
func _keep_clear_of_actors() -> void:
	for found in _live.values():
		if not is_instance_valid(found):
			continue
		var light := found as OmniLight3D
		if light == null:
			continue
		if light.position != Vector3.ZERO:
			light.position = Vector3.ZERO
		if not light.visible or (light.light_cull_mask & LAYER_ACTORS) == 0:
			continue
		var at := light.global_position
		var nearest: Node3D = null
		var gap := ACTOR_LIGHT_GAP
		for a in _actors:
			var actor := a as Node3D
			if actor == null or not is_instance_valid(actor) or not actor.is_visible_in_tree():
				continue
			var feet := actor.global_position
			if at.y < feet.y or at.y > feet.y + ACTOR_LIGHT_HEIGHT:
				continue
			var d := Vector2(at.x - feet.x, at.z - feet.z).length()
			if d < gap:
				gap = d
				nearest = actor
		if nearest == null:
			continue
		var feet := nearest.global_position
		var away := Vector2(at.x - feet.x, at.z - feet.z)
		if away.length() < 0.01:
			away = Vector2(1.0, 0.0)
		away = away.normalized() * ACTOR_LIGHT_GAP
		light.global_position = Vector3(feet.x + away.x, at.y, feet.z + away.y)


## Which of `lamps` ([position, range, light]) the shadows at `at` come from: the nearest whose range reaches it, null
## when none does. `held`, the one in use, stays until another is nearer by SHADOW_LAMP_KEEP. It chooses among the suns of
## an area: the lights the content marks as casting shadows that are far off, with a range over the whole area. Pure.
static func shadow_lamp(lamps: Array, at: Vector3, held: Object = null) -> Object:
	var best: Object = null
	var least := INF
	for lamp in lamps:
		var d: float = (lamp[0] as Vector3).distance_to(at)
		if d > float(lamp[1]):
			continue
		if lamp[2] == held:
			d *= SHADOW_LAMP_KEEP
		if d < least:
			least = d
			best = lamp[2]
	return best


func _reselect(lit_mode: bool) -> void:
	var budget: int = LIGHT_BUDGET[fx] if lit_mode else 0
	var shadow_budget: int = SHADOW_BUDGET[fx] if lit_mode else 0
	_actors = _actors_fn.call() if _actors_fn.is_valid() else []
	var eye := _camera.global_position
	var candidates: Array = []
	var suns: Array = []
	var lamps: Array = []
	var any_caster := false
	var arriving := 0.0
	var seen := {}
	for found in get_tree().get_nodes_in_group(GROUP):
		var light := found as OmniLight3D
		if light == null or not light.is_inside_tree():
			continue
		var id := light.get_instance_id()
		seen[id] = true
		var st := _light_state(id)
		st.want = 0.0
		var lit: Dictionary = light.get_meta("lit")
		if budget > 0 and lit.get("casts", lit.shadow):
			any_caster = true
			var node := light.get_parent() as Node3D
			if node.is_visible_in_tree():
				# The node's place: the light itself steps aside for a creature (`_keep_clear_of_actors`).
				(suns if float(lit.range) >= FAR_LAMP_RADIUS else lamps).append([node.global_position, float(lit.range), light,
						(lit.color as Color).get_luminance() * float(lit.multiplier)])
		if lit.get("sun", false):
			# The ground has no other lamp, so a sun is lit in every mode and outside the budget.
			st.want = 1.0
			if (light.get_parent() as Node3D).is_visible_in_tree():
				arriving += float(lit.get("arrives", 0.0))
			continue
		if lit.get("far", false):
			# The actors' main light in place of the fill, which is lit in every modern level too.
			st.want = 1.0 if is_modern() else 0.0
			if (light.get_parent() as Node3D).is_visible_in_tree():
				arriving += float(lit.arrives)
			continue
		if budget == 0 or not (light.get_parent() as Node3D).is_visible_in_tree():
			continue
		var d := light.global_position.distance_to(eye) - light.omni_range
		if d > MAX_LIGHT_DISTANCE:
			continue
		candidates.append([d, light, id])
	_fill_wanted = clampf(1.0 - arriving, FILL_SHARE_MIN, 1.0)
	# Forget the state of lights that no longer exist.
	for id in _state.keys():
		if not seen.has(id):
			_state.erase(id)
	var focus: Variant = _shadows.focus()
	_shadow_lamp = shadow_lamp(suns, focus if focus != null else eye,
			_shadow_lamp if is_instance_valid(_shadow_lamp) else null)
	if _shadow_lamp != null and focus != null and under_roof(focus):
		_shadow_lamp = null
	_shadow_lamps = lamps if any_caster else null
	candidates.sort_custom(func(a, b): return a[0] < b[0] if a[0] != b[0] else a[2] < b[2])
	var chosen := _choose(candidates, budget)
	var shadow_left := shadow_budget
	_active = 0
	for entry in chosen:
		var light: OmniLight3D = entry[1]
		var spec: Dictionary = light.get_meta("lit")
		_light_state(light.get_instance_id()).want = 1.0
		_active += 1
		var shadowed: bool = shadow_left > 0 and spec.shadow
		if shadowed:
			shadow_left -= 1
		if light.shadow_enabled != shadowed:
			light.shadow_enabled = shadowed
	_shadowed = shadow_budget - shadow_left
	# The lights the frames until the next reselect need to look at: wanted, still lit, or moved
	# off their node (`_ramp`, `_keep_clear_of_actors`). The others are off and stay off, as only a
	# reselect changes what a light wants.
	_live.clear()
	for found in get_tree().get_nodes_in_group(GROUP):
		var light := found as OmniLight3D
		if light == null:
			continue
		var st := _light_state(light.get_instance_id())
		if st.want > 0.0 or st.fade > 0.0 or light.visible or light.position != Vector3.ZERO:
			_live[light.get_instance_id()] = light


# The lights to switch on: `candidates` ([distance from the camera minus range, light, id])
# sorted nearest first, `budget` of them. The lights of the rooms (LAYER_ALL) are the first
# `budget` by that camera order as ever, so the view does not change. The lamps that light only
# the actors (spec.fit) keep the number of places that order gives them, but fill them by
# non-black colour, higher priority, affectdynamic 1 then 2 then 0,
# then the smaller distance / radius from the nearest actor (`_actors`, not the camera), instance
# id on a tie; a lamp no actor is within the radius of
# is not chosen. Not copied: the original's capacity of three lamps per receiver; Godot lights every creature in range of a chosen light and our budget is larger.
func _choose(candidates: Array, budget: int) -> Array:
	var top := candidates.slice(0, mini(budget, candidates.size()))
	var places := 0
	var out: Array = []
	for entry in top:
		if (entry[1] as OmniLight3D).get_meta("lit").fit:
			places += 1
		else:
			out.append(entry)
	if places == 0:
		return out
	var spots: Array = []
	for a in _actors:
		var actor := a as Node3D
		if actor != null and is_instance_valid(actor) and actor.is_visible_in_tree():
			spots.append(actor.global_position + Vector3.UP * ACTOR_LIGHT_HEIGHT * 0.5)
	if spots.is_empty():
		# No creature to measure from (no actor source, or none in view): the camera order stands.
		return top
	var pool: Array = []
	for entry in candidates:
		var light: OmniLight3D = entry[1]
		var spec: Dictionary = light.get_meta("lit")
		if not spec.fit:
			continue
		var at := (light.get_parent() as Node3D).global_position
		var nearest := INF
		for s in spots:
			nearest = minf(nearest, at.distance_to(s))
		var norm := nearest / maxf(light.omni_range, 0.1)
		if norm <= 1.0:
			pool.append([lamp_key(spec.color, spec.priority, spec.dynamic_type, norm, entry[2]), entry])
	pool.sort_custom(func(a, b): return lamp_before(a[0], b[0]))
	for i in mini(places, pool.size()):
		out.append(pool[i][1])
	out.sort_custom(func(a, b): return a[0] < b[0] if a[0] != b[0] else a[2] < b[2])
	return out


# The changing state of a model light: its fade (0..1) and the fade it wants.
func _light_state(id: int) -> Dictionary:
	var st: Variant = _state.get(id, null)
	if st == null:
		st = {"fade": 0.0, "want": 0.0}
		_state[id] = st
	return st


func _ramp(delta: float) -> void:
	for found in _live.values():
		if not is_instance_valid(found):
			continue
		var light := found as OmniLight3D
		if light == null:
			continue
		var spec: Dictionary = light.get_meta("lit")
		var st := _light_state(light.get_instance_id())
		var fade: float = st.fade
		if fade == st.want and (fade > 0.0) == light.visible:
			continue
		var seconds := FADE_IN_SECONDS if st.want > fade else FADE_OUT_SECONDS
		fade = move_toward(fade, st.want, delta / seconds)
		st.fade = fade
		light.light_energy = float(st.get("base", spec.energy)) * fade
		light.visible = fade > 0.001


# A light node a clip keys (scripts/mesh_fx.gd, converter v15): `color`,
# `light_range` (the radius) and `multiplier` are what the clip gives it now, each null
# for the value the node was made with. Called every frame while the clip plays; the
# fade and the budget (_reselect, _ramp) go on as before, on top of these.
func set_light_track(light: OmniLight3D, color: Variant, light_range: Variant, multiplier: Variant) -> void:
	var spec: Dictionary = light.get_meta("lit")
	var st := _light_state(light.get_instance_id())
	light.light_color = spec.color if color == null else color
	light.omni_range = float(spec.range) if light_range == null else maxf(0.05, float(light_range))
	var base: float
	if spec.fit:
		# The fitted energy depends on the radius, so it follows a keyed one.
		var m: float = float(spec.multiplier) if multiplier == null else maxf(0.0, float(multiplier))
		base = fitted_energy(light.omni_range, m)
	else:
		base = float(spec.energy) if multiplier == null else maxf(0.0, float(multiplier)) * float(spec.scale)
	st["base"] = base
	light.light_energy = base * float(st.fade)


# The ambient colour the ambient-only lamps add to a probed actor at `at` (world):
# the sum over the lamps of colour x multiplier x research_attenuation(distance,
# radius), zero beyond the radius, times AMBIENT_LAMP_GAIN. Black when classic or no lamp is near.
func ambient_lamp_colour(at: Vector3) -> Color:
	var sum := Color(0.0, 0.0, 0.0, 0.0)
	if not is_modern() or not is_inside_tree():
		return sum
	for found in get_tree().get_nodes_in_group(AMBIENT_LAMP_GROUP):
		var lamp := found as Node3D
		if lamp == null or not lamp.is_visible_in_tree():
			continue
		var spec: Dictionary = lamp.get_meta("lamp")
		var d := lamp.global_position.distance_to(at)
		if d > float(spec.range):
			continue
		var k: float = float(spec.multiplier) * research_attenuation(d, float(spec.range)) * AMBIENT_LAMP_GAIN
		var c: Color = spec.color
		sum.r += c.r * k
		sum.g += c.g * k
		sum.b += c.b * k
	return sum


# A short real-time light at `at` (world position): a muzzle flash, a blast. A
# flash does not outlast `seconds` and at most MAX_FLASHES live at once.
func flash(at: Vector3, color: Color, energy: float, light_range: float, seconds: float) -> void:
	if not is_inside_tree() or not is_modern() or _fx_rank() < 1 or seconds <= 0.0:
		return
	while _flashes.size() >= MAX_FLASHES:
		var oldest: Dictionary = _flashes.pop_front()
		oldest.light.queue_free()
	var light := OmniLight3D.new()
	light.top_level = true
	light.light_color = color
	light.light_energy = energy
	light.omni_range = light_range
	light.omni_attenuation = 1.2
	light.light_cull_mask = LAYER_ALL
	light.light_specular = 0.0
	light.add_to_group(FLASH_GROUP)
	add_child(light)
	light.global_position = at
	_flashes.append({"light": light, "age": 0.0, "life": seconds, "energy": energy})


func _update_flashes(delta: float) -> void:
	var keep: Array = []
	for f in _flashes:
		f.age += delta
		if f.age >= f.life or not is_instance_valid(f.light):
			if is_instance_valid(f.light):
				f.light.queue_free()
			continue
		f.light.light_energy = f.energy * (1.0 - f.age / f.life)
		keep.append(f)
	_flashes = keep


# ---- bookkeeping ----

# The model templates were freed (a restored save): forget their materials.
func reset_models() -> void:
	_atmosphere.forget()
	_room_probes.reset()
	_shadows.reset()
	_lit_materials.clear()
	_surface_entries.clear()
	surfaces.forget()
	end_flashes()
	if _probes != null:
		_probes.reset()


## Ends the lights of explosions and blasts still fading (the world they were in is gone).
func end_flashes() -> void:
	for f in _flashes:
		if is_instance_valid(f.light):
			f.light.queue_free()
	_flashes.clear()


func attach_probes(probes: Node) -> void:
	_probes = probes
	add_child(_probes)
	_probes.enabled = probes_on
	_probes.apply_mode(is_modern() and _fx_rank() >= 1)


## A mesh that the light around the actors is read from, told while its room is built (lightmap_probes.gd `learn`).
func learn_mesh(mesh: Mesh) -> void:
	if _probes != null and probes_on:
		_probes.learn(mesh)


## The rooms are about to be replaced.
func forget_meshes() -> void:
	if _probes != null:
		_probes.forget_meshes()


# One line for the HUD and the log.
func text() -> String:
	return "lighting %s/%s: lit materials %d (baked meshes %d, fog off %d), lights %d (shadow-capable %d; active %d, shadowed %d; skipped: no values %d, baked %d), probes %d, fog %s" % [
		mode, fx, stats.materials, stats.baked_meshes, stats.fog_off, stats.lights, stats.lights_shadow,
		_active, _shadowed, stats.skip_no_values, stats.skip_baked,
		(_probes.stats.probes if _probes != null else 0),
		("%.0f-%.0f m" % [float(area.get("fog_near", 0.0)), float(area.get("fog_far", 0.0))]) if fog_on() else "off",
	]


# The atmosphere, reflection and shadow effects (scripts/fx_atmosphere.gd, fx_atmosphere_probes.gd,
# fx_shadow.gd) in one line.
func effects_text() -> String:
	var a: Dictionary = _atmosphere.stats
	var r: Dictionary = _room_probes.stats
	var s: Dictionary = _shadows.stats
	return "atmosphere (tier %d): haze bodies %d, soft sheets %d, sky passes %d, room probes %d of %d rooms, contact shadows %d, real shadow meshes %d" % [
		MODERN_FX.tier, a.haze_bodies, a.soft_planes, a.sky_passes, r.probes, r.rooms, s.assigned, s.real_meshes]


# The surface materials' counts: what was built, what was skipped and why.
func surfaces_text() -> String:
	var s: Dictionary = surfaces.stats
	return "surfaces %s (level %d): materials %d (env cube %d, 2d %d, sky-reflection %d; bump %d (height %d); cycle %d; uv-anim %d; water %d; glow %d; sky %d), skipped: distort %d, procedure %d, missing env %d, missing bump %d, shared mesh %d, default env map %s" % [
		"on" if surfaces.enabled else "off", surface_level(), s.materials, s.env_cube, s.env_2d, s.env_sky, s.bump, s.bump_height,
		s.cycle, s.uv_anim, s.water, s.illum, s.sky, s.distort_skipped, s.procedure_skipped, s.skip_missing_env,
		s.skip_missing_bump, s.skip_shared_mesh, (default_envmap() if _sky_reflecting else ("(none)" if default_envmap() == "" else default_envmap() + " (unused)")),
	]


# The counts for the headless checks.
func state() -> Dictionary:
	var s := stats.duplicate()
	s["mode"] = mode
	s["fx"] = fx
	s["active"] = _active
	s["shadowed"] = _shadowed
	s["flashes"] = _flashes.size()
	s["surface_level"] = surface_level()
	s["surfaces"] = surfaces.stats.duplicate()
	s["atmosphere"] = _atmosphere.stats.duplicate()
	s["room_probes"] = _room_probes.stats.duplicate()
	s["shadows"] = _shadows.stats.duplicate()
	return s
