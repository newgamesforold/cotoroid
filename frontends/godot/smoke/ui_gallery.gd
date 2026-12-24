# SPDX-License-Identifier: GPL-3.0-or-later
#
# The interface gallery (specs/ui-design-language.md section 11): opens every screen against a
# stand-in world at each window size and Interface scale, saves a screenshot and reports what runs
# outside the window. Needs a renderer (one small window), not the game's content. Each screen is
# drawn in a SubViewport of the case's size, so a 4K case needs no 4K screen and the one window
# stays small. Each file in res://smoke/gallery/ is one or more views:
#
#   static func views() -> Array            # view names
#   static func open(view, host) -> Node    # adds the screen under `host`, returns what to free
#
# Run: godot --path frontends/godot res://smoke/ui_gallery.tscn -- --out=<dir> [--only=journal,store]
#      [--cases=1920x1080@100,1280x720@150]
# Prints `ui_gallery: <screen>/<view>@<w>x<h>/<scale> overflow=<n>` per shot, `ui_gallery: <control>
# at ...` for each control out of the window, then GALLERY_OK and quits 0 when nothing is out.
# Headless (`--headless`), it draws nothing and saves no shot but still checks the layout: the
# fit test (crates/cotoroid-godot/tests/ui_scaling.rs) runs it that way. Shots are named <screen>-<view>-<w>x<h>-<scale>.png.
extends Node

const UI := preload("res://scripts/ui_kit.gd")
const DIR := "res://smoke/gallery"

var _out := ""
var _only := ""
## [width, height, scale %]: the spec's reference sizes at 100%, the two extreme scales, and 32:9.
var _cases: Array = [
	[1280, 720, 100], [1920, 1080, 100], [2560, 1440, 100], [3840, 2160, 100], [2560, 1080, 100],
	[1920, 1200, 100], [5120, 1440, 100], [1280, 720, 150], [3840, 2160, 75]]
var _bad := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--only="):
			_only = arg.substr(7)
		elif arg.begins_with("--cases="):
			_cases = []
			for s in arg.substr(8).split(","):
				var at := s.split("@")
				var wh := at[0].split("x")
				_cases.append([wh[0].to_int(), wh[1].to_int(), at[1].to_int() if at.size() > 1 else 100])
	_run.call_deferred()


func _run() -> void:
	if not _headless():
		get_window().mode = Window.MODE_WINDOWED
		get_window().size = Vector2i(320, 180)
	var names := PackedStringArray()
	for f in DirAccess.get_files_at(DIR):
		if f.ends_with(".gd"):
			names.append(f.get_basename())
	names.sort()
	for screen in names:
		if _only != "" and not _only.split(",").has(screen):
			continue
		var script: GDScript = load("%s/%s.gd" % [DIR, screen])
		for view in script.views():
			for c in _cases:
				await _shot(script, screen, view, c)
	UI.set_player_scale(100)
	print("GALLERY_OK" if _bad == 0 else "ui_gallery: %d out of the window" % _bad)
	get_tree().quit(0 if _bad == 0 else 1)


func _shot(script: GDScript, screen: String, view: String, c: Array) -> void:
	UI.set_player_scale(float(c[2]))
	var vp := SubViewport.new()
	vp.size = Vector2i(int(c[0]), int(c[1]))
	vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	vp.transparent_bg = false
	add_child(vp)
	var host := Control.new()
	host.name = "Host"
	host.set_anchors_preset(Control.PRESET_FULL_RECT)
	vp.add_child(host)
	await _frames(3)
	var made: Node = script.open(view, host)
	# A screen that applies the saved settings as it opens (the title) is put back on the case's scale.
	UI.set_player_scale(float(c[2]))
	await _settle(made)
	var over := _overflow(vp, made)
	print("ui_gallery: %s/%s@%dx%d/%d overflow=%d" % [screen, view, c[0], c[1], c[2], over])
	_bad += over
	if _out != "" and not _headless():
		var path := "%s/%s-%s-%dx%d-%d.png" % [_out, screen, view, c[0], c[1], c[2]]
		vp.get_texture().get_image().save_png(path)
	if is_instance_valid(made):
		made.queue_free()
	vp.queue_free()
	await _frames(2)


func _headless() -> bool:
	return DisplayServer.get_name() == "headless"


func _frames(n: int) -> void:
	for _i in n:
		await get_tree().process_frame


## Waits until the screen's layout holds still: the visible controls' rects unchanged for
## SETTLE_STILL frames in a row, after at least SETTLE_MIN, and never more than SETTLE_MAX
## (a screen that keeps moving is measured where it is then, as the fixed 30-frame wait did).
const SETTLE_MIN := 4
const SETTLE_STILL := 4
const SETTLE_MAX := 30


func _settle(made: Node) -> void:
	var last := ""
	var still := 0
	for i in SETTLE_MAX:
		await get_tree().process_frame
		var now := _layout(made)
		still = still + 1 if now == last else 0
		last = now
		if i + 1 >= SETTLE_MIN and still >= SETTLE_STILL:
			return


func _layout(root: Node) -> String:
	if not is_instance_valid(root):
		return ""
	var parts := PackedStringArray()
	for node in root.find_children("*", "Control", true, false):
		var c := node as Control
		if c.is_visible_in_tree():
			parts.append(str(c.get_global_rect()))
	return ",".join(parts)


# Visible controls that reach past the window. Text inside a scroll is not out: it is reachable.
func _overflow(vp: SubViewport, root: Node) -> int:
	var window := Rect2(Vector2.ZERO, Vector2(vp.size)).grow(1.0)
	var count := 0
	for node in root.find_children("*", "Control", true, false):
		var c := node as Control
		if not c.is_visible_in_tree() or _clipped(c, root):
			continue
		var r := c.get_global_rect()
		if r.size.x > 0.0 and r.size.y > 0.0 and not window.encloses(r):
			print("ui_gallery: %s at %s" % [str(root.get_path_to(c)), r])
			count += 1
	return count


func _clipped(c: Control, root: Node) -> bool:
	var p := c.get_parent()
	while p != null and p != root.get_parent():
		if p is ScrollContainer:
			return true
		p = p.get_parent()
	return false
