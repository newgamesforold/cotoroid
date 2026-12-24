# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the title scene (the main menu, scripts/title.gd). No game files: the
# Rust test (godot_headless_title_menu) writes synthetic saves into two temporary saves
# folders, two config files that point at them, and the synthetic module with its cache.
# One `title_menu: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/title_menu.tscn -- --settings=<file> \
#     --cfg-saves=<toml> --cfg-empty=<toml> --fix-content=<dir> --fix-cache=<dir> --fix-module=<m>
# The title is built by hand with its test hooks (use_cmdline off, scene changes off, the
# profile check skipped because there is no install), so a start never leaves this scene.
extends Node

const TITLE := preload("res://scripts/title.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const PAUSE_MENU := preload("res://scripts/pause_menu.gd")
const TITLE_SHOTS := preload("res://scripts/title_shots.gd")
const FAKE := preload("res://smoke/creation_fake_world.gd")
const BACKDROP := preload("res://scripts/title_backdrop.gd")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

var _args := {}
var _logo_path := ""
var _table := ""
var _menu := "right"


class FakeWorld:
	extends RefCounted
	var holds: Array = []

	func list_saves(_profile) -> Array:
		return []

	func input_release_all() -> void:
		pass

	func set_inventory_open(on: bool) -> void:
		holds.append(on)


func _say(name: String, value: Variant) -> void:
	print("title_menu: %s=%s" % [name, value])


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--") and "=" in arg:
			_args[arg.get_slice("=", 0).substr(2)] = arg.substr(arg.find("=") + 1)
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	_run.call_deferred()


var _pad_failures := 0


func _pad(button: int) -> InputEventJoypadButton:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button
	ev.pressed = true
	return ev


func _pad_check(ok: bool, what: String) -> void:
	if not ok:
		_pad_failures += 1
		push_error("title_menu pad: " + what)


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


# A title with the hooks set; `fixture` points the evolving backdrop at the synthetic module.
func _title(config: String, usable: bool, fixture := false, fade := 0.05) -> Node:
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.assume_usable = usable
	title.new_game_override = _args.get("fix-module", "") if usable else ""
	title.config_path = config
	title.profile = "k1-patched"
	title.fade_in = fade
	title.logo_path_override = _logo_path
	if fixture:
		title.evolving_content_dir = _args["fix-content"]
		title.evolving_cache_dir = _args["fix-cache"]
		title.shot_table_path = _write_table()
	add_child(title)
	return title


func _armed(title: Node) -> void:
	for i in 600:
		if title.is_armed():
			return
		await get_tree().process_frame


func _free(title: Node) -> void:
	title.queue_free()
	await get_tree().process_frame
	await get_tree().process_frame


func _run() -> void:
	SETTINGS.load_file()
	# The backdrop is behind a feature flag (off in the game); this smoke keeps it tested.
	SETTINGS.evolving_menu_feature = true
	SETTINGS.set_value(SETTINGS.EVOLVING_MENU, true)
	_say("evolving_default", SETTINGS.defaults()[SETTINGS.EVOLVING_MENU])
	await _no_saves()
	await _with_saves()
	await _runs_page()
	await _no_install()
	await _version_footer()
	await _input_checks()
	await _pages()
	await _starts()
	_shot_table()
	_framing()
	await _menu_scene_parts()
	await _modern_parts()
	await _backdrops()
	_launch()
	await _return_to_menu()
	get_tree().quit(1 if _pad_failures > 0 else 0)


# The menu scene's parts on a hand-built model: a skinned mesh with a blended material draws
# solid (an unskinned one and an additive one keep theirs), and the smoke emitter is shown
# with its sprites lifted, with no fog volume.
func _menu_scene_parts() -> void:
	var backdrop: Node3D = BACKDROP.new()
	add_child(backdrop)
	backdrop.setup()
	var model := Node3D.new()
	backdrop.add_child(model)
	var parts := {}
	for part in [["body", true, BaseMaterial3D.BLEND_MODE_MIX], ["glass", false, BaseMaterial3D.BLEND_MODE_MIX],
			["glow", true, BaseMaterial3D.BLEND_MODE_ADD]]:
		var material := StandardMaterial3D.new()
		material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS
		material.blend_mode = part[2]
		var box := BoxMesh.new()
		box.material = material
		var mesh_instance := MeshInstance3D.new()
		mesh_instance.name = part[0]
		mesh_instance.mesh = box
		if part[1]:
			mesh_instance.skin = Skin.new()
		model.add_child(mesh_instance)
		parts[part[0]] = mesh_instance
	var emitter := Node3D.new()
	emitter.name = "fx_puffysand01"
	var particles := CPUParticles3D.new()
	particles.name = "Particles"
	var quad := QuadMesh.new()
	var sprite := StandardMaterial3D.new()
	sprite.albedo_color = Color(0.2, 0.2, 0.2)
	quad.material = sprite
	particles.mesh = quad
	emitter.add_child(particles)
	model.add_child(emitter)
	var solid: int = backdrop._solid_skins(model)
	var state := func(n: String) -> int:
		return (parts[n].get_active_material(0) as BaseMaterial3D).transparency
	_say("menu_solid_skins", "%d body=%d glass=%d glow=%d" % [solid, state.call("body"), state.call("glass"), state.call("glow")])
	var smoke: int = backdrop._add_smoke(model)
	var lifted := particles.material_override as BaseMaterial3D
	_say("menu_smoke", "%d lifted=%s fog=%d volumetric=%s" % [smoke,
		lifted != null and lifted.albedo_color.r > sprite.albedo_color.r,
		backdrop.find_children("*", "FogVolume", true, false).size(),
		(backdrop._env as Environment).volumetric_fog_enabled])
	backdrop.queue_free()
	await get_tree().process_frame



# Modern drawing on hand-built models, as the world has it (modern_fx.gd): the fix-ups turn an
# additive glow additive, a model with a `saber` mesh gets the body shader at tier 1 and up and
# its own material at tier 0 (and gives its light back), glow and tonemap follow the tier.
func _modern_parts() -> void:
	var was_tier := MODERN_FX.tier
	var backdrop: Node3D = BACKDROP.new()
	add_child(backdrop)
	backdrop.setup()
	var model := Node3D.new()
	backdrop.add_child(model)
	var glow_mat := StandardMaterial3D.new()
	glow_mat.set_meta("extras", {"kotor": {"blending": "additive"}})
	glow_mat.transparency = BaseMaterial3D.TRANSPARENCY_DISABLED
	var glow_quad := QuadMesh.new()
	glow_quad.material = glow_mat
	var glow := MeshInstance3D.new()
	glow.mesh = glow_quad
	model.add_child(glow)
	var changed: int = backdrop._fix_template(model)
	_say("modern_fixups", "%d additive=%s" % [changed, glow_mat.blend_mode == BaseMaterial3D.BLEND_MODE_ADD])
	var blade := MeshInstance3D.new()
	var quad := QuadMesh.new()
	var mat := StandardMaterial3D.new()
	var img := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	img.fill(Color(1.0, 0.1, 0.05, 1.0))
	mat.albedo_texture = ImageTexture.create_from_image(img)
	quad.material = mat
	blade.mesh = quad
	blade.set_meta("extras", {"kotor": {"type": "saber"}})
	model.add_child(blade)
	var lights_before: int = FX_SABER.lights_live()
	MODERN_FX.tier = MODERN_FX.LOW
	backdrop._style_blades(model)
	_say("modern_blade_t1", "shader=%s lights=%d" % [blade.material_override is ShaderMaterial, FX_SABER.lights_live() - lights_before])
	backdrop._style_environment()
	_say("modern_env_t1", "glow=%s agx=%s" % [backdrop._env.glow_enabled, backdrop._env.tonemap_mode == Environment.TONE_MAPPER_AGX])
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	backdrop._refresh_blades()
	backdrop._style_environment()
	_say("modern_blade_t0", "shader=%s lights=%d" % [blade.material_override is ShaderMaterial, FX_SABER.lights_live() - lights_before])
	_say("modern_env_t0", "glow=%s" % backdrop._env.glow_enabled)
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	backdrop._refresh_blades()
	_say("modern_blade_back", "shader=%s lights=%d" % [blade.material_override is ShaderMaterial, FX_SABER.lights_live() - lights_before])
	backdrop._release_blades()
	_say("modern_blade_freed", "shader=%s lights=%d" % [blade.material_override is ShaderMaterial, FX_SABER.lights_live() - lights_before])
	MODERN_FX.tier = was_tier
	MODERN_FX.version += 1
	backdrop.queue_free()
	await get_tree().process_frame

# No saves: Continue is not there, New Game is focused, Load is greyed "No saves yet".
func _no_saves() -> void:
	var title := _title(_args["cfg-empty"], true)
	await _armed(title)
	_say("empty_items", ",".join(title.item_ids()))
	_say("empty_focus", title.focused_id())
	_say("empty_load", "enabled=%s sub=%s" % [title.item_enabled("load"), title.item_sub("load")])
	_say("empty_no_problem", title.problem() == "")
	_say("empty_backdrop", title.backdrop_kind() != "evolving")
	_say("logo_fallback", "texture=%s text=%s" % [title.has_logo_texture(), title.logo_text()])
	await _free(title)
	# The logo: a synthetic PNG stands in for the content's texture.
	var png := (_args["fix-cache"] as String).path_join("synthetic-logo.png")
	var image := Image.create(16, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(0.9, 0.7, 0.2, 1.0))
	image.fill_rect(Rect2i(0, 7, 16, 1), Color(0.9, 0.7, 0.2, 0.0))
	_say("logo_png_saved", image.save_png(png) == OK)
	_logo_path = png
	title = _title(_args["cfg-empty"], true)
	await _armed(title)
	_say("logo_texture", "texture=%s text=%s" % [title.has_logo_texture(), title.logo_text()])
	_say("logo_clear", "foot=%.3f clear=%s" % [title._logo_foot, title.logo_clear()])
	_logo_path = ""
	await _free(title)


# A loadable and a refused save: Continue targets the loadable one and starts focused.
func _with_saves() -> void:
	var title := _title(_args["cfg-saves"], true)
	await _armed(title)
	_say("saves_items", ",".join(title.item_ids()))
	_say("saves_focus", title.focused_id())
	_say("saves_continue", "file=%s enabled=%s" % [title.continue_file(), title.item_enabled("continue")])
	_say("saves_continue_sub", title.item_sub("continue").begins_with("good"))
	_say("saves_load", "enabled=%s" % title.item_enabled("load"))
	await _free(title)


# Without an install (the profile cannot be opened): the menu opens, three items are greyed
# and a line names the problem and the doctor command.
func _no_install() -> void:
	var title := _title(_args["cfg-saves"], false)
	await _armed(title)
	_say("noinst_enabled", "continue=%s new=%s load=%s settings=%s quit=%s" % [
		title.item_enabled("continue"), title.item_enabled("new"), title.item_enabled("load"),
		title.item_enabled("settings"), title.item_enabled("quit")])
	_say("noinst_focus", title.focused_id())
	_say("noinst_line", "problem=%s doctor=%s" % [title.problem() != "", "doctor" in title.message_text()])
	_say("noinst_backdrop", title.backdrop_kind())
	await _free(title)


# The footer names the release version the packaging stamps into project.godot; a checkout says "dev".
func _version_footer() -> void:
	const KEY := "application/config/version"
	var before: Variant = ProjectSettings.get_setting(KEY, "")
	for want in [["9.8.7", "Cotoroid 9.8.7  |"], ["", "Cotoroid dev  |"]]:
		ProjectSettings.set_setting(KEY, want[0])
		var title := _title(_args["cfg-saves"], false)
		await _armed(title)
		var footer := title.find_child("FooterLeft", true, false) as Label
		var text := footer.text if footer != null else "(no footer)"
		_pad_check(text.begins_with(want[1]), "the footer says '%s' (got '%s')" % [want[1], text])
		await _free(title)
	ProjectSettings.set_setting(KEY, before)


# Input safety, wrap-around focus, Esc doing nothing on the first page.
func _input_checks() -> void:
	var title := _title(_args["cfg-saves"], true, false, 0.3)
	await get_tree().process_frame
	_say("input_early_armed", title.is_armed())
	title._input(_key(KEY_DOWN))
	title._unhandled_input(_key(KEY_DOWN))
	_say("input_ignored_before_armed", title.focused_id())
	await _armed(title)
	_say("input_armed", title.is_armed())
	title._unhandled_input(_key(KEY_DOWN))
	_say("input_down", title.focused_id())
	title._unhandled_input(_key(KEY_UP))
	title._unhandled_input(_key(KEY_UP))
	_say("input_up_wraps", title.focused_id())
	title._unhandled_input(_key(KEY_DOWN))
	_say("input_down_wraps", title.focused_id())
	title._unhandled_input(_key(KEY_ESCAPE))
	_say("input_esc_first_page", "page='%s' focus=%s" % [title.page(), title.focused_id()])

	# The pad: the D-pad moves the focus, A activates it, B goes back (joypad events, the ui_* actions).
	var before: String = title.focused_id()
	title._unhandled_input(_pad(JOY_BUTTON_DPAD_DOWN))
	_pad_check(title.focused_id() != before, "the D-pad moves the title focus")
	var guard := 0
	while title.focused_id() != "settings" and guard < 10:
		title._unhandled_input(_pad(JOY_BUTTON_DPAD_DOWN))
		guard += 1
	_pad_check(title.focused_id() == "settings", "the D-pad reaches Settings")
	title._unhandled_input(_pad(JOY_BUTTON_DPAD_UP))
	title._unhandled_input(_pad(JOY_BUTTON_DPAD_DOWN))
	title._unhandled_input(_pad(JOY_BUTTON_A))
	_pad_check(title.page() == "settings", "A on Settings opens the page")
	await get_tree().process_frame
	await get_tree().process_frame
	_pad_check(get_viewport().gui_get_focus_owner() != null, "a page takes the focus when it opens")
	title._unhandled_input(_pad(JOY_BUTTON_B))
	_pad_check(title.page() == "", "B goes back to the first page")
	await _free(title)


# Settings open and close with no world; the Load page lists both saves.
func _pages() -> void:
	var title := _title(_args["cfg-saves"], true)
	await _armed(title)
	title.activate("settings")
	await get_tree().process_frame
	_say("settings_open", title.page())
	var boxes: Array = title._page_body.find_children("*", "CheckBox", true, false)
	var names: Array = []
	for b in boxes:
		names.append(b.text)
	_say("settings_rows", "checkboxes=%d evolving=%s" % [boxes.size(), "Evolving menu backdrop" in names])
	title._unhandled_input(_key(KEY_ESCAPE))
	_say("settings_esc", "page='%s' focus=%s" % [title.page(), title.focused_id()])
	title.activate("load")
	await get_tree().process_frame
	var all_buttons: Array = title._page_list.find_children("*", "Button", true, false)
	var buttons: Array = all_buttons.filter(func(b): return not b.has_meta("save_manage"))
	var disabled: Array = []
	for b in buttons:
		disabled.append(b.disabled)
	_say("load_page", "page=%s buttons=%d disabled=%s" % [title.page(), buttons.size(), disabled])
	_say("load_page_manage_buttons", all_buttons.size() - buttons.size())
	await get_tree().process_frame
	var search := title._page_body.find_child("SaveSearch", true, false) as LineEdit
	_say("load_search_focused", get_viewport().gui_get_focus_owner() == search)
	search.text = "good"
	search.text_changed.emit(search.text)
	await get_tree().process_frame
	_say("load_search_rows", title._page_list.find_children("*", "Button", true, false).filter(func(b): return not b.has_meta("save_manage")).size())
	title._unhandled_input(_key(KEY_ESCAPE))
	_say("load_esc", title.page() == "")
	await _free(title)


# Continue and New Game make the request module.gd reads.
func _starts() -> void:
	var title := _title(_args["cfg-saves"], true)
	await _armed(title)
	var kinds: Array = []
	title.started.connect(func(kind): kinds.append(kind))
	title.activate("continue")
	_say("start_continue", "request=%s started=%s" % [LAUNCH.request, kinds])
	await _free(title)
	LAUNCH.take_request()
	var fresh := _title(_args["cfg-empty"], true)
	await _armed(fresh)
	fresh.activate("new")
	_say("start_new", "request=%s" % LAUNCH.take_request())
	await _free(fresh)


# A shot table for the synthetic module: a fallback by prefix, on the side `_menu` says.
func _write_table() -> String:
	var module := String(_args.get("fix-module", ""))
	var shots := [
		{"id": "other", "module": "zzz_m01aa", "covers": ["zzz_"], "eye": [0, 0, 0], "subject": [0, 0, -10]},
		{"id": "synthetic", "module": module, "covers": [module.substr(0, 3)], "kind": "area",
			"eye": [0.0, 1.7, 4.0], "subject": [0.0, 1.0, -6.0], "span": 8, "fov": 50, "menu": _menu},
	]
	_table = (_args["fix-cache"] as String).path_join("title_shots_%s.json" % _menu)
	TITLE_SHOTS.save_table(shots, _table)
	return _table


# The table's lookup: a region beats the module's planet, the longest prefix wins, broken
# shots are dropped, a missing file is no table.
func _shot_table() -> void:
	var shots := [
		{"id": "planet", "module": "tar_m02ac", "covers": ["tar_"], "eye": [0, 0, 0], "subject": [0, 0, -1]},
		{"id": "sewers", "module": "tar_m05aa", "covers": ["tar_m05"], "eye": [0, 0, 0], "subject": [0, 0, -1]},
		{"id": "region", "module": "tar_m03aa", "regions": ["tar_m03ae"], "eye": [0, 0, 0], "subject": [0, 0, -1]},
	]
	var ids := []
	for m in ["tar_m02aa", "TAR_M03AE", "tar_m03aa", "tar_m05ab", "kas_m22aa", ""]:
		ids.append(String(TITLE_SHOTS.find(m, shots).get("id", "-")))
	_say("shots_find", ",".join(ids))
	var path := (_args["fix-cache"] as String).path_join("shots_broken.json")
	TITLE_SHOTS.save_table([{"id": "no_eye", "module": "a", "subject": [0, 0, 0]}, shots[0]], path)
	_say("shots_load", "kept=%d missing=%d" % [TITLE_SHOTS.load_table(path).size(),
		TITLE_SHOTS.load_table(path + ".none").size()])


# The framing at the five window shapes, measured with a camera in a viewport of that shape:
# the subject lands in the middle of the part beside the menu, its span fits, and the
# horizontal field of view stays under the cap. Both menu sides.
func _framing() -> void:
	var shot := {"eye": [10.0, 2.0, 5.0], "subject": [40.0, 8.0, -60.0], "span": 12, "fov": 50}
	for side in ["right", "left"]:
		var parts := []
		for entry in TITLE_SHOTS.ASPECTS:
			var aspect: float = entry[1]
			var size := Vector2(round(720.0 * aspect), 720.0)
			var free := TITLE_SHOTS.free_area(size, side == "left")
			var f := TITLE_SHOTS.frame(shot, aspect, free)
			var view := SubViewport.new()
			view.size = Vector2i(size)
			view.disable_3d = false
			add_child(view)
			var cam := Camera3D.new()
			cam.fov = float(f["fov"])
			view.add_child(cam)
			cam.global_transform = Transform3D(Basis.from_euler(Vector3(f["pitch"], f["yaw"], 0.0)),
				TITLE_SHOTS.vec(shot["eye"]))
			var at := cam.unproject_position(TITLE_SHOTS.vec(shot["subject"])) / size
			var hfov := rad_to_deg(2.0 * atan(tan(deg_to_rad(float(f["fov"])) * 0.5) * aspect))
			var inside := at.x > free.x and at.x < free.y and absf(at.x - (free.x + free.y) * 0.5) < 0.02 \
				and absf(at.y - 0.5) < 0.02
			parts.append("%s:%s%s%s" % [entry[0], "in" if inside else "OUT(%.2f)" % at.x,
				"" if f["fits"] else "-tight", "" if hfov <= TITLE_SHOTS.HFOV_MAX + 0.1 else "-wide"])
			view.queue_free()
		_say("framing_" + side, " ".join(parts))


# The evolving setting picks the backdrop; with no cache it falls back without a crash.
func _backdrops() -> void:
	SETTINGS.set_value(SETTINGS.EVOLVING_MENU, true)
	var no_cache := _title(_args["cfg-saves"], true)
	await _armed(no_cache)
	_say("backdrop_on_without_cache", no_cache.backdrop_kind())
	await _free(no_cache)
	var on := _title(_args["cfg-saves"], true, true)
	await _armed(on)
	_say("backdrop_on", "kind=%s rooms=%d shot=%s" % [on.backdrop_kind(), on.backdrop.rooms_drawn,
		on.backdrop.shot.get("id", "")])
	var vp: Vector2 = on.get_viewport().get_visible_rect().size
	_say("backdrop_free_area", "%s edge=%s" % [on.backdrop.free_area.is_equal_approx(TITLE_SHOTS.free_area(vp, false)),
		on._edge.visible])
	# Turn the setting off on the Settings page: the backdrop changes when the page closes.
	on.activate("settings")
	await get_tree().process_frame
	var box := on._page_body.find_children("*", "CheckBox", true, false).filter(
		func(c): return c.text == "Evolving menu backdrop")[0] as CheckBox
	box.button_pressed = false
	on._unhandled_input(_key(KEY_ESCAPE))
	_say("backdrop_toggled_off", "kind=%s setting=%s" % [on.backdrop_kind(), SETTINGS.get_value(SETTINGS.EVOLVING_MENU)])
	await _free(on)
	var off := _title(_args["cfg-saves"], true, true)
	await _armed(off)
	_say("backdrop_off", off.backdrop_kind())
	await _free(off)
	SETTINGS.set_value(SETTINGS.EVOLVING_MENU, true)
	var empty := _title(_args["cfg-empty"], true, true)
	await _armed(empty)
	_say("backdrop_no_save", empty.backdrop_kind())
	await _free(empty)
	# A shot that puts the menu on the left: the column moves there.
	_menu = "left"
	var left := _title(_args["cfg-saves"], true, true)
	await _armed(left)
	# The headless window is tiny, so compare with the column title_shots.gd places on the left.
	var mirrored := TITLE_SHOTS.menu_column(left.get_viewport().get_visible_rect().size, true)
	_say("backdrop_menu_left", "left=%s column=%s" % [left.menu_on_left(),
		is_equal_approx(left._column.position.x, mirrored.x)])
	await _free(left)
	_menu = "right"


func _launch() -> void:
	_say("launch_none", LAUNCH.has_request())
	LAUNCH.request_load("k1-patched", "a.cotsav")
	_say("launch_has", LAUNCH.has_request())
	_say("launch_take", LAUNCH.take_request())
	_say("launch_taken", LAUNCH.has_request())
	LAUNCH.set_notice("Load failed: no")
	_say("launch_notice", "%s then '%s'" % [LAUNCH.take_notice(), LAUNCH.take_notice()])
	_say("launch_start_args", "%s %s %s" % [
		LAUNCH.start_args_given(PackedStringArray(["--module=a"])),
		LAUNCH.start_args_given(PackedStringArray(["--profile=k1-patched", "--settings=x"])),
		LAUNCH.start_args_given(PackedStringArray(["--load=q"]))])


func _run_save(name: String, run: String, modified: int) -> Dictionary:
	return {
		"name": name, "file": ("%s/%s.cotsav" % [run, name]) if run != "" else name + ".cotsav", "run": run,
		"modified": modified, "size": 10, "module": "m", "area": "a", "area_name": "Somewhere", "tick": 1,
		"profile": "k1-patched", "protocol": 1, "loadable": true, "unreadable": false, "reason": "",
		"character": "Hero", "class_name": "Soldier", "level": 4,
	}


func _page_titles(title: Node) -> Array:
	return title._page_list.find_children("*", "Button", true, false).filter(func(b): return b.has_meta("save_name") and not b.has_meta("save_manage")).map(func(b): return b.get_meta("save_name"))


# The Load page with runs: the run list first (Unsorted last), a run's saves under it, Back and Esc
# step saves -> runs -> the menu, Continue names its run, one run goes straight to its saves, and
# a run can be renamed and deleted from the list (Unsorted has no buttons).
func _runs_page() -> void:
	var fake := FAKE.new()
	fake.saves = [
		_run_save("quick", "Alpha", 5000), _run_save("one", "Beta", 4000),
		_run_save("quick", "Beta", 3000), _run_save("loose", "", 1000),
	]
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.assume_usable = true
	title.world_override = fake
	title.profile = "k1-patched"
	title.fade_in = 0.05
	title.logo_path_override = _logo_path
	add_child(title)
	await _armed(title)
	_say("runs_continue_names_run", "Alpha" in title.item_sub("continue"))
	title.activate("load")
	await _frames(2)
	_say("runs_title_starts_at_list", "titles=%s search=%s" % [_page_titles(title), title._page_body.find_child("SaveSearch", true, false) != null])
	var managed: Array = []
	for name in ["Alpha", "Unsorted"]:
		for b in title._page_list.find_children("*", "Button", true, false):
			if b.has_meta("save_name") and b.get_meta("save_name") == name:
				managed.append("%s=%d" % [name, b.find_children("*", "Button", true, false).filter(func(c): return c.has_meta("save_manage")).size()])
	_say("runs_title_manage_buttons", managed)
	title._on_pick_run("Beta")
	await _frames(2)
	_say("runs_title_beta_saves", "titles=%s search=%s" % [_page_titles(title), title._page_body.find_child("SaveSearch", true, false) != null])
	title._unhandled_input(_key(KEY_ESCAPE))
	await _frames(2)
	_say("runs_title_esc_to_list", "page=%s titles=%s" % [title.page(), _page_titles(title)])
	title._unhandled_input(_key(KEY_ESCAPE))
	await _frames(2)
	_say("runs_title_esc_leaves", "page='%s'" % title.page())
	# Delete a run from the list: Alpha and its one save go; the list stays.
	title.activate("load")
	await _frames(2)
	title._on_manage("delete", {"is_run": true, "run": "Alpha", "name": "Alpha", "count": 1, "file": "Alpha"})
	await _frames(2)
	var modal := title.find_child("SaveManage", true, false)
	_say("runs_title_delete_asks", modal.find_children("*", "Label", true, false).filter(func(l): return "Delete run" in l.text).map(func(l): return l.text))
	(modal.find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(3)
	_say("runs_title_delete_done", "deletes=%s page=%s titles=%s" % [fake.run_deletes, title.page(), _page_titles(title)])
	# A name with a slash is refused by the adapter and the reason stays in the modal.
	title._on_manage("rename", {"is_run": true, "run": "Beta", "name": "Beta", "count": 2, "file": "Beta"})
	await _frames(2)
	modal = title.find_child("SaveManage", true, false)
	(modal.find_child("NewName", true, false) as LineEdit).text = "a/b"
	modal.confirm()
	_say("runs_title_rename_refused", "modal=%s reason=%s renames=%s" % [title.find_child("SaveManage", true, false) != null, modal.find_children("*", "Label", true, false).any(func(l): return "no folders" in l.text), fake.run_renames])
	(modal.find_child("NewName", true, false) as LineEdit).text = "Gamma"
	modal.confirm()
	await _frames(3)
	_say("runs_title_rename_done", "renames=%s titles=%s" % [fake.run_renames, _page_titles(title)])
	# Deleting the last of Gamma's runs leaves Unsorted only: straight to its saves.
	title._on_manage("delete", {"is_run": true, "run": "Gamma", "name": "Gamma", "count": 2, "file": "Gamma"})
	await _frames(2)
	(title.find_child("SaveManage", true, false).find_child("Delete", true, false) as Button).emit_signal("pressed")
	await _frames(3)
	_say("runs_title_one_run_left", "titles=%s" % [_page_titles(title)])
	title._unhandled_input(_key(KEY_ESCAPE))
	await _frames(1)
	_say("runs_title_single_esc_leaves", "page='%s'" % title.page())
	await _free(title)


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


# The pause menu's Quit page offers the main menu; the signal is what module.gd listens to.
func _return_to_menu() -> void:
	var fake := FakeWorld.new()
	var menu := PAUSE_MENU.new()
	menu.setup(fake, "k1-patched")
	add_child(menu)
	var menus := [0]
	menu.menu_requested.connect(func(): menus[0] += 1)
	menu.open()
	menu.show_page("quit")
	for b in menu._body.find_children("*", "Button", true, false):
		if b.text == "Main menu":
			b.emit_signal("pressed")
	_say("return_to_menu", "menus=%d" % menus[0])
	menu.queue_free()
