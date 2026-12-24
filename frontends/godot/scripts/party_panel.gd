# SPDX-License-Identifier: GPL-3.0-or-later
#
# The party selection screen (protocol v11, ADR-0027 amendment 1). A workspace screen
# (specs/ui-design-language.md section 6): the companions as cards on the right, the party chosen so
# far and the actions on the left. Presentation only: the core owns the screen. It is shown exactly
# while the core's play context is the party selection screen and lists the slots the core reports
# (the NPC id, "forced" and "selectable" flags, and the display data the adapter adds: `name`, and a
# `portrait` PNG path, empty when none) and its 3D model. A slot with no name is shown as "Companion n"; one with no portrait
# shows the head glyph. The panel sends ChooseParty with the chosen NPC ids or CancelPartySelection.
# The forced slots are chosen and locked, the slots the core says are not selectable are dimmed and
# cannot be chosen, and Cancel is offered only while no slot is forced. The core validates both
# commands (the HUD's "last result" shows a refusal); the panel never decides one. The Stances list on
# the left follows the cards: the player character, then each companion chosen now, whether or not it is in
# the party yet. A companion's stance is kept by the core for its party-table slot (ADR-0056 decision 14:
# the slot's `stance`, `set_party_slot_stance`), so one set here is the one it fights with after Confirm. Esc does not
# close it: only Cancel does, when the core allows it. The scene holds the core's clock while the
# panel is open (CotoroidWorld.set_hold_clock_for_screens).
#
# Manage mode (P, `open_party`): the same panel with no core selection behind it. It looks like the story's
# selection: each current party member (the leader first) is a large card with the member's 3D model, name,
# level, hit points and Force points (the Force row only when the member has any) and the four stance buttons
# under it. Clicking the card's model (or Enter or Space on the focused card) opens that member's character
# sheet; "View sheet" shows over the model while the card is hovered or focused. The left card, the companion
# cards, the counter, Confirm and Cancel are hidden, and no ChooseParty or CancelPartySelection is ever sent.
# It opens where the other player screens do (in
# combat too) and holds the clock the way they do, with `set_inventory_open` (a windowed scene stops the
# world; the tactical pause the player may have set is never touched, so nothing needs restoring). P or
# Esc closes it. The party itself changes only when the story opens the real selection.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

const UI := preload("res://scripts/ui_kit.gd")
const MODEL_VIEW := preload("res://scripts/inv_model_view.gd")
const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const MODEL_PREFETCH := preload("res://scripts/model_prefetch.gd")
const EMITTERS := preload("res://scripts/emitters.gd")

# A CotoroidWorld (untyped so that the interface gallery can pass a stand-in).
var world

var _root: Control
var _count: BoxContainer
var _title: Label
var _flow: HFlowContainer
var _chosen_list: VBoxContainer
var _note: Label
var _confirm: Button
var _cancel: Button
var _boxes: Array[Button] = []
var _names: Array[String] = []
var _npcs := PackedInt32Array()
# Each card's creature in the area (an entity index, -1 for none), by card.
var _slot_entities := PackedInt32Array()
var _max_picks := 0
var _seen_serial := -1
var _shown_picks := PackedInt32Array()
var _shown_max := -1
var _builder: RefCounted = null
# Manage mode: shown by P with no core selection open (see the header). `_via_sheet` is set while the
# character sheet (or the level-up wizard it can open) is up over the panel, which is hidden meanwhile.
var _manage := false
var _via_sheet := false
# The CharacterSheet; empty, the host scene's `_sheet` is used (a stand-in or smoke may set it).
var sheet = null
var _right: Control
var _left: Control
# Manage mode's pane: the note, the Smart hint and the row of member cards (`_member_cards` by entity).
var _manage_pane: Control
var _manage_hint: Label
var _member_row: HBoxContainer
var _member_cards := {}
var _chosen_head: Control
var _manage_note: Label
var _close_button: Button
var _hints_select: Control
var _hints_manage: Control
# The cards still waiting for their 3D model: [card, slot] pairs, at most one built per frame after the
# frame that showed the screen. Done in the opening frame, the building held the previous picture, which
# in a story opening is the black of a fade, for up to a second before the screen was drawn at all.
# The cards show their portrait meanwhile.
var _model_queue: Array = []
# Reading a companion's model files is most of that work, so worker threads read them
# (model_prefetch.gd), several companions at once, and a card is built once its own files are in:
# the parses under way ([prefetch, its paths]), and the files of each template (`_files_of`).
var _parses: Array = []
var _template_files := {}
# Off when headless, as in module.gd: the dummy renderer's tables are not safe on several threads.
var _parse_ahead := DisplayServer.get_name() != "headless"

## The stances offered per party member (ADR-0056 phase 5), as [id, label, tooltip].
const STANCES := [
	["balanced", "Balanced", "Balanced: the default."],
	["aggressive", "Aggressive", "Aggressive: spends Force freely, heals only below 25%, never retreats."],
	["support", "Support", "Support: heals at 70%, buffs others first, favours holds."],
	["conserve", "Conserve", "Conserve: keeps packs and stims for emergencies, spends Force only on holds."],
]
# The tactics list in the left card, the stance buttons by row, and what the list was built from. A row's key is
# the member's entity index, or in the selection a chosen companion's `slot_key` (`_stance_slots` has its NPC id).
var _tactics_box: VBoxContainer
var _stance_buttons := {}
var _stance_slots := {}
var _tactics_sig := ""
var _tactics_smart := true
var _tactics_hint: Label
# Seconds until the stance list is read again (it polls the core four times a second, not every frame).
var _tactics_wait := 0.0
# How long the opening frame may spend building the models of members already in the area (microseconds).
const IMMEDIATE_BUDGET_USEC := 25000
# Microseconds each card's model took to build (`_show_model`), in build order, and the last `_fill`; read by the smoke test.
var model_usec: Array = []
var fill_usec := 0


## One companion: the 3D model (the portrait when there is none) over a name and a word for its state. A toggle in the chosen state
## while picked; a forced slot is picked and disabled, one that cannot be chosen is disabled and faded.
class Card:
	extends Button

	var title := ""
	var portrait: Texture2D = null
	var view: Control = null
	var _badges: Control = null
	var forced := false
	var locked := false
	var hover := 0.0:
		set(v):
			hover = v
			queue_redraw()
	var _tween: Tween

	func _init() -> void:
		toggle_mode = true
		focus_mode = Control.FOCUS_ALL
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(state, StyleBoxEmpty.new())
		for c in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color", "font_focus_color", "font_disabled_color"]:
			add_theme_color_override(c, Color.TRANSPARENT)
		mouse_entered.connect(_glow.bind(1.0))
		mouse_exited.connect(func() -> void: _glow(1.0 if has_focus() else 0.0))
		focus_entered.connect(_glow.bind(1.0))
		focus_exited.connect(func() -> void: _glow(1.0 if is_hovered() else 0.0))
		toggled.connect(func(_on: bool) -> void: queue_redraw())

	func _glow(to: float) -> void:
		if disabled:
			return
		if _tween != null and _tween.is_valid():
			_tween.kill()
		if not is_inside_tree():
			hover = to
			return
		_tween = create_tween()
		_tween.tween_property(self, "hover", to, 0.12)

	# The picture's rectangle: most of the card, above the name and the state word.
	func _well() -> Rect2:
		var pad := float(UI.u) * 0.7
		return Rect2(pad, pad, size.x - pad * 2.0, size.y - pad * 2.0 - float(UI.u) * 3.2)

	## Puts `model_view` in the picture's rectangle. Clicks go through to the card.
	func hold_view(model_view: Control) -> void:
		view = model_view
		view.mouse_filter = Control.MOUSE_FILTER_IGNORE
		view.modulate.a = 0.5 if (locked and not forced) else 1.0
		add_child(view)
		move_child(view, 0)
		_place_view()

	func _ready() -> void:
		_badges = Control.new()
		_badges.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_badges.set_anchors_preset(Control.PRESET_FULL_RECT)
		_badges.draw.connect(_draw_badges)
		add_child(_badges)
		resized.connect(_place_view)
		toggled.connect(func(_on: bool) -> void: _badges.queue_redraw())

	func _place_view() -> void:
		if view != null:
			var well := _well()
			view.position = well.position
			view.size = well.size
		if _badges != null:
			_badges.queue_redraw()

	## The part of a `source`-sized picture that fills a `target`-sized rectangle at the picture's own aspect (crop to cover, centred),
	## so a square portrait in a tall well is cut at the sides, never stretched.
	static func cover_region(source: Vector2, target: Vector2) -> Rect2:
		if source.x <= 0.0 or source.y <= 0.0 or target.x <= 0.0 or target.y <= 0.0:
			return Rect2(Vector2.ZERO, source)
		var scale := maxf(target.x / source.x, target.y / source.y)
		var part := target / scale
		return Rect2((source - part) * 0.5, part)

	func has_model() -> bool:
		return view != null and view.has_model()

	func _draw_badges() -> void:
		var u := float(UI.u)
		var well := _well()
		var badge := u * 1.3
		if button_pressed:
			var b := Rect2(well.end.x - badge - u * 0.25, well.position.y + u * 0.25, badge, badge)
			_badges.draw_rect(b, UI.GOLD)
			_badges.draw_polyline(PackedVector2Array([b.position + b.size * Vector2(0.22, 0.52), b.position + b.size * Vector2(0.43, 0.72),
					b.position + b.size * Vector2(0.78, 0.28)]), UI.DEEP, 2.0, true)
		if forced:
			var b := Rect2(well.position.x + u * 0.25, well.position.y + u * 0.25, badge, badge)
			_badges.draw_rect(b, UI.DEEP)
			_badges.draw_rect(b, UI.GOLD, false, 1.0)
			var body := Rect2(b.position + b.size * Vector2(0.27, 0.46), b.size * Vector2(0.46, 0.34))
			_badges.draw_rect(body, UI.GOLD)
			_badges.draw_arc(b.position + b.size * Vector2(0.5, 0.46), b.size.x * 0.15, PI, TAU, 10, UI.GOLD, 1.5, true)

	func state_word() -> String:
		if forced:
			return "Required"
		if locked:
			return "Unavailable"
		return "Chosen" if button_pressed else "Available"

	func _faded(c: Color, fade: float) -> Color:
		return Color(c, c.a * fade)

	func _draw() -> void:
		var u := float(UI.u)
		var r := Rect2(Vector2.ZERO, size)
		var chosen := button_pressed
		var fade := 0.5 if (locked and not forced) else 1.0
		var h := 0.0 if disabled else hover
		var fill := UI.REST_FILL.lerp(UI.HOVER_FILL, h)
		var line := UI.LINE.lerp(UI.CYAN, h)
		var glow := Color(UI.CYAN, 0.16 * h)
		if chosen:
			fill = UI.CHOSEN_FILL
			line = UI.GOLD
			glow = Color(UI.GOLD, 0.14)
		var pts := UI.BOX.chamfer(r.grow(-1.0), u * 0.9)
		draw_colored_polygon(pts, _faded(fill, fade))
		var closed := pts.duplicate()
		closed.append(pts[0])
		if glow.a > 0.01:
			draw_polyline(closed, glow, 5.0, true)
		draw_polyline(closed, _faded(line, fade), 1.6 if (chosen or h > 0.5) else 1.1, true)
		if has_focus():
			var inner := UI.BOX.chamfer(r.grow(-u * 0.3), u * 0.6)
			inner.append(inner[0])
			draw_polyline(inner, UI.CYAN, 1.5, true)
		var pad := u * 0.7
		var well := _well()
		var side := well.size.x
		draw_rect(well, _faded(UI.DEEP, fade))
		if has_model():
			pass
		elif portrait != null:
			var inner := well.grow(-1.0)
			draw_texture_rect_region(portrait, inner, cover_region(portrait.get_size(), inner.size), Color(1, 1, 1, fade))
		else:
			UI.draw_glyph(self, "head", well.grow(-side * 0.12), Color(UI.STEEL, 0.7 * fade), 1.6)
		draw_rect(well, _faded(Color(UI.LINE, 0.8), fade), false, 1.0)
		var avail := size.x - pad * 2.0
		var fs := maxi(int(u * 1.15), UI.MIN_TEXT)
		var nf := UI.font(700.0, fs * 0.03)
		var shown := UI.fit(nf, fs, title, avail)
		var nw := nf.get_string_size(shown, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
		draw_string(nf, Vector2((size.x - nw) * 0.5, well.end.y + u * 0.4 + fs * 0.85), shown, HORIZONTAL_ALIGNMENT_LEFT, -1, fs,
				_faded(UI.GOLD if chosen else UI.TEXT, fade))
		var cs := maxi(int(u * 0.72), UI.MIN_TEXT)
		var cf := UI.font(600.0, cs * 0.1)
		var word := state_word().to_upper()
		var ww := cf.get_string_size(word, HORIZONTAL_ALIGNMENT_LEFT, -1, cs).x
		var word_colour := UI.GOLD if (chosen or forced) else (UI.DIM if locked else UI.STEEL)
		draw_string(cf, Vector2((size.x - ww) * 0.5, size.y - pad * 0.85), word, HORIZONTAL_ALIGNMENT_LEFT, -1, cs, _faded(word_colour, fade))


## One member of the current party on the manage screen (P): the 3D model over the name, the level and the hit and Force points.
## A plain button, not a toggle: pressing it opens the member's character sheet. "View sheet" shows over the picture while the
## card is hovered or focused. The stance buttons sit under the card, outside it. Presentation only.
class MemberCard:
	extends Card

	var level := 0
	var leader := false
	var alive := true
	var levelup := false
	var hp := 0
	var max_hp := 0
	var fp := 0
	var max_fp := 0

	func _init() -> void:
		super()
		toggle_mode = false

	func set_vitals(new_hp: int, new_max_hp: int, new_fp: int, new_max_fp: int, new_alive: bool) -> void:
		if new_hp == hp and new_max_hp == max_hp and new_fp == fp and new_max_fp == max_fp and new_alive == alive:
			return
		hp = new_hp
		max_hp = new_max_hp
		fp = new_fp
		max_fp = new_max_fp
		alive = new_alive
		if view != null:
			view.modulate.a = 1.0 if alive else 0.5
		queue_redraw()

	# The text and the bars under the picture.
	func _info_height() -> float:
		return float(UI.u) * 5.4

	func _well() -> Rect2:
		var pad := float(UI.u) * 0.7
		return Rect2(pad, pad, size.x - pad * 2.0, size.y - pad * 2.0 - _info_height())

	func hp_text() -> String:
		return "%d/%d" % [hp, max_hp]

	func fp_text() -> String:
		return "%d/%d" % [fp, max_fp]

	func _draw_badges() -> void:
		if hover < 0.05:
			return
		var u := float(UI.u)
		var well := _well()
		var fs := maxi(int(u * 0.95), UI.MIN_TEXT)
		var f := UI.font(700.0, fs * 0.03)
		var band := Rect2(well.position.x, well.end.y - u * 2.0, well.size.x, u * 2.0)
		_badges.draw_rect(band, Color(UI.DEEP, 0.85 * hover))
		var label := UI.fit(f, fs, "▸ View sheet", band.size.x - u * 0.6)
		var w := f.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
		_badges.draw_string(f, Vector2(band.position.x + (band.size.x - w) * 0.5, band.position.y + (band.size.y + fs * 0.7) * 0.5), label,
				HORIZONTAL_ALIGNMENT_LEFT, -1, fs, Color(UI.CYAN, hover))

	func _bar(label: String, value: String, ratio: float, colour: Color, y: float, fade: float) -> void:
		var u := float(UI.u)
		var pad := u * 0.7
		var fs := maxi(int(u * 0.72), UI.MIN_TEXT)
		var f := UI.font(600.0, fs * 0.1)
		var label_w := u * 1.6
		var value_w := u * 4.2
		draw_string(f, Vector2(pad, y + u * 0.75), label, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, _faded(UI.DIM, fade))
		var vw := f.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs).x
		draw_string(f, Vector2(size.x - pad - vw, y + u * 0.75), value, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, _faded(UI.TEXT, fade))
		var bar := Rect2(pad + label_w, y + u * 0.2, size.x - pad * 2.0 - label_w - value_w, u * 0.5)
		draw_rect(bar, _faded(UI.DEEP, fade))
		draw_rect(Rect2(bar.position, Vector2(bar.size.x * clampf(ratio, 0.0, 1.0), bar.size.y)), _faded(colour, fade))
		draw_rect(bar, _faded(Color(UI.LINE, 0.7), fade), false, 1.0)

	func _draw() -> void:
		var u := float(UI.u)
		var r := Rect2(Vector2.ZERO, size)
		var fade := 1.0 if alive else 0.5
		var h := hover
		var fill := UI.REST_FILL.lerp(UI.HOVER_FILL, h)
		var line := UI.LINE.lerp(UI.CYAN, h)
		var pts := UI.BOX.chamfer(r.grow(-1.0), u * 0.9)
		draw_colored_polygon(pts, _faded(fill, fade))
		var closed := pts.duplicate()
		closed.append(pts[0])
		if h > 0.01:
			draw_polyline(closed, Color(UI.CYAN, 0.16 * h), 5.0, true)
		draw_polyline(closed, _faded(line, fade), 1.6 if h > 0.5 else 1.1, true)
		if has_focus():
			var inner := UI.BOX.chamfer(r.grow(-u * 0.3), u * 0.6)
			inner.append(inner[0])
			draw_polyline(inner, UI.CYAN, 1.5, true)
		var pad := u * 0.7
		var well := _well()
		draw_rect(well, _faded(UI.DEEP, fade))
		if has_model():
			pass
		elif portrait != null:
			var inside := well.grow(-1.0)
			draw_texture_rect_region(portrait, inside, cover_region(portrait.get_size(), inside.size), Color(1, 1, 1, fade))
		else:
			UI.draw_glyph(self, "head", well.grow(-well.size.x * 0.12), Color(UI.STEEL, 0.7 * fade), 1.6)
		draw_rect(well, _faded(Color(UI.LINE, 0.8), fade), false, 1.0)
		# Name (with a leader marker) on the left, the level on the right.
		var fs := maxi(int(u * 1.15), UI.MIN_TEXT)
		var nf := UI.font(700.0, fs * 0.03)
		var cs := maxi(int(u * 0.8), UI.MIN_TEXT)
		var cf := UI.font(600.0, cs * 0.1)
		var tag := "Level up" if levelup else ("Lv %d" % level if level > 0 else "")
		var tag_w := cf.get_string_size(tag, HORIZONTAL_ALIGNMENT_LEFT, -1, cs).x if tag != "" else 0.0
		var base := well.end.y + u * 0.35 + fs * 0.85
		var shown := UI.fit(nf, fs, title, size.x - pad * 2.0 - tag_w - u * 0.5)
		draw_string(nf, Vector2(pad, base), shown, HORIZONTAL_ALIGNMENT_LEFT, -1, fs, _faded(UI.TEXT, fade))
		if tag != "":
			draw_string(cf, Vector2(size.x - pad - tag_w, base), tag, HORIZONTAL_ALIGNMENT_LEFT, -1, cs, _faded(UI.GOLD if levelup else UI.STEEL, fade))
		if leader:
			var ls := maxi(int(u * 0.6), UI.MIN_TEXT)
			var lf := UI.font(600.0, ls * 0.1)
			draw_string(lf, Vector2(pad, base + ls + u * 0.1), "LEADER", HORIZONTAL_ALIGNMENT_LEFT, -1, ls, _faded(UI.STEEL, fade))
		var y := base + u * 1.0
		_bar("HP", hp_text(), float(hp) / float(max_hp) if max_hp > 0 else 0.0, UI.HP, y + (u * 0.5 if leader else 0.0), fade)
		if max_fp > 0:
			_bar("FP", fp_text(), float(fp) / float(max_fp), UI.FP, y + u * 1.2 + (u * 0.5 if leader else 0.0), fade)


func setup(w) -> void:
	world = w
	name = "PartySelection"
	# Above the HUD text and the other panels.
	layer = 10
	var made: Dictionary = UI.workspace("Party selection", Callable(self, "close_manage"))
	_root = made["root"]
	_close_button = made["close_button"]
	_close_button.visible = false
	_title = made["title"]
	_root.visible = false
	add_child(_root)
	_count = UI.stat_inline("0 / 0", "Chosen")
	made["top"].add_child(_count)
	_hints_select = HBoxContainer.new()
	made["hints"].add_child(_hints_select)
	UI.key_hints(_hints_select, [[&"ui_move", "Move"], [&"ui_accept", "Choose or release"]])
	_hints_manage = HBoxContainer.new()
	_hints_manage.visible = false
	made["hints"].add_child(_hints_manage)
	UI.key_hints(_hints_manage, [[&"ui_move", "Move"], [[KEYMAP.OPEN_PARTY, KEYMAP.CLOSE_PANEL], "Close"]])
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	made["body"].add_child(panes)

	# Left: who is in the party so far, and the actions.
	var card: Array = UI.card()
	UI.min_size(card[0], 17.0)
	_left = card[0]
	panes.add_child(card[0])
	card[1].add_child(UI.text("Your party", "name"))
	_chosen_head = UI.section("Chosen companions")
	card[1].add_child(_chosen_head)
	_chosen_list = VBoxContainer.new()
	UI.gap(_chosen_list, 0.25)
	card[1].add_child(_chosen_list)
	card[1].add_child(UI.section("Stances"))
	var tactics_scroll := ScrollContainer.new()
	tactics_scroll.follow_focus = true
	tactics_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tactics_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	card[1].add_child(tactics_scroll)
	_tactics_box = VBoxContainer.new()
	_tactics_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_tactics_box, 0.4)
	tactics_scroll.add_child(_tactics_box)
	_note = UI.text("", "small", UI.DIM, true)
	card[1].add_child(_note)
	_confirm = UI.primary("Confirm", confirm)
	card[1].add_child(_confirm)
	_cancel = UI.button("Cancel", cancel)
	_cancel.alignment = HORIZONTAL_ALIGNMENT_CENTER
	card[1].add_child(_cancel)

	# Manage mode's pane: the party as cards.
	_manage_pane = VBoxContainer.new()
	_manage_pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_manage_pane.visible = false
	UI.gap(_manage_pane, 0.5)
	panes.add_child(_manage_pane)
	_manage_pane.add_child(UI.section("Party"))
	_manage_note = UI.text("Your party can be changed when the game offers a party selection, such as when leaving a base.", "small", UI.DIM, true)
	_manage_pane.add_child(_manage_note)
	_manage_hint = UI.text("Stances need Party tactics set to Smart (Settings).", "small", UI.WARN, true)
	_manage_hint.visible = false
	_manage_pane.add_child(_manage_hint)
	var manage_scroll := ScrollContainer.new()
	manage_scroll.follow_focus = true
	manage_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	manage_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_manage_pane.add_child(manage_scroll)
	var centre := CenterContainer.new()
	centre.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	manage_scroll.add_child(centre)
	_member_row = HBoxContainer.new()
	centre.add_child(_member_row)

	# Right: the companions.
	var right := VBoxContainer.new()
	_right = right
	right.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(right, 0.5)
	panes.add_child(right)
	right.add_child(UI.section("Companions"))
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	right.add_child(scroll)
	_flow = HFlowContainer.new()
	_flow.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(_flow)
	var previous: Callable = _root.get_meta("ui_on_unit")
	var apply := func() -> void:
		_flow.add_theme_constant_override("h_separation", int(0.7 * UI.u))
		_flow.add_theme_constant_override("v_separation", int(0.7 * UI.u))
		_member_row.add_theme_constant_override("separation", int(0.9 * UI.u))
	_root.set_meta("ui_on_unit", func() -> void:
		previous.call()
		apply.call())
	apply.call()


func panel_visible() -> bool:
	return _root != null and _root.visible


## Whether manage mode is on (the panel may be hidden meanwhile by the character sheet).
func manage_open() -> bool:
	return _manage


## Whether the panel is the player's: manage mode is on or the core's selection is open (a sheet over it counts).
func is_open() -> bool:
	return _manage or (world != null and world.has_module() and world.party_screen_open())


# The NPC ids that are chosen, in row order (the order they join).
func picked() -> PackedInt32Array:
	var out := PackedInt32Array()
	for i in _boxes.size():
		if _boxes[i].button_pressed:
			out.append(_npcs[i])
	return out


func confirm() -> int:
	return world.choose_party(picked())


func cancel() -> int:
	return world.cancel_party_selection()


func _process(_delta: float) -> void:
	if world == null or not world.has_module():
		return
	var selection: bool = world.party_screen_open()
	if _manage:
		_watch_manage(selection)
	elif _via_sheet and not _sheet_busy():
		_via_sheet = false
	var open: bool = selection or _manage
	_apply_mode(_manage and not selection)
	_root.visible = open and not _via_sheet
	PAD_HUB.hold(self, _root.visible)
	if not open:
		_seen_serial = -1
		_model_queue.clear()
		_drop_parses()
		return
	if _manage and not selection:
		# The member cards only: the next model, then the stances and the vitals.
		_next_model()
		_tick_tactics(_delta)
		return
	if world.party_screen_serial() != _seen_serial:
		_seen_serial = world.party_screen_serial()
		_fill()
	else:
		_next_model()
	_update_counter()
	_tick_tactics(_delta)


# After the frame that drew the cards: the model of the first card whose files are read.
func _next_model() -> void:
	_model_queue = _model_queue.filter(func(job: Array) -> bool: return is_instance_valid(job[0]))
	if _model_queue.is_empty():
		return
	if _parse_ahead:
		_take_parses()
		_start_parses()
	for i in _model_queue.size():
		var job: Array = _model_queue[i]
		if _parse_ahead and not _files_ready(job[1]):
			continue
		_model_queue.remove_at(i)
		_show_model(job[0], job[1])
		return


# The converted files a slot's model still has to read: its body and head, less those the builder holds
# or a worker has read. None for a creature in the area (the scene's templates, or its own loader).
func _files_of(slot: Dictionary) -> PackedStringArray:
	var out := PackedStringArray()
	var template := str(slot.get("template", ""))
	if _is_in_area(slot) or template == "" or not world.has_method("template_body") or not world.has_method("model_path"):
		return out
	if not _template_files.has(template):
		var body: Dictionary = world.template_body(template)
		var files := {}
		if bool(body.get("ok", false)):
			var main := str(body["model"])
			if String(world.model_path(main)) == "":
				main = str(body["fallback_model"])
			for model in [main, str(body["head"])]:
				if model != "":
					files[model] = String(world.model_path(model))
		_template_files[template] = files
	var wanted: Dictionary = _template_files[template]
	for model in wanted:
		var path: String = wanted[model]
		if path != "" and not CREATURE_MODEL.prefetched.has(path) and not (_builder != null and _builder.has_template(model)):
			out.append(path)
	return out


func _files_ready(slot: Dictionary) -> bool:
	return _files_of(slot).is_empty()


# Hands over what the workers have finished reading.
func _take_parses() -> void:
	for i in range(_parses.size() - 1, -1, -1):
		if _parses[i][0].is_done():
			_parses[i][0].finish()
			_parses.remove_at(i)


# Starts reading the files of the next cards, as many as the shared worker budget has room for.
func _start_parses() -> void:
	var under_way := {}
	for parse in _parses:
		for path in parse[1]:
			under_way[path] = true
	for job in _model_queue:
		var paths := PackedStringArray()
		for path in _files_of(job[1]):
			if not under_way.has(path):
				under_way[path] = true
				paths.append(path)
		if paths.is_empty():
			continue
		if MODEL_PREFETCH.any_running() and MODEL_PREFETCH.busy_workers() + paths.size() > MODEL_PREFETCH.worker_budget():
			return
		var prefetch := MODEL_PREFETCH.new()
		# No clip copies ahead: with them the first opening was no faster and the next one stopped for 80 ms more.
		prefetch.start(paths, {}, true)
		_parses.append([prefetch, paths])


# The screen closed before every model was read: what the workers finish is freed as they finish it.
func _drop_parses() -> void:
	for i in range(_parses.size() - 1, -1, -1):
		if _parses[i][0].is_done():
			_parses[i][0].finish()
			CREATURE_MODEL.drop_prefetched_paths(_parses[i][1])
			_parses.remove_at(i)


func _tick_tactics(delta: float) -> void:
	_tactics_wait -= delta
	if _tactics_wait <= 0.0:
		_tactics_wait = 0.25
		_refresh_tactics()


func _fill() -> void:
	var fill_t0 := Time.get_ticks_usec()
	_model_queue.clear()
	_template_files.clear()
	UI.clear(_flow)
	_boxes.clear()
	_names.clear()
	_npcs = PackedInt32Array()
	_slot_entities = PackedInt32Array()
	_shown_max = -1
	_max_picks = world.party_screen_max_picks()
	var any_forced := false
	var index := 0
	for slot in world.party_screen_slots():
		var forced: bool = slot["forced"]
		var selectable: bool = slot["selectable"]
		var shown: String = slot.get("name", "")
		if shown == "":
			shown = "Companion %d" % (index + 1)
		var card := Card.new()
		UI.min_size(card, 12.0, 21.0)
		card.title = shown
		card.portrait = _portrait_of(slot.get("portrait", ""))
		card.forced = forced
		card.locked = not selectable
		# A forced slot is always chosen and cannot be taken out; a slot that is not selectable
		# cannot be chosen (the core would refuse it).
		card.button_pressed = forced or (selectable and slot["chosen"])
		card.disabled = forced or not selectable
		card.toggled.connect(_on_toggled)
		_flow.add_child(card)
		# A member standing in the area has its body, head and weapons loaded already (module.gd's templates), so its card
		# gets the model at once, within a small budget; the others, and any past the budget, wait their turn in the queue.
		if _is_in_area(slot) and Time.get_ticks_usec() - fill_t0 < IMMEDIATE_BUDGET_USEC:
			_show_model(card, slot)
		else:
			_model_queue.append([card, slot])
		_boxes.append(card)
		_names.append(shown)
		_npcs.append(slot["npc"])
		_slot_entities.append(int(slot.get("entity", -1)))
		any_forced = any_forced or forced
		index += 1
	if _boxes.is_empty():
		_flow.add_child(UI.empty("The party table is empty"))
	# The core refuses Cancel while an NPC is forced: do not offer it.
	_cancel.visible = not any_forced
	_note.text = "Required companions stay in the party." if any_forced else ""
	_update_counter()
	var first: Control = _confirm
	for box in _boxes:
		if not box.disabled:
			first = box
			break
	Callable(UI, "focus").bind(first).call_deferred()
	# The Stances list is read again this frame: it lists the cards chosen.
	_tactics_wait = 0.0
	fill_usec = Time.get_ticks_usec() - fill_t0


# Whether the slot's companion is an entity of the loaded area, whose model can be copied from what the scene holds.
func _is_in_area(slot: Dictionary) -> bool:
	var host: Node = get_parent()
	return int(slot.get("entity", -1)) >= 0 and host != null and host.has_method("build_preview_body")


# The companion's 3D model on its card: the creature itself when it stands in the area (in what it
# wears now), else built from its template. Without either the card keeps its portrait.
func _show_model(card: Card, slot: Dictionary) -> void:
	var t0 := Time.get_ticks_usec()
	var host: Node = get_parent()
	var entity := int(slot.get("entity", -1))
	var template := str(slot.get("template", ""))
	var can_host := entity >= 0 and host != null and host.has_method("build_preview_body")
	if not can_host and (template == "" or not world.has_method("template_body")):
		return
	var view: Control = MODEL_VIEW.new()
	view.set_floor_fit(true)
	card.hold_view(view)
	view.set_active(true)
	var key := "party/%d/%s" % [entity, template]
	view.set_subject(key, func() -> Node3D:
		var model: Node3D = host.build_preview_body(entity) if can_host else _template_model(template)
		return _without_effects(model))
	if not view.has_model():
		card.view = null
		view.queue_free()
	card.queue_redraw()
	model_usec.append(Time.get_ticks_usec() - t0)


# A portrait of the companion, not a scene: smoke and sparks would hide a small model. Freed, not
# hidden: the effects watcher showed hidden ones again (T3-M4 smoked on its card).
static func _without_effects(model: Node3D) -> Node3D:
	if model != null:
		EMITTERS.strip_effects(model)
	return model


func _template_model(template: String) -> Node3D:
	var body: Dictionary = world.template_body(template)
	if not bool(body.get("ok", false)):
		return null
	if _builder != null and (_builder.lighting == null or not is_instance_valid(_builder.lighting)):
		_builder.free_templates()
		_builder = null
	if _builder == null:
		_builder = CREATURE_MODEL.new()
		# The module's lighting when the screen runs in a scene (as the world's models), else a node of its own.
		var host: Node = get_parent()
		var scene_lighting: Variant = host.get("lighting") if host != null else null
		if not (scene_lighting is Node3D) or not is_instance_valid(scene_lighting):
			scene_lighting = CREATURE_MODEL.preview_lighting(self)
		_builder.setup(world, scene_lighting)
	return _builder.build_body(str(body["model"]), str(body["texture"]), str(body["head"]), str(body["fallback_model"]), {}, str(body.get("head_texture", "")))


func _exit_tree() -> void:
	for parse in _parses:
		parse[0].finish()
		CREATURE_MODEL.drop_prefetched_paths(parse[1])
	_parses.clear()
	if _builder != null:
		_builder.free_templates()


# The portrait: a PNG path from the adapter (empty when none), or a texture.
static func _portrait_of(value) -> Texture2D:
	if value is Texture2D:
		return value
	return UI.picture(value, {}) if value is String else null


func _on_toggled(_on: bool) -> void:
	_update_counter()
	# The Stances list follows the cards.
	_refresh_tactics()


func _update_counter() -> void:
	var now := picked()
	if now == _shown_picks and _max_picks == _shown_max:
		return
	_shown_picks = now
	_shown_max = _max_picks
	var n := now.size()
	var value: Label = _count.get_node("Value")
	value.text = "%d / %d" % [n, _max_picks]
	value.add_theme_color_override("font_color", UI.ERROR if n > _max_picks else UI.TEXT)
	UI.clear(_chosen_list)
	if n == 0:
		_chosen_list.add_child(UI.empty("Nobody chosen yet"))
	for i in _boxes.size():
		if _boxes[i].button_pressed:
			_chosen_list.add_child(UI.text(_names[i], "body", UI.GOLD))


# In the core's selection Esc never closes the panel; only Cancel does (when the core allows it). In manage mode P and
# Esc close it (the character sheet over it takes its own keys).
# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not panel_visible():
		return
	if PAD_HUB.cancel(event):
		if _mode_manage:
			close_manage()
		get_viewport().set_input_as_handled()
		return
	if not (event is InputEventKey) or not event.pressed or event.echo:
		return
	if _mode_manage and (KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_PARTY)):
		close_manage()
		get_viewport().set_input_as_handled()
	elif KEYMAP.matches(event, KEYMAP.CLOSE_PANEL):
		get_viewport().set_input_as_handled()


# ---- stances (ADR-0056 phase 5) ----

# Manage mode: one row per member of the current party, the leader included (a stance applies when the member is not the
# leader). The selection: the player character, then each companion chosen on the cards (`_selection_rows`). The name over
# four options. Rebuilt when the rows change; the options are greyed out unless Party tactics is Smart. Presentation only:
# the core owns the stance.
func _refresh_tactics() -> void:
	if _tactics_box == null or not world.has_method("party_stance") or not world.has_method("combat_status"):
		return
	var smart := String(world.party_tactics()) == "smart" if world.has_method("party_tactics") else false
	var rows: Array = world.combat_status()
	var shown: Array = rows if _mode_manage else _selection_rows(rows)
	var sig := ""
	for row in shown:
		sig += "%s:%s:%d;" % [str(row.get("key", row["entity"])), str(row.get("name", "")), int(row["entity"])]
	sig += "M" if _mode_manage else "S"
	if sig != _tactics_sig:
		_tactics_sig = sig
		_build_tactics(shown)
		_tactics_smart = not smart
	if smart != _tactics_smart:
		_tactics_smart = smart
		for key in _stance_buttons:
			for b: Button in _stance_buttons[key]:
				b.disabled = not smart
		if is_instance_valid(_tactics_hint):
			_tactics_hint.visible = not smart and not _mode_manage
		_manage_hint.visible = not smart and _mode_manage
	var kept := _slot_stances() if not _stance_slots.is_empty() else {}
	for key in _stance_buttons:
		var now: String = str(kept.get(_stance_slots[key], "balanced")) if _stance_slots.has(key) else String(world.party_stance(int(key)))
		var buttons: Array = _stance_buttons[key]
		for i in buttons.size():
			var on: bool = STANCES[i][0] == now
			if buttons[i].button_pressed != on:
				buttons[i].set_pressed_no_signal(on)
	if _mode_manage:
		_update_vitals(rows)


## The key of a chosen companion's row in the selection's Stances list.
static func slot_key(npc: int) -> String:
	return "slot%d" % npc


# The stance the core keeps for each slot of the open selection, by NPC id.
func _slot_stances() -> Dictionary:
	var out := {}
	for slot in world.party_screen_slots():
		out[int(slot["npc"])] = str(slot.get("stance", "balanced"))
	return out


# The selection's rows: the player character (by entity, as in manage mode), then each chosen card in card order. A
# card's row has `key` (`slot_key`), `npc`, the card's name and `entity`, its creature when that is in the party now
# (its sheet can be opened), else -1. Without `set_party_slot_stance` (an older stand-in) only the player is listed.
func _selection_rows(rows: Array) -> Array:
	var out: Array = []
	var members := {}
	for row in rows:
		var entity := int(row["entity"])
		members[entity] = true
		if entity >= 0 and bool(row.get("player", false)):
			out.append(row)
	if not world.has_method("set_party_slot_stance"):
		return out
	for i in _boxes.size():
		if not _boxes[i].button_pressed:
			continue
		var entity: int = _slot_entities[i] if i < _slot_entities.size() else -1
		out.append({"key": slot_key(_npcs[i]), "npc": _npcs[i], "name": _names[i], "tag": "", "leader": false,
				"entity": entity if members.has(entity) else -1})
	return out


func _build_tactics(rows: Array) -> void:
	_stance_buttons.clear()
	_stance_slots.clear()
	_member_cards.clear()
	UI.clear(_member_row)
	if _mode_manage:
		_model_queue.clear()
		_build_member_cards(rows)
		return
	UI.clear(_tactics_box)
	_tactics_hint = UI.text("Stances need Party tactics set to Smart (Settings).", "small", UI.WARN, true)
	_tactics_hint.visible = false
	_tactics_box.add_child(_tactics_hint)
	for row in rows:
		var entity := int(row["entity"])
		var by_slot: bool = row.has("npc")
		if entity < 0 and not by_slot:
			continue
		var head := HBoxContainer.new()
		UI.gap(head, 0.5)
		var who_label := UI.text(_who_of(row) + (" (leader)" if row["leader"] else ""), "body")
		who_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		head.add_child(who_label)
		# The sheet is of a creature: a companion not in the party yet has none to show.
		if entity >= 0:
			var sheet_button := UI.button("View sheet", _on_character.bind(entity))
			sheet_button.name = "Character%d" % entity
			head.add_child(sheet_button)
		_tactics_box.add_child(head)
		var flow := HFlowContainer.new()
		var buttons: Array = []
		for stance in STANCES:
			var act: Callable = _on_slot_stance.bind(int(row["npc"]), stance[0]) if by_slot else _on_stance.bind(entity, stance[0])
			var b := UI.tab(stance[1], act, false)
			b.tooltip_text = stance[2]
			flow.add_child(b)
			buttons.append(b)
		var key: Variant = row["key"] if by_slot else entity
		_stance_buttons[key] = buttons
		if by_slot:
			_stance_slots[key] = int(row["npc"])
		_tactics_box.add_child(flow)


func _who_of(row: Dictionary) -> String:
	var given := str(row.get("name", ""))
	var tag := str(row.get("tag", ""))
	if given != "":
		return given
	# A player with no name (one made by the tooling) is "Player", as on the character sheet.
	if bool(row.get("player", false)):
		return "Player"
	return tag if tag != "" else "Member"


# Manage mode: one card per member of the party, in party order (the leader first), each over its four stance buttons. The
# models of members standing in the area are built at once within a small budget, the rest one per frame (`_model_queue`).
func _build_member_cards(rows: Array) -> void:
	var t0 := Time.get_ticks_usec()
	var members := {}
	for m in world.party_members():
		members[int(m["entity"])] = m
	var smart := String(world.party_tactics()) == "smart" if world.has_method("party_tactics") else false
	for row in rows:
		var entity := int(row["entity"])
		if entity < 0:
			continue
		var column := VBoxContainer.new()
		UI.gap(column, 0.4)
		var card := MemberCard.new()
		card.name = "Sheet%d" % entity
		UI.min_size(card, 17.0, 28.0)
		card.title = _who_of(row)
		card.leader = bool(row.get("leader", false))
		card.alive = bool(row.get("alive", true))
		card.locked = not card.alive
		card.hp = int(row.get("hp", 0))
		card.max_hp = int(row.get("max_hp", 0))
		card.fp = int(row.get("fp", 0))
		card.max_fp = int(row.get("max_fp", 0))
		var member: Dictionary = members.get(entity, {})
		card.levelup = int(member.get("pending_level", 0)) > 0
		if member.has("actor") and world.has_method("character_sheet"):
			var facts: Dictionary = world.character_sheet(member["actor"])
			card.level = int(facts.get("level", 0))
			# The status rows have no name for the player; the sheet has the one chosen at creation.
			if str(row.get("name", "")) == "" and str(facts.get("name", "")) != "":
				card.title = str(facts["name"])
		if world.has_method("member_portrait"):
			card.portrait = _portrait_of(world.member_portrait(entity))
		card.tooltip_text = "View %s's character sheet" % card.title
		card.pressed.connect(_on_character.bind(entity))
		column.add_child(card)
		var flow := HFlowContainer.new()
		flow.alignment = FlowContainer.ALIGNMENT_CENTER
		var buttons: Array = []
		for stance in STANCES:
			var b := UI.tab(stance[1], _on_stance.bind(entity, stance[0]), false)
			b.tooltip_text = stance[2]
			b.disabled = not smart
			flow.add_child(b)
			buttons.append(b)
		_stance_buttons[entity] = buttons
		column.add_child(flow)
		_member_row.add_child(column)
		_member_cards[entity] = card
		var slot := {"entity": entity}
		if _is_in_area(slot) and Time.get_ticks_usec() - t0 < IMMEDIATE_BUDGET_USEC:
			_show_model(card, slot)
		else:
			_model_queue.append([card, slot])


func _update_vitals(rows: Array) -> void:
	for row in rows:
		var card = _member_cards.get(int(row["entity"]))
		if card != null:
			card.set_vitals(int(row.get("hp", 0)), int(row.get("max_hp", 0)), int(row.get("fp", 0)), int(row.get("max_fp", 0)), bool(row.get("alive", true)))


func _on_stance(entity: int, stance: String) -> void:
	world.set_party_stance(entity, stance)
	_tactics_wait = 0.0


# A chosen companion's stance, kept by the core for its slot whether or not it is in the party yet.
func _on_slot_stance(npc: int, stance: String) -> void:
	world.set_party_slot_stance(npc, stance)
	_tactics_wait = 0.0


# ---- manage mode ----

## Opens the panel in manage mode (the key `open_party`): the stances and the Character buttons, no
## selection. False when the core's selection is open (the panel is that already), it is open, or
## there is no world or a conversation. The caller says whether a screen may open here
## (module.gd's `_can_open_screen`, and not in a cutscene or a minigame).
func open_manage() -> bool:
	if _manage or world == null or not world.has_module() or world.party_screen_open() or world.dialogue_active():
		return false
	_manage = true
	_via_sheet = false
	_tactics_sig = ""
	_tactics_wait = 0.0
	# The held movement keys let go, then the clock holds as it does for the sheet and the inventory.
	world.input_release_all()
	world.set_inventory_open(true)
	_apply_mode(true)
	_root.visible = true
	_refresh_tactics()
	Callable(UI, "focus").bind(_first_focus()).call_deferred()
	return true


## Closes manage mode and gives the clock back.
func close_manage() -> void:
	if not _manage:
		return
	_end_manage()


func _end_manage() -> void:
	_manage = false
	_via_sheet = false
	if world != null:
		world.set_inventory_open(false)
	_apply_mode(false)
	if _root != null:
		_root.visible = world != null and world.has_module() and world.party_screen_open()


func _first_focus() -> Control:
	for entity in _member_cards:
		return _member_cards[entity]
	for entity in _stance_buttons:
		return _stance_buttons[entity][0]
	return _close_button


var _mode_manage := false


# What shows in each mode: manage hides the companion cards, the counter, Confirm and Cancel and
# explains why the party cannot change; Close shows instead.
func _apply_mode(manage_only: bool) -> void:
	if _right == null or manage_only == _mode_manage:
		return
	_mode_manage = manage_only
	_right.visible = not manage_only
	_left.visible = not manage_only
	_manage_pane.visible = manage_only
	_count.visible = not manage_only
	_chosen_head.visible = not manage_only
	_chosen_list.visible = not manage_only
	_confirm.visible = not manage_only
	_close_button.visible = manage_only
	_hints_select.visible = not manage_only
	_hints_manage.visible = manage_only
	_title.text = "Party" if manage_only else "Party selection"
	if manage_only:
		_cancel.visible = false
		_note.text = ""


# Manage mode ends when the story opens the real selection, a conversation starts or the hold was
# lost (a load or a module change released it); it returns to the panel after the sheet it opened.
func _watch_manage(selection: bool) -> void:
	if selection or world.dialogue_active():
		_end_manage()
	elif _via_sheet:
		if not _sheet_busy():
			_via_sheet = false
			# The sheet gave the hold back when it closed.
			world.set_inventory_open(true)
			Callable(UI, "focus").bind(_first_focus()).call_deferred()
	elif not world.inventory_open():
		_end_manage()


# ---- the Character button ----

func _sheet_of():
	if sheet != null:
		return sheet
	var host: Node = get_parent()
	return host.get("_sheet") if host != null else null


func _sheet_busy() -> bool:
	var s = _sheet_of()
	if s != null and s.is_open():
		return true
	var host: Node = get_parent()
	var wizard = host.get("_levelup") if host != null else null
	return wizard != null and wizard.is_open()


# The packed actor handle of the party member standing at entity `entity`; -1 (the leader) when none.
func _actor_of(entity: int) -> int:
	for m in world.party_members():
		if int(m["entity"]) == entity:
			return m["actor"]
	return -1


## Opens the character sheet on the member at `entity` over the panel, which hides until the sheet
## (and any level-up it opened) is closed; true when the sheet opened.
func open_character(entity: int) -> bool:
	var s = _sheet_of()
	if s == null or _via_sheet:
		return false
	if not s.open(_actor_of(entity)):
		return false
	_via_sheet = true
	_root.visible = false
	return true


func _on_character(entity: int) -> void:
	open_character(entity)
