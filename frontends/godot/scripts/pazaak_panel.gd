# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Pazaak screen (protocol v30, ADR-0043, specs/pazaak.md). A workspace screen
# (specs/ui-design-language.md section 6) with the table as its main pane. Presentation only: the
# core owns the match, every rule and the opponent. The screen is shown exactly while the core's play
# context is Pazaak (a script's PlayPazaak opened it; there is no key for it) and draws what
# Query::Pazaak reports. The cards are drawn (pazaak_cards.gd), not game textures.
#
#   * the top bar: the set, the stake, the credits and the opponent's deck, always visible;
#   * the wager stage, before every match: a stake card (the stake with - and +, a few quick amounts
#     and Start; a free match has no stake) beside the side deck: the ten chosen cards in a row, and
#     below them every Pazaak card in the party's packs, to choose up to ten (the first ten are
#     chosen at first, which is the core's default deck). Start sends PazaakWager; the chosen deck
#     goes to the core just before it as the command PazaakSideDeck
#     (CotoroidWorld.pazaak_choose_side_deck, ADR-0043 amendment 1), queued ahead of the stake in
#     the same batch, so it is the deck the hand is dealt from and a recorded run carries it;
#   * the match: the player's table on the left and the opponent's on the right, each a 3 x 3 board
#     (the nine-card limit shows as empty places), a large total with a bar to 20, the sets won as
#     three marks and STANDS; the side whose turn it is is lit. Between them: what is happening, the
#     main deck and the last few moves. The opponent's hand shows as card backs;
#   * the player's hand: one card per side-deck card. A flip card is one card with a + and a -
#     button under it, each playing it with that sign; KotOR II's tiebreaker is the same and its
#     variable card has four (1 or 2, plus or minus). Its double and sign turners are played like a
#     plus card. The footer says what a special card does while it is pointed at or focused. In a
#     KotOR II tutorial match a card played on a low total asks first (the view's
#     card_warning_below). A used card or a turn that is not the
#     player's disables them (the core refuses a play the cards would allow, and its words appear
#     in the footer);
#   * End turn, Stand and Forfeit. Forfeit asks first; it is a loss and the core takes the stake.
#     End turn is the main action (primary) and Stand takes its place when the table says the
#     player is standing well.
#
# The panel never decides an outcome. The clock is NOT held while it is open: the opponent plays
# inside the core's step. Esc does not close it; only the match ending does. When a match closes a
# short result line is shown at the top.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

const UI := preload("res://scripts/ui_kit.gd")
const CARDS := preload("res://scripts/pazaak_cards.gd")
const DECK_SIZE := 10
# The match total the table cannot go over (the rule's number, used to light Stand and the gauge).
const TARGET := 20
# The gauge turns to "close" from this total.
const CLOSE_AT := 18
const BOARD_PLACES := 9
const SETS_TO_WIN := 3
# In a tutorial match End turn at this total or more, and Stand below the
# second one, ask for a confirmation first. The core does not know of it: it is a frontend guard.
const TUTORIAL_END_TURN_AT := 16
const TUTORIAL_STAND_BELOW := 14
# The kinds of card the side-deck summary counts one by one; the others are its special cards.
const PLAIN_KINDS := ["plus", "minus", "flip"]
# The ways a card that leaves its holder a choice can be played, as rows of [minus, two].
const SIGNS := [[[false, false], [true, false]]]
const SIGNS_AND_SIZES := [[[false, false], [true, false]], [[false, true], [true, true]]]
# Quick stake amounts offered below the most the match allows (which is always offered).
const QUICK_STAKES := [10, 25, 50, 100, 250, 500]
# Card sizes in units (width; the height follows CARDS.ASPECT). A card the player can press keeps
# LIFT units above it to rise into on hover.
const BOARD_CARD := 3.7
const HAND_CARD := 4.6
const CHOOSER_CARD := 3.4
const TRAY_CARD := 2.5
const BACK_CARD := 1.6
const MIX_CARD := 1.3  # the small card beside each count of the side-deck summary
const LIFT := 0.3
# The feed under the main deck: this many of the log's last lines.
const FEED_LINES := 4

# A CotoroidWorld (untyped so that the interface gallery can pass a stand-in).
var world

var _root: Control
var _stats := {}  # name -> the value label of a top bar stat
var _tutorial: Label
var _message: Label
var _wager_box: HBoxContainer
var _stake_amount := 0
var _stake_min := 0
var _stake_max := 0
var _stake_row: HBoxContainer
var _stake_label: Label
var _chips: HBoxContainer
var _stake_note: Label
var _mix: Dictionary = {}  # plus / minus / flip -> the count label of the side-deck summary
var _special_mix: Control
var _mix_note: Label
var _chooser_note: Label
var _tray_title: Label
var _tray: HBoxContainer
var _chooser: HFlowContainer
var _start: Button
var _play_box: VBoxContainer
var _sides := {}  # "opponent" / "player" -> {panel, board, name, gauge, marks, flag, backs}
var _status: Label
var _feed_old: Label
var _feed_last: Label
var _hand: HBoxContainer
var _end_turn: Button
var _stand: Button
var _quit: Button
var _warn: Control
var _warn_title: Label
var _warn_text: Label
var _warn_yes: Button
var _warn_no: Button
var _warn_action := ""
var _warn_card: Array = []  # the card play the question is about: [slot, minus, two]
var _flows: Array = []
var _grids: Array = []
var _toast_layer: PanelContainer
var _toast: Label

var _seen_serial := -1
var _was_open := false
var _view_hash := 0
var _held: Array = []  # the cards held, from the core, at the opening
var _chosen := {}  # index into _held -> true
var _chooser_buttons: Array[Button] = []
var _hand_buttons: Array = []  # [slot, minus, Button, two]
var _command := -1
var _toast_until := 0
var _table_labels := {"opponent": "", "player": ""}
var _table_texts := {"opponent": "", "player": ""}
var _log_shown := ""


## A Pazaak card (pazaak_cards.gd paints it). On the table and in the tray it only shows; in the hand
## and in the side-deck chooser it is a button (chosen in the chooser, disabled once played). `text`
## is the core's text for the card ("+3", "-2", "+/-1", "7", "+3*").
class Face:
	extends Button

	var kind := "main"  # main, plus, minus, flip or back
	var shown := ""  # what the face shows when it is not `text` (a flip card previewing a sign)
	var small := false  # no corner value
	var fresh := false  # the card just drawn, lit softly
	var faded := false  # a card that cannot be played (a flip card's face once used)
	var lit := false  # held lit from outside (a flip card while one of its signs is hovered)
	var interactive := true
	var hover := 0.0:
		set(v):
			hover = v
			queue_redraw()
	var _tween: Tween

	func _init(interact := true) -> void:
		interactive = interact
		toggle_mode = false
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(state, StyleBoxEmpty.new())
		for c in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color", "font_focus_color", "font_disabled_color"]:
			add_theme_color_override(c, Color.TRANSPARENT)
		if interact:
			focus_mode = Control.FOCUS_ALL
			mouse_entered.connect(glow.bind(1.0))
			mouse_exited.connect(func() -> void: glow(1.0 if has_focus() else 0.0))
			focus_entered.connect(glow.bind(1.0))
			focus_exited.connect(func() -> void: glow(1.0 if is_hovered() else 0.0))
			toggled.connect(func(_on: bool) -> void: queue_redraw())
		else:
			focus_mode = Control.FOCUS_NONE
			mouse_filter = Control.MOUSE_FILTER_IGNORE

	## Eases the hover light (and the lift of a card that can be pressed) towards `to`.
	func glow(to: float) -> void:
		if disabled:
			to = 0.0
		if _tween != null and _tween.is_valid():
			_tween.kill()
		if not is_inside_tree():
			hover = to
			return
		_tween = create_tween()
		_tween.tween_property(self, "hover", to, 0.12)

	func _draw() -> void:
		var u := float(UI.u)
		var pad := u * LIFT if interactive else 0.0
		var h := maxf(hover, 1.0 if lit else 0.0)
		var r := Rect2(Vector2(0.0, pad * (1.0 - h)), Vector2(size.x, size.y - pad))
		var chosen := toggle_mode and button_pressed
		var fade := 0.3 if ((disabled and interactive) or faded) else 1.0
		var cut := minf(r.size.x * 0.13, u * 0.55)
		var outline := UI.BOX.chamfer(r.grow(1.0), cut)
		outline.append(outline[0])
		var ring := Color(0, 0, 0, 0)
		if chosen:
			ring = UI.GOLD
		elif h > 0.01 and fade == 1.0:
			ring = Color(UI.CYAN, h)
		elif fresh:
			ring = Color(UI.CYAN, 0.55)
		if ring.a > 0.01:
			draw_polyline(outline, Color(ring, ring.a * 0.18), 7.0, true)
			draw_polyline(outline, Color(ring, ring.a * 0.3), 4.0, true)
		CARDS.paint(self, r, kind, shown if shown != "" else text, small, fade)
		if ring.a > 0.01:
			draw_polyline(outline, ring, 1.8 if chosen else 1.5, true)
		if has_focus():
			var inner := UI.BOX.chamfer(r.grow(-u * 0.2), cut * 0.7)
			inner.append(inner[0])
			draw_polyline(inner, UI.CYAN, 1.5, true)
		if chosen:
			var b := u * 0.85
			var o := Vector2(r.end.x - b + u * 0.15, r.position.y - u * 0.15)
			draw_rect(Rect2(o, Vector2(b, b)), UI.GOLD)
			draw_polyline(PackedVector2Array([o + Vector2(b, b) * Vector2(0.2, 0.52), o + Vector2(b, b) * Vector2(0.42, 0.74),
					o + Vector2(b, b) * Vector2(0.8, 0.28)]), UI.DEEP, 1.8, true)


## An empty place on a board.
class Place:
	extends Control

	func _init() -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func _draw() -> void:
		CARDS.paint_slot(self, Rect2(Vector2.ZERO, size))


## A side's total: the number, "of 20", a bar to 20 with a mark at the close line, and a word for
## where it stands.
class Gauge:
	extends Control

	var total := 0:
		set(v):
			total = v
			queue_redraw()

	func _init() -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func colour() -> Color:
		if total > TARGET:
			return UI.ERROR
		if total == TARGET:
			return UI.OK
		if total >= CLOSE_AT:
			return UI.WARN
		return UI.TEXT

	func word() -> String:
		if total > TARGET:
			return "Over 20"
		if total == TARGET:
			return "Twenty"
		if total >= CLOSE_AT:
			return "Close to 20"
		return ""

	func _draw() -> void:
		var u := float(UI.u)
		var cx := size.x * 0.5
		var big := maxi(int(u * 4.2), UI.MIN_TEXT)
		var f := UI.font(700.0, big * 0.01)
		var number := str(total)
		var nw := f.get_string_size(number, HORIZONTAL_ALIGNMENT_LEFT, -1, big).x
		var y := size.y * 0.5 - u * 0.4
		var c := colour()
		draw_string(f, Vector2(cx - nw * 0.5, y), number, HORIZONTAL_ALIGNMENT_LEFT, -1, big, c)
		var fs := maxi(int(u), UI.MIN_TEXT)
		var f2 := UI.font(500.0)
		var of := "of %d" % TARGET
		var ow := f2.get_string_size(of, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
		draw_string(f2, Vector2(cx - ow * 0.5, y + fs * 1.55), of, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, UI.STEEL)
		var bw := minf(size.x * 0.8, u * 16.0)
		var bar := Rect2(Vector2(cx - bw * 0.5, y + fs * 2.3), Vector2(bw, maxf(u * 0.4, 3.0)))
		draw_rect(bar, Color(UI.LINE, 0.3))
		draw_rect(Rect2(bar.position, Vector2(bw * clampf(float(total) / TARGET, 0.0, 1.0), bar.size.y)), c)
		var mark := bar.position.x + bw * float(CLOSE_AT) / TARGET
		draw_line(Vector2(mark, bar.position.y - u * 0.2), Vector2(mark, bar.end.y + u * 0.2), UI.WARN, 1.0)
		var w := word()
		if w != "":
			var cs := maxi(int(u * 0.7), UI.MIN_TEXT)
			var f3 := UI.font(600.0, cs * 0.1)
			var up := w.to_upper()
			var cw := f3.get_string_size(up, HORIZONTAL_ALIGNMENT_LEFT, -1, cs).x
			draw_string(f3, Vector2(cx - cw * 0.5, bar.end.y + u * 0.5 + cs), up, HORIZONTAL_ALIGNMENT_LEFT, -1, cs, c)


## The sets a side has won, as marks (gold when won), with a light before them while it is the
## side's turn.
class Marks:
	extends Control

	var won := 0:
		set(v):
			won = v
			queue_redraw()
	var active := false:
		set(v):
			active = v
			queue_redraw()

	func _init() -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func _draw() -> void:
		var u := float(UI.u)
		var cy := size.y * 0.5
		var s := u * 0.36
		for i in SETS_TO_WIN:
			var c := Vector2(s + 2.0 + i * (s * 2.0 + u * 0.15), cy)
			var d := PackedVector2Array([c + Vector2(0, -s), c + Vector2(s, 0), c + Vector2(0, s), c + Vector2(-s, 0)])
			if i < won:
				d.append(d[0])
				draw_polyline(d, Color(UI.GOLD, 0.3), 4.0, true)
				d.remove_at(d.size() - 1)
				draw_colored_polygon(d, UI.GOLD)
			else:
				d.append(d[0])
				draw_polyline(d, UI.LINE, 1.3, true)


## A dot that is lit while it is the side's turn.
class TurnLight:
	extends Control

	var on := false:
		set(v):
			on = v
			queue_redraw()

	func _init() -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func _draw() -> void:
		var u := float(UI.u)
		var c := size * 0.5
		if on:
			draw_circle(c, u * 0.5, Color(UI.CYAN, 0.18))
			draw_circle(c, u * 0.3, UI.CYAN)
		else:
			draw_arc(c, u * 0.3, 0.0, TAU, 24, UI.LINE, 1.0, true)


## The main deck: a few card backs stacked.
class Deck:
	extends Control

	func _init() -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE

	func _draw() -> void:
		var u := float(UI.u)
		var off := u * 0.2
		var w := size.x - off * 2.0
		for i in [2, 1, 0]:
			CARDS.paint(self, Rect2(Vector2(off * i, off * i), Vector2(w, size.y - off * 2.0)), "back", "", true,
					1.0 if i == 0 else 0.7)


func setup(w) -> void:
	world = w
	name = "Pazaak"
	layer = 10
	var made: Dictionary = UI.workspace("Pazaak", Callable())
	UI.gap(made["top"], 1.6)
	_root = made["root"]
	_root.visible = false
	add_child(_root)
	_message = made["message"]
	_tutorial = UI.text("", "small")
	_tutorial.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	made["top"].add_child(_tutorial)
	for entry in [["set", "Set", UI.TEXT], ["wager", "Stake", UI.GOLD], ["credits", "Credits", UI.GOLD], ["deck", "Opponent deck", UI.TEXT]]:
		var stat: BoxContainer = UI.stat_inline("0", entry[1], entry[2])
		made["top"].add_child(stat)
		_stats[entry[0]] = stat.get_node("Value")
	PAD_HUB.hints(made["hints"], [[&"ui_move", "Move between cards"], [&"ui_accept", "Play or choose"]], [["X", "Other sign"]])
	var body: Control = made["body"]
	_build_wager(body)
	_build_match(body)
	_build_warning()
	var previous: Callable = _root.get_meta("ui_on_unit")
	var apply := func() -> void:
		for flow in _flows:
			flow.add_theme_constant_override("h_separation", int(0.45 * UI.u))
			flow.add_theme_constant_override("v_separation", int(0.45 * UI.u))
		for grid in _grids:
			grid.add_theme_constant_override("h_separation", int(0.45 * UI.u))
			grid.add_theme_constant_override("v_separation", int(0.45 * UI.u))
	_root.set_meta("ui_on_unit", func() -> void:
		previous.call()
		apply.call())
	apply.call()

	# The result line after a match: its own layer-wide control, so it shows once the screen is gone.
	var toast_root := Control.new()
	toast_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	toast_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(toast_root)
	var top := CenterContainer.new()
	top.set_anchors_preset(Control.PRESET_TOP_WIDE)
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	toast_root.add_child(top)
	_toast_layer = PanelContainer.new()
	_toast_layer.visible = false
	UI.frame(_toast_layer, Color(UI.DEEP, 0.97), UI.GOLD, 1.5, 0.9, 0.9)
	top.add_child(_toast_layer)
	_toast = UI.text("", "body", UI.TEXT)
	_toast_layer.add_child(_toast)
	UI.adopt(toast_root)


# The wager stage: the stake card and the side deck.
func _build_wager(body: Control) -> void:
	_wager_box = HBoxContainer.new()
	_wager_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_wager_box, 1.0)
	body.add_child(_wager_box)
	var stake_card: Array = UI.card()
	UI.min_size(stake_card[0], 19.0)
	_wager_box.add_child(stake_card[0])
	var s: Control = stake_card[1]
	s.add_child(UI.text("Before the match", "name"))
	s.add_child(UI.section("Stake"))
	_stake_row = HBoxContainer.new()
	UI.gap(_stake_row, 0.8)
	s.add_child(_stake_row)
	var less := UI.button("−", func() -> void: set_stake(_stake_amount - 1))
	less.alignment = HORIZONTAL_ALIGNMENT_CENTER
	UI.min_size(less, 2.0, 2.0)
	less.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_stake_row.add_child(less)
	_stake_label = UI.text("0", "value", UI.GOLD)
	_stake_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	UI.min_size(_stake_label, 5.0)
	_stake_row.add_child(_stake_label)
	var more := UI.button("+", func() -> void: set_stake(_stake_amount + 1))
	more.alignment = HORIZONTAL_ALIGNMENT_CENTER
	UI.min_size(more, 2.0, 2.0)
	more.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_stake_row.add_child(more)
	_chips = HBoxContainer.new()
	UI.gap(_chips, 0.4)
	s.add_child(_chips)
	_stake_note = UI.text("", "small", UI.DIM, true)
	s.add_child(_stake_note)
	s.add_child(UI.section("Your side deck"))
	var mix := HBoxContainer.new()
	UI.gap(mix, 1.2)
	s.add_child(mix)
	# One entry per kind: a small card of that kind, then the count with the kind named.
	for entry in [["plus", "+", UI.FP], ["minus", "-", UI.ERROR], ["flip", "+/-", UI.WARN], ["double", "x2", UI.GOLD]]:
		var item := HBoxContainer.new()
		UI.gap(item, 0.4)
		mix.add_child(item)
		var face := _face(entry[1], entry[0], MIX_CARD, false)
		face.small = true
		item.add_child(face)
		var l := UI.text("", "body", entry[2])
		l.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		item.add_child(l)
		_mix[entry[0]] = l
		_special_mix = item  # the last one
	_mix_note = UI.text("", "small", UI.DIM, true)
	s.add_child(_mix_note)
	var space := Control.new()
	space.size_flags_vertical = Control.SIZE_EXPAND_FILL
	s.add_child(space)
	_start = UI.primary("Start", start)
	s.add_child(_start)

	var deck_card: Array = UI.card()
	deck_card[0].size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_wager_box.add_child(deck_card[0])
	var d: Control = deck_card[1]
	_tray_title = UI.section("Side deck")
	d.add_child(_tray_title)
	_tray = HBoxContainer.new()
	UI.gap(_tray, 0.25)
	d.add_child(_tray)
	d.add_child(UI.text("The match deals you four of these at random.", "small", UI.DIM, true))
	d.add_child(UI.section("Cards held"))
	_chooser_note = UI.text("", "small", UI.DIM, true)
	d.add_child(_chooser_note)
	var chooser_scroll := ScrollContainer.new()
	chooser_scroll.follow_focus = true
	chooser_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	chooser_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	d.add_child(chooser_scroll)
	_chooser = _flow()
	_chooser.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	chooser_scroll.add_child(_chooser)


# The match: the two tables with the deck between them, then the hand and the actions.
func _build_match(body: Control) -> void:
	_play_box = VBoxContainer.new()
	_play_box.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(_play_box, 0.8)
	body.add_child(_play_box)
	# The tables scroll: both boards, the hand and the actions need more than a 720 px window at a
	# 150 % Interface scale gives the workspace.
	var table_scroll := ScrollContainer.new()
	table_scroll.follow_focus = true
	table_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	table_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_play_box.add_child(table_scroll)
	var tables := HBoxContainer.new()
	tables.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tables.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(tables, 1.0)
	table_scroll.add_child(tables)
	_sides["player"] = _make_side("You", false)
	tables.add_child(_sides["player"]["panel"])
	tables.add_child(_make_centre())
	_sides["opponent"] = _make_side("Opponent", true)
	tables.add_child(_sides["opponent"]["panel"])

	var hand_card: Array = UI.card()
	_play_box.add_child(hand_card[0])
	var row := HBoxContainer.new()
	UI.gap(row, 1.0)
	hand_card[1].add_child(row)
	var hand_side := VBoxContainer.new()
	UI.gap(hand_side, 0.3)
	row.add_child(hand_side)
	hand_side.add_child(UI.section("Your hand"))
	_hand = HBoxContainer.new()
	UI.gap(_hand, 0.6)
	UI.min_size(_hand, 0.0, HAND_CARD * CARDS.ASPECT + LIFT)
	hand_side.add_child(_hand)
	var gap := Control.new()
	gap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(gap)
	var actions := VBoxContainer.new()
	UI.gap(actions, 0.5)
	actions.size_flags_vertical = Control.SIZE_SHRINK_END
	row.add_child(actions)
	_end_turn = UI.primary("End turn", request_end_turn)
	UI.min_size(_end_turn, 9.0, 2.4)
	actions.add_child(_end_turn)
	_stand = UI.button("Stand", request_stand)
	_stand.alignment = HORIZONTAL_ALIGNMENT_CENTER
	UI.min_size(_stand, 9.0, 2.4)
	actions.add_child(_stand)
	_quit = UI.button("Forfeit…", request_quit)
	_quit.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_quit.size_flags_vertical = Control.SIZE_SHRINK_END
	UI.min_size(_quit, 6.0, 2.4)
	row.add_child(_quit)


func _flow() -> HFlowContainer:
	var f := HFlowContainer.new()
	_flows.append(f)
	return f


# One side of the table: the name, the sets won and STANDS over the board and the total.
func _make_side(title: String, opponent: bool) -> Dictionary:
	var panel := PanelContainer.new()
	panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.frame(panel, UI.DEEP, UI.LINE, 1.0, 0.9, 0.9)
	var v := VBoxContainer.new()
	UI.gap(v, 0.6)
	panel.add_child(v)
	var head := HBoxContainer.new()
	UI.gap(head, 0.6)
	v.add_child(head)
	var light := TurnLight.new()
	UI.min_size(light, 1.0, 1.0)
	light.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(light)
	var who := UI.text(title, "name")
	who.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(who)
	var marks := Marks.new()
	UI.min_size(marks, 3.0, 1.0)
	marks.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(marks)
	var flag := UI.text("", "section", UI.WARN)
	flag.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	head.add_child(flag)
	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	head.add_child(spacer)
	var backs: HBoxContainer = null
	if opponent:
		var caption := UI.text("Hand", "caption")
		caption.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		head.add_child(caption)
		backs = HBoxContainer.new()
		UI.gap(backs, 0.25)
		head.add_child(backs)
	var middle := HBoxContainer.new()
	middle.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(middle, 1.0)
	v.add_child(middle)
	var board := GridContainer.new()
	board.columns = 3
	board.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_grids.append(board)
	middle.add_child(board)
	var gauge := Gauge.new()
	gauge.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(gauge, 7.0, 9.0)
	gauge.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	middle.add_child(gauge)
	return {"panel": panel, "board": board, "name": who, "flag": flag, "light": light, "marks": marks,
			"gauge": gauge, "backs": backs}


# Between the tables: what is happening, the main deck and the last few moves.
func _make_centre() -> Control:
	var c := VBoxContainer.new()
	UI.min_size(c, 9.0)
	c.alignment = BoxContainer.ALIGNMENT_CENTER
	UI.gap(c, 0.6)
	_status = UI.text("", "name", UI.CYAN, true)
	_status.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	c.add_child(_status)
	var holder := CenterContainer.new()
	c.add_child(holder)
	var deck := Deck.new()
	UI.min_size(deck, BOARD_CARD + 0.4, BOARD_CARD * CARDS.ASPECT + 0.4)
	holder.add_child(deck)
	var caption := UI.text("Main deck", "caption")
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	c.add_child(caption)
	var feed := VBoxContainer.new()
	UI.gap(feed, 0.15)
	c.add_child(feed)
	_feed_old = UI.text("", "small", UI.DIM, true)
	feed.add_child(_feed_old)
	_feed_last = UI.text("", "small", UI.TEXT, true)
	feed.add_child(_feed_last)
	return c


# --- what the smoke and the player can see -------------------------------------------

func panel_visible() -> bool:
	return _root != null and _root.visible


# The stage the panel shows: wager, player_turn, opponent_turn, set_over, or "" when
# closed.
func stage() -> String:
	if not panel_visible():
		return ""
	return String(world.pazaak_view().get("stage", ""))


# The footer message: the core's refusal, or "Sending...".
func message_text() -> String:
	return _message.text if _message != null else ""


func status_text() -> String:
	return _status.text if _status != null else ""


# The last moves shown under the main deck.
func log_text() -> String:
	return _log_shown


func toast_text() -> String:
	return _toast.text if _toast_layer != null and _toast_layer.visible else ""


# The table's cards as text, "side" being "player" or "opponent": "[4][+3*]" and so on (the core's
# text, a star marking a card played from the hand).
func table_text(side: String) -> String:
	return _table_texts["player" if side == "player" else "opponent"]


# The figures over a table: "You  total 14  sets 1  STANDS".
func table_label(side: String) -> String:
	return _table_labels["player" if side == "player" else "opponent"]


func chooser_count() -> int:
	return _chooser_buttons.size()


func chosen_count() -> int:
	return _chosen.size()


func stake_value() -> int:
	return _stake_amount


func stake_max() -> int:
	return _stake_max


func hand_buttons() -> Array:
	return _hand_buttons


func start_disabled() -> bool:
	return _start.disabled


func end_turn_disabled() -> bool:
	return _end_turn.disabled


func stand_disabled() -> bool:
	return _stand.disabled


# --- what the buttons do ----------------------------------------------------------------


# The buttons' own handlers: Forfeit always asks first; in a tutorial match End turn and Stand ask
# when the move looks unwise; anything else sends the command at once. Returns the command id, or -1
# when it waits for the answer.
func request_end_turn() -> int:
	return _request("end_turn")


func request_stand() -> int:
	return _request("stand")


func request_quit() -> int:
	return _request("quit")


func _request(action: String) -> int:
	var reason := warning_for(action)
	if reason == "":
		return _send(action)
	_warn_action = action
	_warn_title.text = "Forfeit the match?" if action == "quit" else "Are you sure?"
	_warn_yes.text = "Forfeit" if action == "quit" else "Continue"
	_warn_text.text = reason
	_warn.visible = true
	UI.focus(_warn_no)
	return -1


# A hand card's button: in a tutorial match the core may want a question first.
func request_card(slot: int, minus: bool, two := false) -> int:
	_warn_card = [slot, minus, two]
	return _request("card")


func _send(action: String) -> int:
	match action:
		"card":
			return play_card(_warn_card[0], _warn_card[1], _warn_card[2])
		"end_turn":
			return end_turn()
		"stand":
			return stand()
	return quit()


# The question asked before `action` ("end_turn", "stand", "card" or "quit") on the table now, or an empty
# string when none is due.
func warning_for(action: String) -> String:
	var view: Dictionary = world.pazaak_view()
	if action == "quit":
		var stake := int(view.get("wager", 0)) if not view.is_empty() else 0
		if stake > 0:
			return "Forfeiting counts as a loss: you lose the match and the stake of %d credits." % stake
		return "Forfeiting counts as a loss: you lose the match."
	if view.is_empty() or not bool(view.get("tutorial", false)):
		return ""
	var total := int(view["player"]["total"])
	if action == "end_turn" and total >= TUTORIAL_END_TURN_AT:
		return "Your total is already %d. Ending your turn means drawing another card, which may take you over 20. End the turn anyway?" % total
	if action == "card" and total < int(view.get("card_warning_below", total)):
		return "Your total is only %d. Each side card can be played once in the whole match, so it may be better kept for later. Play it anyway?" % total
	if action == "stand" and total < TUTORIAL_STAND_BELOW:
		return "Your total is only %d. Standing now leaves the opponent plenty of room to beat you. Stand anyway?" % total
	return ""


func warning_visible() -> bool:
	return _warn != null and _warn.visible


# Answers the question: true goes ahead with the move, false drops it. Returns the command id, or
# -1 when nothing was sent.
func answer_warning(proceed: bool) -> int:
	var action := _warn_action
	_warn_action = ""
	_warn.visible = false
	if not proceed or action == "":
		return -1
	return _send(action)


func _build_warning() -> void:
	var made: Array = UI.modal(420.0)
	_warn = made[0]
	_warn.name = "TutorialWarning"
	_warn.visible = false
	_root.add_child(_warn)
	_warn_title = UI.text("Are you sure?", "name")
	made[1].add_child(_warn_title)
	_warn_text = UI.label("", UI.TEXT, true)
	made[1].add_child(_warn_text)
	var row := HBoxContainer.new()
	UI.gap(row, 0.6)
	row.alignment = BoxContainer.ALIGNMENT_END
	made[1].add_child(row)
	_warn_no = UI.primary("Go back", answer_warning.bind(false))
	_warn_no.name = "GoBack"
	row.add_child(_warn_no)
	_warn_yes = UI.button("Continue", answer_warning.bind(true))
	_warn_yes.name = "Continue"
	_warn_yes.alignment = HORIZONTAL_ALIGNMENT_CENTER
	row.add_child(_warn_yes)


# Chooses or releases the held card `index` for the side deck (what clicking it does).
# False when the index is not listed or the deck is full.
func toggle_card(index: int) -> bool:
	if index < 0 or index >= _chooser_buttons.size():
		return false
	var button := _chooser_buttons[index]
	if not button.button_pressed and _chosen.size() >= DECK_SIZE:
		return false
	button.button_pressed = not button.button_pressed
	return true


# Sets the stake, kept within what the match allows.
func set_stake(amount: int) -> void:
	_stake_amount = clampi(amount, _stake_min, _stake_max)
	_stake_label.text = str(_stake_amount)
	for chip in _chips.get_children():
		if chip is Button:
			chip.set_pressed_no_signal(int(chip.get_meta("amount", -1)) == _stake_amount)


# Hands the chosen cards to the core as the side deck and sends PazaakWager with the
# stake picked. The core validates the stake. Returns the command's id.
func start() -> int:
	if not _held.is_empty():
		var indices := PackedInt32Array()
		var keys := _chosen.keys()
		keys.sort()
		for k in keys:
			indices.append(k)
		world.pazaak_choose_side_deck(indices)
	_command = world.pazaak_wager(_stake_amount)
	_set_message("Sending...", false)
	return _command


func play_card(slot: int, minus: bool, two := false) -> int:
	_command = world.pazaak_play_card_as(slot, minus, two)
	_set_message("", false)
	return _command


func end_turn() -> int:
	_command = world.pazaak_end_turn()
	_set_message("", false)
	return _command


func stand() -> int:
	_command = world.pazaak_stand()
	_set_message("", false)
	return _command


func quit() -> int:
	_command = world.pazaak_quit()
	_set_message("", false)
	return _command


# --- the wiring ---------------------------------------------------------------------------

func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	if _toast_layer.visible and Time.get_ticks_msec() > _toast_until:
		_toast_layer.visible = false
	var open: bool = world.pazaak_open()
	if _was_open and not open:
		_show_result()
	_was_open = open
	_root.visible = open
	PAD_HUB.hold(self, open)
	if not open:
		_warn.visible = false
		_seen_serial = -1
		_view_hash = 0
		return
	var view: Dictionary = world.pazaak_view()
	if view.is_empty():
		return
	if world.pazaak_serial() != _seen_serial:
		_seen_serial = world.pazaak_serial()
		_begin(view)
	var h := view.hash()
	if h != _view_hash:
		_view_hash = h
		# A new view replaces a refusal shown for the one before.
		if bool(_message.get_meta("error", false)):
			_set_message("", false)
		_draw(view)
	_poll_answer()
	_keep_focus()


func _face(text: String, kind: String, width: float, interact: bool) -> Face:
	var face := Face.new(interact)
	face.text = text
	face.kind = kind
	UI.min_size(face, width, width * CARDS.ASPECT + (LIFT if interact else 0.0))
	return face


# A new match: read the cards held and choose the core's default deck.
func _begin(view: Dictionary) -> void:
	_command = -1
	_set_message("", false)
	_held = world.pazaak_cards_held()
	_chosen.clear()
	# Choose the cards of the side deck the next match would play (the chosen one, else
	# the default of the first ten held), matching each to a held card of its own kind.
	var taken := {}
	for card in world.pazaak_side_deck():
		for i in _held.size():
			if taken.has(i):
				continue
			if _held[i]["kind"] == card["kind"] and _held[i]["value"] == card["value"]:
				taken[i] = true
				_chosen[i] = true
				break
	UI.clear(_chooser)
	_chooser_buttons.clear()
	for i in _held.size():
		var face := _face(_held[i]["text"], _held[i]["kind"], CHOOSER_CARD, true)
		face.toggle_mode = true
		face.button_pressed = _chosen.has(i)
		face.toggled.connect(_on_card_toggled.bind(i))
		_explain(face, _held[i])
		_chooser.add_child(face)
		_chooser_buttons.append(face)
	var specials := _held.any(func(card: Dictionary) -> bool: return not PLAIN_KINDS.has(card["kind"]))
	_special_mix.visible = specials
	_mix_note.text = "Point at a special card to read what it does." if specials \
			else "A flip card plays as plus or minus: your pick."
	_update_chooser_note()
	_set_stake_range(int(view.get("max_bet", 0)))
	if view.get("stage", "") == "wager":
		Callable(UI, "focus").bind(_start).call_deferred()


# Shows what a special card does in the footer while `control` is pointed at or focused.
func _explain(control: Control, card: Dictionary) -> void:
	var help := String(card.get("help", ""))
	if help == "":
		return
	var show_help := func() -> void: _set_message(help, false)
	control.mouse_entered.connect(show_help)
	control.focus_entered.connect(show_help)
	control.mouse_exited.connect(_drop_help.bind(help))
	control.focus_exited.connect(_drop_help.bind(help))


func _drop_help(help: String) -> void:
	if _message.text == help:
		_set_message("", false)


func _on_card_toggled(on: bool, index: int) -> void:
	if on:
		if _chosen.size() >= DECK_SIZE:
			_chooser_buttons[index].set_pressed_no_signal(false)
			return
		_chosen[index] = true
	else:
		_chosen.erase(index)
	_update_chooser_note()


# The stake's range: 1 to the most that can be staked, or nothing to pick on a free match. The quick
# amounts are rebuilt when the most changes.
func _set_stake_range(most: int) -> void:
	var changed := most != _stake_max or _chips.get_child_count() == 0
	_stake_max = most
	_stake_min = mini(1, most)
	_stake_row.visible = most > 0
	_chips.visible = most > 0
	if changed:
		UI.clear(_chips)
		var amounts: Array = []
		for a in QUICK_STAKES:
			if a < most:
				amounts.append(a)
		amounts = amounts.slice(maxi(0, amounts.size() - 3))
		for a in amounts:
			_chips.add_child(_chip(str(a), a))
		if most > 0:
			_chips.add_child(_chip("Max %d" % most, most))
	set_stake(_stake_amount)


func _chip(content: String, amount: int) -> Button:
	var b := UI.tab(content, func() -> void: set_stake(amount))
	b.set_meta("amount", amount)
	return b


# Ten cards when ten are held, else all that are.
func _deck_complete() -> bool:
	return _held.is_empty() or _chosen.size() == mini(DECK_SIZE, _held.size())


func _update_chooser_note() -> void:
	if _start != null:
		_start.disabled = not _deck_complete()
	var counts := {"plus": 0, "minus": 0, "flip": 0}
	var specials := 0
	var keys := _chosen.keys()
	keys.sort()
	UI.clear(_tray)
	for k in keys:
		var card: Dictionary = _held[k]
		if PLAIN_KINDS.has(card["kind"]):
			counts[card["kind"]] += 1
		else:
			specials += 1
		var face := _face(card["text"], card["kind"], TRAY_CARD, false)
		face.small = true
		_tray.add_child(face)
	for i in range(keys.size(), DECK_SIZE):
		var place := Place.new()
		UI.min_size(place, TRAY_CARD, TRAY_CARD * CARDS.ASPECT)
		_tray.add_child(place)
	_mix["plus"].text = "%d plus" % counts["plus"]
	_mix["minus"].text = "%d minus" % counts["minus"]
	_mix["flip"].text = "%d flip" % counts["flip"]
	_mix["double"].text = "%d special" % specials
	_tray_title.text = "SIDE DECK · %d OF %d" % [_chosen.size(), DECK_SIZE]
	if _held.is_empty():
		_chooser_note.text = "No Pazaak cards are held: you play without a side deck."
	else:
		_chooser_note.text = "Click a held card to choose or release it."


func _draw(view: Dictionary) -> void:
	var stage_name: String = view["stage"]
	_stats["set"].text = str(view["set"])
	_stats["wager"].text = str(view["wager"])
	_stats["credits"].text = str(view["credits"])
	_stats["deck"].text = str(view["opponent_deck"])
	_tutorial.text = "Tutorial match" if view["tutorial"] else ""
	var wagering := stage_name == "wager"
	_wager_box.visible = wagering
	_play_box.visible = not wagering
	if wagering:
		_set_stake_range(int(view["max_bet"]))
		if int(view["max_bet"]) > 0:
			_stake_note.text = "From 1 to %d. The call allows %d and you have %d credits." % [
				view["max_bet"], view["max_wager"], view["credits"]]
		else:
			_stake_note.text = "No stake on this match."
		_start.disabled = not _deck_complete()
		_log_shown = ""
		return
	_draw_table("opponent", "Opponent", view["opponent"], view["opponent_hand_left"], stage_name == "opponent_turn")
	_draw_table("player", "You", view["player"], -1, stage_name == "player_turn")
	var turn := {
		"player_turn": "Your turn",
		"opponent_turn": "The opponent is playing...",
		"set_over": "The set is over: %s." % _last_set_words(view["last_set"]),
	}
	_status.text = turn.get(stage_name, "")
	_draw_hand(view)
	_end_turn.disabled = not view["can_end_turn"]
	_stand.disabled = not view["can_stand"]
	_set_main_action(view)
	var lines: Array = world.pazaak_log()
	var tail := lines.slice(maxi(0, lines.size() - FEED_LINES))
	_log_shown = "\n".join(tail)
	_feed_last.text = String(tail.back()) if not tail.is_empty() else ""
	_feed_old.text = "\n".join(tail.slice(0, maxi(0, tail.size() - 1)))
	_feed_old.visible = _feed_old.text != ""


# Stand takes the main action's look when the table puts the player on the limit, or ahead of an
# opponent who stands; otherwise End turn is the main action. Only the look changes.
func _set_main_action(view: Dictionary) -> void:
	var mine: Dictionary = view["player"]
	var theirs: Dictionary = view["opponent"]
	var stand_first: bool = view["can_stand"] and (int(mine["total"]) == TARGET
			or (bool(theirs["standing"]) and int(mine["total"]) > int(theirs["total"]) and int(mine["total"]) <= TARGET))
	_stand.theme_type_variation = "PrimaryButton" if stand_first else ""
	_end_turn.theme_type_variation = "" if stand_first else "PrimaryButton"


func _last_set_words(outcome: String) -> String:
	match outcome:
		"player":
			return "you won it"
		"opponent":
			return "the opponent won it"
		"tie":
			return "a tie, it is played again"
	return "no result"


func _draw_table(side: String, who: String, table: Dictionary, hand_left: int, active: bool) -> void:
	var s: Dictionary = _sides[side]
	_table_labels[side] = "%s   total %d   sets won %d%s%s" % [
		who, table["total"], table["sets_won"],
		"   STANDS" if table["standing"] else "",
		("   hand %d" % hand_left) if hand_left >= 0 else ""]
	(s["gauge"] as Gauge).total = int(table["total"])
	(s["marks"] as Marks).won = int(table["sets_won"])
	(s["light"] as TurnLight).on = active
	s["flag"].text = "STANDS" if table["standing"] else ""
	if active:
		UI.frame(s["panel"], UI.DEEP, UI.CYAN, 1.5, 0.9, 0.9, Color(UI.CYAN, 0.18))
	else:
		UI.frame(s["panel"], UI.DEEP, UI.LINE, 1.0, 0.9, 0.9)
	var backs: HBoxContainer = s["backs"]
	if backs != null:
		UI.clear(backs)
		for i in maxi(hand_left, 0):
			backs.add_child(_face("", "back", BACK_CARD, false))
	var board: GridContainer = s["board"]
	UI.clear(board)
	var text := ""
	var cards: Array = table["cards"]
	for i in cards.size():
		var card: Dictionary = cards[i]
		text += "[%s]" % card["text"]
		var face := _face(card["text"], CARDS.table_kind(card["text"], card["from_hand"]), BOARD_CARD, false)
		# The card just drawn by the side whose turn it is.
		face.fresh = active and i == cards.size() - 1 and not card["from_hand"]
		board.add_child(face)
	for i in range(cards.size(), BOARD_PLACES):
		var place := Place.new()
		UI.min_size(place, BOARD_CARD, BOARD_CARD * CARDS.ASPECT)
		board.add_child(place)
	_table_texts[side] = text


func _draw_hand(view: Dictionary) -> void:
	UI.clear(_hand)
	_hand_buttons.clear()
	var slot := 0
	# A variable card's two rows of buttons must not stretch the cards beside it.
	var tall: bool = view["hand"].any(func(c: Dictionary) -> bool: return c["kind"] == "variable")
	for card in view["hand"]:
		var off: bool = card["used"] or not view["can_play_card"]
		_drop_help(String(card.get("help", "")))
		if card["kind"] == "flip" or card["kind"] == "tiebreaker":
			_hand.add_child(_signed_card(card, slot, off, SIGNS))
		elif card["kind"] == "variable":
			_hand.add_child(_signed_card(card, slot, off, SIGNS_AND_SIZES))
		else:
			var face := _face(card["text"], card["kind"], HAND_CARD, true)
			face.disabled = off
			if tall:
				face.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
			face.pressed.connect(request_card.bind(slot, card["kind"] == "minus"))
			_explain(face, card)
			_hand.add_child(face)
			_hand_buttons.append([slot, card["kind"] == "minus", face, false])
		slot += 1
	if view["hand"].is_empty():
		_hand.add_child(UI.empty("No side-deck cards"))


# A card whose holder chooses its sign: its face, with a + and a - button under it that play it with
# that sign, and a second pair for the 2 of a variable card (`ways`). Hovering one shows it on the face.
func _signed_card(card: Dictionary, slot: int, off: bool, ways: Array) -> Control:
	var box := VBoxContainer.new()
	UI.gap(box, 0.2)
	var face := _face(card["text"], card["kind"], HAND_CARD, true)
	face.focus_mode = Control.FOCUS_NONE
	face.mouse_filter = Control.MOUSE_FILTER_IGNORE
	face.faded = off
	box.add_child(face)
	for way_row in ways:
		var signs := HBoxContainer.new()
		UI.gap(signs, 0.15)
		box.add_child(signs)
		for way in way_row:
			signs.add_child(_way_button(card, slot, off, face, way[0], way[1]))
	return box


func _way_button(card: Dictionary, slot: int, off: bool, face: Face, minus: bool, two: bool) -> Button:
	var amount: int = (2 if two else 1) if card["kind"] == "variable" else card["value"]
	var sign_text: String = ("-%d" if minus else "+%d") % amount
	var b := UI.button(sign_text, request_card.bind(slot, minus, two))
	b.alignment = HORIZONTAL_ALIGNMENT_CENTER
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.min_size(b, 0.0, 1.8)
	b.disabled = off
	b.add_theme_color_override("font_color", UI.ERROR.lerp(UI.TEXT, 0.4) if minus else UI.FP.lerp(UI.TEXT, 0.45))
	var preview := func(on: bool) -> void:
		face.shown = sign_text if on else ""
		face.lit = on and not b.disabled
		face.queue_redraw()
	b.mouse_entered.connect(preview.bind(true))
	b.mouse_exited.connect(preview.bind(false))
	b.focus_entered.connect(preview.bind(true))
	b.focus_exited.connect(preview.bind(false))
	_explain(b, card)
	_hand_buttons.append([slot, minus, b, two])
	return b


# The core's answer to the last command: a refusal is shown in its words.
func _poll_answer() -> void:
	if _command < 0:
		return
	var result: Dictionary = world.pazaak_result(_command)
	var state: String = result.get("state", "pending")
	if state == "pending":
		return
	_command = -1
	if state == "accepted":
		_set_message("", false)
		_view_hash = 0  # redraw the stage sentence
		return
	var text: String = result.get("text", "")
	if text == "":
		text = "Refused (%s)." % result.get("reason", state)
	_set_message(text, true)


func _set_message(text: String, error: bool) -> void:
	_message.text = text
	_message.set_meta("error", error)
	_message.add_theme_color_override("font_color", UI.ERROR if error else UI.DIM)


func _show_result() -> void:
	var ended: Dictionary = world.pazaak_last_end()
	if ended.is_empty():
		return
	var words := {"won": "You won the match.", "lost": "You lost the match.", "quit": "You forfeited the match."}
	var text: String = words.get(ended["end"], "The match is over.")
	if ended["wager"] > 0:
		text += " Stake %d, credits now %d." % [ended["wager"], ended["credits"]]
	_toast.text = text
	_toast_layer.visible = true
	_toast_until = Time.get_ticks_msec() + 5000


# Esc never closes the panel; only the match ending does. While a question is open, Esc answers
# it with Go back.
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not panel_visible():
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		if warning_visible():
			answer_warning(false)
		get_viewport().set_input_as_handled()
	elif event is InputEventJoypadButton and event.pressed and event.button_index == JOY_BUTTON_X:
		swap_sign()
		get_viewport().set_input_as_handled()


# X: from one sign of a card to the other, the size kept.
func swap_sign() -> void:
	var focused := get_viewport().gui_get_focus_owner()
	for entry in _hand_buttons:
		if entry[2] == focused:
			for other in _hand_buttons:
				if other[0] == entry[0] and other[1] != entry[1] and other[3] == entry[3] and not (other[2] as Button).disabled:
					UI.focus(other[2])
					return


# Every redraw rebuilds the hand, which drops the focus: with a pad it goes to the first playable card, else the
# End turn or Stand button, so the table stays reachable without a mouse.
func _keep_focus() -> void:
	if not PAD_HUB.using_pad() or warning_visible() or stage() == "":
		return
	var owner := get_viewport().gui_get_focus_owner()
	if owner != null and _root.is_ancestor_of(owner) and owner.is_visible_in_tree():
		return
	for entry in _hand_buttons:
		if not (entry[2] as Button).disabled:
			UI.focus(entry[2])
			return
	for b in [_end_turn, _stand, _start]:
		if b.is_visible_in_tree() and not b.disabled:
			UI.focus(b)
			return
