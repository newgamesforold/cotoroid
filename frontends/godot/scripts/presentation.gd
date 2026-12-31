# SPDX-License-Identifier: GPL-3.0-or-later
#
# Draws the core's presentation state (protocol v10, ADR-0029): the global
# screen fade, as a full-screen rectangle whose colour and opacity the core
# computed for the current tick, and the camera orders scripts give
# (SetCameraFacing). Presentation only: nothing here times a fade or decides
# anything; the numbers come from the snapshot through CotoroidWorld.
#
# F6 toggles drawing the fade (a debugging aid: a fade out that content
# never fades back in, for instance because a screen it waits for is not
# built yet, would otherwise hide the scene for good).
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const SCREEN_SHAKE := preload("res://scripts/screen_shake.gd")
const VIDEO_LOOK := preload("res://scripts/video_look.gd")
const BARK_BUBBLE := preload("res://scripts/bark_bubble.gd")
const TUTORIAL_WINDOW := preload("res://scripts/tutorial_window.gd")

## The fade lies over the HUD (layers 3 to 5) and under the panels (8 and up); what is told in words
## (bark_bubble.gd, the "Paused" chip) is on the layer above it.
const FADE_LAYER := 6
const WORDS_LAYER := 7

# A CotoroidWorld (untyped so that smoke tests can pass a stand-in).
var world
var draw_fade := true
var _fade_layer: CanvasLayer
var _rect: ColorRect
var _camera_serial := 0
# The yaw of the last camera order, or null before one has been given.
var camera_yaw = null
# The script cues the core sends and nothing used to draw (effects-gaps audit A1-A4): rumble
# patterns as camera shake, a video effect as a screen look, barks, tutorial windows; and the
# message boxes and datapads of KotOR II's scripts, which pop up as the tutorial windows do.
var shake := SCREEN_SHAKE.new()
var look: ColorRect
var bark_bubble: CanvasLayer
var tutorial_window: CanvasLayer


func setup(w) -> void:
	world = w
	# Below the HUD and the panels: the video look is the scene's. The fade has a layer of its own.
	layer = 0
	# The video look reads the scene and goes first, so the fade covers it.
	look = VIDEO_LOOK.new()
	add_child(look)
	_rect = ColorRect.new()
	_rect.name = "Fade"
	_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_rect.set_anchors_preset(Control.PRESET_FULL_RECT)
	_rect.color = Color(0, 0, 0, 0)
	_rect.visible = false
	_fade_layer = CanvasLayer.new()
	_fade_layer.name = "FadeLayer"
	_fade_layer.layer = FADE_LAYER
	_fade_layer.add_child(_rect)
	add_child(_fade_layer)
	bark_bubble = BARK_BUBBLE.new()
	bark_bubble.setup(w)
	add_child(bark_bubble)
	tutorial_window = TUTORIAL_WINDOW.new()
	tutorial_window.setup(w)
	add_child(tutorial_window)
	if w != null and w.has_signal("step_events"):
		w.step_events.connect(_on_step_events, CONNECT_DEFERRED)


# Called every frame by the module scene: updates the overlay from the core's
# snapshot and reports a new camera order (the yaw to turn the camera to),
# or null. `page_open`: a menu or a panel covers the world. The HUD is hidden then, and some pages
# lie below it, so the fade goes behind them.
func update(page_open := false):
	if world == null:
		return null
	_fade_layer.layer = 0 if page_open else FADE_LAYER
	_update_look()
	var c: Color = world.fade_color()
	_rect.color = c
	_rect.visible = draw_fade and c.a > 0.0
	var serial: int = world.camera_order_serial()
	if serial != _camera_serial:
		_camera_serial = serial
		# A module without an order starts again from 0: nothing to apply.
		if serial > 0:
			camera_yaw = world.camera_order_yaw()
			return camera_yaw
	return null


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.DEBUG_PRESENTATION):
		draw_fade = not draw_fade


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed)


# Reads the Rumble, TutorialWindow, MessageBox, Datapad and Bark presentation changes among `events`
# (decoded CoreEvents), in order.
func ingest(events: Array) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		if kind == "ModuleChanged":
			bark_bubble.clear()
			continue
		if kind != "Presentation" or not event[kind] is Dictionary:
			continue
		var change: Variant = event[kind].get("change")
		if not change is Dictionary or change.is_empty():
			continue
		var variant: String = change.keys()[0]
		var p: Variant = change[variant]
		if not p is Dictionary:
			continue
		match variant:
			"Rumble":
				var pattern := int(p.get("pattern", -1))
				if bool(p.get("start", false)):
					shake.play(pattern, world.table_row("rumble", pattern) if world != null else {})
				else:
					shake.stop(pattern)
			"TutorialWindow":
				tutorial_window.show_window(int(p.get("window", -1)))
			"MessageBox":
				tutorial_window.show_message(int(p.get("strref", -1)), str(p.get("icon", "")))
			"Datapad":
				var text: Variant = p.get("text")
				var refs: Dictionary = text if text is Dictionary else {}
				tutorial_window.show_datapad(int(p.get("item", -1)), _ref(refs.get("name_ref")), _ref(refs.get("description_ref")))
			"Bark":
				var id: Variant = p.get("entity", {})
				var slot := -1
				if id is Dictionary and world != null:
					slot = int(world.entity_index_for_id(int(id.get("index", -1)), int(id.get("generation", -1))))
				bark_bubble.bark(slot, int(p.get("strref", -1)))


# A talk-table reference of an event, -1 for none.
func _ref(value: Variant) -> int:
	return -1 if value == null else int(value)


# Shakes `cam` for this frame: its render offset (h_offset/v_offset), never its transform (see
# screen_shake.gd). Call it once a frame after the camera has been placed.
func apply_shake(cam: Camera3D, delta: float) -> void:
	var offset := shake.step(delta)
	cam.h_offset = offset.x
	cam.v_offset = offset.y


# The video effect now wanted: the conversation entry's, else the script's, else none (-1).
func wanted_video_effect() -> int:
	if world == null:
		return -1
	var content := int(world.content_video_effect())
	return content if content >= 0 else int(world.script_video_effect())


func _update_look() -> void:
	var wanted := wanted_video_effect()
	if wanted != look.effect:
		look.set_effect(wanted, world.table_row("videoeffects", wanted) if wanted >= 0 else {})
