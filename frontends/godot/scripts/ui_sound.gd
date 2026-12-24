# SPDX-License-Identifier: GPL-3.0-or-later
extends Node

## The sounds of the game's own screens: a click and a hover for every kit control, the
## panel open and close sounds, and the few per-action sounds the data names. The sounds are the
## rows of `guisounds.2da`, found by label through `CotoroidWorld.gui_sound`; no resref is written
## here. The title screen and character creation play their own (title.gd, character_creation.gd) and
## never create this node, so nothing doubles there.
##
## `ui_kit.gd` calls `wire` on every button it makes and on every button it styles, and this node
## wires the stragglers (item tiles) as they enter the tree.
##
## Hover is the pointer entering a control. Keyboard focus is the SELECTION in this UI (the inventory
## list selects the row that takes focus, and panels grab focus when they open), so a focus change
## alone never sounds: it does only when a navigation key was pressed in the same moment.
##
## Provisional (no research covers GUI sounds): which label belongs to which situation. The labels
## themselves are the content's own.

const CLICK := "Clicked_Default"
const HOVER := "Entered_Default"
const CHECK := "Checkbox_Check"
const PANEL_OPEN := "Fullscreen_Panel_Added"
const PANEL_CLOSE := "Fullscreen_Panel_Removed"
const ERROR := "Error_Default"
const LEVEL_UP := "Level_Up_Notify"
const QUEST_NEW := "Quest_New_Notify"
const UPGRADE := "Upgrade"

## A focus change within this many milliseconds of a navigation key counts as the player moving.
const NAV_WINDOW_MS := 150
## The least gap between two hover sounds, so a sweep over a list is a patter, not a buzz.
const HOVER_GAP_MS := 45
const NAV_ACTIONS := ["ui_up", "ui_down", "ui_left", "ui_right", "ui_focus_next", "ui_focus_prev"]
const POOL := 3

## The node that plays, or null when no game screen set one up (then every call is a counted no-op).
static var active: Node = null

var _world: Object
var _streams: Dictionary = {}
var _players: Array[AudioStreamPlayer] = []
var _next := 0
var _nav_ms := -100000
var _last_hover_ms := -100000
var _counters := {"played": 0, "no_stream": 0, "hover_skipped_focus": 0, "hover_skipped_rate": 0}
var clock_ms: Callable = Callable()


func setup(world: Object) -> void:
	_world = world
	active = self
	for i in POOL:
		var p := AudioStreamPlayer.new()
		p.bus = "SFX"
		add_child(p)
		_players.append(p)
	get_tree().node_added.connect(_on_node_added)
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


func _exit_tree() -> void:
	if active == self:
		active = null


func counters() -> Dictionary:
	return _counters.duplicate()


## Wires `c` (once) so it clicks, hovers and, for a check box, checks. Safe to call with no node set up.
static func wire(c: BaseButton) -> void:
	if c.has_meta("ui_sound"):
		return
	c.set_meta("ui_sound", true)
	c.mouse_entered.connect(func() -> void: _hover(c))
	c.focus_entered.connect(func() -> void: _focus(c))
	c.pressed.connect(func() -> void: play(CHECK if (c is CheckBox or c is CheckButton) else CLICK))


## Wires a screen's root: its visibility is the panel opening and closing.
static func wire_panel(root: Control) -> void:
	if root.has_meta("ui_sound_panel"):
		return
	root.set_meta("ui_sound_panel", false)
	root.visibility_changed.connect(func() -> void:
		var shown := root.is_visible_in_tree()
		if bool(root.get_meta("ui_sound_panel")) == shown:
			return
		root.set_meta("ui_sound_panel", shown)
		play(PANEL_OPEN if shown else PANEL_CLOSE))
	# A screen already showing when it is wired has opened.
	if root.is_visible_in_tree():
		root.set_meta("ui_sound_panel", true)


static func play(label: String) -> void:
	if active != null:
		active._play_label(label)


static func _hover(c: Control) -> void:
	if active != null and not (c is BaseButton and (c as BaseButton).disabled):
		active._play_hover()


static func _focus(c: Control) -> void:
	if active == null:
		return
	if active._now_ms() - active._nav_ms <= NAV_WINDOW_MS:
		active._play_hover()
	else:
		active._counters.hover_skipped_focus += 1


func _input(event: InputEvent) -> void:
	for action in NAV_ACTIONS:
		if event.is_action_pressed(action):
			_nav_ms = _now_ms()
			return


func _on_node_added(node: Node) -> void:
	if node is BaseButton:
		wire(node)


func _play_hover() -> void:
	var now := _now_ms()
	if now - _last_hover_ms < HOVER_GAP_MS:
		_counters.hover_skipped_rate += 1
		return
	_last_hover_ms = now
	_play_label(HOVER)


func _play_label(label: String) -> void:
	var stream := _stream_of(label)
	if stream == null:
		_counters.no_stream += 1
		return
	var p := _players[_next]
	_next = (_next + 1) % _players.size()
	p.stream = stream
	p.play()
	_counters.played += 1


func _stream_of(label: String) -> AudioStream:
	if not _streams.has(label):
		var stream: AudioStream = null
		if _world != null and is_instance_valid(_world) and _world.has_method("gui_sound"):
			var resref := String(_world.gui_sound(label))
			if resref != "" and _world.has_method("sound_stream"):
				stream = _world.sound_stream(resref)
		if stream == null:
			push_warning("GUI sound %s: no stream (guisounds.2da row or its resource is missing)" % label)
		_streams[label] = stream
	return _streams[label]


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if not parsed is Array:
		return
	for event in parsed:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		var p: Variant = event[kind]
		match kind:
			"LevelGained":
				_play_label(LEVEL_UP)
			"UpgradeInstalled":
				_play_label(UPGRADE)
			"JournalUpdated":
				# A quest that was not in the journal and now is.
				if p is Dictionary and p.get("previous") == null and int(p.get("state", 0)) > 0:
					_play_label(QUEST_NEW)


func _now_ms() -> int:
	return int(clock_ms.call()) if clock_ms.is_valid() else Time.get_ticks_msec()
