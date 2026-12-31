# SPDX-License-Identifier: GPL-3.0-or-later
#
# The line a script has a creature bark (BarkString, protocol Presentation `Bark { entity, strref }`;
# effects-gaps ADR-0029 amendment 6). Presentation only: the core sent who and which
# string and waits on nothing.
#
# It is a panel in the HUD, top left beside the party frames (combat_hud.gd; never under them,
# where the line could not be read), with the speaker's name over the text from the talk table,
# the way both reference engines draw it (reone `barkbubble`, KotOR.js `InGameBark`), not text over
# the creature's head. Which of the two the original does is an owner question.
# Built with the UI kit. The bubble is a singleton (a new bark replaces the one
# showing, counted), held for strlen * 0.11 + 1.0 s (longer when a voice-over line is longer), and
# dismissed once the speaker is 6 m or more from the leader (the distance comes from the frontend's
# own node positions through `distance_to_leader`; the core is not asked). A bark whose string the
# talk table has no text for shows nothing and is counted and warned about. Clicks pass through.
# The speaker is the object's name (a creature's, a placeable's LocName); an object with none, such
# as a use point barking about a blocked hatch, shows the line alone, never its tag.
#
# Voice-over: the protocol's Bark carries no sound resref, so the frontend asks the talk table
# (`world.bark_voice(strref)`: the string's sound and its WAV length) and plays it through the
# module's voice path (`play_voice`); the bubble is held for the longer of the text time and the
# length. A new bark cuts the previous voice-over.
#
# One-line conversations (DialogueKind `Bark`, ADR-0018: a console's message, a companion's
# remark) show here too, as they have no conversation screen (ADR-0029 amendment 22). The bubble
# follows the conversation the world reports, so a loaded save shows the line it was made in. The
# line stays while the core runs the conversation, however far away the speaker is, and afterwards
# for what is left of its reading time. Their voice and mouth are audio_frontend.gd's and
# mouth_sync.gd's, from the conversation's own events.
#
# PROVISIONAL: the placement. Tokens such as <FullName> in the text are shown as they are.
extends CanvasLayer

const UI := preload("res://scripts/ui_kit.gd")

## Under the panels (journal 9), over the HUD (mini map 5, combat bar 4) and over a scene's fade
## (presentation.gd WORDS_LAYER).
const LAYER := 7
const MAX_LINES := 1
## Seconds = characters * 0.11 + 1.0, no cap.
const BASE_SECONDS := 1.0
const PER_CHARACTER := 0.11
## The speaker this far from the leader (metres, squared 36) dismisses the bubble.
const DISMISS_DISTANCE := 6.0
## How far below the top edge the stack starts, in units.
const DROP := 3.2
const WIDTH := 22.0
## The group of the HUD's party frames (combat_hud.gd PARTY_FRAMES_GROUP), and the gap kept
## from them, in units.
const PARTY_FRAMES_GROUP := &"hud_party_frames"
const FRAMES_GAP := 0.6

var world
## Set by the module: `func(slot: int) -> float`, the metres from entity `slot` to the leader
## (negative: unknown). Without it nothing is dismissed by distance.
var distance_to_leader: Callable
## Set by the module: `func(resref: String, slot: int) -> bool` plays a voice-over (true when a
## sound started), `func() -> void` cuts it. Without them barks are text only.
var play_voice: Callable
var stop_voice: Callable
## Set by the module: `func(resref: String, slot: int, strref: int) -> void` starts the speaker's mouth (mouth_sync.gd
## `start_bark`). Without it barks move no mouth.
var mouth_bark: Callable

## Counters: shown, replaced (the bark it replaced), no_text (nothing to show), out_of_range
## (dismissed because the speaker was 6 m or more away).
var counts := {"shown": 0, "replaced": 0, "no_text": 0, "out_of_range": 0, "voiced": 0, "talk": 0}

var _root: Control
var _column: VBoxContainer
## Each: {"panel": Control, "left": float, "speaker": int, "talk": bool, "held": bool}. `talk`: a
## one-line conversation's; `held`: that conversation is still running.
var _lines: Array = []
## The node of the one-line conversation already taken up; -1 without one.
var _talk_node := -1


func setup(w) -> void:
	world = w
	name = "BarkBubble"
	layer = LAYER
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)
	var margin := UI.margin(0.8)
	margin.set_anchors_preset(Control.PRESET_FULL_RECT)
	margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(margin)
	var rows := VBoxContainer.new()
	rows.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(rows, 0.0)
	margin.add_child(rows)
	var space := Control.new()
	space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.min_size(space, 0.0, DROP)
	rows.add_child(space)
	_column = VBoxContainer.new()
	_column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(_column, 0.4)
	rows.add_child(_column)
	UI.adopt(_root)


## Shows the string `strref` barked by entity slot `entity` (-1: unknown; no name is shown).
## `vo_seconds` is the length of the line's voice-over (0: none); the bubble is held that long if it is longer than the text time. Returns true when a panel was made.
func bark(entity: int, strref: int, vo_seconds := 0.0) -> bool:
	var text := ""
	if world != null and world.has_method("strref_text"):
		text = String(world.strref_text(strref)).strip_edges()
	if text == "":
		counts["no_text"] += 1
		push_warning("bark_bubble: string reference %d has no text in the talk table" % strref)
		return false
	var vo_play := 0.0
	if stop_voice.is_valid():
		stop_voice.call()
	if world != null and world.has_method("bark_voice") and play_voice.is_valid():
		var vo: Dictionary = world.bark_voice(strref)
		var resref := String(vo.get("resref", ""))
		if resref != "" and bool(play_voice.call(resref, entity)):
			vo_play = float(vo.get("seconds", 0.0))
			counts["voiced"] += 1
		# A resource-backed bark moves the speaker's mouth through the LIP of
		# the same name, whether or not its voice plays (sound off, a missing WAV).
		if resref != "" and mouth_bark.is_valid():
			mouth_bark.call(resref, entity, strref)
	_show(entity, text, maxf(vo_seconds, vo_play), false)
	return true


# The name shown over a line of entity slot `entity`: never a tag, empty without a name.
func _speaker_name(entity: int) -> String:
	if entity < 0 or world == null or not world.has_method("entity_name"):
		return ""
	var speaker := String(world.entity_name(entity))
	if world.has_method("entity_tag") and speaker == String(world.entity_tag(entity)):
		return ""
	return speaker


# Puts up the panel of a line, in place of the one showing.
func _show(entity: int, text: String, at_least: float, talk: bool) -> void:
	var speaker := _speaker_name(entity)
	var panel := PanelContainer.new()
	panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	UI.frame(panel, UI.DEEP, UI.LINE, 1.0, 0.5, 0.6)
	var body := VBoxContainer.new()
	body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.gap(body, 0.15)
	panel.add_child(body)
	if speaker != "":
		var who := UI.text(speaker, "section", UI.CYAN)
		who.name = "Speaker"
		who.mouse_filter = Control.MOUSE_FILTER_IGNORE
		body.add_child(who)
	var line := UI.text(text, "body", UI.TEXT, true)
	line.name = "Line"
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.min_size(line, WIDTH)
	body.add_child(line)
	if _lines.size() >= MAX_LINES:
		_drop(0)
		counts["replaced"] += 1
	_column.add_child(panel)
	_lines.append({"panel": panel, "left": maxf(seconds_for(text), at_least), "speaker": entity, "talk": talk, "held": talk})
	counts["shown"] += 1


## Takes every line down (the area changed: the speakers are gone).
func clear() -> void:
	while not _lines.is_empty():
		_drop(0)
	_talk_node = -1


# Shows the line of the one-line conversation in progress, once for each of its entries.
func _follow_conversation() -> void:
	if world == null or not world.has_method("dialogue_kind"):
		return
	var kind := String(world.dialogue_kind())
	if kind != "bark":
		_talk_node = -1
		for i in range(_lines.size() - 1, -1, -1):
			_lines[i]["held"] = false
			# A conversation with a screen of its own takes the line's place.
			if kind != "" and bool(_lines[i]["talk"]):
				_drop(i)
		return
	var node := int(world.dialogue_node())
	if node == _talk_node:
		return
	_talk_node = node
	var text := String(world.dialogue_entry_text()).strip_edges()
	# An entry with no words (padding after the line, a silent shot) leaves what shows.
	if text == "":
		return
	_show(int(world.dialogue_speaker_index()), text, 0.0, true)
	counts["talk"] += 1


## Moves the stack right of the party frames while they show, back to the edge when they do not.
func _stand_clear() -> void:
	if _root == null or not is_inside_tree():
		return
	var left := 0.0
	var frames := get_tree().get_first_node_in_group(PARTY_FRAMES_GROUP) as Control
	if frames != null and frames.is_visible_in_tree() and frames.size.x > 0.0:
		left = frames.get_global_rect().end.x + FRAMES_GAP * UI.u
	if not is_equal_approx(_root.offset_left, left):
		_root.offset_left = left


## How long a line of `text` stays.
static func seconds_for(text: String) -> float:
	return BASE_SECONDS + PER_CHARACTER * float(text.length())


## Whether the speaker in slot `entity` is DISMISS_DISTANCE or more from the leader.
func too_far(entity: int) -> bool:
	if entity < 0 or not distance_to_leader.is_valid():
		return false
	var d: float = float(distance_to_leader.call(entity))
	return d >= DISMISS_DISTANCE


func line_count() -> int:
	return _lines.size()


func _drop(i: int) -> void:
	var panel: Control = _lines[i]["panel"]
	_lines.remove_at(i)
	if panel.get_parent() != null:
		panel.get_parent().remove_child(panel)
	panel.queue_free()


func _process(delta: float) -> void:
	_stand_clear()
	_follow_conversation()
	for i in range(_lines.size() - 1, -1, -1):
		_lines[i]["left"] = float(_lines[i]["left"]) - delta
		if bool(_lines[i]["held"]):
			continue
		if float(_lines[i]["left"]) <= 0.0:
			_drop(i)
		elif too_far(int(_lines[i]["speaker"])):
			counts["out_of_range"] += 1
			_drop(i)
