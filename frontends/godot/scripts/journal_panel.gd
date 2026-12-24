# SPDX-License-Identifier: GPL-3.0-or-later
#
# The journal (key J, protocol v21, ADR-0038). A workspace screen
# (specs/ui-design-language.md section 6): the quests on the left, the selected one on the right.
# Presentation only: the entries are the core's (CotoroidWorld.journal_text is
# Query::JournalText: each quest's tag and state, its name and the text of the
# entry the state names from the journal file and the talk table, and whether
# that entry ends the quest). Quests still going come first, finished ones after
# them; inside each group the journal's own priority orders them (lower first,
# a quest the journal does not define last), then the tag. A quest the journal
# does not define shows its tag and no text.
#
# Opening it holds the core's clock (CotoroidWorld.set_inventory_open, the hold of
# the inventory and store panels) and releases every held key. The journal key (J) or Esc or Close
# shuts it. The scene (module.gd) opens it on J when nothing else is open and no
# conversation is going. It refreshes while open when the core's log gains a line
# (a journal change is logged), and it is rebuilt on open.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

const UI := preload("res://scripts/ui_kit.gd")

# A CotoroidWorld (untyped so that smoke/screens_smoke.gd can pass a stand-in).
var world

var _open := false
var _root: Control
var _list: VBoxContainer
var _card: Control
var _card_name: Label
var _card_state: Label
var _card_text: Label
var _text_scroll: ScrollContainer
var _selected := ""
var _seen_log := -1


func setup(w) -> void:
	world = w
	name = "JournalPanel"
	# Above the HUD and the item panels, under the pause menu.
	layer = 9
	var made: Dictionary = UI.workspace("Journal", close)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	UI.key_hints(made["hints"], [[&"ui_updown", "Quests"], [[KEYMAP.OPEN_JOURNAL, KEYMAP.CLOSE_PANEL], "Close"]])
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	made["body"].add_child(panes)
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_stretch_ratio = 0.8
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_list = VBoxContainer.new()
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_list, 0.25)
	scroll.add_child(_list)
	panes.add_child(scroll)
	var card: Array = UI.card()
	_card = card[0]
	_card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	panes.add_child(_card)
	_card_name = UI.text("", "name", UI.GOLD, true)
	card[1].add_child(_card_name)
	_card_state = UI.section("")
	card[1].add_child(_card_state)
	var text_scroll := ScrollContainer.new()
	_text_scroll = text_scroll
	text_scroll.follow_focus = true
	text_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	text_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_card_text = UI.text("", "body", UI.TEXT, true)
	_card_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	text_scroll.add_child(_card_text)
	card[1].add_child(text_scroll)


func is_open() -> bool:
	return _open


# False when it cannot open: it is open already, there is no world, or a
# conversation is going.
func open() -> bool:
	if _open or world == null or not world.has_module():
		return false
	if world.dialogue_active():
		return false
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	PAD_HUB.hold(self, true)
	_root.visible = true
	_fill()
	return true


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	_root.visible = false
	PAD_HUB.hold(self, false)


func toggle() -> void:
	if _open:
		close()
	else:
		open()


# The entries in the order shown: the quests still going, then the finished ones;
# each group by the journal's priority, then the tag.
static func ordered(entries: Array) -> Array:
	var going: Array = []
	var finished: Array = []
	for e in entries:
		if e["ends_quest"]:
			finished.append(e)
		else:
			going.append(e)
	going.sort_custom(_before)
	finished.sort_custom(_before)
	return going + finished


static func _before(a: Dictionary, b: Dictionary) -> bool:
	# A priority of -1 means the journal does not define the quest: last.
	var pa := int(a["priority"]) if int(a["priority"]) >= 0 else 1 << 30
	var pb := int(b["priority"]) if int(b["priority"]) >= 0 else 1 << 30
	if pa != pb:
		return pa < pb
	return str(a["tag"]) < str(b["tag"])


func _process(delta: float) -> void:
	if _open and world.message_log_serial() != _seen_log:
		_fill()
	if _open and PAD_HUB.using_pad():
		# The right stick scrolls the quest text.
		_text_scroll.scroll_vertical += int(PAD_HUB.right_stick().y * delta * float(UI.u) * 40.0)


# The quest list; the selected quest stays selected while it is still there, else the first.
func _fill() -> void:
	_seen_log = world.message_log_serial()
	UI.clear(_list)
	var entries: Array = ordered(world.journal_text())
	_card.visible = not entries.is_empty()
	if entries.is_empty():
		_selected = ""
		_list.add_child(UI.empty("No quests yet"))
		return
	var chosen: Dictionary = entries[0]
	for e in entries:
		if str(e["tag"]) == _selected:
			chosen = e
	_selected = str(chosen["tag"])
	var groups := [["Active", false], ["Finished", true]]
	for g in groups:
		var shown_head := false
		for e in entries:
			if bool(e["ends_quest"]) != g[1]:
				continue
			if not shown_head:
				shown_head = true
				_list.add_child(UI.section(g[0]))
			var row := UI.tab(_heading(e), select.bind(str(e["tag"])), str(e["tag"]) == _selected)
			row.alignment = HORIZONTAL_ALIGNMENT_LEFT
			row.clip_text = true
			row.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			row.set_meta("tag", str(e["tag"]))
			row.focus_entered.connect(select.bind(str(e["tag"])))
			_list.add_child(row)
	_show(chosen)
	Callable(UI, "focus").bind(_selected_row()).call_deferred()


## Shows the quest `tag` in the card.
func select(tag: String) -> void:
	_selected = tag
	for e in world.journal_text():
		if str(e["tag"]) == tag:
			_show(e)
	for row in _list.get_children():
		if row is Button:
			(row as Button).set_pressed_no_signal(str(row.get_meta("tag")) == tag)


func _show(e: Dictionary) -> void:
	_card_name.text = _heading(e)
	_card_state.text = ("Finished" if e["ends_quest"] else "Active").to_upper()
	_card_state.add_theme_color_override("font_color", UI.OK if e["ends_quest"] else UI.CYAN)
	_card_text.text = e["text"] if e["text"] != "" else "(no text for this entry)"


func _selected_row() -> Control:
	for row in _list.get_children():
		if row is Button and row.has_meta("tag") and str(row.get_meta("tag")) == _selected:
			return row
	return null


static func _heading(e: Dictionary) -> String:
	return e["name"] if e["name"] != "" else str(e["tag"])


# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	if PAD_HUB.cancel(event):
		close()
		get_viewport().set_input_as_handled()
	elif event is InputEventKey and event.pressed and not event.echo:
		if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_JOURNAL):
			close()
			get_viewport().set_input_as_handled()
