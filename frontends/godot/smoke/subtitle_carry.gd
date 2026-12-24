# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the conversation panel's subtitles under a voice (scripts/dialogue_panel.gd),
# against a stand-in world and voice, no content. A line shows the first page of a `##` string;
# a following line with text of its own shows that text; a following line with no text shows the
# voiced string's pages no line has shown yet while the voice plays, and nothing once it ends.
# Prints `SUBTITLE_CARRY_OK` when every check holds, else `SUBTITLE_CARRY_FAILED: <why>` and
# exits 1.
extends Node

const PANEL := preload("res://scripts/dialogue_panel.gd")


class FakeWorld:
	extends Node
	var node := 10
	var first := ""
	var rest := ""

	func dialogue_active() -> bool:
		return true

	func dialogue_node() -> int:
		return node

	func dialogue_awaiting_reply() -> bool:
		return false

	func dialogue_kind() -> String:
		return "cinematic"

	func dialogue_panel_wanted() -> bool:
		return first != ""

	func dialogue_can_skip() -> bool:
		return true

	func dialogue_speaker_name() -> String:
		return "Narrator"

	func dialogue_entry_text() -> String:
		return first

	func dialogue_entry_rest() -> String:
		return rest

	func dialogue_reply_count() -> int:
		return 0

	# Pages in equal shares (the real one shares by length; its rule has its own Rust test).
	func subtitle_page_at(text: String, elapsed_ms: int, total_ms: int) -> String:
		var pages := text.split(" ## ", false)
		if pages.is_empty():
			return ""
		if total_ms <= 0:
			return pages[0]
		return pages[clampi(elapsed_ms * pages.size() / total_ms, 0, pages.size() - 1)]

	func skip_node() -> int:
		return -1

	func select_reply(_i: int) -> int:
		return -1


class FakeAudio:
	extends Node
	var node := -1
	var heard := Vector2.ZERO

	func voice_line_node() -> int:
		return node

	func voice_progress() -> Vector2:
		return heard if node >= 0 else Vector2.ZERO


var _world := FakeWorld.new()
var _audio := FakeAudio.new()
var _panel: CanvasLayer
var _failed := false


func _ready() -> void:
	add_child(_world)
	add_child(_audio)
	_panel = PANEL.new()
	add_child(_panel)
	_panel.setup(_world)
	_panel.audio = _audio
	_run.call_deferred()


func _expect(what: String, ok: bool) -> void:
	if not ok and not _failed:
		_failed = true
		print("SUBTITLE_CARRY_FAILED: " + what)


func _line(node: int, first: String, rest: String) -> void:
	_world.node = node
	_world.first = first
	_world.rest = rest
	_panel.refresh()


func _run() -> void:
	await get_tree().process_frame
	# A voiced string of three pages: the line shows its first.
	_audio.node = 10
	_audio.heard = Vector2(0.5, 12.0)
	_line(10, "Alpha one.", "Beta two. ## Gamma three. ## Delta four.")
	_expect("the voiced line shows its first page", _panel._shown_text() == "Alpha one.")
	_expect("the panel shows", _panel._stack.visible)
	# The next line has the second page as its own text: it shows its own text.
	_audio.heard = Vector2(4.0, 12.0)
	_line(11, "Beta two.", "")
	_expect("a line with text shows its own", _panel._shown_text() == "Beta two.")
	# A line with no text while the voice plays on: the pages no line has shown, from here.
	_audio.heard = Vector2(8.0, 12.0)
	_line(12, "", "")
	_expect("a line without text shows the next unshown page", _panel._shown_text() == "Gamma three.")
	_expect("the panel stays up under the voice", _panel._stack.visible)
	_audio.heard = Vector2(11.0, 12.0)
	_panel.refresh()
	_expect("the later page follows the voice", _panel._shown_text() == "Delta four.")
	_expect(
		"the history keeps the carried pages",
		_panel.history_entries().any(func(h: Dictionary) -> bool: return h["text"] == "Gamma three. Delta four.")
	)
	# The voice ends: the line without text shows nothing.
	_audio.node = -1
	_panel.refresh()
	_expect("nothing once the voice ends", _panel._shown_text() == "" and not _panel._stack.visible)
	# A line without text after a voice with no further pages shows nothing.
	_audio.node = 13
	_audio.heard = Vector2(0.2, 3.0)
	_line(13, "Short.", "")
	_line(14, "", "")
	_expect("no carry without pages left", not _panel._stack.visible)
	if _failed:
		get_tree().quit(1)
		return
	print("SUBTITLE_CARRY_OK")
	get_tree().quit(0)
