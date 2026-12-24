# SPDX-License-Identifier: GPL-3.0-or-later
#
# Picks a title backdrop shot (title_shots.gd) by hand: fly through a module, click the subject,
# preview the framing at each window shape with the menu column drawn in, save to the table.
# Developer tool; needs the install and the cache.
#   godot --path frontends/godot res://scenes/title_shot_picker.tscn -- --shot=<id>
#   godot --path frontends/godot res://scenes/title_shot_picker.tscn -- --module=<m> [--id=<id>]
#     [--profile=k1-patched] [--config=<toml>]
#
# Fly: hold the right mouse button to look, W A S D to move, Q / E down and up, Shift faster.
# Left click: the subject is where the mouse ray meets the rooms (or far along it) and the eye
# is the camera's place. Space: the eye is the camera's place, the subject stays.
# 1-5: preview at 4:3, 16:10, 16:9, 21:9, 32:9 (the game's framing, the menu column outlined,
# bars where the window is a different shape); 0 or right mouse: fly again.
# [ ]: span, - =: field of view, , .: the subject's height, K: sky or area, M: menu side,
# Ctrl+S: save the shot into the table (by id), F12: a screenshot into the user data folder (title_shots/).
extends Node

const BACKDROP := preload("res://scripts/title_backdrop.gd")
const TITLE_SHOTS := preload("res://scripts/title_shots.gd")
const SPEED := 6.0
const FAST := 6.0
const LOOK := 0.004

var shot := {}
var _world: Node
var _backdrop: BACKDROP
var _overlay: Control
var _hud: Label
var _yaw := 0.0
var _pitch := 0.0
var _preview := -1
var _profile := "k1-patched"
var _config := ""
var _status := ""
var _message := ""


func _ready() -> void:
	var module := ""
	var id := ""
	var shot_id := ""
	for arg in OS.get_cmdline_user_args():
		var key := arg.get_slice("=", 0)
		var value := arg.substr(arg.find("=") + 1)
		match key:
			"--shot":
				shot_id = value
			"--module":
				module = value.to_lower()
			"--id":
				id = value
			"--profile":
				_profile = value
			"--config":
				_config = value
	if shot_id != "":
		shot = TITLE_SHOTS.by_id(shot_id, TITLE_SHOTS.load_table()).duplicate(true)
		if shot.is_empty():
			push_error("title_shot_picker: no shot '%s' in the table" % shot_id)
			get_tree().quit(2)
			return
	elif module != "":
		shot = {"id": id if id != "" else module, "module": module, "covers": [], "regions": [],
			"kind": "area", "eye": [0.0, 1.7, 0.0], "subject": [0.0, 1.7, -50.0], "span": 12.0,
			"height": 0.0, "fov": TITLE_SHOTS.FOV_DEFAULT, "menu": "right"}
	else:
		push_error("title_shot_picker: give --shot=<id> or --module=<module>")
		get_tree().quit(2)
		return
	_backdrop = BACKDROP.new()
	_backdrop.collide = true
	_backdrop.drive_camera = false
	add_child(_backdrop)
	_backdrop.setup()
	var ui := CanvasLayer.new()
	add_child(ui)
	_overlay = Control.new()
	_overlay.set_anchors_preset(Control.PRESET_FULL_RECT)
	_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_overlay.draw.connect(_draw_overlay)
	ui.add_child(_overlay)
	_hud = Label.new()
	_hud.position = Vector2(12, 8)
	_hud.add_theme_color_override("font_outline_color", Color.BLACK)
	_hud.add_theme_constant_override("outline_size", 6)
	ui.add_child(_hud)
	if not _load():
		get_tree().quit(1)
		return
	var start: Variant = shot.get("eye")
	if shot_id == "" and _world.has_method("player_index") and int(_world.call("player_index")) >= 0:
		var at: Vector3 = _world.call("interpolated_position", int(_world.call("player_index")))
		shot["eye"] = TITLE_SHOTS.to_array(at + Vector3(0.0, 1.7, 0.0))
		shot["subject"] = TITLE_SHOTS.to_array(at + Vector3(0.0, 1.7, -50.0))
		start = shot["eye"]
	_backdrop.camera.global_position = TITLE_SHOTS.vec(start)
	_face_subject()


# (Re)loads the module and draws the shot (again after K changes the kind).
func _load() -> bool:
	if _world == null:
		_world = ClassDB.instantiate("CotoroidWorld")
		_world.set_physics_process(false)
		_world.config_file = _config
		add_child(_world)
		if not _world.load_module(_profile, String(shot["module"])):
			push_error("title_shot_picker: module %s did not load" % shot["module"])
			return false
	var keep := _backdrop.camera.global_transform
	if not _backdrop.show_vista(_world, shot):
		push_error("title_shot_picker: %s" % _backdrop.load_error)
		return false
	_backdrop.camera.global_transform = keep
	return true


func _face_subject() -> void:
	var to := TITLE_SHOTS.vec(shot["subject"]) - _backdrop.camera.global_position
	if to.length() > 0.01:
		to = to.normalized()
		_yaw = atan2(-to.x, -to.z)
		_pitch = asin(clampf(to.y, -1.0, 1.0))
	_backdrop.camera.fov = float(shot.get("fov", TITLE_SHOTS.FOV_DEFAULT))


func _process(delta: float) -> void:
	if _backdrop == null or _backdrop.camera == null:
		return
	var cam := _backdrop.camera
	if _preview < 0:
		var move := Vector3.ZERO
		if Input.is_key_pressed(KEY_W):
			move.z -= 1.0
		if Input.is_key_pressed(KEY_S):
			move.z += 1.0
		if Input.is_key_pressed(KEY_A):
			move.x -= 1.0
		if Input.is_key_pressed(KEY_D):
			move.x += 1.0
		if Input.is_key_pressed(KEY_E):
			move.y += 1.0
		if Input.is_key_pressed(KEY_Q):
			move.y -= 1.0
		var speed := SPEED * (FAST if Input.is_key_pressed(KEY_SHIFT) else 1.0)
		cam.global_basis = Basis.from_euler(Vector3(_pitch, _yaw, 0.0))
		cam.global_position += cam.global_basis * move * speed * delta
		cam.fov = float(shot.get("fov", TITLE_SHOTS.FOV_DEFAULT))
	else:
		_place_preview()
	_hud.text = _hud_text()
	var unit := maxf(get_viewport().get_visible_rect().size.y / 54.0, 10.0)
	_hud.position = Vector2(unit * 0.8, unit * 0.5)
	_hud.add_theme_font_size_override("font_size", int(unit * 0.8))
	_hud.add_theme_constant_override("outline_size", int(unit * 0.4))
	_overlay.queue_redraw()


# The game's framing at the preview shape, inside the window: the camera's field of view is
# widened when the shape is wider than the window, so the band between the bars is exactly
# what that shape shows.
func _place_preview() -> void:
	var window := _overlay.get_viewport_rect().size
	var aspect: float = TITLE_SHOTS.ASPECTS[_preview][1]
	var size := _preview_size(window, aspect)
	var left := String(shot.get("menu", "right")) == "left"
	var f := TITLE_SHOTS.frame(shot, aspect, TITLE_SHOTS.free_area(size, left))
	var fov := float(f["fov"])
	if size.y < window.y:
		fov = rad_to_deg(2.0 * atan(tan(deg_to_rad(fov) * 0.5) * window.y / size.y))
	var cam := _backdrop.camera
	cam.fov = fov
	cam.global_transform = Transform3D(Basis.from_euler(Vector3(f["pitch"], f["yaw"], 0.0)),
		TITLE_SHOTS.vec(shot["eye"]))
	_status = "fits beside the menu" if f["fits"] else "TIGHT: the span does not fit"


# The largest rectangle of `aspect` inside the window.
func _preview_size(window: Vector2, aspect: float) -> Vector2:
	if window.x / window.y > aspect:
		return Vector2(window.y * aspect, window.y)
	return Vector2(window.x, window.x / aspect)


func _draw_overlay() -> void:
	var window := _overlay.get_viewport_rect().size
	var cam := _backdrop.camera
	var subject := TITLE_SHOTS.vec(shot["subject"])
	if _preview >= 0:
		var aspect: float = TITLE_SHOTS.ASPECTS[_preview][1]
		var size := _preview_size(window, aspect)
		var origin := (window - size) * 0.5
		var shade := Color(0.0, 0.0, 0.0, 0.85)
		_overlay.draw_rect(Rect2(0, 0, origin.x, window.y), shade)
		_overlay.draw_rect(Rect2(origin.x + size.x, 0, origin.x + 1.0, window.y), shade)
		_overlay.draw_rect(Rect2(0, 0, window.x, origin.y), shade)
		_overlay.draw_rect(Rect2(0, origin.y + size.y, window.x, origin.y + 1.0), shade)
		var col := TITLE_SHOTS.menu_column(size, String(shot.get("menu", "right")) == "left")
		var rect := Rect2(origin.x + col.x, origin.y + size.y * 0.05, col.y - col.x, size.y * 0.85)
		_overlay.draw_rect(rect, Color(0.3, 0.8, 1.0, 0.18))
		_overlay.draw_rect(rect, Color(0.3, 0.8, 1.0, 0.9), false, 2.0)
	if not cam.is_position_behind(subject):
		var at := cam.unproject_position(subject)
		var cross := maxf(get_viewport().get_visible_rect().size.y / 54.0, 10.0) * 0.7
		var hfov := 2.0 * atan(tan(deg_to_rad(cam.fov) * 0.5) * window.x / window.y)
		var radius := tan(deg_to_rad(float(shot.get("span", 10.0)))) / tan(hfov * 0.5) * window.x * 0.5
		_overlay.draw_arc(at, radius, 0.0, TAU, 64, Color(1.0, 0.8, 0.2, 0.9), 2.0)
		_overlay.draw_line(at - Vector2(cross, 0), at + Vector2(cross, 0), Color(1.0, 0.8, 0.2), 2.0)
		_overlay.draw_line(at - Vector2(0, cross), at + Vector2(0, cross), Color(1.0, 0.8, 0.2), 2.0)


func _hud_text() -> String:
	var mode := "fly" if _preview < 0 else "preview %s (%s)" % [TITLE_SHOTS.ASPECTS[_preview][0], _status]
	return "%s  [%s]  %s  kind=%s  menu=%s\neye %s  subject %s  span %.0f  fov %.0f  height %.2f\n%s\n%s" % [
		shot.get("id", ""), shot.get("module", ""), mode, shot.get("kind", "area"), shot.get("menu", "right"),
		shot["eye"], shot["subject"], float(shot.get("span", 10.0)), float(shot.get("fov", 50.0)),
		float(shot.get("height", 0.0)),
		"RMB look  WASD/QE move  LMB subject+eye  Space eye  1-5 preview  0 fly  [ ] span  - = fov  , . height  K kind  M menu  Ctrl+S save  F12 shot",
		_message]


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and Input.is_mouse_button_pressed(MOUSE_BUTTON_RIGHT):
		var motion := event as InputEventMouseMotion
		_yaw -= motion.relative.x * LOOK
		_pitch = clampf(_pitch - motion.relative.y * LOOK, -1.5, 1.5)
		return
	if event is InputEventMouseButton and event.pressed:
		var button := event as InputEventMouseButton
		if button.button_index == MOUSE_BUTTON_RIGHT and _preview >= 0:
			_fly()
		elif button.button_index == MOUSE_BUTTON_LEFT and _preview < 0:
			_pick(button.position)
		return
	if not (event is InputEventKey and event.pressed):
		return
	var key := (event as InputEventKey).keycode
	if (event as InputEventKey).ctrl_pressed and key == KEY_S:
		_save()
		return
	match key:
		KEY_0:
			_fly()
		KEY_1, KEY_2, KEY_3, KEY_4, KEY_5:
			_preview = key - KEY_1
		KEY_SPACE:
			shot["eye"] = TITLE_SHOTS.to_array(_backdrop.camera.global_position)
		KEY_BRACKETLEFT:
			shot["span"] = maxf(float(shot.get("span", 10.0)) - 1.0, 1.0)
		KEY_BRACKETRIGHT:
			shot["span"] = minf(float(shot.get("span", 10.0)) + 1.0, 40.0)
		KEY_MINUS:
			shot["fov"] = maxf(float(shot.get("fov", 50.0)) - 2.0, 20.0)
		KEY_EQUAL:
			shot["fov"] = minf(float(shot.get("fov", 50.0)) + 2.0, TITLE_SHOTS.VFOV_MAX)
		KEY_COMMA:
			shot["height"] = clampf(float(shot.get("height", 0.0)) - 0.05, -0.9, 0.9)
		KEY_PERIOD:
			shot["height"] = clampf(float(shot.get("height", 0.0)) + 0.05, -0.9, 0.9)
		KEY_K:
			shot["kind"] = "area" if String(shot.get("kind", "area")) == "sky" else "sky"
			_load()
		KEY_M:
			shot["menu"] = "left" if String(shot.get("menu", "right")) == "right" else "right"
		KEY_F12:
			_screenshot()


func _fly() -> void:
	_preview = -1
	_backdrop.camera.global_position = TITLE_SHOTS.vec(shot["eye"])
	_face_subject()


# The subject where the mouse ray meets the rooms (or 150 m along it); the eye is the camera.
func _pick(at: Vector2) -> void:
	var cam := _backdrop.camera
	var from := cam.project_ray_origin(at)
	var dir := cam.project_ray_normal(at)
	var hit := _backdrop.get_world_3d().direct_space_state.intersect_ray(
		PhysicsRayQueryParameters3D.create(from, from + dir * 2000.0, BACKDROP.ROOM_LAYER))
	var point: Vector3 = hit["position"] if not hit.is_empty() else from + dir * 150.0
	shot["subject"] = TITLE_SHOTS.to_array(point)
	shot["eye"] = TITLE_SHOTS.to_array(cam.global_position)
	_message = "subject %s (%s)" % [shot["subject"], "hit" if not hit.is_empty() else "far along the ray"]


func _save() -> void:
	var shots := TITLE_SHOTS.load_table()
	var replaced := false
	for i in shots.size():
		if String(shots[i].get("id", "")) == String(shot["id"]):
			shots[i] = shot
			replaced = true
	if not replaced:
		shots.append(shot)
	var path := ProjectSettings.globalize_path(TITLE_SHOTS.TABLE)
	_message = ("saved %s to %s" % [shot["id"], path]) if TITLE_SHOTS.save_table(shots, path) else "SAVE FAILED: " + path
	print("title_shot_picker: " + _message)


func _screenshot() -> void:
	var dir := OS.get_user_data_dir().path_join("title_shots")
	DirAccess.make_dir_recursive_absolute(dir)
	var path := dir.path_join("%s_%d.png" % [shot["id"], Time.get_ticks_msec()])
	get_viewport().get_texture().get_image().save_png(path)
	_message = "screenshot " + path
