# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the script cues the core sends and nothing used to draw (effects-gaps audit
# package A, scripts/presentation.gd with screen_shake.gd, video_look.gd, bark_bubble.gd and
# tutorial_window.gd). A stand-in world with hand-built rows (no game content) stands in for
# CotoroidWorld. It checks:
#   rumble        a pattern moves the whole picture, near and far alike, by the camera's lens (never
#                 its transform), ends after its last keyframe with the camera's own lens back, a stop
#                 ends it early, an unknown pattern is counted, a looping pattern runs until stopped;
#   video effect  effect 0 is drawn (it is a real effect), -1 is none, the conversation's wins over
#                 the script's and the look is gone with the conversation, an unknown row is counted;
#   bark          the string shows as a panel with the speaker's name, goes after its time, the cap
#                 replaces the oldest, a string with no text is counted;
#   tutorial      the window opens, holds the core's clock and releases it on dismissal, queues a
#                 second, a window with no text is counted;
#   message box   the same window with the string's text and the picture the script names, no title;
#   datapad       the same window with the item's description, without its name.
# Prints SCRIPT_CUES_OK.
extends Node

const PRESENTATION := preload("res://scripts/presentation.gd")
const SHAKE := preload("res://scripts/screen_shake.gd")
const LOOK := preload("res://scripts/video_look.gd")

var _failures := 0


class StubWorld extends Node:
	signal step_events(events_json: String)
	var tables := {}
	var texts := {}
	var names := {0: "Speaker Zero", 1: "tar05_usepoint"}
	var tags := {1: "tar05_usepoint"}
	var windows := {}
	var messages := {}
	var datapads := {}
	var asked: Array = []
	var talk_kind := ""
	var talk_node := -1
	var talk_text := ""
	var content_effect := -1
	var script_effect := -1
	var held := false
	var hold_calls: Array = []

	func table_row(table: String, row: int) -> Dictionary:
		return tables.get(table, {}).get(row, {})

	func strref_text(strref: int) -> String:
		return texts.get(strref, "")

	var voices := {}

	func bark_voice(strref: int) -> Dictionary:
		return voices.get(strref, {"resref": "", "seconds": 0.0})

	func entity_name(i: int) -> String:
		return names.get(i, "")

	func entity_tag(i: int) -> String:
		return tags.get(i, "")

	func entity_index_for_id(index: int, _generation: int) -> int:
		return index

	func tutorial_window(window: int) -> Dictionary:
		return windows.get(window, {"ok": false})

	func message_box(strref: int, icon: String) -> Dictionary:
		asked.append([strref, icon])
		return messages.get(strref, {"ok": false})

	func datapad(item: int, name_ref: int, description_ref: int) -> Dictionary:
		asked.append([item, name_ref, description_ref])
		return datapads.get(item, {"ok": false})

	func inventory_open() -> bool:
		return held

	func set_inventory_open(open: bool) -> void:
		held = open
		hold_calls.append(open)

	func input_release_all() -> void:
		pass

	func dialogue_kind() -> String:
		return talk_kind

	func dialogue_node() -> int:
		return talk_node

	func dialogue_entry_text() -> String:
		return talk_text

	func dialogue_speaker_index() -> int:
		return 0

	func content_video_effect() -> int:
		return content_effect

	func script_video_effect() -> int:
		return script_effect

	func fade_color() -> Color:
		return Color(0, 0, 0, 0)

	func camera_order_serial() -> int:
		return 0

	func camera_order_yaw() -> float:
		return 0.0


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		print("SCRIPT_CUES_FAIL: ", what)


# The parts of the window in front; one it replaced stays in the tree until the frame ends.
func _window_part(window: CanvasLayer, part: String, type: String) -> Node:
	for node in window.find_children(part, type, true, false):
		if not node.is_queued_for_deletion() and not _going(node, window):
			return node
	return null


func _going(node: Node, top: Node) -> bool:
	while node != null and node != top:
		if node.is_queued_for_deletion():
			return true
		node = node.get_parent()
	return false


func _window_title(window: CanvasLayer) -> String:
	var title := _window_part(window, "Title*", "Label") as Label
	return title.text if title != null else ""


func _window_picture(window: CanvasLayer) -> TextureRect:
	return _window_part(window, "Picture*", "TextureRect") as TextureRect


func _window_text(window: CanvasLayer) -> String:
	var pages := _window_part(window, "Pages*", "ScrollContainer")
	var text := ""
	if pages != null:
		for label in pages.find_children("*", "Label", true, false):
			text += (label as Label).text + "|"
	return text


func _event(change: Dictionary) -> Dictionary:
	return {"Presentation": {"tick": 1, "change": change}}


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	var world := StubWorld.new()
	add_child(world)
	# Synthetic rows in the shape of rumble.2da / videoeffects.2da (strings, `****` cells left out).
	world.tables["rumble"] = {
		3: {"label": "ShortBoth", "looping": "0", "lsamples": "2", "rsamples": "2", "lmagnitude1": "1", "ltime1": "0", "rmagnitude1": "1", "rtime1": "0", "lmagnitude2": "0", "ltime2": "1", "rmagnitude2": "0", "rtime2": "1"},
		4: {"label": "LoopRight", "looping": "1", "lsamples": "0", "rsamples": "2", "rmagnitude1": "0.5", "rtime1": "0", "rmagnitude2": "0.5", "rtime2": "1"},
		5: {"label": "Empty", "looping": "0", "lsamples": "0", "rsamples": "0"},
	}
	world.tables["videoeffects"] = {
		0: {"label": "SEC", "enablesaturation": "1", "saturation": "0.15", "modulationred": "1", "modulationgreen": "1.4", "modulationblue": "2", "enablescannoise": "1"},
		2: {"label": "RED", "enablesaturation": "1", "saturation": "0.2", "modulationred": "2.4", "modulationgreen": "0.4", "modulationblue": "0.4", "enablescannoise": "0"},
	}
	world.texts = {77: "A line of bark text.", 78: "Another."}
	world.windows = {2: {"ok": true, "row": 42, "pages": PackedStringArray(["First page: <ActionUp>.", "Second page."]), "icon": ""}, 0: {"ok": true, "row": 9, "pages": PackedStringArray(["Race."]), "icon": ""}}
	var presentation := PRESENTATION.new()
	presentation.setup(world)
	add_child(presentation)
	var camera := Camera3D.new()
	camera.position = Vector3(1.0, 2.0, 3.0)
	camera.rotation = Vector3(0.1, 0.2, 0.0)
	add_child(camera)
	var home := camera.transform
	# A face and a wall behind it, off the middle, and where they are in the still picture.
	var face := camera.to_global(Vector3(0.2, 0.1, -1.5))
	var wall := camera.to_global(Vector3(-4.0, 2.0, -20.0))
	var face_home := camera.unproject_position(face)
	var wall_home := camera.unproject_position(wall)
	# In pixels: the furthest a shake may take the picture.
	var most := SHAKE.AMPLITUDE * get_viewport().get_visible_rect().size.y * 0.5 / tan(deg_to_rad(camera.fov) * 0.5)

	# ---- screen_shake.gd, the pure parts ----
	var row: Dictionary = world.tables["rumble"][3]
	var l: Array = SHAKE.keyframes(row, "l")
	_check(l == [[0.0, 1.0], [1.0, 0.0]], "keyframes read in time order")
	_check(is_equal_approx(SHAKE.level_at(l, 0.5), 0.5), "linear between keyframes")
	_check(SHAKE.level_at(l, 2.0) == 0.0, "zero after the last keyframe")
	_check(SHAKE.parse(row)["length"] == 1.0, "length is the last keyframe time")
	_check(SHAKE.keyframes({"lsamples": "99"}, "l").is_empty(), "samples without cells are skipped, never invented")

	# ---- rumble through the event path ----
	presentation.ingest([_event({"Rumble": {"pattern": 3, "start": true}})])
	_check(presentation.shake.active_count() == 1, "rumble starts")
	var moved := false
	var t := 0.0
	while t < 0.9:
		presentation.apply_shake(camera, 1.0 / 60.0)
		t += 1.0 / 60.0
		var face_by := camera.unproject_position(face) - face_home
		var wall_by := camera.unproject_position(wall) - wall_home
		moved = moved or wall_by.length() > most * 0.1
		_check(face_by.distance_to(wall_by) < 0.02, "the wall moves as far as the face: %s and %s" % [wall_by, face_by])
		_check(maxf(absf(wall_by.x), absf(wall_by.y)) <= most + 0.02, "the shake stays toned down: %s" % wall_by)
		_check(camera.transform == home, "the camera's transform is never touched")
	_check(moved, "the picture moved while the pattern ran")
	for i in 20:
		presentation.apply_shake(camera, 1.0 / 60.0)
	_check(presentation.shake.active_count() == 0, "the pattern ended after its last keyframe")
	_check(camera.projection == Camera3D.PROJECTION_PERSPECTIVE and camera.unproject_position(wall) == wall_home, "the camera's own lens is back after it")
	presentation.ingest([_event({"Rumble": {"pattern": 4, "start": true}})])
	for i in 600:
		presentation.apply_shake(camera, 1.0 / 60.0)
	_check(presentation.shake.active_count() == 1, "a looping pattern runs until stopped")
	presentation.ingest([_event({"Rumble": {"pattern": 4, "start": false}})])
	presentation.apply_shake(camera, 1.0 / 60.0)
	_check(presentation.shake.active_count() == 0 and camera.unproject_position(wall) == wall_home, "a stop ends it at once")
	presentation.ingest([_event({"Rumble": {"pattern": 99, "start": true}}), _event({"Rumble": {"pattern": 5, "start": true}})])
	_check(presentation.shake.counts["unknown"] == 1 and presentation.shake.counts["empty"] == 1, "an unknown row and an empty row are counted")
	# A pattern that is stopped before it is started again is not an error.
	presentation.ingest([_event({"Rumble": {"pattern": 7, "start": false}})])
	_check(presentation.shake.counts["stopped"] == 1 or presentation.shake.active_count() == 0, "a stray stop is harmless")

	# ---- video effect ----
	presentation.update()
	_check(not presentation.look.visible and presentation.look.effect == -1, "no effect: nothing drawn")
	world.script_effect = 0
	presentation.update()
	_check(presentation.look.visible and presentation.look.effect == 0, "effect 0 is a real effect and is drawn")
	var look := LOOK.look_of(world.tables["videoeffects"][0])
	_check(look["use_colour"] and look["scan"] and is_equal_approx(look["saturation"], 0.15) and look["modulation"] == Vector3(1.0, 1.4, 2.0), "row 0 is read from its columns")
	world.content_effect = 2
	presentation.update()
	_check(presentation.look.effect == 2, "the conversation's effect wins over the script's")
	_check(not LOOK.look_of(world.tables["videoeffects"][2])["scan"], "a row without scan noise draws none")
	world.content_effect = -1
	presentation.update()
	_check(presentation.look.effect == 0, "the script's effect is back when the conversation's is gone")
	world.script_effect = -1
	presentation.update()
	_check(not presentation.look.visible and presentation.look.effect == -1, "disabled: nothing drawn")
	world.content_effect = 9
	presentation.update()
	_check(presentation.look.counts["unknown"] == 1 and not presentation.look.visible, "an unknown row is counted and draws nothing")
	world.content_effect = -1
	presentation.update()

	# ---- barks ----
	presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 77}})])
	var bubble: CanvasLayer = presentation.bark_bubble
	_check(bubble.line_count() == 1, "a bark shows a panel")
	var speaker := bubble.find_child("Speaker", true, false) as Label
	var line := bubble.find_child("Line", true, false) as Label
	_check(speaker != null and speaker.text.to_lower() == "speaker zero", "the panel names the speaker")
	_check(line != null and line.text == "A line of bark text.", "the panel shows the talk-table text")
	presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 12345}})])
	_check(bubble.counts["no_text"] == 1 and bubble.line_count() == 1, "a string with no text is counted, not shown")
	for i in 3:
		presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 78}})])
	_check(bubble.line_count() == 1 and bubble.counts["replaced"] >= 1, "a new bark replaces the one showing (singleton), counted")
	bubble._process(20.0)
	_check(bubble.line_count() == 0, "a bark goes after its time")
	# An object with no name of its own (the use point at a blocked sewer hatch): the line alone, not
	# its tag over it.
	presentation.ingest([_event({"Bark": {"entity": {"index": 1, "generation": 0}, "strref": 77}})])
	_check(bubble.line_count() == 1 and bubble.find_child("Speaker", true, false) == null, "a speaker with only a tag shows no name")
	bubble._process(20.0)
	# The stack stands right of the party frames while they show, never under them.
	var frames_layer := CanvasLayer.new()
	add_child(frames_layer)
	var frames := Control.new()
	frames.position = Vector2(10.0, 10.0)
	frames.size = Vector2(300.0, 200.0)
	frames.add_to_group(bubble.PARTY_FRAMES_GROUP)
	frames_layer.add_child(frames)
	bubble._process(0.0)
	var stack: Control = bubble.get_child(0)
	_check(stack.offset_left >= 310.0, "barks stand right of the party frames")
	frames.visible = false
	bubble._process(0.0)
	_check(stack.offset_left == 0.0, "with the frames hidden, barks go back to the edge")
	frames_layer.free()
	_check(is_equal_approx(bubble.seconds_for("x"), 1.11) and is_equal_approx(bubble.seconds_for("x".repeat(100)), 12.0), "strlen * 0.11 + 1.0 s")
	# Voice-over: the sound is asked of the world, played through the module's callable, and
	# holds the bubble when longer than the text.
	world.voices = {77: {"resref": "vo_test", "seconds": 40.0}}
	var played: Array = []
	bubble.play_voice = func(resref: String, slot: int) -> bool:
		played.append([resref, slot])
		return true
	var stopped := [0]
	bubble.stop_voice = func() -> void: stopped[0] += 1
	presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 77}})])
	_check(played == [["vo_test", 0]] and stopped[0] == 1 and bubble.counts["voiced"] == 1, "a bark with a sound plays it and cuts the last one")
	bubble._process(20.0)
	_check(bubble.line_count() == 1, "a 40 s voice-over holds the bubble past the text time")
	bubble._process(21.0)
	_check(bubble.line_count() == 0, "the bubble goes when the voice-over ends")
	world.voices = {}
	played.clear()
	presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 77}})])
	_check(played.is_empty() and bubble.counts["voiced"] == 1, "an empty resref plays nothing")
	bubble._process(20.0)
	bubble.play_voice = Callable()
	bubble.stop_voice = Callable()
	# The 6 m rule and the VO hold.
	var far := [0.0]
	bubble.distance_to_leader = func(_slot: int) -> float: return far[0]
	presentation.ingest([_event({"Bark": {"entity": {"index": 0, "generation": 0}, "strref": 77}})])
	bubble._process(0.1)
	_check(bubble.line_count() == 1, "a speaker in range keeps the bubble")
	far[0] = 5.9
	bubble._process(0.1)
	_check(bubble.line_count() == 1, "5.9 m keeps it")
	far[0] = 6.0
	bubble._process(0.1)
	_check(bubble.line_count() == 0 and bubble.counts["out_of_range"] == 1, "6 m dismisses it")
	far[0] = 0.0
	bubble.bark(0, 77, 30.0)
	bubble._process(20.0)
	_check(bubble.line_count() == 1, "a longer voice-over holds the bubble")
	bubble._process(11.0)
	_check(bubble.line_count() == 0, "and it goes when the voice-over ends")

	# ---- one-line conversations (DialogueKind Bark) show in the same bubble ----
	far[0] = 0.0
	var line_text := func() -> String:
		var label := bubble.find_child("Line", true, false) as Label
		return label.text if label != null else ""
	world.talk_kind = "bark"
	world.talk_node = 5
	world.talk_text = "The ship cannot fly."
	bubble._process(0.0)
	_check(bubble.line_count() == 1 and line_text.call() == "The ship cannot fly.", "a one-line conversation shows its line")
	speaker = bubble.find_child("Speaker", true, false) as Label
	_check(speaker != null and speaker.text.to_lower() == "speaker zero", "its speaker is named")
	far[0] = 50.0
	bubble._process(60.0)
	_check(bubble.line_count() == 1 and bubble.counts["talk"] == 1, "the line stays, shown once, while the conversation runs")
	world.talk_node = 6
	world.talk_text = ""
	bubble._process(0.1)
	_check(line_text.call() == "The ship cannot fly.", "an entry with no words leaves the line up")
	far[0] = 0.0
	world.talk_kind = ""
	bubble._process(0.1)
	_check(bubble.line_count() == 0, "the line goes with the conversation once its reading time is over")
	world.talk_kind = "bark"
	world.talk_node = 7
	world.talk_text = "The ship cannot fly."
	bubble._process(0.1)
	world.talk_kind = ""
	bubble._process(1.0)
	_check(bubble.line_count() == 1, "a short one stays up for its reading time")
	world.talk_kind = "cinematic"
	bubble._process(0.0)
	_check(bubble.line_count() == 0 and bubble.counts["talk"] == 2, "a conversation with a screen takes the line down and shows none here")
	world.talk_kind = "bark"
	world.talk_node = 8
	bubble._process(0.0)
	world.talk_kind = ""
	presentation.ingest([{"ModuleChanged": {"module": "next"}}])
	_check(bubble.line_count() == 0, "a module change takes the line down")

	# ---- tutorial windows ----
	var tutorial: CanvasLayer = presentation.tutorial_window
	presentation.ingest([_event({"TutorialWindow": {"window": 2}}), _event({"TutorialWindow": {"window": 0}}), _event({"TutorialWindow": {"window": 1}})])
	_check(tutorial.is_open() and world.held, "a tutorial window opens and holds the clock")
	_check(tutorial.counts["no_text"] == 1, "a window with no text is counted")
	var labels := tutorial.find_children("*", "Label", true, false)
	var shown := ""
	for label in labels:
		shown += (label as Label).text + "|"
	_check(shown.contains("First page: W.") and shown.contains("Second page."), "all the pages show")
	tutorial.dismiss()
	_check(tutorial.is_open() and world.held, "the second window opens after the first")
	tutorial.dismiss()
	_check(not tutorial.is_open() and not world.held and world.hold_calls == [true, false], "the clock is released once, after the last")
	world.held = true
	presentation.ingest([_event({"TutorialWindow": {"window": 0}})])
	tutorial.dismiss()
	_check(world.held, "a hold that was not ours is left alone")

	# ---- message boxes and datapads, in the same window ----
	world.held = false
	world.hold_calls.clear()
	var plate := ImageTexture.create_from_image(Image.create(4, 4, false, Image.FORMAT_RGBA8))
	tutorial._pictures["stand-in/plate"] = plate
	world.messages = {
		50: {"ok": true, "title": "", "pages": PackedStringArray(["A message."]), "icon": "stand-in/plate"},
		51: {"ok": true, "title": "", "pages": PackedStringArray(["A plain message."]), "icon": ""},
	}
	world.datapads = {6: {"ok": true, "title": "", "pages": PackedStringArray(["What it says."]), "icon": ""}}
	var no_text: int = tutorial.counts["no_text"]
	presentation.ingest([
		_event({"MessageBox": {"strref": 50, "icon": "plate"}}),
		_event({"Datapad": {"item": 6, "text": {"name_ref": 60, "description_ref": null}}}),
		_event({"MessageBox": {"strref": 51, "icon": ""}}),
		_event({"MessageBox": {"strref": 99, "icon": ""}}),
	])
	_check(world.asked == [[50, "plate"], [6, 60, -1], [51, ""], [99, ""]], "each names its text and picture (%s)" % [world.asked])
	_check(tutorial.counts["no_text"] == no_text + 1, "a message with no text is counted")
	_check(tutorial.is_open() and world.held, "a message box holds the clock")
	_check(_window_title(tutorial) == "" and _window_text(tutorial).contains("A message."), "a message box shows its text without a title")
	var image := _window_picture(tutorial)
	_check(image != null and image.texture == plate, "a message box shows the picture the script names")
	_check(image != null and image.get_index() < _window_part(tutorial, "Pages*", "ScrollContainer").get_index(), "the picture stands over the text")
	tutorial.dismiss()
	_check(_window_title(tutorial) == "" and _window_text(tutorial).contains("What it says."), "a datapad shows its text without a title")
	_check(_window_picture(tutorial) == null, "a datapad shows no picture")
	tutorial.dismiss()
	_check(_window_text(tutorial).contains("A plain message.") and _window_picture(tutorial) == null, "a message without a picture shows its text alone")
	tutorial.dismiss()
	_check(not tutorial.is_open() and world.hold_calls == [true, false], "the clock runs on after the last")
	# Every event shows one: the core decides how often.
	presentation.ingest([_event({"MessageBox": {"strref": 51, "icon": ""}})])
	_check(tutorial.is_open(), "the same message shows again")
	tutorial.dismiss()

	if _failures == 0:
		print("SCRIPT_CUES_OK")
	get_tree().quit(0 if _failures == 0 else 1)
