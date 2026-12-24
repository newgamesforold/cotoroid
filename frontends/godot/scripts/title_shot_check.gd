# SPDX-License-Identifier: GPL-3.0-or-later
#
# Renders the title menu with each shot of the table (title_shots.gd) at the five window shapes
# (4:3, 16:10, 16:9, 21:9, 32:9), so a shot picked on one display can be checked on all. The
# real title scene runs inside a SubViewport resized to each shape: the menu column, the scrim
# and the camera framing are the game's own. Developer tool; needs the install and the cache.
#   godot --path frontends/godot res://scenes/title_shot_check.tscn -- --out=<dir> \
#     [--shots=all|id,id] [--height=540] [--profile=k1-patched] [--config=<toml>]
# Writes <id>_<shape>.png per shot and shape, <id>.png (the five side by side) and sheet_<n>.png
# (up to SHEET_ROWS shots each), and one `title_shot_check:` line per shot and shape.
extends Node

const TITLE := preload("res://scripts/title.gd")
const TITLE_SHOTS := preload("res://scripts/title_shots.gd")
## Frames to wait after the title is up (textures, lightmaps), and after each resize.
const SETTLE_FRAMES := 90
const RESIZE_FRAMES := 20
const STRIP_HEIGHT := 200
const SHEET_ROWS := 8

var _out := ""
var _which := "all"
var _height := 540
var _profile := "k1-patched"
var _config := ""


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		var key := arg.get_slice("=", 0)
		var value := arg.substr(arg.find("=") + 1)
		match key:
			"--out":
				_out = value
			"--shots":
				_which = value
			"--height":
				_height = maxi(int(value), 120)
			"--profile":
				_profile = value
			"--config":
				_config = value
	if _out == "":
		push_error("title_shot_check: --out=<dir> is required")
		get_tree().quit(2)
		return
	DirAccess.make_dir_recursive_absolute(_out)
	AudioServer.set_bus_mute(0, true)
	_run.call_deferred()


func _run() -> void:
	var shots := TITLE_SHOTS.load_table()
	var wanted := PackedStringArray() if _which == "all" else _which.split(",")
	var strips: Array[Image] = []
	for shot in shots:
		var id := String(shot.get("id", ""))
		if not wanted.is_empty() and id not in wanted:
			continue
		var strip := await _check(shot)
		if strip != null:
			strips.append(strip)
	_sheets(strips)
	get_tree().quit(0)


func _check(shot: Dictionary) -> Image:
	var id := String(shot.get("id", ""))
	var view := SubViewport.new()
	view.size = Vector2i(roundi(_height * 16.0 / 9.0), _height)
	view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	add_child(view)
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.profile = _profile
	title.config_path = _config
	title.fade_in = 0.05
	title.startup_movies_force = 0
	title.shot_override = id
	view.add_child(title)
	for i in 1200:
		if title.is_armed():
			break
		await get_tree().process_frame
	for i in SETTLE_FRAMES:
		await get_tree().process_frame
	var images: Array[Image] = []
	for entry in TITLE_SHOTS.ASPECTS:
		var aspect: float = entry[1]
		view.size = Vector2i(roundi(_height * aspect), _height)
		for i in RESIZE_FRAMES:
			await get_tree().process_frame
		var image := view.get_texture().get_image()
		var shape := String(entry[0]).replace(":", "x")
		image.save_png(_out.path_join("%s_%s.png" % [id, shape]))
		images.append(image)
		var framing: Dictionary = title.backdrop.framing
		print("title_shot_check: %s %s kind=%s fits=%s fov=%.1f" % [id, entry[0], title.backdrop_kind(),
			framing.get("fits", false), float(framing.get("fov", 0.0))])
	view.queue_free()
	await get_tree().process_frame
	var strip := _strip(images)
	strip.save_png(_out.path_join("%s.png" % id))
	return strip


# The five shapes side by side at STRIP_HEIGHT, a thin gap between them.
func _strip(images: Array[Image]) -> Image:
	var gap := 6
	var width := 0
	for image in images:
		width += roundi(float(image.get_width()) * STRIP_HEIGHT / image.get_height()) + gap
	var strip := Image.create(width, STRIP_HEIGHT, false, Image.FORMAT_RGBA8)
	strip.fill(Color(0.3, 0.3, 0.3))
	var x := 0
	for image in images:
		var small := image.duplicate() as Image
		small.convert(Image.FORMAT_RGBA8)
		var w := roundi(float(image.get_width()) * STRIP_HEIGHT / image.get_height())
		small.resize(w, STRIP_HEIGHT, Image.INTERPOLATE_BILINEAR)
		strip.blit_rect(small, Rect2i(0, 0, w, STRIP_HEIGHT), Vector2i(x, 0))
		x += w + gap
	return strip


func _sheets(strips: Array[Image]) -> void:
	var n := 0
	for start in range(0, strips.size(), SHEET_ROWS):
		var rows := strips.slice(start, start + SHEET_ROWS)
		var width := 0
		for strip in rows:
			width = maxi(width, (strip as Image).get_width())
		var sheet := Image.create(width, rows.size() * (STRIP_HEIGHT + 6), false, Image.FORMAT_RGBA8)
		for i in rows.size():
			var strip: Image = rows[i]
			sheet.blit_rect(strip, Rect2i(Vector2i.ZERO, strip.get_size()), Vector2i(0, i * (STRIP_HEIGHT + 6)))
		n += 1
		sheet.save_png(_out.path_join("sheet_%d.png" % n))
