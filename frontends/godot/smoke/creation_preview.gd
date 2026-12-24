# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed check of the character creator on REAL content (needs a local install and the
# asset cache; nothing is committed): `--profile=k1-patched`. Prints one `creation_preview: k=v`
# line per observation and quits 0 when every check holds, 1 otherwise.
#
# Default mode: the creator on its own (it opens its own world): each class and gender builds a
# body with a head on step 1; the editor's preview builds the body, a portrait change rebuilds
# it, drag turns it and the wheel zooms it; Appearance frames the head in the neutral light;
# Randomise gives a legal build. `--sizes=1920x1080,1280x720` (the default) repeats the walk at
# each window size. `--shots=<prefix>` saves <prefix>-<size>-<step>.png of each step.
#
# `--e2e`: from the title scene, New Game, a custom character (an ability, a skill, the feat
# and a typed name), Play; then the module scene starts from the launch request and prints its
# `run header: player spec ...` line, which the caller checks for the custom values and
# "creation":true. The expected values are printed as `creation_preview: e2e_expect=...`.
extends Node

const CREATION := preload("res://scenes/character_creation.tscn")
const TITLE := preload("res://scripts/title.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const LOGIC := preload("res://scripts/creation_logic.gd")

var _shots := ""
var _profile := "k1-patched"
var _sizes: Array = [Vector2i(1920, 1080), Vector2i(1280, 720)]
var _e2e := false
var _failed := 0
var _size_tag := ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--shots="):
			_shots = arg.substr(8)
		elif arg.begins_with("--profile="):
			_profile = arg.get_slice("=", 1)
		elif arg == "--e2e":
			_e2e = true
		elif arg.begins_with("--sizes="):
			_sizes = []
			for s in arg.substr(8).split(","):
				var p := s.split("x")
				if p.size() == 2:
					_sizes.append(Vector2i(int(p[0]), int(p[1])))
	_run.call_deferred()


func _say(k: String, v: Variant) -> void:
	print("creation_preview: %s=%s" % [k, v])


func _check(name: String, ok: bool, detail: Variant = "") -> void:
	_say(name, "pass" if ok else "FAIL %s" % str(detail))
	if not ok:
		_failed += 1


func _settle(frames := 10) -> void:
	for _i in frames:
		await get_tree().process_frame
	await RenderingServer.frame_post_draw


func _shoot(step: String) -> void:
	await _settle(12)
	if _shots != "":
		var path := "%s-%s-%s.png" % [_shots, _size_tag, step]
		var err := get_viewport().get_texture().get_image().save_png(path)
		_say("shot", "%s err=%d" % [path, err])


# The strongly cyan, opaque pixels of the preview's own render (every second pixel each way).
# With the cool stage light from behind, pfhc1 gave 2583 at 1920x1080 (the blue on its hair);
# from the side, the worst portrait gives about 20.
const CYAN_LIMIT := 250


func _cyan_pixels(p: Control) -> int:
	var im: Image = p._vp.get_texture().get_image()
	var n := 0
	for y in range(0, im.get_height(), 2):
		for x in range(0, im.get_width(), 2):
			var px := im.get_pixel(x, y)
			if px.a > 0.9 and px.b > 0.45 and px.b > px.r + 0.2 and px.g > px.r:
				n += 1
	return n


func _window(size: Vector2i) -> void:
	var w := get_window()
	w.mode = Window.MODE_WINDOWED
	w.size = size
	await _settle(6)
	_size_tag = "%dx%d" % [get_viewport().get_visible_rect().size.x, get_viewport().get_visible_rect().size.y]


func _run() -> void:
	if _e2e:
		await _end_to_end()
	else:
		for s in _sizes:
			await _window(s)
			await _walk()
	if _failed == 0:
		print("CREATION_PREVIEW_OK")
	get_tree().quit(0 if _failed == 0 else 1)


func _armed(node: Node) -> void:
	for i in 600:
		if node.is_armed():
			return
		await get_tree().process_frame


func _walk() -> void:
	var c: Node = CREATION.instantiate()
	c.profile = _profile
	c.change_scene = false
	c.creation_seed = 4242
	add_child(c)
	await _armed(c)
	await _settle(20)
	_check("usable_%s" % _size_tag, c.usable(), c._problem)
	if not c.usable():
		c.queue_free()
		return
	_say("classes", c._classes.map(func(k): return "%s/%s" % [k.get("row"), k.get("name")]))
	_say("class_numbers", c._classes.map(func(k): return "%s die %s skills %s feats %s" % [k.get("name"), k.get("hit_die"), k.get("skill_points"), k.get("granted_feats")]))
	_say("portraits", c.logic.portraits().size())
	_say("issues_default", c.logic.issues())
	for g in [LOGIC.FEMALE, LOGIC.MALE]:
		if c.logic.gender() != g:
			c._on_gender(g)
			await _settle(20)
		for i in mini(c._classes.size(), 3):
			var v: Control = c.stage.figure(i)
			var app := -1
			_check("figure_%s_g%d_c%d_model" % [_size_tag, g, i], v.has_model(), c.stage.body_info(app))
			_check("figure_%s_g%d_c%d_head" % [_size_tag, g, i], v.head_bounds().size.y > 0.05, v.head_bounds())
		await _shoot("step1-%s" % ("female" if g == LOGIC.FEMALE else "male"))
	c._on_gender(LOGIC.FEMALE)
	await _settle(10)
	c.customise()
	await _settle(30)
	var p: Control = c.stage.preview()
	_check("preview_model_%s" % _size_tag, p.has_model(), c.stage.body_info(c.logic.appearance()))
	_check("preview_head_framing", p.framing() == "head" and p.lighting_name() == "neutral")
	await _shoot("editor-appearance")
	# The head view holds steady while the idle clip plays: the aim eases with the head, never in
	# steps (the figure vibrated: it followed in 2 mm jumps). A few frames first, as
	# a screenshot stalls one.
	await _settle(4)
	var aims: Array = []
	for i in 40:
		await get_tree().process_frame
		aims.append(p.frame_state()["target"])
	var worst := 0.0
	for i in range(1, aims.size()):
		worst = maxf(worst, (aims[i] - aims[i - 1]).length())
	_check("head_view_steady_%s" % _size_tag, worst < 0.0015, worst)
	c._toggle_light()
	await _settle(4)
	_check("light_toggle_text", p.lighting_name() == "stage" and c._light_btn.text == "Lighting: stage", c._light_btn.text)
	await _shoot("editor-appearance-stage")
	# No blue patches on the hair under the stage light (seen on pfhc1): the
	# strongly cyan pixels of the head view, every portrait of the gender.
	var worst_cyan := [0, -1]
	for e in c.logic.portraits():
		c._pick_portrait(int(e.get("row", -1)), true)
		await _settle(6)
		var n := _cyan_pixels(p)
		if n > worst_cyan[0]:
			worst_cyan = [n, int(e.get("row", -1))]
	_say("stage_cyan_worst_%s" % _size_tag, worst_cyan)
	_check("stage_no_blue_hair_%s" % _size_tag, worst_cyan[0] < CYAN_LIMIT, worst_cyan)
	# Every head of either gender is framed alike, whatever its hair: the same distance, and the eyes at
	# one height on the screen.
	for g in [LOGIC.MALE, LOGIC.FEMALE]:
		c._on_gender(g)
		var distances: Array = []
		var eyes: Array = []
		var faces: Array = c.logic.portraits()
		# Backwards: the first one is the gender's own choice already, and picking it again does nothing.
		for k in range(faces.size() - 1, -1, -1):
			c._pick_portrait(int(faces[k].get("row", -1)), true)
			await _settle(6)
			distances.append(float(p.frame_state()["distance"]))
			var eye := p._model.find_child("eyela", true, false) as Node3D
			eyes.append(p._cam.unproject_position(eye.global_position).y / float(p._vp.size.y))
		_check("heads_framed_alike_%s_g%d" % [_size_tag, g], distances.max() - distances.min() < 0.001 and eyes.max() - eyes.min() < 0.06, [distances.min(), distances.max(), eyes.min(), eyes.max()])
		_say("eyes_on_screen_%s_g%d" % [_size_tag, g], [eyes.min(), eyes.max()])
	c._toggle_light()
	await _settle(4)
	# A portrait change rebuilds the preview.
	var key: String = p.subject_key()
	var list: Array = c.logic.portraits()
	if list.size() > 1:
		c._pick_portrait(int(list[1].get("row", -1)), true)
		await _settle(10)
		_check("portrait_rebuilds", p.subject_key() != key and p.has_model(), [key, p.subject_key()])
		await _shoot("editor-appearance-portrait2")
		c._pick_portrait(int(list[0].get("row", -1)), true)
	# Wheel out from the head view to the full body: the top of the head stays in the view,
	# below the edge fade, at every step (part way out it went past the top edge).
	await _settle(4)
	var out := InputEventMouseButton.new()
	out.button_index = MOUSE_BUTTON_WHEEL_DOWN
	out.pressed = true
	var worst_top := INF
	for i in 24:
		var hb: AABB = p.head_bounds()
		var top: Vector3 = p._model.global_transform * Vector3(hb.get_center().x, hb.end.y, hb.get_center().z)
		var fade := minf(p.size.x, p.size.y) * 0.12
		var y: float = p._cam.unproject_position(top).y * p.size.y / float(p._vp.size.y)
		worst_top = minf(worst_top, y - fade)
		if i == 12:
			await _shoot("editor-appearance-midzoom")
		p._on_input(out)
	_check("head_top_in_view_zooming_out_%s" % _size_tag, worst_top >= 0.0, worst_top)
	p.set_framing("body")
	p.set_framing("head")
	await _settle(4)
	# Drag turns, the wheel zooms.
	var yaw: float = p._pivot.rotation.y
	var drag := InputEventMouseMotion.new()
	drag.button_mask = MOUSE_BUTTON_MASK_LEFT
	drag.relative = Vector2(60, 0)
	p._on_input(drag)
	_check("drag_turns", absf(p._pivot.rotation.y - yaw) > 0.1)
	var zoom: float = p.frame_state()["zoom"]
	var wheel := InputEventMouseButton.new()
	wheel.button_index = MOUSE_BUTTON_WHEEL_UP
	wheel.pressed = true
	for i in 6:
		p._on_input(wheel)
	_check("wheel_zooms", float(p.frame_state()["zoom"]) > zoom)
	await _shoot("editor-appearance-zoom")
	for s in ["abilities", "skills", "feats", "name", "summary"]:
		c.open_section(s)
		await _settle(12)
		if s == "abilities":
			_check("body_framing", p.framing() == "body" and p.lighting_name() == "stage")
		await _shoot("editor-%s" % s)
	c.open_section("abilities")
	c.randomise("everything")
	await _settle(12)
	_check("random_legal_%s" % _size_tag, c.logic.issues().is_empty(), c.logic.issues())
	_check("play_enabled_%s" % _size_tag, c.play_enabled(), c.play_reason())
	await _shoot("editor-random")
	c.open_section("summary")
	await _settle(8)
	await _shoot("editor-random-summary")
	c.queue_free()
	await _settle(4)


# From the title: New Game, a custom character, Play; then the module scene from the request.
func _end_to_end() -> void:
	await _window(Vector2i(1280, 720))
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.profile = _profile
	title.fade_in = 0.05
	add_child(title)
	await _armed(title)
	_check("e2e_creation_available", title.creation_available(), title.problem())
	title.activate("new")
	var c: Node = title.creator
	if c == null:
		_check("e2e_creator", false)
		return
	await _armed(c)
	await _settle(10)
	c.customise()
	await _settle(10)
	var logic = c.logic
	# An ability: a point from Strength to Constitution (or any legal move).
	var moved := false
	for a in 6:
		for b in 6:
			if moved or a == b:
				continue
			if logic.lower_ability(a):
				if logic.raise_ability(b):
					moved = true
				else:
					logic.raise_ability(a)
	_check("e2e_ability", moved and logic.is_custom("abilities"), logic.scores())
	# A skill: one rank off the first ranked skill.
	var skill_ok := false
	for e in logic.skills():
		if int(e.get("ranks", 0)) > 0 and logic.remove_rank(int(e.get("row", -1))):
			skill_ok = true
			break
	_check("e2e_skill", skill_ok and logic.is_custom("skills"))
	# The feat: the first pickable candidate that is not the recommended pick.
	var feat := -1
	for e in logic.feat_candidates():
		var row := int(e.get("row", -1))
		if String(e.get("refusal", "")) == "" and not logic.is_feat_chosen(row) and logic.pick_feat(row):
			feat = row
			break
	_check("e2e_feat", feat >= 0 and logic.is_custom("feats"), feat)
	logic.set_name_parts("Tessa", "Varn")
	c.open_section("summary")
	await _settle(10)
	await _shoot("e2e-summary")
	_check("e2e_legal", logic.issues().is_empty(), logic.issues())
	var expect: Dictionary = logic.args()
	_say("e2e_expect", JSON.stringify(expect))
	c.play()
	await _settle(4)
	var req := LAUNCH.request.duplicate(true)
	_check("e2e_request", req.get("kind", "") == "new" and not Dictionary(req.get("player", {})).is_empty(), req)
	title.queue_free()
	await _settle(4)
	# The module scene takes the request and prints its run header.
	var main: Node = load("res://scenes/module.tscn").instantiate()
	add_child(main)
	await _settle(30)
	_check("e2e_module_loaded", bool(main.get("loaded")), main.get("_status"))
	if main.get("world") != null and main.world.has_method("last_error"):
		_say("e2e_last_error", main.world.last_error())
	await _shoot("e2e-module")
