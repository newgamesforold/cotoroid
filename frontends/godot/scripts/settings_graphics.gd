# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Graphics settings: the rows of the "[graphics]" section of
# user://settings.cfg, the four presets, and how a set of values is put to work. Frontend
# state only: nothing here is in a save or a snapshot, nothing decides an outcome.
#
# The page exists so that a slower PC can turn things down; the default (High) is what the
# game looks like on a good one, using Godot's renderer fully. settings.gd includes ROWS
# in its TABLE (so the file round trip is one code path) and calls `apply(values)` from
# its own `apply(world)`, which the module calls at start-up and the pause menu calls
# after every change; the module itself is not touched.
#
# * ROWS: key, label, "choice" or "bool", default, help, options ([value, label] each).
# * PRESETS: Low, Medium, High (the defaults) and Ultra set only PRESET_ROWS (the quality
#   options). Changing one of those rows by hand names the preset "custom", unless the
#   values happen to be a preset's. The other rows (lighting mode, vsync, frame cap,
#   window mode, emitter sprites, dangly meshes, movie upscaling, the FPS counter) are the player's own
#   and no preset touches them.
# * `plan(values)` is the pure part: the Viewport / RenderingServer / DisplayServer values
#   a set of values means (the smoke checks the presets through it).
# * `apply(values)` puts it to work, all live: the root viewport (anti-aliasing, 3D render
#   scale and upscaler, shadow atlas), the shadow filter, vsync, the frame cap, the window
#   mode, the FPS counter, and, through the module's AreaLighting node
#   (area_lighting.gd `apply_graphics`), the lighting mode, the effects level, the surface
#   cap, the actors' ambient probes, the emitter sprites and the dangly meshes. Only what
#   changed since the last call is put to work, so a debug key (F3, F7, F8, F10, Ctrl+8)
#   is not undone by the next unrelated settings change. A command-line flag wins over its
#   setting (area_lighting.gd and `engine_flag_given`): --lighting=, --lighting-fx=,
#   --lighting-probes=, --surfaces=, --no-model-sprites, --dangly=, and the engine's
#   --disable-vsync, --max-fps / --fixed-fps and the window flags (-f, -w, --resolution,
#   --position).
extends RefCounted

const FPS_OVERLAY := preload("res://scripts/settings_fps.gd")
const UI := preload("res://scripts/ui_kit.gd")

const PRESET := "graphics/preset"
const LIGHTING_MODE := "graphics/lighting_mode"
const EFFECTS := "graphics/effects"
const AA := "graphics/aa"
const RENDER_SCALE := "graphics/render_scale"
const UPSCALER := "graphics/upscaler"
const VSYNC := "graphics/vsync"
const FRAME_CAP := "graphics/frame_cap"
const WINDOW_MODE := "graphics/window_mode"
## The size of the whole interface (spec section 3: the unit times this, in percent). Not part of a preset.
const UI_SCALE := "graphics/ui_scale"
const SHADOW_ATLAS := "graphics/shadow_atlas"
const SHADOW_FILTER := "graphics/shadow_filter"
const PROBES := "graphics/probes"
const SURFACES := "graphics/surfaces"
const SPRITES := "graphics/emitter_sprites"
const DANGLY := "graphics/dangly"
const MODERN_FX := "graphics/modern_fx"
const MOVIE_UPSCALING := "graphics/movie_upscaling"
const SHOW_FPS := "graphics/show_fps"
const BRIGHTNESS := "graphics/brightness"

const SECTION_PREFIX := "graphics/"

## Each row: key, label, kind ("choice", "bool" or "slider": a whole 0..100), default, help, options (choice only:
## [value, label] pairs; the value's type is the default's).
const ROWS := [
	[PRESET, "Preset", "choice", "high",
		"Sets the quality options below. Changing one of them yourself makes it Custom. The lighting mode, "
		+ "vsync, frame cap, window mode, emitter sprites, dangly meshes and FPS counter are not part of a preset.",
		[["low", "Low"], ["medium", "Medium"], ["high", "High"], ["ultra", "Ultra"], ["custom", "Custom"]]],
	[LIGHTING_MODE, "Lighting", "choice", "modern",
		"Modern: tonemapping, glow, real-time lights. Classic: the original's flat lightmapped look, for comparing. (F7)",
		[["modern", "Modern"], ["classic", "Classic"]]],
	[EFFECTS, "Effects level", "choice", "full",
		"Off: lightmaps and ambient only. Low: a few lights, no shadows. Fast: more lights, soft shadows at the feet. Full: "
		+ "characters cast real shadows, shadows from two lights, ambient occlusion. Ultra: more shadows, bounce light, light shafts, reflections. (F8)",
		[["off", "Off"], ["low", "Low"], ["fast", "Fast"], ["full", "Full"], ["ultra", "Ultra"]]],
	[AA, "Anti-aliasing", "choice", "msaa2",
		"MSAA smooths edges and costs the most; FXAA is cheap and softens the picture; TAA is smooth but can smear "
		+ "fast motion. An upscaler (below) does its own and ignores this.",
		[["off", "Off"], ["fxaa", "FXAA"], ["msaa2", "MSAA 2x"], ["msaa4", "MSAA 4x"], ["taa", "TAA"]]],
	[RENDER_SCALE, "Render scale", "choice", 100,
		"The 3D picture is drawn at this share of the window and scaled up; menus and text stay sharp. "
		+ "The biggest single speed-up on a slow graphics card.",
		[[50, "50%"], [60, "60%"], [70, "70%"], [75, "75%"], [80, "80%"], [90, "90%"], [100, "100%"]]],
	[UPSCALER, "Upscaler (below 100%)", "choice", "bilinear",
		"Bilinear is the plain stretch. FSR 1 sharpens the stretched picture in one pass, a small cost "
		+ "(about 1.5 ms a frame at 75% on built-in graphics). FSR 2 rebuilds detail over several frames, "
		+ "needs a recent graphics card and replaces the anti-aliasing. Where FSR is unavailable bilinear is used.",
		[["bilinear", "Bilinear"], ["fsr1", "FSR 1"], ["fsr2", "FSR 2"]]],
	[VSYNC, "VSync", "bool", true,
		"Waits for the screen's refresh: no tearing, a little more delay."],
	[FRAME_CAP, "Frame cap", "choice", 0,
		"Stops the game drawing faster than this (saves power and heat). Off: as fast as it can, or the screen's "
		+ "refresh with VSync.",
		[[0, "Off"], [30, "30"], [60, "60"], [120, "120"], [144, "144"]]],
	[WINDOW_MODE, "Window", "choice", "borderless",
		"Full screen (borderless) fills the desktop with a window without changing the screen's mode; "
		+ "Exclusive fullscreen takes the screen. Windowed is the developer size. Alt+Enter switches between the window and full screen.",
		[["borderless", "Full screen (borderless)"], ["windowed", "Windowed"], ["fullscreen", "Exclusive fullscreen"]]],
	[UI_SCALE, "Interface scale", "choice", 100,
		"The size of every menu, panel and line of text, on top of the size that follows the window. Shows at once.",
		[[75, "75%"], [85, "85%"], [100, "100%"], [115, "115%"], [130, "130%"], [150, "150%"]]],
	[SHADOW_ATLAS, "Shadow map size", "choice", 4096,
		"The memory for all lights' shadows. Larger is sharper and uses more video memory.",
		[[2048, "2048"], [4096, "4096"], [8192, "8192"]]],
	[SHADOW_FILTER, "Shadow softness", "choice", "low",
		"The edge filter of shadows: Hard is cheapest; higher is softer and costs more.",
		[["hard", "Hard"], ["very_low", "Very low"], ["low", "Low"], ["medium", "Medium"], ["high", "High"], ["ultra", "Ultra"]]],
	[PROBES, "Ambient probes on creatures", "bool", true,
		"Creatures take the light of the room around them (a few rays each, every moment). Off: one flat ambient colour."],
	[SURFACES, "Surface effects", "choice", "auto",
		"At most this level of shiny and wet surfaces: 1 basic, 2 environment maps and bump, 3 refracted water, "
		+ "4 screen-space reflections. Auto follows the effects level. (F10)",
		[["auto", "Auto"], ["0", "Off"], ["1", "1"], ["2", "2"], ["3", "3"], ["4", "4"]]],
	[SPRITES, "Emitter sprites", "bool", true,
		"Smoke, sparks, glows and the like drawn as sprites. (Ctrl+8)"],
	[DANGLY, "Swaying hair and cloth", "bool", true,
		"Dangly meshes: hair, robes, lekku, plants. (F3)"],
	[MODERN_FX, "Modern effects", "bool", true,
		"Smoke, fire, sparks, blaster bolts, fog, water and the rest drawn with today's techniques, as far as the "
		+ "effects level allows. Off: the original sprites and materials, for comparing."],
	[MOVIE_UPSCALING, "Movie upscaling", "choice", "sharp",
		"How the movies are scaled up to the screen. Sharp: smooth scaling with a light sharpen. Smooth: smooth "
		+ "scaling only. Off: the plain bilinear stretch. Not part of a preset.",
		[["sharp", "Sharp"], ["smooth", "Smooth"], ["off", "Off"]]],
	[BRIGHTNESS, "Brightness", "slider", 57,
		"The picture's overall brightness, 0 to 100, as the original's display setting. 57 is the original's default and "
		+ "leaves the picture as it is; lower is darker, higher is brighter. Not part of a preset."],
	[SHOW_FPS, "Show FPS", "bool", false,
		"A small frame counter in the top-right corner."],
]

## The quality options a preset sets (the rest of ROWS are the player's own).
const PRESET_ROWS := [EFFECTS, AA, RENDER_SCALE, UPSCALER, SHADOW_ATLAS, SHADOW_FILTER, PROBES, SURFACES]

const PRESETS := {
	"low": {
		EFFECTS: "low", AA: "off", RENDER_SCALE: 75, UPSCALER: "bilinear", SHADOW_ATLAS: 2048,
		SHADOW_FILTER: "hard", PROBES: false, SURFACES: "1",
	},
	"medium": {
		EFFECTS: "fast", AA: "fxaa", RENDER_SCALE: 100, UPSCALER: "bilinear", SHADOW_ATLAS: 2048,
		SHADOW_FILTER: "low", PROBES: true, SURFACES: "2",
	},
	"high": {
		EFFECTS: "full", AA: "msaa2", RENDER_SCALE: 100, UPSCALER: "bilinear", SHADOW_ATLAS: 4096,
		SHADOW_FILTER: "low", PROBES: true, SURFACES: "auto",
	},
	"ultra": {
		EFFECTS: "ultra", AA: "msaa4", RENDER_SCALE: 100, UPSCALER: "fsr2", SHADOW_ATLAS: 8192,
		SHADOW_FILTER: "medium", PROBES: true, SURFACES: "auto",
	},
}

# ---- smoke density (the GPU views of scripts/fx_particles.gd; tiers are modern_fx.gd's) ----
#
# The effects level (a preset sets it) decides how many particles a smoke, steam or cloud view may draw, and how
# many times as many "fill" smoke asks for (`FxParticles.is_fill`: big, long-lived puffs that fill a room or a
# corridor) as its emitter's data does; stationary smoke keeps the original quads at every tier. Tiers 0 and 1 draw the original quads, which are
# not thinned or thickened. A view asks for `min(data * density, cap)` particles; the data's own count is what it
# gets at density 1.
const SMOKE_CAP := {2: 256, 3: 384, 4: 512}
# Fill smoke has its own cap: the shared one (256/384/512) cut a 960-particle haze to 512 and a 600 one to 512, below
# what the data asks for, so the emitter at the end of a corridor drew half its smoke, spread over the whole room.
# Not higher: at Ultra 1024 cost about 9 ms of GPU beside the smoke and looked about the same as 640 with more alpha (FILL_GAIN), about 3 ms.
const FILL_CAP := {2: 320, 3: 480, 4: 640}
const FILL_DENSITY := {2: 1.0, 3: 2.0, 4: 2.5}
# Fill smoke's puffs are also bigger and a little thicker, so that they cover a corridor instead of standing in it as a ball:
# the share of the puff's size, and the factor on its alpha (shader `gain`).
const FILL_SCALE := {2: 1.0, 3: 1.5, 4: 1.7}
const FILL_GAIN := {2: 1.2, 3: 1.9, 4: 2.4}
# While a haze body shows (tiers 3 and 4, `FxParticles.is_fill` smoke with volumetric fog running) the fill view draws this
# share of its puffs: the body is the air, the puffs are the billows in it. At tier 2 there is no body and all of them draw.
const HAZE_PUFFS := {2: 1.0, 3: 0.4, 4: 0.4}

const SHADOW_QUALITY := {
	"hard": 0, "very_low": 1, "low": 2, "medium": 3, "high": 4, "ultra": 5,
}

## What was last put to work, key -> value (only the differences are applied again).
static var _applied := {}
static var _fps_overlay: Node = null


static func is_graphics_key(key: String) -> bool:
	return key.begins_with(SECTION_PREFIX)


static func defaults() -> Dictionary:
	var d := {}
	for row in ROWS:
		d[row[0]] = row[3]
	return d


## The row of `key`, or an empty array.
static func row_of(key: String) -> Array:
	for row in ROWS:
		if row[0] == key:
			return row
	return []


## Whether `value` is one the row of `key` offers (always true for a bool row of the
## right type; the type itself is checked by the caller).
static func allows(key: String, value: Variant) -> bool:
	var row := row_of(key)
	if not row.is_empty() and String(row[2]) == "slider":
		return typeof(value) == TYPE_INT and int(value) >= 0 and int(value) <= 100
	if row.is_empty() or String(row[2]) != "choice":
		return true
	for option in row[5]:
		if typeof(option[0]) == typeof(value) and option[0] == value:
			return true
	return false


## Fills the preset's rows into `values` ("custom" changes nothing).
static func apply_preset_values(values: Dictionary, preset: String) -> void:
	if not PRESETS.has(preset):
		return
	for key in PRESET_ROWS:
		values[key] = PRESETS[preset][key]


## The preset whose rows `values` holds, "custom" when it is none.
static func match_preset(values: Dictionary) -> String:
	for preset in ["low", "medium", "high", "ultra"]:
		var same := true
		for key in PRESET_ROWS:
			if values.get(key) != PRESETS[preset][key]:
				same = false
				break
		if same:
			return preset
	return "custom"


## Keeps the preset and the quality rows of `values` consistent after `changed` was set:
## choosing a preset fills its rows; changing a quality row by hand names the preset it
## now equals, or "custom".
static func reconcile(values: Dictionary, changed: String) -> void:
	if changed == PRESET:
		apply_preset_values(values, String(values.get(PRESET, "custom")))
	elif PRESET_ROWS.has(changed):
		values[PRESET] = match_preset(values)


# ---- what the values mean (pure) ----

## The engine values a set of values means. `fsr_ok`: whether FSR (1 or 2) can be used here.
## Keys: msaa (Viewport.MSAA_*), screen_space_aa (Viewport.SCREEN_SPACE_AA_*), taa,
## scale (1.0 = native), scale_mode (Viewport.SCALING_3D_MODE_*), atlas, shadow_quality
## (RenderingServer.SHADOW_QUALITY_*), vsync, max_fps (0 = unlimited), window_mode
## (DisplayServer.WINDOW_MODE_*).
static func plan(values: Dictionary, fsr_ok := true) -> Dictionary:
	var scale := clampf(float(values.get(RENDER_SCALE, 100)) / 100.0, 0.5, 1.0)
	var upscaled := scale < 0.999
	var fsr := upscaled and fsr_ok and String(values.get(UPSCALER, "bilinear")) == "fsr2"
	# FSR 1 sharpens the stretched picture once; unlike FSR 2 it keeps the anti-aliasing.
	var fsr1 := upscaled and fsr_ok and String(values.get(UPSCALER, "bilinear")) == "fsr1"
	var msaa := Viewport.MSAA_DISABLED
	var screen_aa := Viewport.SCREEN_SPACE_AA_DISABLED
	var taa := false
	if not fsr:
		match String(values.get(AA, "off")):
			"fxaa":
				screen_aa = Viewport.SCREEN_SPACE_AA_FXAA
			"msaa2":
				msaa = Viewport.MSAA_2X
			"msaa4":
				msaa = Viewport.MSAA_4X
			"taa":
				taa = true
	var window := DisplayServer.WINDOW_MODE_WINDOWED
	match String(values.get(WINDOW_MODE, "windowed")):
		"borderless":
			window = DisplayServer.WINDOW_MODE_FULLSCREEN
		"fullscreen":
			window = DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN
	return {
		"msaa": msaa,
		"screen_space_aa": screen_aa,
		"taa": taa,
		"scale": scale if upscaled else 1.0,
		"scale_mode": Viewport.SCALING_3D_MODE_FSR2 if fsr else (Viewport.SCALING_3D_MODE_FSR if fsr1 else Viewport.SCALING_3D_MODE_BILINEAR),
		"atlas": int(values.get(SHADOW_ATLAS, 4096)),
		"shadow_quality": int(SHADOW_QUALITY.get(String(values.get(SHADOW_FILTER, "low")), 2)),
		"vsync": bool(values.get(VSYNC, true)),
		"max_fps": int(values.get(FRAME_CAP, 0)),
		"window_mode": window,
	}


# ---- command line ----

static func _args_have(args: PackedStringArray, flags: Array, prefixes: Array) -> bool:
	for arg in args:
		if flags.has(arg):
			return true
		for prefix in prefixes:
			if arg.begins_with(prefix):
				return true
	return false


## Whether the engine was started with a flag that fixes `what`: "vsync", "fps" or "window". Godot leaves the
## flags it used itself out of OS.get_cmdline_args(), so the extension reads them.
static func engine_flag_given(what: String, args := CotoroidSetup.engine_args()) -> bool:
	match what:
		"vsync":
			return _args_have(args, ["--disable-vsync"], [])
		"fps":
			return _args_have(args, ["--max-fps", "--fixed-fps"], [])
		"window":
			return _args_have(args, ["-f", "--fullscreen", "-w", "--windowed", "--resolution", "--position"], [])
	return false


# ---- applying ----

static func _tree() -> SceneTree:
	return Engine.get_main_loop() as SceneTree


static func _headless() -> bool:
	return DisplayServer.get_name() == "headless"


## Puts `values` (key -> value for every row of ROWS) to work. See the header.
static func apply(values: Dictionary) -> void:
	var tree := _tree()
	if tree == null:
		return
	var fsr_ok := RenderingServer.get_rendering_device() != null
	var p := plan(values, fsr_ok)
	var root := tree.root
	_apply_viewport(root, p)
	_apply_output(p)
	_apply_fps_overlay(tree, bool(values.get(SHOW_FPS, false)))
	if _changed("ui_scale", int(values.get(UI_SCALE, 100))):
		UI.set_player_scale(float(values.get(UI_SCALE, 100)))
	# The module's lighting node carries the scene-side settings (it also remembers what it
	# applied, since a new module has a new node).
	for node in tree.get_nodes_in_group("cotoroid_area_lighting"):
		if node.has_method("apply_graphics"):
			node.call("apply_graphics", values)


static func _changed(key: String, value: Variant) -> bool:
	if _applied.has(key) and typeof(_applied[key]) == typeof(value) and _applied[key] == value:
		return false
	_applied[key] = value
	return true


static func _apply_viewport(root: Viewport, p: Dictionary) -> void:
	if _changed("msaa", p.msaa):
		root.msaa_3d = p.msaa
	if _changed("screen_space_aa", p.screen_space_aa):
		root.screen_space_aa = p.screen_space_aa
	if _changed("taa", p.taa):
		root.use_taa = p.taa
	if _changed("scale_mode", p.scale_mode):
		root.scaling_3d_mode = p.scale_mode
	if _changed("scale", p.scale):
		root.scaling_3d_scale = p.scale
	if _changed("atlas", p.atlas):
		root.positional_shadow_atlas_size = p.atlas
	if _changed("shadow_quality", p.shadow_quality):
		RenderingServer.positional_soft_shadow_filter_set_quality(p.shadow_quality)
		RenderingServer.directional_soft_shadow_filter_set_quality(p.shadow_quality)


## Vsync, the frame cap and the window mode (none of them in a headless run, and none that
## the engine's own command line fixed).
static func _apply_output(p: Dictionary) -> void:
	if _headless():
		return
	if _changed("vsync", p.vsync) and not engine_flag_given("vsync"):
		DisplayServer.window_set_vsync_mode(
			DisplayServer.VSYNC_ENABLED if p.vsync else DisplayServer.VSYNC_DISABLED)
	if _changed("max_fps", p.max_fps) and not engine_flag_given("fps"):
		Engine.max_fps = p.max_fps
	if _changed("window_mode", p.window_mode) and not engine_flag_given("window"):
		DisplayServer.window_set_mode(p.window_mode)


static func _apply_fps_overlay(tree: SceneTree, on: bool) -> void:
	if on:
		if _fps_overlay == null or not is_instance_valid(_fps_overlay):
			_fps_overlay = FPS_OVERLAY.new()
			# Deferred: this can run while the root is still setting its children up.
			tree.root.add_child.call_deferred(_fps_overlay)
	elif _fps_overlay != null:
		if is_instance_valid(_fps_overlay):
			_fps_overlay.queue_free()
		_fps_overlay = null


## The FPS counter node (null while off), for the smoke.
static func fps_overlay() -> Node:
	return _fps_overlay if (_fps_overlay != null and is_instance_valid(_fps_overlay)) else null


## Forgets what was applied (the next `apply` puts everything to work again).
static func forget() -> void:
	_applied.clear()


## The most particles one smoke, steam or cloud view draws at effects tier `tier` (clamped to 2 to 4: the lower
## tiers draw the original quads).
static func smoke_cap(tier: int) -> int:
	return int(SMOKE_CAP[clampi(tier, 2, 4)])


## How many times as many particles as its data asks for the fill smoke draws at effects tier `tier`.
static func fill_density(tier: int) -> float:
	return float(FILL_DENSITY[clampi(tier, 2, 4)])


## How much bigger the puffs of fill smoke are at effects tier `tier`.
static func fill_scale(tier: int) -> float:
	return float(FILL_SCALE[clampi(tier, 2, 4)])


## How many times as thick the puffs of fill smoke are at effects tier `tier`.
static func fill_gain(tier: int) -> float:
	return float(FILL_GAIN[clampi(tier, 2, 4)])


## The share of its puffs a fill view draws at effects tier `tier` while a haze body shows (1 below tier 3).
static func haze_puffs(tier: int) -> float:
	return float(HAZE_PUFFS[clampi(tier, 2, 4)])


## The largest density of any tier: a fill view is built with room for it.
static func fill_density_max() -> float:
	var top := 1.0
	for t in FILL_DENSITY:
		top = maxf(top, float(FILL_DENSITY[t]))
	return top


## The most particles one fill smoke view draws at effects tier `tier` (`FxParticles.is_fill`).
static func fill_cap(tier: int) -> int:
	return int(FILL_CAP[clampi(tier, 2, 4)])
