# SPDX-License-Identifier: GPL-3.0-or-later
#
# The character sheet and the "level up available" mark (protocol v21, ADR-0038).
# A workspace screen (specs/ui-design-language.md section 6): the party member tabs in the top
# bar; on the left a card with the name, class and level, the big figures (vitality, Force,
# defence, attack), the saves and the abilities as stat groups, and the level-up action; on the
# right the skills, feats and Force powers as sectioned lists. It is the same sheet that
# character creation shows as "your character", read after the game starts.
# Presentation only: the sheet is the core's derived view (CotoroidWorld.character_sheet is
# Query::CharacterSheet: name, classes, level, experience, hit and Force points, defence,
# attack, saves, abilities, skills, feats, powers, alignment), computed on every read and never
# stored here.
#
# * The member tabs list the party (CotoroidWorld.party_members); the sheet is the leader's
#   when it opens, and a click shows another member's.
# * "Level up" is the primary action while the core says the selected character has a level
#   pending (the sheet's pending_level); it asks the scene to open the level-up wizard (signal
#   level_up_requested) and the sheet closes meanwhile. The scene opens the sheet again when
#   the wizard closes.
# * The mark: a compact button at the top right of the play view, "Level up available", shown
#   while the leader or any party member has a level pending and nothing else is open. Clicking
#   it opens the sheet on that member.
#
# Opening the sheet holds the core's clock (CotoroidWorld.set_inventory_open, the hold of the
# inventory and store panels) and releases every held key. The key (the key map's
# open_character, C) or Esc or Close shuts it. The scene (module.gd) opens it on the key when
# nothing else is open and no conversation is going.
extends CanvasLayer

const ALIGNMENT_TEXT := preload("res://scripts/alignment_text.gd")
const FORM_TEXT := preload("res://scripts/form_text.gd")
const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

# The wizard is wanted for the character with this packed handle.
signal level_up_requested(actor: int)

const UI := preload("res://scripts/ui_kit.gd")
const EFFECT_STRIP := preload("res://scripts/effect_icon_strip.gd")
const MODEL_VIEW := preload("res://scripts/inv_model_view.gd")
const ABILITY_NAMES := ["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"]
const SAVE_NAMES := ["Fortitude", "Reflex", "Will"]
# Frames between two looks at the party for the mark.
const POLL_FRAMES := 15

# A CotoroidWorld (untyped so that smoke/screens_smoke.gd can pass a stand-in).
var world
# Called with no arguments: whether the scene allows opening a screen now (no menu
# or panel open, no conversation). Set by the scene; absent means always.
var can_open: Callable

var _open := false
var _actor := -1
var _root: Control
# The whole screen: smoke tests and the scene find the sheet's controls under it.
var _body: Control
var _members_box: HBoxContainer
var _page: VBoxContainer
var _mark: Button
var _mark_actor := -1
var _frames := 0
var _seen_log := -1
var _members: Array = []
var _sheet: Dictionary = {}
var _level_up_button: Button
# The member's 3D model, kept between rebuilds so it is not made again for every refresh.
var _model_pane: Control
var _model: Control
# Icon textures by file path (null when the file does not load).
var _icons := {}
var _effects_sig := ""   # the effect icons the open sheet was built with
var _effects_strip: Node = null   # the open sheet's effect strip (its time sweeps turn between rebuilds)
var _effects_unit := 0   # the unit the effect strip was sized at (it does not follow the unit by itself)


# A closed screen keeps its model pane out of the tree, so freeing the screen would not free it.
func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and is_instance_valid(_model_pane) and _model_pane.get_parent() == null:
		_model_pane.free()


func setup(w, allow: Callable = Callable()) -> void:
	world = w
	can_open = allow
	name = "CharacterSheet"
	# Above the HUD and the item panels, under the wizard and the pause menu.
	layer = 9
	var made: Dictionary = UI.workspace("Character", close)
	_root = made["root"]
	_body = _root
	_root.visible = false
	add_child(_root)
	_members_box = HBoxContainer.new()
	_members_box.name = "Members"
	UI.gap(_members_box, 0.25)
	made["top"].add_child(_members_box)
	UI.key_hints(made["hints"], [[&"ui_updown", "Move"], [&"ui_accept", "Select"], [KEYMAP.NEXT_PARTY_MEMBER, "Next member"], [[KEYMAP.OPEN_CHARACTER, KEYMAP.CLOSE_PANEL], "Close"]])
	_page = made["body"]
	# The effect icon strip is sized once when it is built: rebuild the sheet when the unit moves.
	var place: Callable = _root.get_meta("ui_on_unit")
	_root.set_meta("ui_on_unit", func() -> void:
		place.call()
		if _open and _effects_unit != 0 and UI.u != _effects_unit:
			_select(_actor, UI.focused_name(_root)))
	_build_model_pane()
	_build_mark()


# The mark sits in a holder that carries the kit's theme and unit, since it is not part of the
# workspace; the holder never takes the mouse.
func _mark_text() -> String:
	return "Level up available (%s)" % KEYMAP.hint(KEYMAP.OPEN_CHARACTER)


func _build_mark() -> void:
	var holder := Control.new()
	holder.name = "MarkHolder"
	holder.set_anchors_preset(Control.PRESET_FULL_RECT)
	holder.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(holder)
	_mark = UI.tab(_mark_text(), _on_mark_pressed, true)
	if UI.pad_node() != null:
		UI.pad_node().device_changed.connect(func(_pad: bool) -> void: _mark.text = _mark_text())
	_mark.name = "LevelUpMark"
	_mark.visible = false
	_mark.focus_mode = Control.FOCUS_NONE
	UI.min_size(_mark, 0.0, 2.2)
	_mark.anchor_left = 1.0
	_mark.anchor_right = 1.0
	_mark.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	holder.add_child(_mark)
	holder.set_meta("ui_on_unit", func() -> void:
		var edge := float(UI.u)
		_mark.offset_left = -edge
		_mark.offset_right = -edge
		_mark.offset_top = edge * 0.6)
	UI.adopt(holder)


func is_open() -> bool:
	return _open


func actor() -> int:
	return _actor


func mark_visible() -> bool:
	return _mark != null and _mark.visible


func mark_actor() -> int:
	return _mark_actor


# Opens the sheet on `who` (a packed handle), or on the leader when -1. False when
# it cannot open: it is open already, there is no world, or a conversation is going.
func open(who := -1) -> bool:
	if _open or world == null or not world.has_module():
		return false
	if world.dialogue_active():
		return false
	_members = world.party_members()
	if _members.is_empty():
		return false
	_open = true
	world.input_release_all()
	world.set_inventory_open(true)
	_model.set_active(true)
	_root.visible = true
	_mark.visible = false
	PAD_HUB.hold(self, true)
	_select(who if who >= 0 else _leader(), "")
	return true


func close() -> void:
	if not _open:
		return
	_open = false
	world.set_inventory_open(false)
	_model.set_active(false)
	_root.visible = false
	PAD_HUB.hold(self, false)


func toggle() -> void:
	if _open:
		close()
	else:
		open()


func _leader() -> int:
	for m in _members:
		if m["leader"]:
			return m["actor"]
	return _members[0]["actor"]


# Shows `who`'s sheet. `keep` is the name of the control that had focus (it gets it back after
# the rebuild); empty on opening, which focuses the level-up action or the chosen tab.
func _select(who: int, keep := "") -> void:
	_actor = who
	_members = world.party_members()
	_sheet = world.character_sheet(who)
	_seen_log = world.message_log_serial()
	_rebuild(keep)


# ---- the mark ----

func _process(_delta: float) -> void:
	if world == null:
		return
	if _open:
		# A level taken or experience given while the sheet is up changes it.
		if world.message_log_serial() != _seen_log:
			_select(_actor, UI.focused_name(_root))
			return
		# An effect that lands or ends changes the icons of the open sheet.
		_frames += 1
		if _frames >= POLL_FRAMES:
			_frames = 0
			var mine := _effects_of_shown()
			if EFFECT_STRIP.signature(mine) != _effects_sig:
				_select(_actor, UI.focused_name(_root))
			elif _effects_strip != null and is_instance_valid(_effects_strip):
				# The time sweeps turn without rebuilding the sheet.
				_effects_strip.update_times(mine)
		return
	_frames += 1
	if _frames < POLL_FRAMES:
		return
	_frames = 0
	_refresh_mark()


func _refresh_mark() -> void:
	var allowed: bool = (not can_open.is_valid()) or can_open.call()
	var pending := -1
	if world.has_module() and allowed:
		for m in world.party_members():
			if int(m["pending_level"]) > 0 and m["alive"]:
				# The leader first, then the others in party order.
				if pending < 0 or m["leader"]:
					pending = m["actor"]
	_mark_actor = pending
	_mark.visible = pending >= 0 and not _open
	if _mark.visible:
		_mark.set_pressed_no_signal(true)


func _on_mark_pressed() -> void:
	if _mark_actor >= 0:
		open(_mark_actor)


# ---- the sheet: layout only ----

func _rebuild(keep: String) -> void:
	if _model_pane.get_parent() != null:
		_model_pane.get_parent().remove_child(_model_pane)
	UI.clear(_members_box)
	UI.clear(_page)
	_level_up_button = null
	var number := 0
	for m in _members:
		number += 1
		var b := UI.tab(_member_label(m, number), _select.bind(m["actor"], "Member%d" % number), m["actor"] == _actor)
		b.name = "Member%d" % number
		UI.with_picture(b, UI.portrait(world, int(m["entity"]), _icons))
		_members_box.add_child(b)
	if _sheet.is_empty():
		_page.add_child(UI.empty("This character has no sheet."))
		Callable(UI, "focus").bind(_chosen_tab()).call_deferred()
		return
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	_page.add_child(panes)
	panes.add_child(_identity_card())
	UI.rejoin(panes, _model_pane)
	_show_model()
	panes.add_child(_lists())
	_restore_focus.call_deferred(keep)


# The member tab of the chosen character.
func _chosen_tab() -> Control:
	for b in _members_box.get_children():
		if b is Button and (b as Button).button_pressed:
			return b
	return null


func _restore_focus(keep: String) -> void:
	var target: Control = null
	if keep != "":
		target = _root.find_child(keep, true, false) as Control
	if target == null:
		target = _level_up_button if _level_up_button != null and not _level_up_button.disabled else _chosen_tab()
	UI.focus(target)


# The core names a creature through its sheet (the player has no name part); the
# module's tag is the fallback. A pending level is marked.
func _member_label(m: Dictionary, number: int) -> String:
	var sheet: Dictionary = world.character_sheet(m["actor"])
	var text: String = sheet.get("name", "")
	if text == "":
		text = "Player" if m["player"] else (m["tag"] if m["tag"] != "" else "Member %d" % number)
	if m["leader"]:
		text += " *"
	if int(m["pending_level"]) > 0:
		text += " (level up)"
	return text


# The left pane: who this is, the figures, and the level-up action at its foot.
func _identity_card() -> Control:
	var s := _sheet
	var card: Array = UI.card()
	var panel: Control = card[0]
	panel.name = "Identity"
	panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	panel.size_flags_stretch_ratio = 1.15
	var column: VBoxContainer = card[1]
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(scroll)
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(content, 0.9)
	scroll.add_child(content)

	var classes := PackedStringArray()
	for c in s["classes"]:
		classes.append("%s %d" % [c["class"]["text"], c["level"]])
	var who: String = s["name"] if s["name"] != "" else _member_name(_actor)
	var words := VBoxContainer.new()
	UI.gap(words, 0.1)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.add_child(UI.text(who, "name", UI.GOLD, true))
	var line := HBoxContainer.new()
	UI.gap(line, 0.8)
	var class_line := UI.text(" / ".join(classes), "body", Color(0, 0, 0, 0), true)
	class_line.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(class_line)
	line.add_child(UI.text("Level %d" % s["level"], "small"))
	words.add_child(line)
	var head := HBoxContainer.new()
	UI.gap(head, 0.8)
	for c in s["classes"]:
		var class_icon: Texture2D = _icon("class", int(c["class"]["row"]))
		if class_icon != null:
			var badge := UI.well(class_icon)
			UI.min_size(badge, 3.2, 3.2)
			head.add_child(badge)
	head.add_child(words)
	content.add_child(head)

	var next := int(s["next_level_experience"])
	var xp := VBoxContainer.new()
	UI.gap(xp, 0.2)
	xp.add_child(UI.text("Experience %d%s" % [s["experience"], (" of %d for the next level" % next) if next > 0 else " (highest level)"], "small", Color(0, 0, 0, 0), true))
	xp.add_child(UI.meter(clampf(float(s["experience"]) / float(next), 0.0, 1.0) if next > 0 else 1.0, UI.GOLD))
	content.add_child(xp)
	if int(s["pending_level"]) > 0:
		content.add_child(UI.text("Level up available: level %d is waiting" % s["pending_level"], "body", UI.OK, true))

	content.add_child(_group("Vitals", [
		UI.stat("%d / %d" % [s["hit_points"], s["max_hit_points"]], "Vitality", UI.HP),
		UI.stat("%d / %d" % [s["force_points"], s["max_force_points"]], "Force", UI.FP),
		UI.stat(str(s["defence"]), "Defence"),
		UI.stat(UI.signed(int(s["melee_attack_bonus"])), "Attack"),
	]))
	var both := HBoxContainer.new()
	UI.gap(both, 1.5)
	both.add_child(_group("Attack bonus", [
		UI.stat(UI.signed(int(s["base_attack_bonus"])), "Base"),
		UI.stat(UI.signed(int(s["melee_attack_bonus"])), "Melee"),
		UI.stat(UI.signed(int(s["ranged_attack_bonus"])), "Ranged"),
	]))
	var saves: PackedInt32Array = s["saves"]
	var save_stats: Array = []
	for i in 3:
		save_stats.append(UI.stat(UI.signed(saves[i]), SAVE_NAMES[i]))
	both.add_child(_group("Saves", save_stats))
	content.add_child(both)

	var abilities := VBoxContainer.new()
	UI.gap(abilities, 0.4)
	abilities.add_child(UI.section("Abilities"))
	var grid := VBoxContainer.new()
	grid.name = "Abilities"
	UI.gap(grid, 0.6)
	var cells := HBoxContainer.new()
	for a in 6:
		if a % 3 == 0:
			cells = HBoxContainer.new()
			UI.gap(cells, 1.0)
			grid.add_child(cells)
		var v: Dictionary = s["abilities"][a]
		var cell := UI.stat(str(v["effective"]), ABILITY_NAMES[a], UI.OK if v["effective"] > v["base"] else (UI.ERROR if v["effective"] < v["base"] else UI.TEXT))
		cell.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var detail := "modifier %s" % UI.signed(int(v["modifier"]))
		if v["effective"] != v["base"]:
			detail += "  ·  base %d" % v["base"]
		cell.add_child(UI.text(detail, "small", Color(0, 0, 0, 0), true))
		cells.add_child(cell)
	abilities.add_child(grid)
	content.add_child(abilities)

	var align := VBoxContainer.new()
	UI.gap(align, 0.2)
	align.add_child(UI.text("Alignment %d (0 dark, 100 light)" % s["alignment"], "small", Color(0, 0, 0, 0), true))
	align.add_child(UI.meter(clampf(float(s["alignment"]) / 100.0, 0.0, 1.0), UI.CYAN))
	var mastery := ALIGNMENT_TEXT.mastery(str(s.get("mastery", "")))
	if mastery != "":
		align.add_child(UI.text(mastery, "small", Color(0, 0, 0, 0), true))
	content.add_child(align)

	# (v46, ADR-0066) KotOR II: the Force form the character holds, and whether it is active.
	var forms: Dictionary = s.get("forms", {})
	if not forms.is_empty():
		var form_line := UI.text(FORM_TEXT.sheet_line(forms), "small", Color(0, 0, 0, 0), true)
		form_line.name = "Form"
		content.add_child(form_line)

	content.add_child(_effects_section())

	var pending := int(s["pending_level"])
	if pending > 0:
		_level_up_button = UI.primary("Level up (to level %d)" % pending, _on_level_up_pressed)
	else:
		_level_up_button = UI.button("Level up (no level waiting)", _on_level_up_pressed, true)
		_level_up_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_level_up_button.name = "LevelUp"
	column.add_child(_level_up_button)
	return panel


# The effects of the shown character: one icon per effect group
# from the core (`world.active_effects`: shields first, then harms, then buffs), permanent ones included,
# at most ten, the rest flagged "+N".
func _effects_section() -> Control:
	var box := VBoxContainer.new()
	box.name = "Effects"
	UI.gap(box, 0.4)
	box.add_child(UI.section("Effects"))
	_effects_sig = _effects_signature()
	_effects_unit = UI.u
	var mine := _effects_of_shown()
	if mine.is_empty():
		box.add_child(UI.text("None", "small"))
		return box
	var strip: Node = EFFECT_STRIP.new()
	strip.setup(float(UI.u), _icons)
	strip.show_icons(mine)
	box.add_child(strip)
	_effects_strip = strip
	return box


# The effect groups held by the character on the sheet.
func _effects_of_shown() -> Array:
	var out: Array = []
	if world == null or not world.has_method("active_effects"):
		return out
	var entity := -1
	for m in _members:
		if int(m["actor"]) == _actor:
			entity = int(m["entity"])
	if entity < 0:
		return out
	for v in world.active_effects(entity):
		if v is Dictionary:
			out.append(v)
	return out


func _effects_signature() -> String:
	return EFFECT_STRIP.signature(_effects_of_shown())


# A section heading over a row of stats.
func _group(title: String, stats: Array) -> VBoxContainer:
	var box := VBoxContainer.new()
	UI.gap(box, 0.4)
	box.add_child(UI.section(title))
	var row := HBoxContainer.new()
	UI.gap(row, 1.0)
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for st in stats:
		(st as Control).size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(st)
	box.add_child(row)
	return box


# The right pane: skills, feats and powers as sectioned lists.
func _lists() -> Control:
	var s := _sheet
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.name = "Lists"
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_stretch_ratio = 1.0
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var column := VBoxContainer.new()
	column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(column, 1.0)
	scroll.add_child(column)

	var skills := _list_box("Skills (%d)" % s["skills"].size())
	for k in s["skills"]:
		skills.add_child(UI.list_row(k["skill"]["text"], "ranks %d  ·  total" % k["ranks"], str(k["value"]), UI.well(_icon("skill", int(k["skill"]["row"])))))
	if s["skills"].is_empty():
		skills.add_child(UI.empty("No skills"))
	column.add_child(skills)

	var feats := _list_box("Feats (%d)" % s["feats"].size())
	for f in s["feats"]:
		feats.add_child(UI.list_row(f["text"], "", "", UI.well(_icon("feat", int(f["row"])))))
	if s["feats"].is_empty():
		feats.add_child(UI.empty("No feats"))
	column.add_child(feats)

	var powers := _list_box("Force powers (%d)" % s["powers"].size())
	for p in s["powers"]:
		powers.add_child(UI.list_row(p["spell"]["text"], "Cost %d" % p["cost"], "", UI.well(_icon("power", int(p["spell"]["row"])))))
	if s["powers"].is_empty():
		powers.add_child(UI.empty("No Force powers"))
	column.add_child(powers)
	return scroll


func _list_box(title: String) -> VBoxContainer:
	var box := VBoxContainer.new()
	UI.gap(box, 0.25)
	box.add_child(UI.section(title))
	return box


func _member_name(who: int) -> String:
	for m in _members:
		if m["actor"] == who:
			return "Player" if m["player"] else (m["tag"] if m["tag"] != "" else "Party member")
	return "Character"


func _on_level_up_pressed() -> void:
	var who := _actor
	close()
	level_up_requested.emit(who)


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
		if KEYMAP.matches(event, KEYMAP.CLOSE_PANEL) or KEYMAP.matches(event, KEYMAP.OPEN_CHARACTER):
			close()
			get_viewport().set_input_as_handled()


# Y: the next party member (the shoulder buttons belong to the hub).
func _input(event: InputEvent) -> void:
	if _open and event is InputEventJoypadButton and event.pressed and event.button_index == JOY_BUTTON_Y:
		cycle_member(1)
		get_viewport().set_input_as_handled()


## The next (+1) or previous (-1) party member's sheet.
func cycle_member(step: int) -> void:
	if not _open or _members.size() < 2:
		return
	var at := 0
	for i in _members.size():
		if _members[i]["actor"] == _actor:
			at = i
	_select(_members[posmod(at + step, _members.size())]["actor"], "")


# ---- the model and the icons ----

# The member's model in a framed pane, as the inventory shows it; empty when the scene gives no
# model builder.
func _build_model_pane() -> void:
	_model_pane = Control.new()
	_model_pane.name = "ModelPane"
	_model_pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_model_pane.size_flags_stretch_ratio = 0.8
	UI.min_size(_model_pane, 8.0)
	var frame := Panel.new()
	UI.frame(frame, Color(UI.DEEP, 0.5), Color(UI.LINE, 0.7), 1.2, 1.1, 0.0)
	frame.set_anchors_preset(Control.PRESET_FULL_RECT)
	frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_model_pane.add_child(frame)
	_model = MODEL_VIEW.new()
	_model.set_anchors_preset(Control.PRESET_FULL_RECT)
	_model_pane.add_child(_model)
	var hint := UI.text("Drag to turn  -  wheel to zoom", "small", Color(UI.DIM, 0.8))
	hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	hint.set_anchors_preset(Control.PRESET_BOTTOM_WIDE)
	hint.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_model_pane.add_child(hint)


func _show_model() -> void:
	var host := get_parent()
	var entity := -1
	for m in _members:
		if m["actor"] == _actor:
			entity = int(m["entity"])
	var key := "%d/%d" % [entity, int(_sheet.get("level", 0))]
	_model.set_subject(key, func() -> Node3D:
		if host == null or entity < 0 or not host.has_method("build_preview_body"):
			return null
		return host.build_preview_body(entity))


# The texture of the icon file `world.<kind>_icon(row)` names; null when there is none.
func _icon(kind: String, row: int) -> Texture2D:
	return UI.row_icon(world, kind, row, _icons, true)
