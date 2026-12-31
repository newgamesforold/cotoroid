# SPDX-License-Identifier: GPL-3.0-or-later
#
# The frames around the party selection screen opening ("black screen in
# between main game and party selection screen"). Loads scenes/module.tscn on the synthetic module
# whose load script opens the screen (user args: --content --cache
# --module, --hold-clock=1) and looks at every frame from the module's first to the Confirm
# press. A frame must show the world or the screen, never an empty one:
#   * the frame the core opens the screen is the frame the panel shows (no frame between);
#   * the first frame the panel shows already lists every companion's card (the shell is not
#     built over several frames) and builds no 3D model: the models follow on later frames, one
#     a frame, with the shell on screen, so a slow model build never holds the picture;
#   * no loading cover or fade covers the world while the panel is not up.
# A windowed run (not --headless) also reads each picture back: from the frame the core opens the
# screen on, no frame is black (mean luminance under 0.02).
# One `party_frames: name=value` line per observation; the Rust test reads them:
#   frames              frames looked at
#   open_frame          the first frame in which the core reported the screen open
#   panel_frame         the first frame in which the panel was shown
#   gap_frames          panel_frame - open_frame (0)
#   empty_frames        frames in which the panel was shown with no card (0)
#   covered_frames      frames in which a cover or a fade hid the world and the panel was not up (0)
#   black_frames        windowed only: frames under the luminance threshold (0), else `n/a`
#   rows                the cards of the panel
#   models_first_frame  cards with a model in the first frame the panel was shown (0)
#   queued_first_frame  cards whose model waits in the queue in that frame (all of them)
#   queue_drained_after frames the panel was up before the queue was empty (headless one a frame: rows + 1
#                       at most; windowed the models' files are read on worker threads first)
#   models_per_frame_max  the most models any one frame added (1)
#   closed              Confirm closed the screen
#   fade_over_hud       in play, a scene's fade lies over every part of the HUD and under what is told in words
#   fade_under_pages    with a page open it lies under the page
extends Node

const BLACK_LUMA := 0.02

var _main: Node3D
var _world: CotoroidWorld
var _last: Node


## Emits `after_all` at the end of every frame's _process (the last priority): what a frame shows.
class Last:
	extends Node
	signal after_all

	func _init() -> void:
		process_priority = 100000

	func _process(_delta: float) -> void:
		after_all.emit()


func _ready() -> void:
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_last = Last.new()
	add_child(_last)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("party_frames: %s=%s" % [name, value])


func _models(panel) -> int:
	var n := 0
	for card in panel.get("_boxes"):
		if card.has_model():
			n += 1
	return n


func _luma() -> float:
	var img := get_viewport().get_texture().get_image()
	img.resize(32, 18, Image.INTERPOLATE_NEAREST)
	var sum := 0.0
	for y in 18:
		for x in 32:
			var c := img.get_pixel(x, y)
			sum += c.r * 0.3 + c.g * 0.59 + c.b * 0.11
	return sum / 576.0


func _button(node: Node, text: String) -> Button:
	if node is Button and node.text == text:
		return node
	for child in node.get_children():
		var found := _button(child, text)
		if found != null:
			return found
	return null


func _run() -> void:
	var windowed := DisplayServer.get_name() != "headless"
	_world = _main.get_node("World")
	var panel = _main.get("_party")
	var frames := 0
	var open_frame := -1
	var panel_frame := -1
	var empty := 0
	var covered := 0
	var black := 0
	var black_frames_list: Array = []
	var models_first := -1
	var queued_first := -1
	var drained_after := -1
	var models_max_step := 0
	var models_before := 0
	var up_frames := 0
	# The frames are looked at as they stand once the scene has run its _process of the frame.
	while frames < 3000 and up_frames < 60:
		await _last.after_all
		if windowed:
			await RenderingServer.frame_post_draw
		frames += 1
		if not _main.get("loaded"):
			continue
		var open: bool = _world.party_screen_open()
		var shown: bool = panel.panel_visible()
		if open and open_frame < 0:
			open_frame = frames
		if shown and panel_frame < 0:
			panel_frame = frames
			models_first = _models(panel)
			queued_first = panel.get("_model_queue").size()
		if shown and panel.get("_boxes").is_empty():
			empty += 1
		var cover = _main.get("_loading_cover")
		if (cover != null or _world.fade_color().a >= 1.0) and not shown:
			covered += 1
		# From the frame the core opens the screen (the engine's very first frame draws nothing yet).
		if windowed and open_frame >= 0 and _luma() < BLACK_LUMA:
			black += 1
			black_frames_list.append(frames)
		if shown:
			up_frames += 1
			if drained_after < 0 and panel.get("_model_queue").is_empty():
				drained_after = up_frames
			var now := _models(panel)
			models_max_step = maxi(models_max_step, now - models_before)
			models_before = now
	_say("frames", frames)
	_say("open_frame", open_frame)
	_say("panel_frame", panel_frame)
	_say("gap_frames", panel_frame - open_frame if open_frame >= 0 and panel_frame >= 0 else "none")
	_say("empty_frames", empty)
	_say("covered_frames", covered)
	_say("black_frames", black if windowed else "n/a")
	_say("black_frame_numbers", black_frames_list)
	_say("rows", panel.get("_boxes").size())
	_say("models_first_frame", models_first)
	_say("queued_first_frame", queued_first)
	_say("queue_drained_after", drained_after)
	_say("models_per_frame_max", models_max_step)
	var confirm := _button(panel, "Confirm")
	if confirm == null:
		printerr("party_screen_frames: no Confirm button")
		get_tree().quit(4)
		return
	confirm.emit_signal("pressed")
	for i in 5:
		await _last.after_all
	var cover: Rect2 = load("res://scripts/party_panel.gd").Card.cover_region(Vector2(64, 64), Vector2(100, 160))
	var wide: Rect2 = load("res://scripts/party_panel.gd").Card.cover_region(Vector2(64, 64), Vector2(160, 100))
	_say("cover_tall", cover)
	_say("cover_aspect_kept", absf(cover.size.x / cover.size.y - 100.0 / 160.0) < 0.001 and absf(wide.size.x / wide.size.y - 1.6) < 0.001 and cover.position.x > 0.0 and cover.position.y == 0.0)
	_say("fill_usec", panel.get("fill_usec"))
	_say("model_usec", panel.get("model_usec"))
	_say("closed", (not panel.panel_visible()) and not _world.party_screen_open())
	var fade: CanvasLayer = _main.find_child("FadeLayer", true, false)
	var hud := [_main.get_node("HUD"), _main.get("_combat_hud"), _main.get("_mini_map")]
	hud += [_main.get("_hp_bars").get("_layer"), _main.get("_combat_markers").get("_layer"), _main.get("_traps").get("_layer"), _main.get("_control").get("_layer")]
	var words := [_main.get("_paused_layer"), _main.get("_presentation").bark_bubble]
	var over := func(l: CanvasLayer) -> bool: return l.layer < fade.layer
	var under := func(l: CanvasLayer) -> bool: return l.layer > fade.layer
	_say("fade_over_hud", hud.all(over) and words.all(under))
	_main.get("_inventory").toggle_inventory()
	for i in 3:
		await _last.after_all
	_say("fade_under_pages", _main.get("_inventory").inventory_visible() and under.call(_main.get("_inventory")) and _main.get("_paused_layer").layer < _main.get("_inventory").layer)
	get_tree().quit(0)
