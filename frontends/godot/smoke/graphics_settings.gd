# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the Graphics settings (scripts/settings_graphics.gd and
# the graphics rows of settings.gd), no module and no content: the table, the file round
# trip, the presets and what they mean (`plan`), what is put to work on the root viewport
# and on a lighting node (area_lighting.gd `apply_graphics`), that the command line and the
# debug keys win over the settings, and the FPS counter. Headless Godot cannot judge
# pixels, and the window / vsync / frame cap are not applied in a headless run.
# One `graphics_settings: name=value` line per observation; the test reads them. Prints
# GRAPHICS_SETTINGS_OK when no check failed.
#   godot --headless --path frontends/godot res://smoke/graphics_settings.tscn
extends Node

const SETTINGS := preload("res://scripts/settings.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const GRAPHICS := preload("res://scripts/settings_graphics.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const DANGLY := preload("res://scripts/dangly.gd")


# What a module is to the lighting node: the two switches it keeps.
class FakeModule:
	extends Node
	var _model_sprites := true
	var _dangly := DANGLY.new()


var _failures := 0
var _file := ""


func _say(name: String, value: Variant) -> void:
	print("graphics_settings: %s=%s" % [name, value])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("graphics_settings FAIL: %s" % what)


func _ready() -> void:
	_run.call_deferred()


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _run() -> void:
	_file = OS.get_user_data_dir().path_join("graphics_settings_smoke.cfg")
	SETTINGS.path = _file
	_table()
	_file_round_trip()
	_presets()
	_plan()
	await _viewport()
	await _lighting()
	await _lighting_flags()
	_alt_enter()
	await _fps_counter()
	_modern_fx_tier()
	DirAccess.remove_absolute(_file)
	if _failures == 0:
		print("GRAPHICS_SETTINGS_OK")
		get_tree().quit(0)
	else:
		printerr("graphics_settings: %d failure(s)" % _failures)
		get_tree().quit(1)


func _table() -> void:
	var graphics := 0
	var choices := 0
	var bools := 0
	var sliders := 0
	var keys := {}
	for row in SETTINGS.table():
		_check(not keys.has(row[0]), "key %s is once in the table" % row[0])
		keys[row[0]] = true
		if not GRAPHICS.is_graphics_key(row[0]):
			continue
		graphics += 1
		if row[2] == "choice":
			choices += 1
			_check(row.size() == 6 and GRAPHICS.allows(row[0], row[3]), "%s: the default is one of its options" % row[0])
		elif row[2] == "slider":
			sliders += 1
			_check(typeof(row[3]) == TYPE_INT and GRAPHICS.allows(row[0], row[3]), "%s: a slider row has a whole default in 0..100" % row[0])
		else:
			bools += 1
			_check(typeof(row[3]) == TYPE_BOOL, "%s: a bool row has a bool default" % row[0])
	_say("table", "graphics=%d choices=%d bools=%d sliders=%d total=%d" % [graphics, choices, bools, sliders, SETTINGS.table().size()])
	# The defaults are the High preset.
	var d := GRAPHICS.defaults()
	var high: bool = GRAPHICS.match_preset(d) == "high" and d[GRAPHICS.PRESET] == "high"
	_say("defaults_are_high", high)
	_check(high, "the defaults are the High preset")
	_check(GRAPHICS.PRESETS.size() == 4, "four presets")
	for preset in GRAPHICS.PRESETS:
		for key in GRAPHICS.PRESET_ROWS:
			_check(GRAPHICS.PRESETS[preset].has(key) and GRAPHICS.allows(key, GRAPHICS.PRESETS[preset][key]),
					"preset %s: %s is an option" % [preset, key])


func _file_round_trip() -> void:
	DirAccess.remove_absolute(_file)
	_check(not SETTINGS.load_file(), "no file: defaults")
	_check(SETTINGS.get_value(GRAPHICS.PRESET) == "high", "defaults: High")
	# A file saved with the defaults has no [graphics] section (it is what it always was).
	SETTINGS.save_file()
	var plain := FileAccess.get_file_as_string(_file)
	_say("default_file", "graphics_section=%s" % plain.contains("[graphics]"))
	_check(not plain.contains("[graphics]") and plain.contains("[cutscenes]"), "defaults write no [graphics] section")
	_say("set_low", "problem='%s'" % SETTINGS.set_value(GRAPHICS.PRESET, "low"))
	_check(SETTINGS.get_value(GRAPHICS.EFFECTS) == "low" and SETTINGS.get_value(GRAPHICS.RENDER_SCALE) == 75
			and SETTINGS.get_value(GRAPHICS.PROBES) == false, "choosing Low fills its rows")
	# The player's own rows are not part of a preset.
	SETTINGS.set_value(GRAPHICS.SHOW_FPS, true)
	SETTINGS.set_value(GRAPHICS.VSYNC, false)
	SETTINGS.set_value(GRAPHICS.FRAME_CAP, 60)
	_check(SETTINGS.get_value(GRAPHICS.PRESET) == "low", "vsync, frame cap and the FPS counter do not make a preset Custom")
	SETTINGS.set_value(GRAPHICS.PRESET, "medium")
	_check(SETTINGS.get_value(GRAPHICS.SHOW_FPS) == true and SETTINGS.get_value(GRAPHICS.FRAME_CAP) == 60
			and SETTINGS.get_value(GRAPHICS.AA) == "fxaa", "a preset leaves the player's own rows alone")
	# Brightness: a 0..100 whole slider, default 57, not part of a preset.
	_check(SETTINGS.get_value(GRAPHICS.BRIGHTNESS) == 57 and SETTINGS.set_value(GRAPHICS.BRIGHTNESS, 30) == "" and SETTINGS.get_value(GRAPHICS.BRIGHTNESS) == 30, "brightness is set")
	_check(SETTINGS.set_value(GRAPHICS.BRIGHTNESS, 101) != "" and SETTINGS.set_value(GRAPHICS.BRIGHTNESS, "bright") != "" and SETTINGS.get_value(GRAPHICS.BRIGHTNESS) == 30, "brightness refuses 101 and a string")
	_check(SETTINGS.get_value(GRAPHICS.PRESET) == "medium", "brightness does not make a preset Custom")
	SETTINGS.set_value(GRAPHICS.BRIGHTNESS, 57)
	_say("set_aa", "problem='%s'" % SETTINGS.set_value(GRAPHICS.AA, "msaa4"))
	_check(SETTINGS.get_value(GRAPHICS.PRESET) == "custom", "a quality row changed by hand: Custom")
	var text := FileAccess.get_file_as_string(_file)
	var has_section: bool = text.contains("[graphics]") and text.contains("aa=\"msaa4\"") and text.contains("preset=\"custom\"")
	_say("file_has_section", has_section)
	_check(has_section, "the file has the [graphics] section")
	_check(SETTINGS.load_file(), "the file reads back")
	_check(SETTINGS.get_value(GRAPHICS.AA) == "msaa4" and SETTINGS.get_value(GRAPHICS.PRESET) == "custom"
			and SETTINGS.get_value(GRAPHICS.FRAME_CAP) == 60 and SETTINGS.get_value(GRAPHICS.VSYNC) == false,
			"the values round trip")
	# Changing rows back to a preset's values names the preset.
	SETTINGS.set_value(GRAPHICS.AA, "msaa2")
	SETTINGS.set_value(GRAPHICS.EFFECTS, "full")
	SETTINGS.set_value(GRAPHICS.SHADOW_ATLAS, 4096)
	SETTINGS.set_value(GRAPHICS.SHADOW_FILTER, "low")
	SETTINGS.set_value(GRAPHICS.SURFACES, "auto")
	SETTINGS.set_value(GRAPHICS.RENDER_SCALE, 100)
	SETTINGS.set_value(GRAPHICS.UPSCALER, "bilinear")
	SETTINGS.set_value(GRAPHICS.PROBES, true)
	_check(SETTINGS.get_value(GRAPHICS.PRESET) == "high", "rows equal to a preset's name the preset (%s)" % SETTINGS.get_value(GRAPHICS.PRESET))
	# Refusals.
	_check(SETTINGS.set_value(GRAPHICS.AA, "bogus") != "", "an unknown option is refused")
	_check(SETTINGS.set_value(GRAPHICS.RENDER_SCALE, "75") != "", "a wrong type is refused")
	_check(SETTINGS.set_value(GRAPHICS.RENDER_SCALE, 55) != "", "a number that is not an option is refused")
	_check(SETTINGS.get_value(GRAPHICS.AA) == "msaa2", "a refused change leaves the value")
	# A file with a bad option or a wrong type keeps the defaults for those rows only.
	var f := FileAccess.open(_file, FileAccess.WRITE)
	f.store_string("[graphics]\naa=\"bogus\"\nrender_scale=\"75\"\nframe_cap=120\nshow_fps=true\n")
	f.close()
	SETTINGS.load_file()
	_say("bad_file", "aa=%s scale=%s cap=%s fps=%s" % [SETTINGS.get_value(GRAPHICS.AA), SETTINGS.get_value(GRAPHICS.RENDER_SCALE),
			SETTINGS.get_value(GRAPHICS.FRAME_CAP), SETTINGS.get_value(GRAPHICS.SHOW_FPS)])
	_check(SETTINGS.get_value(GRAPHICS.AA) == "msaa2" and SETTINGS.get_value(GRAPHICS.RENDER_SCALE) == 100
			and SETTINGS.get_value(GRAPHICS.FRAME_CAP) == 120 and SETTINGS.get_value(GRAPHICS.SHOW_FPS) == true,
			"a bad option or type in the file gives that row's default, the rest is kept")
	DirAccess.remove_absolute(_file)
	SETTINGS.load_file()


func _values_of(preset: String) -> Dictionary:
	var v := GRAPHICS.defaults()
	GRAPHICS.apply_preset_values(v, preset)
	v[GRAPHICS.PRESET] = preset
	return v


func _presets() -> void:
	var low := _values_of("low")
	_say("preset_low", "fx=%s probes=%s surfaces=%s aa=%s scale=%s up=%s atlas=%s" % [low[GRAPHICS.EFFECTS], low[GRAPHICS.PROBES],
			low[GRAPHICS.SURFACES], low[GRAPHICS.AA], low[GRAPHICS.RENDER_SCALE], low[GRAPHICS.UPSCALER], low[GRAPHICS.SHADOW_ATLAS]])
	_check(low[GRAPHICS.EFFECTS] == "low" and low[GRAPHICS.PROBES] == false and low[GRAPHICS.SURFACES] == "1" and low[GRAPHICS.AA] == "off"
			and low[GRAPHICS.RENDER_SCALE] == 75 and low[GRAPHICS.UPSCALER] == "bilinear" and low[GRAPHICS.SHADOW_ATLAS] == 2048, "Low")
	var medium := _values_of("medium")
	_check(medium[GRAPHICS.EFFECTS] == "fast" and medium[GRAPHICS.PROBES] == true and medium[GRAPHICS.SURFACES] == "2"
			and medium[GRAPHICS.AA] == "fxaa" and medium[GRAPHICS.SHADOW_ATLAS] == 2048 and medium[GRAPHICS.RENDER_SCALE] == 100, "Medium")
	var high := _values_of("high")
	_check(high[GRAPHICS.EFFECTS] == "full" and high[GRAPHICS.AA] == "msaa2" and high[GRAPHICS.SHADOW_ATLAS] == 4096
			and high[GRAPHICS.RENDER_SCALE] == 100, "High")
	var ultra := _values_of("ultra")
	_check(ultra[GRAPHICS.EFFECTS] == "ultra" and ultra[GRAPHICS.AA] == "msaa4" and ultra[GRAPHICS.SHADOW_ATLAS] == 8192
			and ultra[GRAPHICS.UPSCALER] == "fsr2", "Ultra: FSR 2 upscaler below 100%")
	# Each preset is distinct, and the effects levels rise with them.
	var seen := {}
	for preset in ["low", "medium", "high", "ultra"]:
		seen[str(_values_of(preset))] = true
	_check(seen.size() == 4, "four distinct presets")
	var rank := func(p: String) -> int: return AREA_LIGHTING.FX_LEVELS.find(GRAPHICS.PRESETS[p][GRAPHICS.EFFECTS])
	_check(rank.call("low") < rank.call("medium") and rank.call("medium") < rank.call("high") and rank.call("high") < rank.call("ultra"),
			"the effects levels rise with the presets")


func _plan() -> void:
	var p := GRAPHICS.plan(_values_of("low"), true)
	_say("plan_low", "msaa=%d aa=%d taa=%s scale=%.2f mode=%d atlas=%d" % [p.msaa, p.screen_space_aa, p.taa, p.scale, p.scale_mode, p.atlas])
	_check(p.msaa == Viewport.MSAA_DISABLED and p.screen_space_aa == Viewport.SCREEN_SPACE_AA_DISABLED and not p.taa
			and is_equal_approx(p.scale, 0.75) and p.scale_mode == Viewport.SCALING_3D_MODE_BILINEAR and p.atlas == 2048, "Low plan")
	# Low with FSR 2 asked for: FSR 2 where there is a rendering device, bilinear at the same scale where not.
	var low_fsr := _values_of("low")
	low_fsr[GRAPHICS.UPSCALER] = "fsr2"
	_check(GRAPHICS.plan(low_fsr, true).scale_mode == Viewport.SCALING_3D_MODE_FSR2, "FSR 2 asked for and available")
	var no_fsr := GRAPHICS.plan(low_fsr, false)
	_check(no_fsr.scale_mode == Viewport.SCALING_3D_MODE_BILINEAR and is_equal_approx(no_fsr.scale, 0.75), "no FSR 2 here: bilinear at the same scale")
	var m := GRAPHICS.plan(_values_of("medium"), true)
	_check(m.screen_space_aa == Viewport.SCREEN_SPACE_AA_FXAA and m.msaa == Viewport.MSAA_DISABLED and m.scale == 1.0
			and m.scale_mode == Viewport.SCALING_3D_MODE_BILINEAR, "Medium plan: FXAA at native scale")
	var h := GRAPHICS.plan(_values_of("high"), true)
	_check(h.msaa == Viewport.MSAA_2X and h.atlas == 4096 and h.shadow_quality == 2, "High plan: MSAA 2x")
	var u := GRAPHICS.plan(_values_of("ultra"), true)
	_check(u.msaa == Viewport.MSAA_4X and u.atlas == 8192 and u.shadow_quality == 3, "Ultra plan: MSAA 4x")
	# An upscaler replaces the anti-aliasing; at 100% FSR 2 is not used.
	var v := _values_of("high")
	v[GRAPHICS.RENDER_SCALE] = 75
	v[GRAPHICS.UPSCALER] = "fsr2"
	var fsr := GRAPHICS.plan(v, true)
	_check(fsr.msaa == Viewport.MSAA_DISABLED and fsr.scale_mode == Viewport.SCALING_3D_MODE_FSR2, "FSR 2 below 100% drops MSAA")
	v[GRAPHICS.RENDER_SCALE] = 100
	_check(GRAPHICS.plan(v, true).scale_mode == Viewport.SCALING_3D_MODE_BILINEAR and GRAPHICS.plan(v, true).msaa == Viewport.MSAA_2X,
			"at 100% the upscaler is not used and MSAA stays")
	# FSR 1 sharpens the stretched picture once: it keeps the anti-aliasing, and needs a rendering device as FSR 2 does.
	var f1 := _values_of("high")
	f1[GRAPHICS.RENDER_SCALE] = 75
	f1[GRAPHICS.UPSCALER] = "fsr1"
	var p1 := GRAPHICS.plan(f1, true)
	_say("plan_fsr1", "mode=%d msaa=%d scale=%.2f" % [p1.scale_mode, p1.msaa, p1.scale])
	_check(p1.scale_mode == Viewport.SCALING_3D_MODE_FSR and p1.msaa == Viewport.MSAA_2X and is_equal_approx(p1.scale, 0.75),
			"FSR 1 below 100% keeps MSAA")
	_check(GRAPHICS.plan(f1, false).scale_mode == Viewport.SCALING_3D_MODE_BILINEAR, "no FSR here: FSR 1 falls back to bilinear")
	f1[GRAPHICS.RENDER_SCALE] = 100
	_check(GRAPHICS.plan(f1, true).scale_mode == Viewport.SCALING_3D_MODE_BILINEAR, "at 100% FSR 1 is not used")
	_check(GRAPHICS.ROWS.any(func(r: Array) -> bool: return r[0] == GRAPHICS.UPSCALER and r[5].any(func(c: Array) -> bool: return c[0] == "fsr1")),
			"the upscaler offers FSR 1")
	v[GRAPHICS.AA] = "taa"
	_check(GRAPHICS.plan(v, true).taa and GRAPHICS.plan(v, true).msaa == Viewport.MSAA_DISABLED, "TAA")
	v[GRAPHICS.FRAME_CAP] = 144
	v[GRAPHICS.VSYNC] = false
	v[GRAPHICS.WINDOW_MODE] = "borderless"
	var o := GRAPHICS.plan(v, true)
	_check(o.max_fps == 144 and not o.vsync and o.window_mode == DisplayServer.WINDOW_MODE_FULLSCREEN, "frame cap, vsync, borderless")
	v[GRAPHICS.WINDOW_MODE] = "fullscreen"
	_check(GRAPHICS.plan(v, true).window_mode == DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN, "exclusive fullscreen")
	v[GRAPHICS.WINDOW_MODE] = "windowed"
	_check(GRAPHICS.plan(v, true).window_mode == DisplayServer.WINDOW_MODE_WINDOWED, "windowed")
	_check(GRAPHICS.engine_flag_given("window", PackedStringArray(["--resolution", "1280x720"]))
			and GRAPHICS.engine_flag_given("vsync", PackedStringArray(["--disable-vsync"]))
			and GRAPHICS.engine_flag_given("fps", PackedStringArray(["--max-fps", "30"]))
			and not GRAPHICS.engine_flag_given("window", PackedStringArray(["--headless"])), "the engines own flags are recognised")
	# The test starts Godot with --fixed-fps. The engine takes that flag out of its own list, and a setting must not win over it.
	_say("started_with", "fps=%s vsync=%s window=%s" % [GRAPHICS.engine_flag_given("fps"), GRAPHICS.engine_flag_given("vsync"), GRAPHICS.engine_flag_given("window")])
	_say("plan_ok", _failures == 0)


func _viewport() -> void:
	GRAPHICS.forget()
	SETTINGS.set_value(GRAPHICS.PRESET, "ultra")
	SETTINGS.apply_graphics()
	var root := get_tree().root
	_say("viewport_ultra", "msaa=%d atlas=%d scale=%.2f" % [root.msaa_3d, root.positional_shadow_atlas_size, root.scaling_3d_scale])
	_check(root.msaa_3d == Viewport.MSAA_4X and root.positional_shadow_atlas_size == 8192 and root.scaling_3d_scale == 1.0,
			"Ultra is put to work on the root viewport")
	SETTINGS.set_value(GRAPHICS.PRESET, "low")
	SETTINGS.apply_graphics()
	var fsr_here := RenderingServer.get_rendering_device() != null
	_say("viewport_low", "msaa=%d atlas=%d scale=%.2f fsr2=%s" % [root.msaa_3d, root.positional_shadow_atlas_size, root.scaling_3d_scale, root.scaling_3d_mode == Viewport.SCALING_3D_MODE_FSR2])
	_check(root.msaa_3d == Viewport.MSAA_DISABLED and root.positional_shadow_atlas_size == 2048 and is_equal_approx(root.scaling_3d_scale, 0.75),
			"Low is put to work on the root viewport")
	_check(root.scaling_3d_mode == Viewport.SCALING_3D_MODE_BILINEAR, "Low scales with bilinear")
	SETTINGS.set_value(GRAPHICS.UPSCALER, "fsr2")
	SETTINGS.apply_graphics()
	_check((root.scaling_3d_mode == Viewport.SCALING_3D_MODE_FSR2) == fsr_here, "FSR 2 exactly where there is a rendering device")
	SETTINGS.set_value(GRAPHICS.PRESET, "medium")
	SETTINGS.apply_graphics()
	_check(root.screen_space_aa == Viewport.SCREEN_SPACE_AA_FXAA and root.scaling_3d_scale == 1.0, "Medium: FXAA, native scale")
	SETTINGS.set_value(GRAPHICS.AA, "taa")
	SETTINGS.apply_graphics()
	_check(root.use_taa and root.screen_space_aa == Viewport.SCREEN_SPACE_AA_DISABLED, "TAA replaces FXAA")
	SETTINGS.set_value(GRAPHICS.PRESET, "high")
	SETTINGS.apply_graphics()
	_check(root.msaa_3d == Viewport.MSAA_2X and not root.use_taa and root.positional_shadow_atlas_size == 4096, "High: MSAA 2x, no TAA")
	await _frames(1)


func _new_lighting(host: Node) -> Node3D:
	var env := Environment.new()
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	host.add_child(world_env)
	var camera := Camera3D.new()
	host.add_child(camera)
	var node: Node3D = AREA_LIGHTING.new()
	host.add_child(node)
	node.setup(null, camera, world_env)
	return node


func _lighting() -> void:
	SETTINGS.set_value(GRAPHICS.PRESET, "high")
	var host := FakeModule.new()
	add_child(host)
	var lighting := _new_lighting(host)
	await _frames(1)
	# Defaults (High): the first apply changes nothing visible.
	SETTINGS.apply_graphics()
	_check(lighting.fx == "full" and lighting.mode == "modern" and lighting.probes_on and lighting.surface_level() == 3, "High: full, modern, probes, surfaces 3")
	SETTINGS.set_value(GRAPHICS.PRESET, "low")
	SETTINGS.apply_graphics()
	_say("lighting_low", "fx=%s probes=%s surfaces=%d" % [lighting.fx, lighting.probes_on, lighting.surface_level()])
	_check(lighting.fx == "low" and not lighting.probes_on and lighting.surface_level() == 1, "Low is put to work on the lighting")
	SETTINGS.set_value(GRAPHICS.PRESET, "medium")
	SETTINGS.apply_graphics()
	_check(lighting.fx == "fast" and lighting.probes_on and lighting.surface_level() == 2, "Medium: fast, probes, surfaces 2")
	SETTINGS.set_value(GRAPHICS.PRESET, "ultra")
	SETTINGS.apply_graphics()
	_check(lighting.fx == "ultra" and lighting.surface_level() == 4, "Ultra: ultra, surfaces 4")
	# The cap holds a high effects level to the surface level chosen.
	SETTINGS.set_value(GRAPHICS.SURFACES, "2")
	SETTINGS.apply_graphics()
	_check(lighting.fx == "ultra" and lighting.surface_level() == 2, "the surface cap lowers the level only")
	SETTINGS.set_value(GRAPHICS.SURFACES, "0")
	SETTINGS.apply_graphics()
	_check(lighting.surface_level() == 0, "surfaces off")
	SETTINGS.set_value(GRAPHICS.SURFACES, "auto")
	SETTINGS.set_value(GRAPHICS.LIGHTING_MODE, "classic")
	SETTINGS.apply_graphics()
	_check(lighting.mode == "classic" and lighting.surface_level() == 1, "classic lighting, surfaces 1")
	SETTINGS.set_value(GRAPHICS.LIGHTING_MODE, "modern")
	# A debug key survives an unrelated settings change: only what changed is applied.
	SETTINGS.apply_graphics()
	lighting.cycle_fx()
	var after_key: String = lighting.fx
	SETTINGS.set_value(GRAPHICS.SHOW_FPS, false)
	SETTINGS.set_value(GRAPHICS.SHADOW_FILTER, "high")
	SETTINGS.apply_graphics()
	_check(lighting.fx == after_key, "F8 survives a setting that is not the effects level (%s)" % lighting.fx)
	# The emitter sprites and the dangly meshes, through the module node.
	_check(host._model_sprites and host._dangly.enabled and EMITTERS.sprites_visible, "sprites and dangly start on")
	SETTINGS.set_value(GRAPHICS.SPRITES, false)
	SETTINGS.set_value(GRAPHICS.DANGLY, false)
	SETTINGS.apply_graphics()
	_say("sprites_dangly", "sprites=%s module=%s dangly=%s" % [EMITTERS.sprites_visible, host._model_sprites, host._dangly.enabled])
	_check(not host._model_sprites and not EMITTERS.sprites_visible and not host._dangly.enabled, "sprites and dangly off")
	SETTINGS.set_value(GRAPHICS.SPRITES, true)
	SETTINGS.set_value(GRAPHICS.DANGLY, true)
	SETTINGS.apply_graphics()
	_check(host._model_sprites and EMITTERS.sprites_visible and host._dangly.enabled, "sprites and dangly on again")
	host.queue_free()
	await _frames(2)


func _lighting_flags() -> void:
	# The command line fixes a setting: the flag's value stays whatever the settings say.
	SETTINGS.set_value(GRAPHICS.PRESET, "high")
	SETTINGS.apply_graphics()
	var host := FakeModule.new()
	add_child(host)
	var env := Environment.new()
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	host.add_child(world_env)
	var camera := Camera3D.new()
	host.add_child(camera)
	var lighting: Node3D = AREA_LIGHTING.new()
	host.add_child(lighting)
	lighting.parse_args(PackedStringArray(["--lighting-fx=fast", "--lighting-probes=0", "--surfaces=0", "--lighting=classic", "--no-model-sprites", "--dangly=0"]))
	lighting.setup(null, camera, world_env)
	host._model_sprites = false
	host._dangly.enabled = false
	for preset in ["ultra", "low", "medium"]:
		SETTINGS.set_value(GRAPHICS.PRESET, preset)
		SETTINGS.set_value(GRAPHICS.SPRITES, true)
		SETTINGS.set_value(GRAPHICS.DANGLY, true)
		SETTINGS.set_value(GRAPHICS.LIGHTING_MODE, "modern")
		SETTINGS.apply_graphics()
		_check(lighting.fx == "fast" and not lighting.probes_on and lighting.surface_level() == 0 and lighting.mode == "classic",
				"%s: the flags --lighting-fx, --lighting-probes, --surfaces and --lighting win (fx=%s mode=%s)" % [preset, lighting.fx, lighting.mode])
		_check(not host._model_sprites and not host._dangly.enabled, "%s: --no-model-sprites and --dangly=0 win" % preset)
	_say("flags_win", _failures == 0)
	host.queue_free()
	await _frames(2)
	EMITTERS.sprites_visible = true
	SETTINGS.set_value(GRAPHICS.SPRITES, true)
	SETTINGS.set_value(GRAPHICS.DANGLY, true)
	SETTINGS.set_value(GRAPHICS.LIGHTING_MODE, "modern")
	SETTINGS.set_value(GRAPHICS.PRESET, "high")


# Alt+Enter (window_keys.gd): the setting goes to the window and back to the mode it came from, the key is
# blanked so no menu takes it for Enter, and a plain Enter is left alone.
func _alt_enter() -> void:
	var keys: Node = get_node_or_null("/root/WindowKeys")
	_check(keys != null and get_tree().root.window_input.is_connected(keys.handle), "WindowKeys listens to the window")
	var before: Variant = SETTINGS.get_value(GRAPHICS.WINDOW_MODE)
	SETTINGS.set_value(GRAPHICS.WINDOW_MODE, "fullscreen")
	var heard := [0]
	var count := func() -> void: heard[0] += 1
	keys.changed.connect(count)
	var modes := []
	for i in 2:
		var ev := InputEventKey.new()
		ev.keycode = KEY_ENTER
		ev.alt_pressed = true
		ev.pressed = true
		_check(ev.is_action_pressed(&"ui_accept"), "a menu would take Alt+Enter for Enter")
		keys.handle(ev)
		modes.append(SETTINGS.get_value(GRAPHICS.WINDOW_MODE))
		_check(not ev.is_action_pressed(&"ui_accept"), "Alt+Enter is blanked for the menus")
	_check(modes == ["windowed", "fullscreen"] and heard[0] == 2, "Alt+Enter: to the window and back (%s, %d)" % [modes, heard[0]])
	var plain := InputEventKey.new()
	plain.keycode = KEY_ENTER
	plain.pressed = true
	keys.handle(plain)
	_check(plain.is_action_pressed(&"ui_accept") and heard[0] == 2, "a plain Enter is left alone")
	keys.changed.disconnect(count)
	SETTINGS.set_value(GRAPHICS.WINDOW_MODE, before)
	_say("alt_enter", _failures == 0)


func _fps_counter() -> void:
	SETTINGS.set_value(GRAPHICS.SHOW_FPS, true)
	SETTINGS.apply_graphics()
	await _frames(3)
	var overlay: Node = GRAPHICS.fps_overlay()
	_check(overlay != null and overlay.is_inside_tree(), "the FPS counter is in the tree")
	var shown: String = overlay.text() if overlay != null else ""
	_say("fps_text", shown.contains("FPS"))
	_check(shown.contains("FPS"), "the counter reads FPS (%s)" % shown)
	_check(overlay != null and (overlay.get_child(0) as Control).mouse_filter == Control.MOUSE_FILTER_IGNORE, "the counter takes no mouse")
	SETTINGS.set_value(GRAPHICS.SHOW_FPS, false)
	SETTINGS.apply_graphics()
	await _frames(2)
	_check(GRAPHICS.fps_overlay() == null and get_tree().root.get_node_or_null("CotoroidFpsOverlay") == null, "the counter goes when switched off")


# The effects tier: the effects level, and 0 for classic lighting, the setting off or the flag.
func _modern_fx_tier() -> void:
	_check(MODERN_FX.tier_for("off", true, true, false) == MODERN_FX.OFF, "modern_fx off level")
	_check(MODERN_FX.tier_for("low", true, true, false) == MODERN_FX.LOW, "modern_fx low level")
	_check(MODERN_FX.tier_for("fast", true, true, false) == MODERN_FX.FAST, "modern_fx fast level")
	_check(MODERN_FX.tier_for("full", true, true, false) == MODERN_FX.FULL, "modern_fx full level")
	_check(MODERN_FX.tier_for("ultra", true, true, false) == MODERN_FX.ULTRA, "modern_fx ultra level")
	_check(MODERN_FX.tier_for("ultra", false, true, false) == MODERN_FX.OFF, "modern_fx classic lighting")
	_check(MODERN_FX.tier_for("ultra", true, false, false) == MODERN_FX.OFF, "modern_fx setting off")
	_check(MODERN_FX.tier_for("ultra", true, true, true) == MODERN_FX.OFF, "modern_fx flag")
