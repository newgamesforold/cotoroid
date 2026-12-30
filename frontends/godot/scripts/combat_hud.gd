# SPDX-License-Identifier: GPL-3.0-or-later
#
# The combat HUD for mouse and keyboard (ADR-0047
# sections 5 and 7). Presentation only: every number comes from the adapter's queries
# (combat_status, attack_preview, quickbar, attack_modes, leader_powers), every action is a
# command the core accepts or refuses, and nothing here decides an outcome. The reasons for a hit
# chance show inside the target panel, not in a tooltip; a quick item's tooltip is the inventory's, and a
# bar slot's says what the action does (action_tooltip.gd, the content's own descriptions).
#
#   * Party frames, top left: name, health, Force points, what the member is doing, the orders
#     queued behind it. A click takes control (SetLeader), or hands an armed friendly item over.
#   * Target panel, top centre: the hovered or selected or current target with its health, hit
#     chance and damage (setting "combat/show_odds"); the terms behind the chance while the
#     breakdown key is held or the pointer is over the panel.
#   * Queue strip, above the bar: the plan, as round discs numbered in gold and blue like those
#     over the targets (combat_markers.gd), never mistaken for the square buttons below: the
#     round clock, the current action, up to four orders (a
#     click removes one), and a red chip with the reason for an order that failed or was dropped.
#   * Action bar, a dock of square buttons with neutral key caps: Attack, the attack modes (feats) and the Force powers in the core's order, or
#     the layout the player chose in the picker (bar_picker.gd, the Edit button at its end, key
#     "open_bar_picker"). The automatic layout never reshuffles in a fight (combat_bar.gd).
#   * Quick items, bottom right: the party's usable items by what the data says (combat_bar.gd),
#     V and B for the first two friendly ones, G for the first thrown one.
#
# Visible: the party frames and quick items whenever the world is in play; the bar, strip and
# target panel fade out when no party member is in combat (they stay for a moment after
# the last fight, while an enemy is targeted or hovered, while a use is armed and while an
# auto-pause holds), or stay up while pinned by their key (X). Everything
# hides during a conversation or a cutscene, with a panel or menu open, and when the player is
# dead. All sizes come from the window height (the conversation panel's text size rule), and
# the groups hug the corners and the bottom centre, so a wide window only adds space.
extends CanvasLayer

const ALIGNMENT_TEXT := preload("res://scripts/alignment_text.gd")
const UI := preload("res://scripts/ui_kit.gd")
const TIP := preload("res://scripts/item_tooltip.gd")
const TIP_BUTTON := preload("res://scripts/tip_button.gd")
const ACTION_TIP := preload("res://scripts/action_tooltip.gd")
# How tall a bar or quick slot is, in HUD units: the picture and two lines of text.
const SLOT_HEIGHT := 4.6
# How many orders the strip has room for: the core's `MAX_ORDERS`.
const BAR_ORDERS := 4
## The group of the party frames' box, so a panel at the top left (bark_bubble.gd) can stand clear.
const PARTY_FRAMES_GROUP := &"hud_party_frames"
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_GLYPHS := preload("res://scripts/pad_glyphs.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const EFFECT_STRIP := preload("res://scripts/effect_icon_strip.gd")
const COMMANDS := preload("res://scripts/combat_commands.gd")
const BAR := preload("res://scripts/combat_bar.gd")
const TARGETS := preload("res://scripts/combat_targets.gd")
const POINTER := preload("res://scripts/pointer.gd")
const CONTROL_STYLE := preload("res://scripts/control_style.gd")
const PAUSE := preload("res://scripts/combat_pause.gd")
const MARKERS := preload("res://scripts/combat_markers.gd")
const AREA := preload("res://scripts/combat_area.gd")
const FORM_TEXT := preload("res://scripts/form_text.gd")
## Across a step of the plan in the queue strip, in units: what happens now, and what follows.
const NOW_DISC := 3.4
const NEXT_DISC := 2.6

const LINGER_SECONDS := 1.5
## The party frames and the action bar are refreshed this far apart (s; see `update`).
const SLOW_REFRESH_SECONDS := 0.05
## How long a control hint line (Mouse look's or planning's) stays up before it fades.
const HINT_SECONDS := 5.0
const HINT_FADE_RATE := 2.0

## The control hint lines already shown and faded ("look", "plan"); cleared when a fight ends, so
## each comes back once after combat. Static: an area change (a new HUD) does not bring them back.
static var _hints_done := {}

## The action bar pinned up out of combat by its key (X by default), with the party's weapons
## drawn (`world.set_weapons_drawn`). Static, so the pin lasts the
## game session across area changes (the HUD is rebuilt with each module); it is not saved.
static var pinned := false
const FADE_RATE := 4.0
const NOTICE_SECONDS := 2.5
# How long an alignment or mastery line stays up (placeholder for the original's cue).
const CUE_SECONDS := 4.0
const FLASH_SECONDS := 3.0
const PREVIEW_FRAMES := 15
const HP_COLOUR := UI.HP
const FP_COLOUR := UI.FP
const BAD := UI.ERROR

## The world adapter (CotoroidWorld or a stand-in).
var world: Object
## actions_panel.gd: arming a use for the next click. Optional.
var actions: Node
var camera: Camera3D
var controls: CONTROL_STYLE
## Callable(index) -> Node3D, Callable() -> int (the hovered entity), Callable() -> bool (a
## menu, panel, conversation or cutscene is up), Callable() opens the K panel.
var node_of := Callable()
var hovered_of := Callable()
var blocked_of := Callable()
var open_picker := Callable()
## Callable() opens the Force form picker (form_picker.gd; KotOR II).
var open_form_picker := Callable()

var commands
var bar
var pause
## The chosen enemy (an entity index), or -1.
var selected := -1

var _u := 0.0
var _root: Control
var _frames_box: VBoxContainer
var _frames: Array = []
var _frames_sig := ""
var _slow_age := 0.0
var _target_panel: PanelContainer
var _target_name: Label
var _target_hp: Label
var _target_fill: ColorRect
var _target_back: ColorRect
var _target_odds: Label
var _target_hint: Label
var _target_terms: Label
var _bottom: VBoxContainer
var _control_hint: Label
var _notice_label: Label
var _strip: HBoxContainer
var _strip_sig := ""
var _clock: Control
var _bar_box: HBoxContainer
var _bar_dock: PanelContainer
var _area: RefCounted
# Power: its area, or {} (world.power_area runs a script on a copy of the world, so once each).
var _areas := {}
# A power or thrown item under the pointer on the bar: its reach shows on the target.
var _hover_power := -1
## The pad chord shown on the bar (set_chord), and the throw point a bumper snapped to (snap_aim).
var _chord: StringName = &""
var _snap_point: Variant = null
var _snap_basis := Basis.IDENTITY
# Where the pointer was when the use was armed: until it moves, the selected enemy is the aim.
var _armed_mouse := Vector2.INF
var _bar_sig := ""
var _slot_buttons: Array = []
var _quick_box: HBoxContainer
var _quick_sig := ""
# The item serial and leader the quick slots were last read for: the slots re-read the
# leader's quickbar only when what anyone holds changed (ADR-0025 amendment 17) or the leader
# did, not every frame.
var _quick_seen := ""
var _quick_buttons: Array = []
## The Stealth toggle at the left end of the quick items (shown while the leader wears a stealth field
## generator or is stealthed), its last state ({stealthed, generator, refusal}) and the scale it was built at.
var _stealth_button: TIP_BUTTON = null
var _stealth_pad := false
var _stealth_state := {}
var _stealth_u := 0.0
# The hover row of a group's items (built on first use): its panel, box, buttons, the slot it is for, the grace left.
var _quick_row: PanelContainer
var _quick_row_box: HBoxContainer
var _quick_row_buttons: Array = []
var _quick_row_index := 0
var _quick_row_grace := 0.0
const QUICK_ROW_GRACE := 0.25
# The hover column of a power line's tiers (ADR-0047 amendment 7), built on first use: the
# lowest tier at the top, the best at the bottom next to its bar slot.
var _power_col: PanelContainer
var _power_col_box: VBoxContainer
var _power_col_buttons: Array = []
var _power_col_index := -1
var _power_col_grace := 0.0

var _rows: Array = []
var _leader_row: Dictionary = {}
var _fade := 0.0
var _linger := 0.0
var _notice_left := 0.0
# Alignment and mastery lines not yet shown (placeholder for the original's cue). They have
# their own label outside the bar: the bar is hidden out of a fight, and hints and refusals share
# the notice label.
var _alignment_lines: Array[String] = []
var _cue_label: Label
var _cue_left := 0.0
var _flashes: Array = []
var _preview: Dictionary = {}
var _preview_key := ""
var _preview_age := 0
# The combat hint (ADR-0047 am. 4), cached under its own key like the preview.
var _hint: Dictionary = {}
var _hint_key := ""
var _hint_age := 0
var _hover_mode := ""
var _panel_hot := false
var _kept_target := -1
var _icons := {}
## A party frame's portrait, in units.
const FACE_WIDTH := 3.2
## Effect icons under a party frame (the rest shows as "+N"; the Character Sheet has ten).
const PARTY_EFFECT_SLOTS := 6
var _in_combat := false
var _was_in_combat := false
## The hint line on screen ("look", "plan" or ""), how long it has been up, and its opacity.
var _ctl_hint_kind := ""
var _ctl_hint_age := 0.0
var _ctl_hint_alpha := 0.0
var _last_attack_target := -1
var _auto_next_for := -1
## Smart companions' intent lines (ADR-0056 phase 5): entity index to the core's `line`, polled a few times a second, not each frame.
const INTENT_INTERVAL := 0.3
var _intent_lines := {}
var _intent_age := INTENT_INTERVAL


class Clock extends Control:
	## 0..1 through the round; below 0 draws an empty ring (no round running).
	var value := -1.0

	func _draw() -> void:
		var c := size * 0.5
		var r := minf(size.x, size.y) * 0.42
		draw_arc(c, r, 0.0, TAU, 32, Color(UI.LINE, 0.8), 2.0, true)
		if value >= 0.0:
			draw_arc(c, r, -PI * 0.5, -PI * 0.5 + TAU * clampf(value, 0.0, 1.0), 32, UI.CYAN, 3.0, true)


func setup(w: Object) -> void:
	world = w
	name = "CombatHud"
	layer = 4
	commands = COMMANDS.new(w)
	commands.notice = Callable(self, "show_notice")
	bar = BAR.new()
	pause = PAUSE.new(w)
	_root = Control.new()
	_root.name = "Root"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.theme = UI.theme()
	add_child(_root)
	_frames_box = VBoxContainer.new()
	_frames_box.name = "Frames"
	_frames_box.add_to_group(PARTY_FRAMES_GROUP)
	_frames_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_frames_box)
	_build_target_panel()
	_bottom = VBoxContainer.new()
	_bottom.name = "Bottom"
	_bottom.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_bottom.alignment = BoxContainer.ALIGNMENT_END
	_root.add_child(_bottom)
	_notice_label = Label.new()
	_notice_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_notice_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_notice_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_bottom.add_child(_notice_label)
	_cue_label = Label.new()
	_cue_label.name = "AlignmentCue"
	_cue_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_cue_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cue_label.anchor_left = 0.5
	_cue_label.anchor_right = 0.5
	_cue_label.anchor_top = 0.72
	_cue_label.anchor_bottom = 0.72
	_cue_label.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_cue_label.grow_vertical = Control.GROW_DIRECTION_BOTH
	_cue_label.visible = false
	_root.add_child(_cue_label)
	_strip = HBoxContainer.new()
	_strip.name = "Strip"
	_strip.alignment = BoxContainer.ALIGNMENT_CENTER
	_strip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_bottom.add_child(_strip)
	_bar_box = HBoxContainer.new()
	_bar_box.name = "Bar"
	_bar_box.alignment = BoxContainer.ALIGNMENT_CENTER
	_bar_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_bar_dock = PanelContainer.new()
	_bar_dock.name = "BarDock"
	_bar_dock.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	_bar_dock.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_bar_dock.add_child(_bar_box)
	_bottom.add_child(_bar_dock)
	_control_hint = Label.new()
	_control_hint.name = "MouseLookHint"
	_control_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_control_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_control_hint.anchor_left = 0.5
	_control_hint.anchor_right = 0.5
	_control_hint.anchor_top = 1.0
	_control_hint.anchor_bottom = 1.0
	_control_hint.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_control_hint.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_control_hint.hide()
	_root.add_child(_control_hint)
	_quick_box = HBoxContainer.new()
	_quick_box.name = "Quick"
	_quick_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_quick_box)
	_root.visible = false


## Forgets what belongs to a module or a save that has gone (layouts, selection, pauses).
func reset() -> void:
	selected = -1
	bar.reset()
	pause.reset()
	_flashes = []
	_frames_sig = ""
	_strip_sig = ""
	_bar_sig = ""
	_quick_sig = ""
	_quick_seen = ""
	_areas = {}
	_kept_target = -1
	_last_attack_target = -1
	_auto_next_for = -1
	_preview = {}
	_preview_key = ""
	_hint = {}
	_hint_key = ""


## The words after "PAUSED" in the paused label ("Enemy sighted"), "" when none.
func pause_note() -> String:
	return pause.note


## Shows a short line above the strip (a refusal, "No enemy in view").
func show_notice(text: String, bad := false) -> void:
	_notice_label.text = text
	_notice_label.add_theme_color_override("font_color", BAD if bad else UI.GOLD)
	_notice_left = NOTICE_SECONDS


## Whether the HUD is drawn now (not hidden by a conversation, cutscene, panel or menu).
func hud_visible() -> bool:
	return _root != null and _root.visible


## Whether the bar, strip and target panel are showing (not faded out).
func bar_visible() -> bool:
	return _root != null and _root.visible and _bottom.visible


## The members' frames as {entity, name} in order (what the smoke reads).
func frame_names() -> Array:
	var out: Array = []
	for f in _frames:
		out.append(f["name"].text)
	return out


# ---- per frame ----

func update(delta: float) -> void:
	if world == null or not world.has_module():
		_root.visible = false
		return
	# Each frame, as a module load makes a new adapter that starts with them away.
	if world.has_method("set_weapons_drawn"):
		world.set_weapons_drawn(pinned)
	var notices: Array = world.take_combat_notices() if world.has_method("take_combat_notices") else []
	_rows = world.combat_status()
	_leader_row = {}
	_in_combat = false
	for row in _rows:
		if row["leader"]:
			_leader_row = row
		_in_combat = _in_combat or bool(row["in_combat"])
	if _was_in_combat and not _in_combat:
		_hints_done.clear()
		_ctl_hint_age = 0.0
	_was_in_combat = _in_combat
	pause.update(delta, notices, _rows)
	_flash_from(notices)
	commands.update()
	_auto_next()
	var blocked: bool = blocked_of.is_valid() and bool(blocked_of.call())
	_root.visible = not blocked and not world.player_dead()
	if not _root.visible:
		if _area != null:
			_area.hide_area()
		return
	var u := float(UI.current_unit(get_viewport()))
	if not is_equal_approx(u, _u):
		_u = u
		_apply_scale()
	_update_fade(delta)
	_poll_intents(delta)
	# The party frames and the action bar show what changes at most once a core tick (hit points,
	# effects, which slots can be used): refreshed SLOW_REFRESH_SECONDS apart, and at once after a
	# rebuild or a wake.
	_slow_age += delta
	var slow := _slow_age >= SLOW_REFRESH_SECONDS or _frames_sig == "" or _bar_sig == ""
	if slow:
		_slow_age = 0.0
		_refresh_frames()
	_refresh_target(delta)
	_refresh_bottom(delta, slow)
	_refresh_quick()
	if slow:
		_refresh_stealth()
	_tick_quick_row(delta)
	_tick_power_column(delta)
	_refresh_control_hint(delta)
	_place_bottom()
	_refresh_area()


## Whether the HUD is on screen at all (no conversation, panel or death in the way).
func on_screen() -> bool:
	return _root.visible


## The HUD's scale unit, pixels.
func unit() -> float:
	return _u


func _planning() -> bool:
	return controls != null and controls.planning


# The hint line shows for HINT_SECONDS when its mode starts, then fades; it comes back once after
# each fight (see `_hints_done`).
func _refresh_control_hint(delta: float) -> void:
	var hints := PackedStringArray()
	var kind := ""
	if _planning():
		kind = "plan"
		hints.append("Hover for details")
		hints.append("Click an attack to queue it")
	elif controls != null and CONTROL_STYLE.mouse_look_style() and not controls.pad_active:
		var pause_key := KEYMAP.label(KEYMAP.TACTICAL_PAUSE)
		var cursor_key := KEYMAP.label(KEYMAP.FREE_CURSOR)
		if pause_key != "(unbound)":
			hints.append("%s  Plan attacks" % pause_key)
		if cursor_key != "(unbound)":
			hints.append("%s  %s" % [cursor_key, "Look around" if controls.cursor_freed else "Show cursor"])
		if not hints.is_empty():
			kind = "look"
	if kind != _ctl_hint_kind:
		if _ctl_hint_kind != "" and _ctl_hint_age >= HINT_SECONDS:
			_hints_done[_ctl_hint_kind] = true
		_ctl_hint_kind = kind
		_ctl_hint_age = 0.0
		_ctl_hint_alpha = 0.0
	var want := 0.0
	if kind != "" and not _hints_done.has(kind):
		_ctl_hint_age += delta
		if _ctl_hint_age < HINT_SECONDS:
			want = 1.0
		elif _ctl_hint_alpha <= 0.0:
			_hints_done[kind] = true
	_ctl_hint_alpha = move_toward(_ctl_hint_alpha, want, HINT_FADE_RATE * delta) if want == 0.0 else 1.0
	_control_hint.text = "   ·   ".join(hints)
	_control_hint.modulate.a = _ctl_hint_alpha
	_control_hint.visible = _ctl_hint_alpha > 0.0


## Whether a control hint line ("look" or "plan") has had its showing and stays faded until a fight ends.
func hint_done(kind: String) -> bool:
	return _hints_done.has(kind)


func _update_fade(delta: float) -> void:
	var armed: bool = actions != null and actions.armed()
	if pinned or _fight_on() or armed or pause.holding() or _planning():
		_linger = LINGER_SECONDS
	elif _linger > 0.0:
		_linger -= delta
	var want := 1.0 if _linger > 0.0 else 0.0
	_fade = move_toward(_fade, want, FADE_RATE * delta)
	_bottom.visible = _fade > 0.02
	_bottom.modulate.a = _fade


# Whether there is a fight left. The core keeps a member in combat for 8 seconds after a round
# (IN_COMBAT_TICKS), a rule for what they may do; the bar need not wait for it once no member
# has anything to do and no living enemy is engaged.
func _fight_on() -> bool:
	if not _in_combat:
		return false
	if not world.has_method("hp_bars"):
		return true
	for row in _rows:
		if not row.get("current", {}).is_empty() or not row.get("orders", []).is_empty():
			return true
	for enemy in world.hp_bars():
		if bool(enemy["in_combat"]):
			return true
	return false


## The pin key: keeps the bar up and the party's weapons drawn out of combat until pressed again. A fight shows the bar either
## way; unpinning lets it fade as usual once no fight is left.
func toggle_pin() -> void:
	pinned = not pinned


## Whether the bar is pinned up out of combat.
func is_pinned() -> bool:
	return pinned


## Keeps the bar up for a while (a key was pressed, a target was chosen).
func wake() -> void:
	_slow_age = SLOW_REFRESH_SECONDS
	_linger = LINGER_SECONDS
	_fade = maxf(_fade, 0.5)


func _apply_scale() -> void:
	_root.theme = UI.theme(int(_u))
	var g := _u * 0.6
	_frames_box.position = Vector2(g, g)
	_target_panel.offset_top = g
	_bottom.offset_bottom = -g
	_quick_box.offset_right = -g
	_quick_box.offset_bottom = -g
	_frames_sig = ""
	_strip_sig = ""
	_bar_sig = ""
	_quick_sig = ""
	_quick_seen = ""
	_style_target()
	UI.styled(_notice_label, int(_u), 600.0, _notice_label.get_theme_color("font_color"))
	UI.styled(_cue_label, int(_u * 1.2), 600.0, UI.GOLD)
	UI.styled(_control_hint, int(_u * 0.82), 500.0, UI.TEXT)
	_control_hint.add_theme_color_override("font_outline_color", Color.BLACK)
	_control_hint.add_theme_constant_override("outline_size", maxi(2, int(_u * 0.18)))
	_cue_label.add_theme_color_override("font_outline_color", Color.BLACK)
	_cue_label.add_theme_constant_override("outline_size", int(_u * 0.25))
	_bottom.add_theme_constant_override("separation", int(_u * 0.7))
	_bar_dock.add_theme_stylebox_override("panel", UI.box(UI.DEEP, UI.LINE, 1.5, _u * 0.4, int(_u * 0.35)))
	_strip.add_theme_constant_override("separation", int(_u * 0.3))
	_bar_box.add_theme_constant_override("separation", int(_u * 0.25))
	_quick_box.add_theme_constant_override("separation", int(_u * 0.25))
	_frames_box.add_theme_constant_override("separation", int(_u * 0.35))
	# Anchored groups: bottom centre and bottom right.
	_bottom.anchor_left = 0.5
	_bottom.anchor_right = 0.5
	_bottom.anchor_top = 1.0
	_bottom.anchor_bottom = 1.0
	_bottom.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_bottom.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_quick_box.anchor_left = 1.0
	_quick_box.anchor_right = 1.0
	_quick_box.anchor_top = 1.0
	_quick_box.anchor_bottom = 1.0
	_quick_box.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	_quick_box.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_quick_box.offset_right = -g
	_quick_box.offset_bottom = -g
	_bottom.offset_bottom = -g


# ---- party frames ----

func _member_name(row: Dictionary, number: int) -> String:
	var given := str(row.get("name", ""))
	if given != "":
		return given
	if row["player"]:
		return "Player"
	return str(row["tag"]) if str(row["tag"]) != "" else "Member %d" % number


# A member's portrait at the head of its frame, cropped to fill.
func _face(picture: Texture2D) -> Control:
	var rect := TextureRect.new()
	rect.name = "Portrait"
	rect.texture = picture
	rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_COVERED
	rect.clip_contents = true
	rect.custom_minimum_size = Vector2(_u * FACE_WIDTH, _u * FACE_WIDTH)
	rect.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return rect


func _bar_control(colour: Color) -> Control:
	var back := ColorRect.new()
	back.color = Color(0.0, 0.0, 0.0, 0.7)
	back.custom_minimum_size = Vector2(0.0, maxf(3.0, _u * 0.28))
	back.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var fill := ColorRect.new()
	fill.color = colour
	fill.set_anchors_preset(Control.PRESET_FULL_RECT)
	fill.anchor_right = 1.0
	fill.mouse_filter = Control.MOUSE_FILTER_IGNORE
	back.add_child(fill)
	back.set_meta("fill", fill)
	return back


func _build_frames() -> void:
	for c in _frames_box.get_children():
		_frames_box.remove_child(c)
		c.queue_free()
	_frames = []
	for row in _rows:
		var panel := PanelContainer.new()
		panel.custom_minimum_size = Vector2(_u * 12.5, 0.0)
		panel.mouse_filter = Control.MOUSE_FILTER_STOP
		var line := HBoxContainer.new()
		line.mouse_filter = Control.MOUSE_FILTER_IGNORE
		line.add_theme_constant_override("separation", int(_u * 0.45))
		panel.add_child(line)
		var face := UI.portrait(world, int(row["entity"]), _icons)
		if face != null:
			panel.custom_minimum_size.x += _u * FACE_WIDTH
			line.add_child(_face(face))
		var box := VBoxContainer.new()
		box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		box.mouse_filter = Control.MOUSE_FILTER_IGNORE
		box.add_theme_constant_override("separation", int(_u * 0.12))
		line.add_child(box)
		var top := HBoxContainer.new()
		top.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var name_label := UI.styled(Label.new(), int(_u * 0.95), 600.0, UI.TEXT)
		name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		name_label.clip_text = true
		name_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var hp_label := UI.styled(Label.new(), int(_u * 0.8), 500.0, HP_COLOUR)
		hp_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		top.add_child(name_label)
		top.add_child(hp_label)
		box.add_child(top)
		var hp_bar := _bar_control(HP_COLOUR)
		box.add_child(hp_bar)
		var fp_label := UI.styled(Label.new(), int(_u * 0.7), 500.0, FP_COLOUR)
		fp_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
		box.add_child(fp_label)
		var fp_bar := _bar_control(FP_COLOUR)
		box.add_child(fp_bar)
		var act := UI.styled(Label.new(), int(_u * 0.75), 400.0, UI.DIM)
		act.clip_text = true
		act.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		act.mouse_filter = Control.MOUSE_FILTER_IGNORE
		box.add_child(act)
		var intent := UI.styled(Label.new(), int(_u * 0.7), 400.0, UI.CYAN)
		intent.clip_text = true
		intent.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		intent.mouse_filter = Control.MOUSE_FILTER_IGNORE
		intent.visible = false
		box.add_child(intent)
		var chips := HBoxContainer.new()
		chips.mouse_filter = Control.MOUSE_FILTER_IGNORE
		chips.add_theme_constant_override("separation", int(_u * 0.25))
		var chip_labels: Array = []
		for _i in 4:
			var chip := Button.new()
			chip.flat = true
			chip.expand_icon = true
			chip.custom_minimum_size = Vector2(_u * 1.5, _u * 1.5)
			for state in ["normal", "hover", "pressed", "disabled", "focus"]:
				chip.add_theme_stylebox_override(state, StyleBoxEmpty.new())
			chip.add_theme_font_size_override("font_size", maxi(int(_u * 0.65), UI.MIN_TEXT))
			chip.add_theme_color_override("font_color", UI.GOLD)
			chip.focus_mode = Control.FOCUS_NONE
			chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
			chip.visible = false
			chips.add_child(chip)
			chip_labels.append(chip)
		box.add_child(chips)
		# (v46, ADR-0066) KotOR II: the leader's Force form, a small chip shown only while the game gives
		# the leader forms (never in KotOR I); a click opens the picker (form_picker.gd).
		var form_chip := Button.new()
		form_chip.name = "FormChip"
		form_chip.expand_icon = true
		form_chip.alignment = HORIZONTAL_ALIGNMENT_LEFT
		form_chip.icon_alignment = HORIZONTAL_ALIGNMENT_LEFT
		form_chip.focus_mode = Control.FOCUS_NONE
		form_chip.visible = false
		form_chip.add_theme_font_size_override("font_size", maxi(int(_u * 0.7), UI.MIN_TEXT))
		form_chip.add_theme_constant_override("icon_max_width", int(_u * 1.6))
		form_chip.pressed.connect(_on_form_chip)
		box.add_child(form_chip)
		var effects: Node = EFFECT_STRIP.new()
		effects.setup(_u, _icons, PARTY_EFFECT_SLOTS)
		box.add_child(effects)
		var entity: int = row["entity"]
		panel.gui_input.connect(_on_frame_input.bind(entity))
		_frames_box.add_child(panel)
		_frames.append({"panel": panel, "name": name_label, "hp": hp_label, "hp_bar": hp_bar, "fp": fp_label,
			"fp_bar": fp_bar, "act": act, "intent": intent, "chips": chip_labels, "effects": effects, "effects_sig": "", "entity": entity, "form_chip": form_chip})


func _on_frame_input(event: InputEvent, entity: int) -> void:
	if not (event is InputEventMouseButton) or not event.pressed or event.button_index != MOUSE_BUTTON_LEFT:
		return
	click_frame(entity)


## A click on the frame of the member at entity `entity`: the armed friendly item goes to it,
## else it takes control. Returns whether anything was sent.
func click_frame(entity: int) -> bool:
	if entity < 0:
		return false
	if actions != null and actions.on_party_click(entity):
		return true
	if entity == int(_leader_row.get("entity", -2)):
		return false
	world.set_leader(entity)
	return true


func _refresh_frames() -> void:
	var sig := "%d|" % int(_u)
	for row in _rows:
		# The portrait changes with the alignment.
		var stage: int = world.entity_dark_stage(int(row["entity"])) if world.has_method("entity_dark_stage") else 0
		sig += "%d:%s:%d;" % [row["entity"], row["tag"], stage]
	if sig != _frames_sig:
		_frames_sig = sig
		_build_frames()
	for i in mini(_frames.size(), _rows.size()):
		var f: Dictionary = _frames[i]
		var row: Dictionary = _rows[i]
		f["name"].text = _member_name(row, i + 1)
		var max_hp := maxi(1, int(row["max_hp"]))
		f["hp"].text = "%d/%d" % [row["hp"], row["max_hp"]]
		(f["hp_bar"].get_meta("fill") as ColorRect).anchor_right = clampf(float(row["hp"]) / float(max_hp), 0.0, 1.0)
		var max_fp := int(row["max_fp"])
		f["fp"].text = "Force %d/%d" % [row["fp"], max_fp] if max_fp > 0 else ""
		f["fp"].visible = max_fp > 0
		f["fp_bar"].visible = max_fp > 0
		(f["fp_bar"].get_meta("fill") as ColorRect).anchor_right = clampf(float(row["fp"]) / float(maxi(1, max_fp)), 0.0, 1.0)
		var current: Dictionary = row["current"]
		f["act"].text = _action_text(current, true) if not current.is_empty() else ""
		var intent_text: String = _intent_lines.get(int(row["entity"]), "") if _in_combat else ""
		var intent_label: Label = f["intent"]
		if intent_label.text != intent_text:
			intent_label.text = intent_text
			intent_label.visible = intent_text != ""
		var orders: Array = MARKERS.sequence(row)["steps"].filter(func(s: Dictionary) -> bool: return s["order"])
		for n in 4:
			var chip: Button = f["chips"][n]
			chip.visible = n < orders.size()
			if n < orders.size():
				chip.icon = _action_icon(orders[n]["action"])
				chip.text = "" if chip.icon != null else "%d %s" % [orders[n]["number"], _action_text(orders[n]["action"], false)]
		_refresh_effects(f, int(row["entity"]))
		_refresh_form_chip(f, bool(row["leader"]))
		var panel: PanelContainer = f["panel"]
		var leader := bool(row["leader"])
		# A new style box only when the leader changes (a style change re-lays the panel out).
		if f.get("leader_style", null) != leader:
			f["leader_style"] = leader
			panel.add_theme_stylebox_override("panel", UI.box(UI.PANEL, UI.GOLD if leader else UI.LINE, 1.5 if leader else 1.0, _u * 0.4, int(_u * 0.45)))
		panel.modulate = Color(1, 1, 1, 1) if bool(row["alive"]) else Color(1, 1, 1, 0.45)


## Whether the leader knows any Force form (never in KotOR I).
func has_forms() -> bool:
	return world != null and world.has_method("leader_forms") and not (world.leader_forms() as Dictionary).is_empty()


## The form chip, or its key: the picker opens on the leader's forms. A leader with none is told so.
func _on_form_chip() -> void:
	if not has_forms():
		show_notice("This character knows no Force forms", true)
		return
	if open_form_picker.is_valid():
		open_form_picker.call()


## The leader's form chip: the current form's picture (else its short name), dimmed while it is not
## active (a lightsaber form without a lightsaber), hidden when the game gives no forms. The forms
## are re-read when the adapter's forms serial moves, the leader changes, or once a second (a power
## learned at a level-up moves none of them).
func _refresh_form_chip(f: Dictionary, leader: bool) -> void:
	var chip: Button = f["form_chip"]
	if not leader or not world.has_method("leader_forms"):
		chip.visible = false
		return
	var key := "%d:%d:%d" % [world.forms_serial(), int(f["entity"]), floori(Time.get_ticks_msec() / 1000.0)]
	if f.get("form_key", "") == key:
		return
	f["form_key"] = key
	var forms: Dictionary = world.leader_forms()
	chip.visible = not forms.is_empty()
	if forms.is_empty():
		return
	var name := FORM_TEXT.current_name(forms)
	var picture: Texture2D = null
	for known in forms["known"]:
		if int(known["id"]) == int(forms["current"]):
			picture = UI.picture(str(known.get("icon", "")), _icons)
	chip.icon = picture
	chip.text = (" " + name) if name != "" else " No form"
	if picture == null and name != "":
		chip.text = FORM_TEXT.short(name)
	chip.modulate = Color(1, 1, 1, 1) if bool(forms["active"]) else Color(1, 1, 1, 0.5)
	chip.tooltip_text = FORM_TEXT.chip_tip(forms, KEYMAP.hint(KEYMAP.OPEN_FORMS))


## Re-reads each companion's intent line about three times a second while a fight is on (Smart tactics only; the core gives
## `none` for the leader, Classic and a member with an order queued, which leaves no line).
func _poll_intents(delta: float) -> void:
	if not _in_combat or not world.has_method("party_intent"):
		if not _intent_lines.is_empty():
			_intent_lines.clear()
		_intent_age = INTENT_INTERVAL
		return
	_intent_age += delta
	if _intent_age < INTENT_INTERVAL:
		return
	_intent_age = 0.0
	_intent_lines.clear()
	for row in _rows:
		if row["leader"] or not row["alive"]:
			continue
		var intent: Dictionary = world.party_intent(int(row["entity"]))
		if intent.get("kind", "none") != "none":
			_intent_lines[int(row["entity"])] = str(intent.get("line", ""))


## What an action reads as: its feat, power or item, with the target's name when `with_target`.
func _action_text(a: Dictionary, with_target: bool) -> String:
	var text := "Action"
	match a.get("kind", "other"):
		"attack":
			var word: String = a.get("mode", "")
			text = BAR.MODE_LABELS.get(word, word) if word != "" else "Attack"
		"cast":
			text = bar.power_label(world, int(a.get("power", -1)))
		"item":
			text = _item_name(int(a.get("item", -1)))
	var target := int(a.get("target", -1))
	if with_target and target >= 0 and a.get("kind", "") != "item":
		var who: String = world.entity_name(target)
		if who != "":
			text += " on " + who
	return text


## The picture of an action: its feat, power or item, else the weapon in hand. Mode pictures
## come from the leader's list, so another member's feat may have none.
func _action_icon(a: Dictionary) -> Texture2D:
	match a.get("kind", "other"):
		"attack":
			var word: String = a.get("mode", "")
			if word == "":
				return _icon(world.leader_weapon_icon())
			for m in world.attack_modes():
				if m["mode"] == word:
					return _icon(str(m.get("icon", "")))
		"cast":
			return _icon(world.power_icon(int(a.get("power", -1))))
		"item":
			return _icon(world.item_icon(int(a.get("item", -1))))
	return null


func _item_name(item: int) -> String:
	for q in bar.quick_items(world):
		for m in q["members"]:
			if int(m["item"]) == item and str(m["name"]) != "":
				return str(m["name"])
	return "Item"


# ---- target panel ----

func _build_target_panel() -> void:
	_target_panel = PanelContainer.new()
	_target_panel.name = "Target"
	_target_panel.mouse_filter = Control.MOUSE_FILTER_STOP
	_target_panel.anchor_left = 0.5
	_target_panel.anchor_right = 0.5
	_target_panel.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_target_panel.mouse_entered.connect(func() -> void: _panel_hot = true)
	_target_panel.mouse_exited.connect(func() -> void: _panel_hot = false)
	var box := VBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_panel.add_child(box)
	var top := HBoxContainer.new()
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_name = Label.new()
	_target_name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_target_name.clip_text = true
	_target_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_target_name.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_hp = Label.new()
	_target_hp.mouse_filter = Control.MOUSE_FILTER_IGNORE
	top.add_child(_target_name)
	top.add_child(_target_hp)
	box.add_child(top)
	var back := ColorRect.new()
	back.color = Color(0.0, 0.0, 0.0, 0.7)
	_target_back = back
	back.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_fill = ColorRect.new()
	_target_fill.color = BAD
	_target_fill.set_anchors_preset(Control.PRESET_FULL_RECT)
	_target_fill.mouse_filter = Control.MOUSE_FILTER_IGNORE
	back.add_child(_target_fill)
	box.add_child(back)
	_target_odds = Label.new()
	_target_odds.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_child(_target_odds)
	_target_hint = Label.new()
	_target_hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_target_hint.visible = false
	box.add_child(_target_hint)
	_target_terms = Label.new()
	_target_terms.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_target_terms.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(_target_terms)
	_target_panel.visible = false
	_root.add_child(_target_panel)


func _style_target() -> void:
	_target_back.custom_minimum_size = Vector2(0.0, maxf(3.0, _u * 0.23))
	_target_panel.custom_minimum_size = Vector2(_u * 17.0, 0.0)
	_target_panel.add_theme_stylebox_override("panel", UI.box(UI.PANEL, UI.LINE, 1.0, _u * 0.5, int(_u * 0.6)))
	UI.styled(_target_name, int(_u * 1.05), 600.0, UI.TEXT)
	UI.styled(_target_hp, int(_u * 0.85), 500.0, BAD)
	UI.styled(_target_odds, int(_u * 0.9), 500.0, UI.CYAN)
	UI.styled(_target_hint, int(_u * 0.85), 600.0, BAD)
	_target_hint.custom_minimum_size = Vector2(_u * 16.0, 0.0)
	UI.styled(_target_terms, int(_u * 0.75), 400.0, UI.DIM)
	_target_terms.custom_minimum_size = Vector2(_u * 16.0, 0.0)


## The hovered hostile, else (while the pointer is over the panel) the one last shown, else the
## selected one, else the one the leader is attacking; -1 for none.
func target_for_panel() -> int:
	if _planning():
		return key_target()
	var hover := _hovered_hostile()
	if hover >= 0:
		return hover
	if _panel_hot and _kept_target >= 0 and world.is_attackable(_kept_target):
		return _kept_target
	return key_target()


func _hovered_hostile() -> int:
	if not hovered_of.is_valid() or _mouse_over_hud():
		return -1
	var h: int = hovered_of.call()
	return h if h >= 0 and world.is_attackable(h) else -1


func _mouse_over_hud() -> bool:
	# Mouse look and the gamepad point with the screen centre, never at the HUD.
	if POINTER.centre:
		return false
	var c := get_viewport().gui_get_hovered_control()
	return c != null and _root.is_ancestor_of(c)


## The target a bar key or Enter acts on: the hovered, selected or current enemy.
## During mouse-look planning, selection takes priority. Does not change the selection.
func key_target() -> int:
	var r := _resolve_key_target()
	return int(r.get("index", -1))


## The same target, for a key or click that is about to act on it: a hovered hostile that is not
## yet the selected one becomes the selected one (hover an enemy and press the action's key).
## `by_key`: a keyboard press, which always takes the highlighted enemy, planning or not;
## a click on a bar button while planning keeps the selected one.
func take_key_target(by_key := false) -> int:
	var r := _resolve_key_target(by_key)
	if r.is_empty():
		return -1
	if bool(r["select"]):
		selected = int(r["index"])
	return int(r["index"])


# {"index", "select"} from the core adapter's rule (input.rs `action_target`), or {}.
func _resolve_key_target(by_key := false) -> Dictionary:
	var current: Dictionary = _leader_row.get("current", {})
	var cur := int(current.get("target", -1))
	if cur >= 0 and (current.get("kind", "") == "item" or not world.is_attackable(cur)):
		cur = -1
	var sel := selected if selected >= 0 and world.is_attackable(selected) else -1
	# Moving the pointer to a HUD button can cross other enemies, so a planning click keeps the
	# chosen target. A key press does not move the pointer: the highlighted enemy is meant.
	var hover := -1 if _planning() and sel >= 0 and not by_key else _hovered_hostile()
	return world.action_target(hover, sel, cur)


func _refresh_target(_delta: float) -> void:
	var t := target_for_panel()
	var hover := _hovered_hostile() >= 0
	var shown := t >= 0 and (_in_combat or _linger > 0.0 or hover)
	_target_panel.visible = shown
	if not shown:
		_kept_target = -1
		return
	_kept_target = t
	_target_name.text = world.entity_name(t)
	for b in world.hp_bars():
		if int(b["index"]) == t:
			_target_hp.text = "%d/%d" % [b["hp"], b["max_hp"]]
			_target_fill.anchor_right = clampf(float(b["hp"]) / float(maxi(1, int(b["max_hp"]))), 0.0, 1.0)
	# The odds are the attack's: while a power or an item is being aimed they would answer the wrong question.
	var aiming: String = actions.armed_use().get("kind", "") if actions != null and actions.armed() else ""
	var show_odds := bool(SETTINGS.get_value(SETTINGS.COMBAT_SHOW_ODDS)) and aiming not in ["power", "item", "friend_item"]
	_refresh_hint(t, aiming)
	_target_odds.visible = show_odds
	_target_terms.visible = false
	if not show_odds:
		return
	var key := "%d|%s" % [t, _hover_mode]
	_preview_age += 1
	if key != _preview_key or _preview_age >= PREVIEW_FRAMES:
		_preview_key = key
		_preview_age = 0
		_preview = world.attack_preview(t, _hover_mode)
	_target_odds.text = odds_text(_preview)
	var want_terms: bool = _panel_hot or Input.is_action_pressed(KEYMAP.SHOW_HIT_TERMS)
	_target_terms.visible = want_terms and bool(_preview.get("ok", false))
	_target_terms.text = terms_text(_preview) if _target_terms.visible else ""


## The hint line under the target (ADR-0047 am. 4): what the weapon in hand, or the power or item
## being aimed, would lose to the target's defences. Hidden for a full verdict, a refusal and
## when the setting is off; it does not depend on the odds setting.
func _refresh_hint(target: int, aiming: String) -> void:
	var want := bool(SETTINGS.get_value(SETTINGS.COMBAT_HINTS)) and aiming not in ["friend_item", "skill"] and world.has_method("attack_effectiveness")
	if not want:
		_target_hint.visible = false
		return
	var use: Dictionary = actions.armed_use() if aiming != "" else {"kind": "attack", "mode": _hover_mode}
	var key := "%d|%s|%s|%s" % [target, use.get("kind", ""), str(use.get("id", "")), str(use.get("mode", ""))]
	_hint_age += 1
	if key != _hint_key or _hint_age >= PREVIEW_FRAMES:
		_hint_key = key
		_hint_age = 0
		_hint = world.attack_effectiveness(target, use)
	_apply_hint(_hint)


## Shows or hides the hint label for an `attack_effectiveness` answer: red for a wasted attack,
## gold for a reduced one, hidden otherwise.
func _apply_hint(h: Dictionary) -> void:
	var verdict := str(h.get("verdict", "full"))
	var shown := bool(h.get("ok", false)) and verdict != "full" and str(h.get("text", "")) != ""
	_target_hint.visible = shown
	if not shown:
		return
	_target_hint.text = str(h["text"])
	_target_hint.add_theme_color_override("font_color", BAD if verdict == "wasted" else UI.GOLD)

## The panel's line: "78% to hit   6-14 damage" (or why there is no preview).
static func odds_text(p: Dictionary) -> String:
	if p.is_empty():
		return ""
	if not bool(p.get("ok", false)):
		return "Cannot attack: %s" % str(p.get("refusal", "")).replace("_", " ")
	var text := "%d%% to hit   %d-%d damage" % [p["hit_percent"], p["damage_min"], p["damage_max"]]
	if int(p["attacks"]) > 1:
		text += "   x%d attacks" % int(p["attacks"])
	if int(p["critical_percent"]) > 0:
		text += "   crit %d%%" % int(p["critical_percent"])
	return text


## The terms behind the chance, one per line: "Your attack  +5  Base attack bonus".
static func terms_text(p: Dictionary) -> String:
	var lines: PackedStringArray = []
	for t in p.get("terms", []):
		var who := "Your attack" if t["kind"] == "attack" else ("Their defence" if t["kind"] == "defence" else ("Their deflection roll" if t["kind"] == "deflection" else "Miss chance"))
		var value := int(t["value"])
		lines.append("%s  %s%d%s  %s" % [who, "+" if value >= 0 and t["kind"] != "miss" else "", value, "%" if t["kind"] == "miss" else "", t["source"]])
	if bool(p.get("assured", false)):
		lines.append("Every hit lands")
	if bool(p.get("deflected", false)):
		lines.append("The attack is deflected")
	return "\n".join(lines)


# ---- queue strip and action bar ----

func _refresh_bottom(delta: float, slow := true) -> void:
	# Shifts mostly come in conversations, when the HUD is hidden: they wait for it, then show
	# one at a time whether or not the bar is up.
	if _cue_left <= 0.0 and not _alignment_lines.is_empty():
		_cue_label.text = _alignment_lines.pop_front()
		_cue_label.visible = true
		_cue_left = CUE_SECONDS
	if _cue_left > 0.0:
		_cue_left -= delta
		_cue_label.modulate.a = clampf(_cue_left / 0.5, 0.0, 1.0)
		if _cue_left <= 0.0:
			_cue_label.text = ""
			_cue_label.visible = false
	if _notice_left > 0.0:
		_notice_left -= delta
		if _notice_left <= 0.0:
			_notice_label.text = ""
	for n in range(_flashes.size() - 1, -1, -1):
		_flashes[n]["left"] = float(_flashes[n]["left"]) - delta
		if float(_flashes[n]["left"]) <= 0.0:
			_flashes.remove_at(n)
			_strip_sig = ""
	_refresh_strip()
	if slow:
		_refresh_bar()
	else:
		_apply_chord()


func _flash_from(notices: Array) -> void:
	for n in notices:
		var kind: String = n.get("kind", "")
		var line := ALIGNMENT_TEXT.notice(kind, str(n.get("reason", "")))
		if line != "":
			_alignment_lines.append(line)
			continue
		if kind == "hint":
			if bool(SETTINGS.get_value(SETTINGS.COMBAT_HINTS)):
				show_notice("%s: %s" % [world.entity_name(int(n.get("actor", -1))), str(n.get("reason", ""))], true)
			continue
		if kind != "order_failed" and kind != "order_dropped":
			continue
		var reason := str(n.get("reason", "")).replace("_", " ")
		_flashes.append({"text": "x %s" % reason if reason != "" else "x order", "left": FLASH_SECONDS})
		_strip_sig = ""
		wake()


func _chip_style(line: Color) -> StyleBox:
	return UI.box(UI.PANEL, line, 1.0, _u * 0.3, int(_u * 0.35))


func _refresh_strip() -> void:
	var current: Dictionary = _leader_row.get("current", {})
	var plan: Dictionary = MARKERS.sequence(_leader_row)
	var back: Dictionary = plan["then"]
	var sig := "%d|%s|%s|" % [int(_u), str(current.get("action", -1)), str(back.get("action", -1))]
	for step: Dictionary in plan["steps"]:
		sig += "%s:%s," % [step["number"], step["action"]["action"]]
	sig += "|%d" % _flashes.size()
	if sig != _strip_sig:
		_strip_sig = sig
		for c in _strip.get_children():
			_strip.remove_child(c)
			c.queue_free()
		var clock := Clock.new()
		clock.custom_minimum_size = Vector2(_u * 2.6, _u * 2.6)
		clock.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		clock.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_clock = clock
		_strip.add_child(clock)
		var idle := current.is_empty()
		_strip.add_child(_queue_tile("Idle" if idle else _action_text(current, false),
			null if idle else _action_icon(current), 0 if idle else 1, UI.GOLD, _u * NOW_DISC))
		_strip.add_child(_strip_arrow())
		var given := 0
		for step: Dictionary in plan["steps"]:
			if step["number"] == 1:
				continue
			var tile := _queue_tile(_action_text(step["action"], false), _action_icon(step["action"]), step["number"], UI.CYAN, _u * NEXT_DISC)
			if step["order"]:
				tile.name = "order_%d" % given
				given += 1
				tile.mouse_filter = Control.MOUSE_FILTER_STOP
				tile.pressed.connect(_on_order_pressed.bind(int(step["action"]["action"])))
				var remove := UI.styled(Label.new(), int(_u * 0.7), 600.0, UI.TEXT)
				remove.add_theme_color_override("font_outline_color", Color.BLACK)
				remove.add_theme_constant_override("outline_size", int(_u * 0.2))
				remove.text = "x"
				remove.mouse_filter = Control.MOUSE_FILTER_IGNORE
				remove.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
				remove.grow_horizontal = Control.GROW_DIRECTION_BEGIN
				remove.offset_right = -_u * 0.25
				tile.add_child(remove)
			_strip.add_child(tile)
		for _n in BAR_ORDERS - given:
			_strip.add_child(_queue_room())
		if not back.is_empty():
			_strip.add_child(_strip_arrow())
			_strip.add_child(_queue_tile("Then " + _action_text(back, false), _action_icon(back), 0, UI.STEEL, _u * NEXT_DISC))
		for flash in _flashes:
			var red := PanelContainer.new()
			red.add_theme_stylebox_override("panel", _chip_style(BAD))
			red.mouse_filter = Control.MOUSE_FILTER_IGNORE
			var red_label := UI.styled(Label.new(), int(_u * 0.8), 600.0, BAD)
			red_label.text = str(flash["text"])
			red_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
			red.add_child(red_label)
			_strip.add_child(red)
	if _clock != null and is_instance_valid(_clock):
		var v := -1.0
		if bool(_leader_row.get("has_round", false)):
			var start := int(_leader_row["round_start"])
			var span := maxi(1, int(_leader_row["round_end"]) - start + 1)
			v = clampf(float(int(_leader_row["tick"]) - start) / float(span), 0.0, 1.0)
		(_clock as Clock).value = v
		_clock.queue_redraw()


# One step of the plan in the queue strip: the same round picture as over the target's head, with
# small text below. It takes no clicks unless the caller says so. Compare _slot_button: the bar's
# buttons are square, sit in a dock and show keys.
func _queue_tile(text: String, picture: Texture2D, number: int, rim: Color, across: float) -> Button:
	var tile := Button.new()
	tile.custom_minimum_size = Vector2(maxf(across, _u * 4.0), across + _u * 1.0)
	tile.focus_mode = Control.FOCUS_NONE
	tile.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tile.size_flags_vertical = Control.SIZE_SHRINK_END
	for state in ["normal", "hover", "pressed", "focus"]:
		tile.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	var face := VBoxContainer.new()
	face.name = "Face"
	face.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	face.add_theme_constant_override("separation", 0)
	face.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tile.add_child(face)
	face.add_child(MARKERS.disc(picture, number, rim, across, _u))
	var caption := UI.styled(Label.new(), int(_u * 0.55), 500.0, UI.TEXT)
	caption.name = "Caption"
	caption.text = text
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	caption.clip_text = true
	caption.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	caption.add_theme_color_override("font_outline_color", Color.BLACK)
	caption.add_theme_constant_override("outline_size", int(_u * 0.2))
	caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
	face.add_child(caption)
	return tile


# A place in the queue with nothing in it: a small hollow ring that no one will try to press.
func _queue_room() -> Control:
	var room := Panel.new()
	room.name = "Room"
	room.add_theme_stylebox_override("panel", _room_style())
	room.custom_minimum_size = Vector2(_u, _u)
	room.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	room.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return room


func _strip_arrow() -> Label:
	var arrow := UI.styled(Label.new(), int(_u * 1.1), 600.0, UI.DIM)
	arrow.text = ">"
	arrow.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	arrow.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return arrow


func _on_order_pressed(action: int) -> void:
	commands.clear_order(action)


func _refresh_bar() -> void:
	if _leader_row.is_empty():
		return
	var leader := int(_leader_row["entity"])
	var slots: Array = bar.slots(world, leader, _in_combat, BAR.character_key(_leader_row))
	var sig := "%d|%s|" % [int(_u), _on_pad()]
	for s in slots:
		sig += "%s%s;" % ["c" if s.get("custom", false) else "", s["id"]]
	if sig != _bar_sig:
		_bar_sig = sig
		_build_bar(slots)
	for i in mini(slots.size(), _slot_buttons.size()):
		var b: Button = _slot_buttons[i]
		var empty: bool = slots[i]["kind"] == "empty"
		b.disabled = not bool(slots[i]["enabled"])
		_show_slot(b, _icon(str(slots[i]["icon"])), str(slots[i]["label"]))
		# A free slot of a customised bar is a dim placeholder that shows its key.
		b.modulate.a = 0.4 if empty else 1.0
	_apply_chord()


func _build_bar(slots: Array) -> void:
	close_power_column()
	for c in _bar_box.get_children():
		_bar_box.remove_child(c)
		c.queue_free()
	_slot_buttons = []
	var prev_kind := ""
	var pad_texts := chord_texts(slots)
	for i in slots.size():
		var s: Dictionary = slots[i]
		if prev_kind != "" and prev_kind != s["kind"] and not s.get("custom", false):
			var gap := Control.new()
			gap.custom_minimum_size = Vector2(_u * 0.5, 0.0)
			gap.mouse_filter = Control.MOUSE_FILTER_IGNORE
			_bar_box.add_child(gap)
		prev_kind = s["kind"]
		var b := _slot_button(str(s["label"]), int(s["key_index"]), KEYMAP.ACTION_BAR[int(s["key_index"]) - 1] if int(s["key_index"]) > 0 else &"", pad_texts[i])
		b.name = "slot_%d" % (i + 1)
		b.pressed.connect(_on_slot_pressed.bind(i))
		if s["kind"] != "empty":
			# What the action does, read when the pointer rests on the slot (action_tooltip.gd).
			b.tooltip_text = str(s["label"]) if str(s["label"]) != "" else "Action"
			b.set_tip(_slot_tip.bind(i))
		if s["kind"] == "mode":
			b.mouse_entered.connect(func() -> void: _hover_mode = str(s["mode"]))
			b.mouse_exited.connect(func() -> void: _hover_mode = "")
		elif s["kind"] == "power":
			# The slot's power is read when the pointer arrives: a line's default can change.
			b.mouse_entered.connect(_on_power_slot_entered.bind(i))
			b.mouse_exited.connect(func() -> void: _hover_power = -1)
		_bar_box.add_child(b)
		_slot_buttons.append(b)
	# The picker's button, always there while the bar shows (a character with no power sees only
	# attacks in it). The K panel is still how to cast what is not on the bar.
	var edit := Button.new()
	edit.name = "slot_edit"
	edit.focus_mode = Control.FOCUS_NONE
	edit.text = "Edit"
	if not _on_pad() and InputMap.has_action(KEYMAP.OPEN_BAR_PICKER) and KEYMAP.label(KEYMAP.OPEN_BAR_PICKER) != "(unbound)":
		edit.add_child(UI.key_cap(KEYMAP.label(KEYMAP.OPEN_BAR_PICKER), _u))
	edit.add_theme_font_size_override("font_size", maxi(int(_u * 0.65), UI.MIN_TEXT))
	edit.custom_minimum_size = Vector2(_u * 4.4, _u * SLOT_HEIGHT)
	edit.pressed.connect(_on_edit_pressed)
	_bar_box.add_child(edit)


func _on_power_slot_entered(index: int) -> void:
	var slots: Array = _bar_slots()
	if index < slots.size() and slots[index]["kind"] == "power":
		_hover_power = int(slots[index]["spell"])
	open_power_column(index)


func _bar_slots() -> Array:
	return bar.slots(world, int(_leader_row.get("entity", -1)), _in_combat, BAR.character_key(_leader_row))


## Opens the column of a power line's tiers above bar slot `index` (nothing for a line of one).
func open_power_column(index: int) -> void:
	var slots: Array = _bar_slots()
	if index < 0 or index >= slots.size() or slots[index].get("members", []).size() < 2:
		return
	_power_col_grace = QUICK_ROW_GRACE
	if _power_col == null or not _power_col.visible or _power_col_index != index:
		_build_power_column(index)


## Closes the tier column.
func close_power_column() -> void:
	if _power_col != null:
		_power_col.visible = false
		for c in _power_col_box.get_children():
			_power_col_box.remove_child(c)
			c.queue_free()
	_power_col_buttons = []
	_power_col_index = -1


# A button per tier, lowest first, so the best sits at the bottom next to the slot; the slot's
# default is gold-framed. A click makes that tier the default and does not cast it.
func _build_power_column(index: int) -> void:
	var slots: Array = _bar_slots()
	if index < 0 or index >= slots.size() or slots[index].get("members", []).size() < 2:
		close_power_column()
		return
	var s: Dictionary = slots[index]
	if _power_col == null:
		_power_col = PanelContainer.new()
		_power_col.name = "PowerColumn"
		_power_col_box = VBoxContainer.new()
		_power_col.add_child(_power_col_box)
		_root.add_child(_power_col)
	_power_col.add_theme_stylebox_override("panel", UI.box(UI.DEEP, UI.LINE, 1.5, _u * 0.3, int(_u * 0.25)))
	_power_col_box.add_theme_constant_override("separation", int(_u * 0.25))
	for c in _power_col_box.get_children():
		_power_col_box.remove_child(c)
		c.queue_free()
	_power_col_buttons = []
	_power_col_index = index
	for m in s["members"]:
		var b := TIP_BUTTON.new()
		b.name = "tier_%d" % int(m["spell"])
		b.focus_mode = Control.FOCUS_NONE
		b.custom_minimum_size = Vector2(_u * 2.8, _u * 2.8)
		b.clip_contents = true
		b.tooltip_text = str(m["label"]) if str(m["label"]) != "" else "Power"
		var is_default: bool = int(m["spell"]) == int(s["spell"])
		var fill := UI.CHOSEN_FILL if is_default else UI.REST_FILL
		var line := UI.GOLD if is_default else UI.LINE
		for state in ["normal", "hover", "pressed", "focus", "disabled"]:
			b.add_theme_stylebox_override(state, UI.box(fill if state != "hover" else UI.HOVER_FILL, line, 1.5 if is_default else 1.0, _u * 0.2, int(_u * 0.1)))
		var pic := TextureRect.new()
		pic.name = "Icon"
		pic.texture = _icon(str(m["icon"]))
		pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		pic.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, int(_u * 0.2))
		pic.modulate.a = 1.0 if bool(m["enabled"]) else 0.4
		pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
		b.add_child(pic)
		b.set_tip(func() -> String: return ACTION_TIP.power_tip(world, int(m["spell"]), str(m["label"]), int(m["cost"]), bool(m["enabled"]), str(m.get("blocked", ""))))
		b.mouse_entered.connect(func() -> void: _hover_power = int(m["spell"]))
		b.mouse_exited.connect(func() -> void: _hover_power = -1)
		b.pressed.connect(choose_power_default.bind(int(s["line"]), int(m["spell"])))
		_power_col_box.add_child(b)
		_power_col_buttons.append(b)
	_power_col.visible = true
	_power_col.reset_size()
	_place_power_column()


# The column sits right above its slot, centred on it, kept on screen.
func _place_power_column() -> void:
	if _power_col == null or _power_col_index < 0 or _power_col_index >= _slot_buttons.size():
		return
	var slot: Control = _slot_buttons[_power_col_index]
	var size := _power_col.get_combined_minimum_size()
	_power_col.size = size
	var view := _root.get_viewport_rect().size
	var x := slot.global_position.x + (slot.size.x - size.x) * 0.5
	_power_col.global_position = Vector2(clampf(x, 0.0, maxf(view.x - size.x, 0.0)), maxf(slot.global_position.y - size.y, 0.0))


## Makes `spell` the default of power line `line` on the leader's bar and redraws. Does not cast.
func choose_power_default(line: int, spell: int) -> void:
	bar.set_power_default(BAR.character_key(_leader_row), line, spell)
	_refresh_bar()
	if _power_col != null and _power_col.visible:
		_build_power_column(_power_col_index)


# Keeps the column open while the pointer is on its slot or on it, for a short grace.
func _tick_power_column(delta: float) -> void:
	if _power_col == null or not _power_col.visible:
		return
	if _power_col_index < 0 or _power_col_index >= _slot_buttons.size():
		close_power_column()
		return
	_place_power_column()
	var mouse := get_viewport().get_mouse_position()
	var over: bool = _power_col.get_global_rect().has_point(mouse)
	over = over or (_slot_buttons[_power_col_index] as Control).get_global_rect().has_point(mouse)
	if over:
		_power_col_grace = QUICK_ROW_GRACE
		return
	_power_col_grace -= delta
	if _power_col_grace <= 0.0:
		close_power_column()


func _on_edit_pressed() -> void:
	wake()
	if open_picker.is_valid():
		open_picker.call()


## The leader's row of combat_status (what the picker names and files a layout under).
func leader_row() -> Dictionary:
	return _leader_row


## Whether any party member is in combat (the picker keeps new powers off a bar in a fight).
func in_combat() -> bool:
	return _in_combat


## A slot or quick picture from an absolute file path, cached (null for none).
func icon_texture(path: String) -> Texture2D:
	return _icon(path)


# Whether the last input came from a gamepad: the badges name its buttons then.
static func _on_pad() -> bool:
	var pad: Node = UI.pad_node()
	return pad != null and bool(pad.call("is_pad"))


## What reaches each of `slots` on a gamepad ("RT+A", or "" for none): the slots of `chord_slots`.
static func chord_texts(slots: Array) -> Array:
	var counts := {"RT": 0, "LT": 0}
	return slots.map(func(s: Dictionary) -> String:
		var kind := str(s["kind"])
		if not kind in ["attack", "mode", "power"]:
			return ""
		var trigger := "LT" if kind == "power" else "RT"
		var n: int = counts[trigger]
		counts[trigger] = n + 1
		return "%s+%s" % [trigger, CHORD_GLYPHS[n]] if n < CHORD_GLYPHS.size() else "")


# A slot or quick button: a picture with small text below, a badge top left with the key, or with
# `pad_text` while a gamepad is used (nothing where the pad has no button for it).
func _slot_button(text: String, _key_index: int, action: StringName, pad_text := "") -> TIP_BUTTON:
	var b := TIP_BUTTON.new()
	# A HUD button never takes keyboard focus: a focused button would turn Tab into focus
	# navigation and Space into "press it", stealing the party swap and the pause.
	b.focus_mode = Control.FOCUS_NONE
	b.custom_minimum_size = Vector2(_u * 3.6, _u * SLOT_HEIGHT)
	b.clip_contents = true
	var box := VBoxContainer.new()
	box.name = "Face"
	box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	box.alignment = BoxContainer.ALIGNMENT_CENTER
	box.add_theme_constant_override("separation", 0)
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	b.add_child(box)
	var pic := TextureRect.new()
	pic.name = "Icon"
	pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	pic.custom_minimum_size = Vector2(_u * 2.2, _u * 2.2)
	pic.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
	pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_child(pic)
	var caption := UI.styled(Label.new(), int(_u * 0.58), 500.0, UI.TEXT)
	caption.name = "Caption"
	caption.text = text
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	caption.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	caption.max_lines_visible = 2
	caption.add_theme_constant_override("line_spacing", -int(_u * 0.12))
	caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_child(caption)
	if _on_pad():
		if pad_text != "":
			var cap := UI.pad_cap(pad_text, _u)
			cap.name = "Key"
			cap.position = Vector2(_u * 0.15, _u * 0.15)
			b.add_child(cap)
	elif action != &"":
		var key: String = KEYMAP.label(action) if InputMap.has_action(action) else ""
		if key != "" and key != "(unbound)":
			b.add_child(UI.key_cap(key, _u))
	return b


# What a slot shows. A greyed slot dims its picture and text too: the button's own disabled
# look reaches only what it draws itself.
func _show_slot(b: Button, picture: Texture2D, text: String) -> void:
	var pic := b.get_node("Face/Icon") as TextureRect
	pic.texture = picture
	pic.visible = picture != null
	(b.get_node("Face/Caption") as Label).text = text
	(b.get_node("Face") as Control).modulate.a = 0.4 if b.disabled else 1.0


func _on_slot_pressed(index: int) -> void:
	var slots: Array = bar.slots(world, int(_leader_row.get("entity", -1)), _in_combat, BAR.character_key(_leader_row))
	if index >= slots.size() or slots[index]["kind"] == "empty":
		return
	_press_slot(slots[index], Input.is_key_pressed(KEY_SHIFT))


# The tooltip of bar slot `index`, read when the pointer rests on it: what the action does.
func _slot_tip(index: int) -> String:
	var slots: Array = bar.slots(world, int(_leader_row.get("entity", -1)), _in_combat, BAR.character_key(_leader_row))
	if index >= slots.size():
		return ""
	var s: Dictionary = slots[index]
	match str(s["kind"]):
		"attack":
			return ACTION_TIP.attack_tip()
		"mode":
			return ACTION_TIP.mode_tip(world, str(s["mode"]), str(s["label"]))
		"power":
			return ACTION_TIP.power_tip(world, int(s["spell"]), str(s["label"]), int(s.get("cost", -1)), bool(s["enabled"]), str(s.get("blocked", "")))
	return ""


# A bar slot pressed by the mouse or its key: it goes to the queue for the target there is (the
# hovered, selected or current one), and only with none does it wait for a click on one.
func _press_slot(slot: Dictionary, shift: bool, by_key := false) -> void:
	wake()
	if not bool(slot["enabled"]):
		show_notice("Not available now", true)
		return
	var queue := shift or _planning()
	if bar.activate(slot, take_key_target(by_key), queue, commands) == "arm":
		_arm_slot(slot, queue)


# ---- quick items ----

# One slot per group (V healing, B stims, G grenades, H shields, none for the rest), showing the
# group's default item. While the pointer is on a slot with two or more items, a row of them
# opens above it; a click on one makes it the default and does not use it.
func _refresh_quick() -> void:
	# The pad changes: a button moved on the Controls page changes what a slot shows.
	var seen := "%d|%d|%s|%s" % [world.item_serial(), world.leader_index(), _on_pad(), KEYMAP.pad_changes()]
	if seen == _quick_seen:
		return
	_quick_seen = seen
	var items: Array = bar.quick_items(world)
	var sig := "%d|%d|%s|%s" % [int(_u), items.size(), _on_pad(), KEYMAP.pad_changes()]
	for q in items:
		sig += "|%d:%s:%s" % [q["key_index"], q["group"], q["key"]]
	if sig != _quick_sig:
		_quick_sig = sig
		for c in _quick_box.get_children():
			if c == _stealth_button:
				continue
			_quick_box.remove_child(c)
			c.queue_free()
		_quick_buttons = []
		var actions_by_key := {1: KEYMAP.QUICK_ITEM_1, 2: KEYMAP.QUICK_ITEM_2, 3: KEYMAP.QUICK_THROW, 4: KEYMAP.QUICK_SHIELD}
		for i in items.size():
			var q: Dictionary = items[i]
			var key_index := int(q["key_index"])
			var action: StringName = actions_by_key.get(key_index, &"")
			var b := _slot_button("", key_index, action, PAD_GLYPHS.input_label(KEYMAP.pad_input(action)))
			b.name = "quick_%d" % i
			b.size_flags_vertical = Control.SIZE_SHRINK_END
			var count := UI.styled(Label.new(), int(_u * 0.7), 600.0, UI.GOLD)
			count.name = "Count"
			count.mouse_filter = Control.MOUSE_FILTER_IGNORE
			count.set_anchors_and_offsets_preset(Control.PRESET_TOP_RIGHT)
			count.grow_horizontal = Control.GROW_DIRECTION_BEGIN
			count.offset_right = -_u * 0.25
			b.add_child(count)
			b.gui_input.connect(_on_quick_input.bind(i))
			b.pressed.connect(_on_quick_pressed.bind(i, false))
			b.set_tip(_quick_tip.bind(i))
			b.mouse_entered.connect(open_quick_row.bind(i))
			if bool(q["hostile"]):
				b.mouse_entered.connect(func() -> void: _hover_power = int(q["power"]))
				b.mouse_exited.connect(func() -> void: _hover_power = -1)
			_quick_box.add_child(b)
			_quick_buttons.append(b)
	for i in mini(items.size(), _quick_buttons.size()):
		var q: Dictionary = items[i]
		var b: Button = _quick_buttons[i]
		var name_text := str(q["name"]) if str(q["name"]) != "" else "Item"
		b.tooltip_text = name_text
		var count_text := "x%d" % q["count"]
		if int(q["total"]) != int(q["count"]):
			count_text += " / %d" % q["total"]
		(b.get_node("Count") as Label).text = count_text
		b.disabled = int(q["count"]) <= 0
		_show_slot(b, _icon(str(q["icon"])), name_text)
	if _quick_row != null and _quick_row.visible:
		_build_quick_row(_quick_row_index)


## The Stealth skill's row in skills.2da (SKILL_STEALTH in nwscript.nss).
const STEALTH_SKILL := 2

## The leader's stealth toggle (world.leader_stealth): {} without a leader or adapter.
func stealth_state() -> Dictionary:
	if world == null or not world.has_method("leader_stealth"):
		return {}
	return world.leader_stealth()


## Whether Stealth is offered: the leader wears a stealth field generator (or has a power or feat in its place), or
## is stealthed.
func stealth_offered() -> bool:
	var st := stealth_state()
	return bool(st.get("stealthed", false)) or bool(st.get("generator", false))


## The resref of the Stealth skill's icon ("" when there is none).
func stealth_icon_path() -> String:
	return str(world.skill_icon(STEALTH_SKILL)) if world.has_method("skill_icon") else ""


## Why entering stealth is refused, in a few words (the core's word from leader_stealth).
static func stealth_refusal_text(refusal: String) -> String:
	match refusal:
		"": return ""
		"not_allowed": return "Needs ranks in Stealth and a stealth field generator"
		"in_combat": return "Not in combat"
		"in_conversation": return "Not in a conversation"
	return "Cannot enter stealth now"


## The Stealth button and its key: leaves stealth, or enters it when the core would allow it, else
## says why not. The toggle is the Stealth skill used on the leader; the core decides.
func toggle_stealth() -> void:
	var st := stealth_state()
	if st.is_empty():
		return
	var refusal := str(st.get("refusal", ""))
	if not bool(st.get("stealthed", false)) and refusal != "":
		show_notice(stealth_refusal_text(refusal), true)
		return
	commands.stealth(STEALTH_SKILL)


# The Stealth button at the left end of the quick items: there only while the leader wears a
# stealth field generator (or has a power or feat in its place) or is stealthed, gold-framed while on, greyed with the reason when the
# core would refuse entering (in combat, in a conversation, no ranks).
func _refresh_stealth() -> void:
	var st := stealth_state()
	if not stealth_offered():
		if _stealth_button != null:
			_quick_box.remove_child(_stealth_button)
			_stealth_button.queue_free()
			_stealth_button = null
		_stealth_state = {}
		return
	if _stealth_button != null and (not is_equal_approx(_stealth_u, _u) or _stealth_pad != _on_pad()):
		_quick_box.remove_child(_stealth_button)
		_stealth_button.queue_free()
		_stealth_button = null
	if _stealth_button == null:
		_stealth_u = _u
		_stealth_pad = _on_pad()
		_stealth_state = {}
		_stealth_button = _slot_button("Stealth", 0, KEYMAP.TOGGLE_STEALTH, "LT")   # on the wheel
		_stealth_button.name = "stealth"
		_stealth_button.size_flags_vertical = Control.SIZE_SHRINK_END
		_stealth_button.pressed.connect(toggle_stealth)
		_stealth_button.set_tip(_stealth_tip)
		_quick_box.add_child(_stealth_button)
	if _stealth_button.get_index() != 0:
		_quick_box.move_child(_stealth_button, 0)
	if st == _stealth_state:
		return
	_stealth_state = st
	var on := bool(st.get("stealthed", false))
	_stealth_button.disabled = not on and str(st.get("refusal", "")) != ""
	for state in ["normal", "hover", "pressed", "focus", "disabled"]:
		if on:
			_stealth_button.add_theme_stylebox_override(state, UI.box(UI.CHOSEN_FILL if state != "hover" else UI.HOVER_FILL, UI.GOLD, 1.5, _u * 0.2, int(_u * 0.1)))
		else:
			_stealth_button.remove_theme_stylebox_override(state)
	_show_slot(_stealth_button, _icon(stealth_icon_path()), "Stealth on" if on else "Stealth")


func _stealth_tip() -> String:
	var st := _stealth_state
	var on := bool(st.get("stealthed", false))
	var note := "Stealth mode is on; press again to leave it" if on else stealth_refusal_text(str(st.get("refusal", "")))
	return ACTION_TIP.skill_tip(world, STEALTH_SKILL, "Stealth", note, "Skill · on" if on else "Skill")


## Opens the row of a group's items above quick slot `index` (nothing for a group of one).
func open_quick_row(index: int) -> void:
	var items: Array = bar.quick_items(world)
	if index < 0 or index >= items.size() or items[index]["members"].size() < 2:
		return
	_quick_row_grace = QUICK_ROW_GRACE
	if _quick_row == null or not _quick_row.visible or _quick_row_index != index:
		_build_quick_row(index)


## Closes the item row.
func close_quick_row() -> void:
	if _quick_row != null:
		_quick_row.visible = false
		for c in _quick_row_box.get_children():
			_quick_row_box.remove_child(c)
			c.queue_free()
	_quick_row_buttons = []


# Builds the row for slot `index`: a button per member, the default one gold-framed.
func _build_quick_row(index: int) -> void:
	var items: Array = bar.quick_items(world)
	if index < 0 or index >= items.size() or items[index]["members"].size() < 2:
		close_quick_row()
		return
	var q: Dictionary = items[index]
	if _quick_row == null:
		_quick_row = PanelContainer.new()
		_quick_row.name = "QuickRow"
		_quick_row_box = HBoxContainer.new()
		_quick_row.add_child(_quick_row_box)
		_root.add_child(_quick_row)
	_quick_row.add_theme_stylebox_override("panel", UI.box(UI.DEEP, UI.LINE, 1.5, _u * 0.3, int(_u * 0.25)))
	_quick_row_box.add_theme_constant_override("separation", int(_u * 0.25))
	for c in _quick_row_box.get_children():
		_quick_row_box.remove_child(c)
		c.queue_free()
	_quick_row_buttons = []
	_quick_row_index = index
	for m in q["members"]:
		var b := TIP_BUTTON.new()
		b.name = "member_%s" % str(m["key"]).replace(":", "_")
		b.focus_mode = Control.FOCUS_NONE
		b.custom_minimum_size = Vector2(_u * 2.8, _u * 2.8)
		b.clip_contents = true
		b.tooltip_text = str(m["name"]) if str(m["name"]) != "" else "Item"
		var is_default: bool = m["key"] == q["key"]
		var fill := UI.CHOSEN_FILL if is_default else UI.REST_FILL
		var line := UI.GOLD if is_default else UI.LINE
		for state in ["normal", "hover", "pressed", "focus", "disabled"]:
			b.add_theme_stylebox_override(state, UI.box(fill if state != "hover" else UI.HOVER_FILL, line, 1.5 if is_default else 1.0, _u * 0.2, int(_u * 0.1)))
		var pic := TextureRect.new()
		pic.name = "Icon"
		pic.texture = _icon(str(m["icon"]))
		pic.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		pic.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		pic.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, int(_u * 0.2))
		pic.modulate.a = 1.0 if int(m["count"]) > 0 else 0.4
		pic.mouse_filter = Control.MOUSE_FILTER_IGNORE
		b.add_child(pic)
		var badge := UI.styled(Label.new(), int(_u * 0.6), 600.0, UI.GOLD)
		badge.name = "Count"
		badge.text = "x%d" % int(m["count"])
		badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		badge.set_anchors_and_offsets_preset(Control.PRESET_BOTTOM_RIGHT)
		badge.grow_horizontal = Control.GROW_DIRECTION_BEGIN
		badge.grow_vertical = Control.GROW_DIRECTION_BEGIN
		badge.offset_right = -_u * 0.15
		b.add_child(badge)
		b.set_tip(_member_tip.bind(m["item"], m["count"]))
		b.pressed.connect(choose_quick_default.bind(str(q["group"]), str(m["key"])))
		_quick_row_box.add_child(b)
		_quick_row_buttons.append(b)
	_quick_row.visible = true
	_quick_row.reset_size()
	_place_quick_row()


# The row sits right above its slot, right edges level, kept on screen.
func _place_quick_row() -> void:
	if _quick_row == null or _quick_row_index >= _quick_buttons.size():
		return
	var slot: Control = _quick_buttons[_quick_row_index]
	var size := _quick_row.get_combined_minimum_size()
	_quick_row.size = size
	var x := slot.global_position.x + slot.size.x - size.x
	var view := _root.get_viewport_rect().size
	_quick_row.global_position = Vector2(maxf(x, 0.0), maxf(slot.global_position.y - size.y, 0.0))
	_quick_row.global_position.x = minf(_quick_row.global_position.x, maxf(view.x - size.x, 0.0))


## Makes member `key` the default of `group` and redraws the slots. Does not use the item.
func choose_quick_default(group: String, key: String) -> void:
	bar.set_quick_default(group, key)
	_quick_seen = ""
	_refresh_quick()


# Keeps the row open while the pointer is on its slot or on it, for a short grace.
func _tick_quick_row(delta: float) -> void:
	if _quick_row == null or not _quick_row.visible:
		return
	_place_quick_row()
	var mouse := get_viewport().get_mouse_position()
	var over: bool = _quick_row.get_global_rect().has_point(mouse)
	if _quick_row_index < _quick_buttons.size():
		over = over or (_quick_buttons[_quick_row_index] as Control).get_global_rect().has_point(mouse)
	if over:
		_quick_row_grace = QUICK_ROW_GRACE
		return
	_quick_row_grace -= delta
	if _quick_row_grace <= 0.0:
		close_quick_row()


# The tooltip of a row member: the inventory's for that item, counting its own stack.
func _member_tip(item: int, count: int) -> String:
	for row in world.party_pack():
		if int(row["item"]) == item:
			var entry: Dictionary = row.duplicate()
			entry["stack"] = count
			return TIP.tooltip_for(world, entry)
	return ""


# The tooltip of quick slot `index`, read when the pointer rests on it: the inventory's, for the
# item the slot would use, counting the slot's whole group. Empty for a slot that has run out,
# whose item is gone from the packs: the panel then shows its name.
func _quick_tip(index: int) -> String:
	var items: Array = bar.quick_items(world)
	if index >= items.size():
		return ""
	var q: Dictionary = items[index]
	for row in world.party_pack():
		if int(row["item"]) == int(q["item"]):
			var entry: Dictionary = row.duplicate()
			entry["stack"] = q["count"]
			return TIP.tooltip_for(world, entry)
	return ""


func _icon(path: String) -> Texture2D:
	return UI.picture(path, _icons)


func _on_quick_input(event: InputEvent, index: int) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT:
		_on_quick_pressed(index, true)


func _on_quick_pressed(index: int, give: bool) -> void:
	var items: Array = bar.quick_items(world)
	if index >= items.size():
		return
	use_quick(items[index], give or Input.is_key_pressed(KEY_SHIFT))


## Uses quick slot `q`. A friendly item goes to the leader at once, or with `give` waits for a
## party member (a click on a frame, or the next-member key); an item used on oneself only
## (`self_only`, an energy shield) always goes to the leader. A mine is laid where the leader stands. A thrown item goes at the current
## or hovered enemy as an order, or waits for a click.
func use_quick(q: Dictionary, give: bool) -> void:
	wake()
	if not bool(q.get("fits", true)):
		show_notice("Nothing here %s can use" % ("a droid" if bar.leader_droid() else "the living"), true)
		return
	if int(q["count"]) <= 0:
		show_notice("None left", true)
		return
	if str(q["group"]) == "mines":
		if actions != null:
			actions.lay_mine(int(q["item"]))
		else:
			bar.activate_quick(q, commands)
		return
	if not bool(q["hostile"]):
		if give and actions != null and not bool(q.get("self_only", false)):
			actions.arm_friend_item(int(q["item"]), str(q["name"]))
		else:
			var as_order: bool = commands.item_takes_action()
			bar.activate_quick(q, commands)
			if as_order and actions != null:
				actions.watch_sent(commands.last_item_id)
		return
	if actions != null and bool(q["thrown"]) and actions.armed_use().get("kind", "") == "item" and int(actions.armed_use()["id"]) == int(q["item"]):
		confirm_aim()
		return
	var result: String = bar.activate_quick(q, commands)
	if result == "arm":
		if actions != null:
			actions.arm("item", int(q["item"]), str(q["name"]), "", "order")
		else:
			show_notice("Pick a target", true)


# ---- keys ----

func _arm_slot(s: Dictionary, shift := false) -> void:
	if actions == null:
		show_notice("Pick a target", true)
		return
	match s["kind"]:
		"attack":
			actions.arm("attack", -1, "Attack", "", "order" if shift else "")
		"mode":
			actions.arm("mode", -1, str(s["label"]), str(s["mode"]), "order" if shift else "")
		"power":
			actions.arm("power", int(s["spell"]), str(s["label"]), "", "order")


## A key press from module.gd. Returns whether the HUD used it. Never called in a
## conversation (module.gd answers the keys there first).
func handle_key(event: InputEventKey) -> bool:
	if not event.pressed or event.echo or _rows.is_empty():
		return false
	# An armed friendly item: the next-member key picks the member after the leader.
	if actions != null and actions.armed() and actions.armed_use().get("kind", "") == "friend_item" and KEYMAP.pressed(event, KEYMAP.NEXT_PARTY_MEMBER):
		var next := _next_member()
		if next >= 0:
			actions.on_party_click(next)
		return true
	var number := KEYMAP.bar_slot(event)
	if number > 0:
		return press_bar_key(number, event.shift_pressed)
	if KEYMAP.pressed(event, KEYMAP.NEXT_TARGET):
		select_step(1)
		return true
	if KEYMAP.pressed(event, KEYMAP.PREV_TARGET):
		select_step(-1)
		return true
	if KEYMAP.pressed(event, KEYMAP.ATTACK_TARGET):
		if actions != null and actions.armed() and confirm_aim():
			return true
		attack_selected()
		return true
	if KEYMAP.pressed(event, KEYMAP.PIN_ACTION_BAR):
		toggle_pin()
		return true
	if KEYMAP.pressed(event, KEYMAP.OPEN_FORMS):
		_on_form_chip()
		return true
	if KEYMAP.pressed(event, KEYMAP.TOGGLE_STEALTH):
		toggle_stealth()
		return true
	if KEYMAP.pressed(event, KEYMAP.CLEAR_LAST_ORDER):
		commands.clear_last(_rows)
		return true
	if KEYMAP.pressed(event, KEYMAP.CLEAR_ALL_ORDERS):
		commands.clear_all()
		return true
	for pair in [[KEYMAP.QUICK_ITEM_1, 1], [KEYMAP.QUICK_ITEM_2, 2], [KEYMAP.QUICK_THROW, 3], [KEYMAP.QUICK_SHIELD, 4]]:
		if _loose(event, pair[0]):
			press_quick_key(pair[1], event.shift_pressed)
			return true
	return false


# A key of `action` pressed with or without Shift (and without Ctrl or Alt).
func _loose(event: InputEventKey, action: StringName) -> bool:
	return event.is_action(action, false) and not (event.ctrl_pressed or event.alt_pressed or event.meta_pressed)


func _next_member() -> int:
	var found := false
	for row in _rows:
		if found and bool(row["alive"]):
			return int(row["entity"])
		found = found or bool(row["leader"])
	for row in _rows:
		if bool(row["alive"]) and not bool(row["leader"]):
			return int(row["entity"])
	return -1


## The member before the leader (alive, wrapping), or -1.
func _prev_member() -> int:
	var before := -1
	for row in _rows:
		if bool(row["leader"]):
			if before >= 0:
				return before
			break
		if bool(row["alive"]):
			before = int(row["entity"])
	for i in range(_rows.size() - 1, -1, -1):
		var row: Dictionary = _rows[i]
		if bool(row["alive"]) and not bool(row["leader"]):
			return int(row["entity"])
	return -1


## The pad's LB / RB during a friendly-item aim: the item goes to the previous (-1) or next (1)
## member, the same path as the next-member key. Returns whether an item was armed for a member.
func step_party_target(direction: int) -> bool:
	if actions == null or not actions.armed() or actions.armed_use().get("kind", "") != "friend_item":
		return false
	var member := _next_member() if direction >= 0 else _prev_member()
	if member < 0:
		show_notice("No one else to give it to", true)
		return true
	actions.on_party_click(member)
	return true


## The pad's LB / RB during a thrown-item aim: the next (1) or previous (-1) enemy in view becomes
## the target and the throw goes to its feet, until the camera turns or the next step.
func snap_aim(direction: int) -> void:
	select_step(direction)
	var place: Variant = _entity_place(selected) if selected >= 0 else null
	if place != null and camera != null:
		_snap_point = place
		_snap_basis = camera.global_transform.basis


# The snapped throw point while it still holds (the camera has not turned), else null.
func _snap_aim() -> Variant:
	if _snap_point == null:
		return null
	if actions == null or not actions.armed_for_floor() or camera == null \
			or not camera.global_transform.basis.is_equal_approx(_snap_basis):
		_snap_point = null
		return null
	return _snap_point


# ---- the pad's trigger chords (gamepad.gd; layout in keymap.gd PAD) ----

const CHORD_GLYPHS := ["A", "B", "X", "Y"]

## The four slots a trigger chord reaches, in bar order, each a copy of the bar slot with
## "bar_index" (its place on the bar): kind "weapon" is the first four attack and mode slots,
## "force" the first four power slots.
func chord_slots(kind: StringName) -> Array:
	var wanted := ["attack", "mode"] if kind == &"weapon" else ["power"]
	var out: Array = []
	var slots := _bar_slots()
	for i in slots.size():
		if str(slots[i]["kind"]) in wanted:
			var s: Dictionary = (slots[i] as Dictionary).duplicate()
			s["bar_index"] = i
			out.append(s)
			if out.size() == 4:
				break
	return out


## A chord press: slot `index` (0-3) of `kind`, queued like a shifted bar key. Returns whether
## there was a slot.
func press_chord(kind: StringName, index: int) -> bool:
	var slots := chord_slots(kind)
	if index < 0 or index >= slots.size():
		wake()
		show_notice("Nothing in that slot", true)
		return false
	_press_slot(slots[index], true)
	return true


## While a trigger is held (`kind` "weapon" or "force"; &"" lets go) the four chord slots show the
## face-button glyphs over their key caps and the other bar slots dim.
func set_chord(kind: StringName) -> void:
	_chord = kind
	_apply_chord()


## The chord shown now ("weapon", "force" or &"").
func chord() -> StringName:
	return _chord


func _apply_chord() -> void:
	var mine := {}
	if _chord != &"":
		var order := chord_slots(_chord)
		for n in order.size():
			mine[int(order[n]["bar_index"])] = n
	for i in _slot_buttons.size():
		var b: Control = _slot_buttons[i]
		var old := b.get_node_or_null("ChordCap")
		var key := b.get_node_or_null("Key") as Control
		var glyph: String = CHORD_GLYPHS[int(mine[i])] if mine.has(i) else ""
		# Keep a cap that already shows the right glyph (this runs every frame while a trigger is held).
		if old != null and (glyph == "" or str(old.get_meta("chord_glyph", "")) != glyph):
			b.remove_child(old)
			old.queue_free()
			old = null
		if key != null:
			key.visible = glyph == ""
		if glyph != "" and old == null:
			var cap := UI.pad_cap(glyph, _u)
			cap.name = "ChordCap"
			cap.set_meta("chord_glyph", glyph)
			cap.position = Vector2(_u * 0.15, _u * 0.15)
			b.add_child(cap)
		if glyph == "" and _chord != &"":
			b.modulate.a = minf(b.modulate.a, 0.3)


## Bar key `number` (1 to 10): acts on the hovered or current hostile at once as an order, or,
## with none, arms the slot so the next click is its target. `shift` makes a plain attack join
## the queue. Returns true (the key was the bar's).
func press_bar_key(number: int, shift: bool) -> bool:
	var slots: Array = bar.slots(world, int(_leader_row.get("entity", -1)), _in_combat, BAR.character_key(_leader_row))
	wake()
	var slot: Dictionary = {}
	for s in slots:
		if int(s["key_index"]) == number:
			slot = s
	# No slot, or a free one on a customised bar: the key does nothing.
	if slot.is_empty() or slot["kind"] == "empty":
		return true
	_press_slot(slot, shift, true)
	return true


## Quick key 1 (V), 2 (B) or 3 (G).
func press_quick_key(number: int, shift: bool) -> void:
	var q: Dictionary = bar.quick_for_key(world, number)
	if q.is_empty():
		show_notice("Nothing in that slot", true)
		return
	use_quick(q, shift)


## F (1) and Shift+F (-1): the next or previous visible hostile, nearest to the camera first.
func select_step(direction: int) -> void:
	wake()
	var order := TARGETS.visible_hostiles(world, camera, node_of)
	var from := selected if selected >= 0 else key_target()
	var next := TARGETS.step(order, from, direction)
	if next < 0:
		show_notice("No enemy in view", true)
		return
	selected = next


## Enter: attack the target, or add an attack to the plan while the planning HUD is open.
func attack_selected() -> void:
	wake()
	var t := take_key_target(true)
	if t < 0:
		show_notice("No target - press F", true)
		return
	commands.attack(t, _planning())


# ---- auto-next ----

# When the leader's attack target has died and the setting is on, an ordinary Attack on the
# nearest hostile already in the fight that the leader can see (never an order). An enemy that
# has not joined the fight is never picked, so a kill does not send the character across the
# map. With none engaged yet it keeps watching while the leader is in combat, and gives up once
# the leader has something else to do or the fight is over; at most one attack per kill.
func _auto_next() -> void:
	var current: Dictionary = _leader_row.get("current", {})
	if current.get("kind", "") == "attack" and int(current.get("target", -1)) >= 0:
		_last_attack_target = int(current["target"])
		_auto_next_for = -1
		return
	if _last_attack_target < 0 or _auto_next_for == _last_attack_target:
		return
	if not world.entity_dead(_last_attack_target) and world.entity_alive(_last_attack_target):
		return
	if not bool(SETTINGS.get_value(SETTINGS.COMBAT_AUTO_NEXT)) or not current.is_empty() \
			or not (_leader_row.get("orders", []) as Array).is_empty() or not bool(_leader_row.get("in_combat", false)):
		_auto_next_for = _last_attack_target
		return
	var order := TARGETS.engaged_hostiles(world, node_of, _leader_position())
	if not order.is_empty():
		_auto_next_for = _last_attack_target
		commands.attack(int(order[0]), false)


# Where the leader stands (the camera's position when the leader has no node yet).
func _leader_position() -> Vector3:
	var node: Node3D = node_of.call(int(_leader_row.get("entity", -1))) if node_of.is_valid() else null
	if node != null and is_instance_valid(node):
		return node.global_position
	return camera.global_position if camera != null else Vector3.ZERO


# Hollow: a see-through fill would show the seam a flat circle has down its middle.
func _room_style() -> StyleBox:
	var style := MARKERS.round_box(Color.TRANSPARENT, Color(UI.STEEL, 0.8), 1, _u)
	style.draw_center = false
	return style


# ---- the reach of what is being aimed ----

## The area of power `power`, {"radius", "on_caster"}, or {} when it has none to draw.
func area_of(power: int) -> Dictionary:
	if power < 0 or not world.has_method("power_area"):
		return {}
	if not _areas.has(power):
		_areas[power] = world.power_area(power)
	return _areas[power]


## How far an action of the plan reaches, metres, or 0.
func action_reach(a: Dictionary) -> float:
	var area := area_of(int(a.get("power", -1)))
	return float(area.get("radius", 0.0))


# The power of the armed use, or -1.
func _armed_power() -> int:
	if actions == null or not actions.armed():
		return -1
	var use: Dictionary = actions.armed_use()
	match use.get("kind", ""):
		"power":
			return int(use["id"])
		"item":
			for q in bar.quick_items(world):
				for m in q["members"]:
					if int(m["item"]) == int(use["id"]):
						return int(m["power"])
	return -1


## True while a thrown item (grenade or mine) is armed: it always goes to the floor under the
## pointer, never snapping to a creature or the selected target.
func aims_at_floor() -> bool:
	return actions != null and actions.armed_for_floor() and camera != null and not _mouse_over_hud()


# What the armed use would go to now: {"index"} an entity, {"point"} a place on the floor, or {}.
func _aim() -> Dictionary:
	var mouse := POINTER.position(get_viewport())
	if _armed_mouse == Vector2.INF:
		_armed_mouse = mouse
	if aims_at_floor():
		var snap_at: Variant = _snap_aim()
		if snap_at != null:
			return {"point": snap_at}
		var spot: Variant = world.pick(camera.project_ray_origin(mouse), camera.project_ray_normal(mouse))
		return {"point": spot} if spot != null else {}
	var hover: int = hovered_of.call() if hovered_of.is_valid() and not _mouse_over_hud() else -1
	if hover >= 0:
		return {"index": hover}
	var target := key_target()
	if target >= 0 and mouse == _armed_mouse:
		return {"index": target}
	if actions != null and actions.armed_for_floor() and camera != null and not _mouse_over_hud():
		var point: Variant = world.pick(camera.project_ray_origin(mouse), camera.project_ray_normal(mouse))
		if point != null:
			return {"point": point}
	return {"index": target} if target >= 0 else {}


## Fires the armed use at what it is aimed at: Enter, or the throw key pressed again. False when
## it has no aim, and it stays armed.
func confirm_aim() -> bool:
	var aim := _aim()
	if aim.has("index"):
		return actions.on_click(int(aim["index"]), false, false)
	if aim.has("point"):
		return actions.on_floor_click(aim["point"])
	return false


func _refresh_area() -> void:
	if _area == null:
		_area = AREA.new(self)
	if actions == null or not actions.armed():
		_armed_mouse = Vector2.INF
		if world.has_method("stop_aiming"):
			world.stop_aiming()
	var power := _armed_power()
	var armed := power >= 0
	if not armed:
		power = _hover_power
	var area := area_of(power)
	if area.is_empty():
		_area.hide_area()
		return
	var centre: Variant = null
	if bool(area["on_caster"]):
		centre = _entity_place(int(_leader_row.get("entity", -1)))
	elif armed:
		var aim := _aim()
		if aim.has("point"):
			centre = aim["point"]
		elif aim.has("index"):
			centre = _entity_place(int(aim["index"]))
	else:
		centre = _entity_place(key_target())
	if centre == null:
		_area.hide_area()
	else:
		_area.show_at(centre, float(area["radius"]))
		_area.mark_struck(_struck_people(power, centre, float(area["radius"])) if aims_at_floor() else [])


# Those whom the armed thrown item would hit at `place`, for combat_area.gd.
func _struck_people(power: int, place: Vector3, reach: float) -> Array:
	var out: Array = []
	if not world.has_method("struck_at"):
		return out
	for index in world.struck_at(power, place, reach):
		var at: Variant = _entity_place(index)
		if at != null:
			out.append({"at": at, "radius": MARKERS.ring_radius(node_of.call(index))})
	return out


func _entity_place(index: int) -> Variant:
	if index < 0 or not node_of.is_valid():
		return null
	var node: Node3D = node_of.call(index)
	return node.global_position if node != null and is_instance_valid(node) else null


# The bar sits at the bottom centre; when the quick slots at the bottom right would run into it
# (a full bar in a narrow window, or a large Interface scale) it moves left, never past the left
# margin, so the two groups do not overlap.
func _place_bottom() -> void:
	var view := _root.get_viewport_rect().size
	var g := _u * 0.6
	var hint_size := _control_hint.get_combined_minimum_size() if _control_hint.visible else Vector2.ZERO
	var bar_width := _bottom.get_combined_minimum_size().x if _bottom.visible else 0.0
	var half := maxf(bar_width, hint_size.x) * 0.5
	var shift := 0.0
	if _quick_box.get_child_count() > 0:
		var quick_left := view.x - g - _quick_box.get_combined_minimum_size().x
		shift = minf(0.0, quick_left - _u * 0.6 - (view.x * 0.5 + half))
	shift = maxf(shift, g - (view.x * 0.5 - half))
	shift = minf(shift, 0.0)
	_bottom.offset_left = shift
	_bottom.offset_right = shift
	_control_hint.offset_left = shift
	_control_hint.offset_right = shift
	_control_hint.offset_bottom = -g
	_bottom.offset_bottom = -g - (hint_size.y + _u * 0.25 if _control_hint.visible else 0.0)


## The strip under a party frame: the member's effects that wear off, from `world.active_effects`.
## Redrawn only when the groups, the seconds left (to the strip's bucket) or a shield change; hidden
## by the "Show effects under party portraits" setting.
func _refresh_effects(f: Dictionary, entity: int) -> void:
	var strip: Node = f["effects"]
	var groups: Array = []
	if bool(SETTINGS.get_value(SETTINGS.PARTY_EFFECTS)) and world != null and world.has_method("active_effects"):
		groups = EFFECT_STRIP.filter_groups(world.active_effects(entity), false)
	var sig: String = EFFECT_STRIP.signature(groups)
	if sig != str(f["effects_sig"]):
		f["effects_sig"] = sig
		strip.show_icons(groups)
	# The time sweeps turn every frame, without rebuilding the strip.
	strip.update_times(groups)


## The screen rectangle of the target panel (hit chance, reasons) while it shows, else an empty one.
## The hold-Alt effects panel keeps clear of it.
func target_rect() -> Rect2:
	if _target_panel == null or not _target_panel.visible:
		return Rect2()
	return _target_panel.get_global_rect()
