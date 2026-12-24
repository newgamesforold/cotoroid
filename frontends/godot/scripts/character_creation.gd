# SPDX-License-Identifier: GPL-3.0-or-later
#
# The character creator (piece e).
# A full-screen layer: the title scene (title.gd) instantiates
# scenes/character_creation.tscn over its menu and hands it its world (profile open, no
# module) and sound helper (`host`); run on its own (smoke/creation_preview.gd, or as
# the scene) it opens its own CotoroidWorld and profile.
#
# Step 1: three posed figures (one per creation class, each in its own build) on one stage,
# a Female/Male switch, the focused class's card (hit die, skill points, granted feats, the
# class description, a line that the class also opens some conversation choices, "Cannot be
# changed later"), and "Customise" / "Start as <Class>". Focus opens on the female scout, so
# Enter (New Game) then Enter starts the recommended build with a random name.
#
# The editor: a rail of sections (Appearance, Abilities, Skills, Feats, Name, Summary; ✎ for
# custom, a dot for something left to spend, a lock for Randomise), the large preview (drag,
# Q/E, arrows, right stick; wheel zoom; head framing and neutral light for Appearance and
# Name), and a panel with the section, an explanation and the sheet the core computes, whose
# changed numbers flash their difference. Recommended (R) per section, Randomise (Everything
# or Look only), build codes and presets, and "Play as <name>", disabled with the reason
# while the core reports issues. Tab / Shift+Tab move between sections; Esc goes back to step
# 1 keeping everything, and Esc on step 1 back to the title.
#
# Every number and rule comes from the core (creation_logic.gd asks CotoroidWorld); names and
# descriptions from the install's dialog.tlk. The words here are interface help about the
# mechanics only, never story (AGENTS.md rule 7). Presentation only.
extends CanvasLayer

signal closed
signal play_requested(player: Dictionary)

const LOGIC := preload("res://scripts/creation_logic.gd")
const CODES := preload("res://scripts/creation_codes.gd")
const STAGE := preload("res://scripts/creation_stage.gd")
const UI := preload("res://scripts/ui_kit.gd")
const BOX := preload("res://scripts/ui_box.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

const SOUND_HOVER := "Entered_Default"
const SOUND_SELECT := "Clicked_Default"
const SLIDE := 0.22

const SECTION_TITLES := {
	"appearance": "Appearance", "abilities": "Abilities", "skills": "Skills", "feats": "Feats",
	"name": "Name", "summary": "Summary",
}
const SECTION_HELP := {
	"appearance": "Your portrait picks your face and your body build for the class. It cannot be changed later.",
	"abilities": "Spend your ability points. Every two points of a score raise its modifier; each row shows what the next point costs. Intelligence sets your skill points.",
	"skills": "Spend your skill points. Class skills are cheaper and go higher than cross-class skills. Points you leave unspent carry over to your next level.",
	"feats": "Your class grants the feats listed first. Pick from the list below; a greyed feat says what it needs.",
	"name": "The name conversations use. A die draws one from the game's own name lists.",
	"summary": "Your whole build. Class, gender, portrait and name cannot be changed later.",
}
const CLASS_LINE := "Your class also opens some conversation choices."
const PERMANENT := "Cannot be changed later"
const SHEET := [
	["vitality", "Vitality"], ["defence", "Defence"], ["force_points", "Force points"],
	["melee_attack", "Melee attack"], ["ranged_attack", "Ranged attack"], ["base_attack", "Base attack"],
	["fort", "Fortitude"], ["reflex", "Reflex"], ["will", "Will"],
]
const SIGNED := ["melee_attack", "ranged_attack", "base_attack", "fort", "reflex", "will"]

## The content profile when the scene runs on its own (`--profile=`).
@export var profile := "k1-patched"
@export var config_path := ""
## The seed of the creator's random source (Randomise, the dice, the first name); -1 picks one.
@export var creation_seed := -1
## Test hook: false stops a standalone Play from changing scene.
var change_scene := true

var world: Object = null
var module := ""
var profile_id := ""
var hosted := false
var logic: LOGIC
var stage: STAGE

var _c := _tokens()
var _play_ui := Callable()
var _own_world := false
var _usable := true
var _problem := ""
var _step := 1
var _section := "appearance"
var _classes: Array = []
var _focus_class := 0
var _armed := false
var _busy := false
var _refresh_queued := false
var _prev_sheet := {}
var _ability_focus := 0
var _skill_focus := -1
var _feat_focus := -1
var _note := ""
var _pending_section := ""
var _fs := 15
var _sound: AudioStreamPlayer
var _streams := {}

var _canvas: Control
var _root: Control
var _step1: Control
var _editor: Control
var _title: Label
var _subtitle: Label
var _gender_box: HBoxContainer
var _gender_buttons: Array = []
var _cards: Array = []
var _desc_panel: Panel
var _desc_foot: HBoxContainer
var _desc_scroll: ScrollContainer
var _desc: Label
var _desc_line: Label
var _desc_perm: Label
var _s1_hints: HBoxContainer
var _btn_custom: Button
var _btn_start: Button
var _s1_note: Label
var _back_btn: Button
var _status: Label
var _rand_btn: MenuButton
var _code_btn: MenuButton
var _rail: VBoxContainer
var _rail_items := {}
var _panel: PanelContainer
var _panel_title: Label
var _rec_btn: Button
var _lock_btn: Button
var _explain: Label
var _scroll: ScrollContainer
var _content: VBoxContainer
var _note_label: Label
var _sheet_grid: GridContainer
var _sheet_cells := {}
var _hints: HBoxContainer
var _issue: Label
var _play_btn: Button
var _light_btn: Button
var _turn_hint: Label
var _dialog: Control
var _dialog_edit: LineEdit
var _dialog_msg: Label
var _portrait_tiles: Array = []
var _name_full: Label
var _name_first: LineEdit
var _name_last: LineEdit
var _detail: Label


## Called by the title before adding the creator: its world (profile open), sound helper (a
## Callable taking a guisounds label), profile id and new-game module.
func host(world_: Object, play_ui: Callable, profile_id_: String, module_: String) -> void:
	world = world_
	_play_ui = play_ui
	profile_id = profile_id_
	module = module_
	hosted = true


func _ready() -> void:
	layer = 20
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--creation-seed=") and creation_seed < 0:
			creation_seed = int(arg.substr(16))
		elif not hosted and arg.begins_with("--profile="):
			profile = arg.get_slice("=", 1)
		elif not hosted and arg.begins_with("--config="):
			config_path = arg.substr(9)
	if world == null:
		_open_own_world()
	if creation_seed < 0:
		var r := RandomNumberGenerator.new()
		r.randomize()
		creation_seed = r.randi() & 0x7fffffff
	logic = LOGIC.new(world, creation_seed)
	_classes = []
	for c in logic.view().get("classes", []):
		_classes.append(c)
	_focus_class = maxi(_class_index(logic.class_row()), 0)
	_build()
	_layout()
	get_viewport().size_changed.connect(_on_resized)
	get_viewport().gui_focus_changed.connect(_on_focus_changed)
	_show_step(1, false)
	_canvas.modulate.a = 0.0
	create_tween().tween_property(_canvas, "modulate:a", 1.0, SLIDE)
	if _pending_section != "":
		open_section(_pending_section)


# Standalone: a CotoroidWorld of our own with the profile open.
func _open_own_world() -> void:
	_own_world = true
	world = ClassDB.instantiate("CotoroidWorld")
	if world == null:
		_usable = false
		_problem = "The extension is not loaded."
		return
	world.name = "CreationWorld"
	world.config_file = config_path
	world.set_physics_process(false)
	add_child(world)
	if not world.open_profile(profile):
		_usable = false
		_problem = String(world.last_error()).get_slice("\n", 0)
	profile_id = String(world.active_profile()) if world.has_method("active_profile") else profile
	if profile_id == "":
		profile_id = profile
	module = String(world.new_game_module()) if world.has_method("new_game_module") else ""


# The colour tokens: the kit's, under the keys the drawn controls read.
static func _tokens() -> Dictionary:
	return {
		"accent": UI.CYAN, "text": UI.TEXT, "dim": UI.DIM, "line": UI.LINE, "panel": UI.PANEL,
		"deep": UI.DEEP, "gold": UI.GOLD, "ok": UI.OK, "warn": UI.WARN, "error": UI.ERROR,
	}


func tokens() -> Dictionary:
	return _c


# ---------------------------------------------------------------- what the tests read

func step() -> int:
	return _step


func section() -> String:
	return _section


func focused_class_row() -> int:
	return int(_classes[_focus_class].get("row", -1)) if _focus_class < _classes.size() else -1


func play_enabled() -> bool:
	return _play_btn != null and not _play_btn.disabled


func play_text() -> String:
	return _play_btn.text if _play_btn != null else ""


func play_reason() -> String:
	return _issue.text if _issue != null else ""


func start_text() -> String:
	return _btn_start.text if _btn_start != null else ""


func note_text() -> String:
	return _note


func is_armed() -> bool:
	return _armed


func usable() -> bool:
	return _usable and logic != null and logic.ok()


# ---------------------------------------------------------------- building

func _build() -> void:
	_canvas = Control.new()
	_canvas.name = "Canvas"
	_canvas.set_anchors_preset(Control.PRESET_FULL_RECT)
	_canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_canvas)
	stage = STAGE.new()
	stage.name = "Stage"
	_canvas.add_child(stage)
	# Opaque even over the title: its scene must not show through the creator.
	stage.setup(world, profile_id, _c["accent"])
	_root = Control.new()
	_root.name = "Root"
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_canvas.add_child(_root)
	_build_step1()
	_build_editor()
	_build_dialog()


func _label(text := "", size_mul := 1.0, weight := 500.0, colour: Color = Color.WHITE, tracking := 0.0) -> Label:
	var l := Label.new()
	l.text = text
	l.set_meta("size_mul", size_mul)
	l.set_meta("weight", weight)
	l.set_meta("tracking", tracking)
	l.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UI.styled(l, int(_fs * size_mul), weight, colour, tracking)
	return l


# Re-applies the font sizes of every label made by `_label` (after a resize).
func _restyle(node: Node) -> void:
	for l in node.find_children("*", "Label", true, false):
		if l.has_meta("size_mul"):
			var size := int(_fs * float(l.get_meta("size_mul")))
			l.add_theme_font_override("font", UI.font(float(l.get_meta("weight")), size * float(l.get_meta("tracking"))))
			l.add_theme_font_size_override("font_size", maxi(size, 9))


func _button(text: String, on_press: Callable, primary := false) -> Button:
	var b := Button.new()
	b.text = text
	b.focus_mode = Control.FOCUS_ALL
	b.pressed.connect(func() -> void:
		_click()
		on_press.call())
	if primary:
		b.theme_type_variation = "PrimaryButton"
	return b


func _build_step1() -> void:
	_step1 = Control.new()
	_step1.name = "Step1"
	_step1.set_anchors_preset(Control.PRESET_FULL_RECT)
	_step1.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_step1)
	_title = _label("NEW CHARACTER", 1.9, 650.0, _c["text"], 0.16)
	_step1.add_child(_title)
	_subtitle = _label("Choose a class. Each one shows its own build.", 1.0, 450.0, _c["dim"])
	_step1.add_child(_subtitle)
	_gender_box = HBoxContainer.new()
	_gender_box.add_theme_constant_override("separation", 0)
	_step1.add_child(_gender_box)
	for g in [LOGIC.FEMALE, LOGIC.MALE]:
		var b := Button.new()
		b.name = "Gender%d" % g
		b.text = "Female" if g == LOGIC.FEMALE else "Male"
		b.toggle_mode = true
		b.focus_mode = Control.FOCUS_ALL
		b.pressed.connect(_on_gender.bind(g))
		_gender_box.add_child(b)
		_gender_buttons.append(b)
	for i in _classes.size():
		var card := _make_card(i)
		_step1.add_child(card)
		_cards.append(card)
	# A plain Panel with its children placed by _layout: a long text scrolls and never grows it.
	_desc_panel = Panel.new()
	_desc_panel.name = "ClassText"
	_step1.add_child(_desc_panel)
	_desc_scroll = ScrollContainer.new()
	_desc_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_desc_panel.add_child(_desc_scroll)
	_desc = _label("", 0.95, 450.0, _c["text"])
	_desc.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_desc.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_desc_scroll.add_child(_desc)
	var foot := HBoxContainer.new()
	_desc_foot = foot
	_desc_panel.add_child(foot)
	_desc_line = _label(CLASS_LINE, 0.9, 500.0, _c["dim"])
	_desc_line.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_desc_line.clip_text = true
	_desc_line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	foot.add_child(_desc_line)
	_desc_perm = _label(PERMANENT.to_upper(), 0.78, 650.0, _c["gold"], 0.12)
	foot.add_child(_desc_perm)
	_s1_hints = HBoxContainer.new()
	_s1_hints.name = "Hints"
	_s1_hints.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_step1.add_child(_s1_hints)
	_s1_note = _label("", 0.85, 500.0, _c["error"])
	_s1_note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_s1_note.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_step1.add_child(_s1_note)
	_btn_custom = _button("Customise", customise)
	_btn_custom.name = "Customise"
	_step1.add_child(_btn_custom)
	_btn_start = _button("Start", start_as, true)
	_btn_start.name = "Start"
	_step1.add_child(_btn_start)


# A class card: the figure's place on the stage plus its name and numbers under it. The
# invisible button over it takes the mouse: hover lights the name, a click focuses the class.
func _make_card(i: int) -> Control:
	var c: Dictionary = _classes[i]
	var card := Control.new()
	card.name = "Card%d" % i
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var name_label := _label(String(c.get("name", "")).to_upper(), 1.45, 650.0, _c["text"], 0.14)
	name_label.name = "Name"
	name_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	card.add_child(name_label)
	var stats := _label("", 0.92, 500.0, _c["dim"])
	stats.name = "Stats"
	stats.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	stats.text = class_numbers_text(c)
	card.add_child(stats)
	var hit := Button.new()
	hit.name = "Hit"
	hit.flat = true
	hit.focus_mode = Control.FOCUS_NONE
	for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
		hit.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	hit.mouse_entered.connect(func() -> void:
		_card_hover(i, true))
	hit.mouse_exited.connect(func() -> void:
		_card_hover(i, false))
	hit.pressed.connect(func() -> void:
		if _armed and not _busy:
			_set_class_focus(i)
			_btn_start.grab_focus())
	card.add_child(hit)
	return card


## A class card's numbers, per level where the class gives them every level: "Vitality 10 per
## level  ·  9 starting feats" over "Skill points 4 to start, then 1 per level" (at the class's
## default Intelligence, as the core computes them).
static func class_numbers_text(c: Dictionary) -> String:
	var feats := int(c.get("granted_feats", 0))
	return "Vitality %d per level  ·  %d starting %s\nSkill points %d to start, then %d per level" % [
		int(c.get("hit_die", 0)), feats, "feat" if feats == 1 else "feats",
		int(c.get("skill_points", 0)), int(c.get("skill_points_per_level", 0))]


func _card_hover(i: int, on: bool) -> void:
	var l := _cards[i].get_node("Name") as Label
	l.add_theme_color_override("font_color", _c["accent"] if on and i != _focus_class else (_c["gold"] if i == _focus_class else _c["text"]))


func _build_editor() -> void:
	_editor = Control.new()
	_editor.name = "Editor"
	_editor.set_anchors_preset(Control.PRESET_FULL_RECT)
	_editor.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_editor)
	_back_btn = _button("", back)
	_back_btn.name = "Back"
	_editor.add_child(_back_btn)
	_status = _label("", 0.85, 650.0, _c["dim"], 0.16)
	_editor.add_child(_status)
	_rand_btn = MenuButton.new()
	_rand_btn.name = "Randomise"
	_rand_btn.text = "Randomise ▾"
	_rand_btn.focus_mode = Control.FOCUS_ALL
	_rand_btn.flat = false
	var pop := _rand_btn.get_popup()
	pop.add_item("Everything", 0)
	pop.add_item("Look only (portrait and name)", 1)
	pop.id_pressed.connect(func(id: int) -> void:
		_click()
		randomise("everything" if id == 0 else "look"))
	_editor.add_child(_rand_btn)
	_code_btn = MenuButton.new()
	_code_btn.name = "BuildCode"
	_code_btn.text = "Build code ▾"
	_code_btn.focus_mode = Control.FOCUS_ALL
	_code_btn.flat = false
	_code_btn.about_to_popup.connect(_fill_code_menu)
	_code_btn.get_popup().id_pressed.connect(_on_code_menu)
	_editor.add_child(_code_btn)
	_rail = VBoxContainer.new()
	_rail.name = "Rail"
	UI.gap(_rail, 0.25)
	_editor.add_child(_rail)
	for s in LOGIC.SECTIONS:
		var item := RailItem.new()
		item.name = "Rail_%s" % s
		item.caption = SECTION_TITLES[s]
		item.c = _c
		item.pressed.connect(func() -> void:
			_click()
			open_section(s))
		_rail.add_child(item)
		_rail_items[s] = item
	_light_btn = _button("", _toggle_light)
	_light_btn.name = "Light"
	_editor.add_child(_light_btn)
	_turn_hint = _label("Drag or Q / E to turn  ·  Wheel to zoom", 0.8, 500.0, Color(_c["dim"], 0.75))
	_turn_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_editor.add_child(_turn_hint)
	_panel = PanelContainer.new()
	_panel.name = "Panel"
	_editor.add_child(_panel)
	var v := VBoxContainer.new()
	UI.gap(v, 0.5)
	_panel.add_child(v)
	var head := HBoxContainer.new()
	UI.gap(head, 0.5)
	v.add_child(head)
	_panel_title = _label("", 1.4, 650.0, _c["accent"], 0.14)
	_panel_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_panel_title.clip_text = true
	head.add_child(_panel_title)
	_rec_btn = _button("Recommended", func() -> void:
		recommend(_section))
	_rec_btn.name = "Recommended"
	_rec_btn.tooltip_text = "Put this section back to the recommended build (R)."
	head.add_child(_rec_btn)
	_lock_btn = Button.new()
	_lock_btn.name = "Lock"
	_lock_btn.toggle_mode = true
	_lock_btn.text = "Lock"
	_lock_btn.tooltip_text = "A locked section is never changed by Randomise."
	_lock_btn.toggled.connect(func(on: bool) -> void:
		_click()
		logic.set_locked(_section, on)
		_update_rail())
	head.add_child(_lock_btn)
	_explain = _label("", 0.9, 450.0, _c["dim"])
	_explain.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	v.add_child(_explain)
	v.add_child(_rule())
	_scroll = ScrollContainer.new()
	_scroll.name = "Scroll"
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.follow_focus = true
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	v.add_child(_scroll)
	_content = VBoxContainer.new()
	_content.name = "Content"
	_content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(_content, 0.3)
	_scroll.add_child(_content)
	_note_label = _label("", 0.85, 500.0, _c["warn"])
	_note_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_note_label.visible = false
	v.add_child(_note_label)
	v.add_child(_rule())
	var sheet_head := _label("YOUR CHARACTER", 0.78, 650.0, _c["dim"], 0.16)
	v.add_child(sheet_head)
	_sheet_grid = GridContainer.new()
	_sheet_grid.name = "Sheet"
	_sheet_grid.columns = 6
	v.add_child(_sheet_grid)
	for pair in SHEET:
		var name_l := _label(pair[1], 0.82, 500.0, _c["dim"])
		_sheet_grid.add_child(name_l)
		var cell := HBoxContainer.new()
		UI.gap(cell, 0.25)
		cell.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var val := _label("", 1.0, 650.0, _c["text"])
		val.name = "Value"
		cell.add_child(val)
		var delta := _label("", 0.82, 700.0, _c["ok"])
		delta.name = "Delta"
		cell.add_child(delta)
		_sheet_grid.add_child(cell)
		_sheet_cells[pair[0]] = cell
	_hints = HBoxContainer.new()
	_hints.name = "Hints"
	_hints.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_editor.add_child(_hints)
	_issue = _label("", 0.85, 500.0, _c["error"])
	_issue.name = "Issue"
	_issue.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_issue.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_editor.add_child(_issue)
	_play_btn = _button("Play", play, true)
	_play_btn.name = "Play"
	_editor.add_child(_play_btn)


func _rule() -> ColorRect:
	return UI.rule()


# Key hints in the kit's look, each part centred on the bar.
func _show_hints(box: HBoxContainer, pairs: Array) -> void:
	UI.key_hints(box, pairs)
	for part in box.get_children():
		(part as Control).size_flags_vertical = Control.SIZE_SHRINK_CENTER
		(part as Control).mouse_filter = Control.MOUSE_FILTER_IGNORE


# The build-code paste box: a modal panel over the editor.
func _build_dialog() -> void:
	_dialog = Control.new()
	_dialog.name = "CodeDialog"
	_dialog.set_anchors_preset(Control.PRESET_FULL_RECT)
	_dialog.mouse_filter = Control.MOUSE_FILTER_STOP
	_dialog.visible = false
	_root.add_child(_dialog)
	var dim := ColorRect.new()
	dim.color = Color(0, 0, 0, 0.6)
	dim.set_anchors_preset(Control.PRESET_FULL_RECT)
	_dialog.add_child(dim)
	var panel := PanelContainer.new()
	panel.name = "Box"
	_dialog.add_child(panel)
	var v := VBoxContainer.new()
	UI.gap(v, 0.5)
	panel.add_child(v)
	v.add_child(_label("PASTE A BUILD CODE", 1.1, 650.0, _c["accent"], 0.14))
	_dialog_edit = LineEdit.new()
	_dialog_edit.name = "Code"
	_dialog_edit.placeholder_text = CODES.PREFIX + "..."
	_dialog_edit.text_submitted.connect(func(_t: String) -> void:
		_apply_code())
	v.add_child(_dialog_edit)
	_dialog_msg = _label("", 0.88, 500.0, _c["error"])
	_dialog_msg.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	v.add_child(_dialog_msg)
	var row := HBoxContainer.new()
	row.alignment = BoxContainer.ALIGNMENT_END
	UI.gap(row, 0.5)
	v.add_child(row)
	var cancel := _button("Cancel", _close_dialog)
	cancel.name = "Cancel"
	row.add_child(cancel)
	var use := _button("Use code", _apply_code, true)
	use.name = "Use"
	row.add_child(use)


# ---------------------------------------------------------------- layout

func _vp() -> Vector2:
	return get_viewport().get_visible_rect().size


func _on_resized() -> void:
	_layout()


# Positions from the window's size (offsets, not fixed sizes): it works at 1280×720 and at
# 1920×1080 and at any aspect ratio.
func _layout() -> void:
	var vp := _vp()
	# The kit sets the unit from the window and gives the root its theme.
	UI.apply_unit(_root)
	_fs = UI.u
	_restyle(_root)
	_sheet_grid.add_theme_constant_override("h_separation", int(_fs * 0.65))
	_sheet_grid.add_theme_constant_override("v_separation", int(_fs * 0.12))
	var m := vp.y * 0.03
	var side := maxf(vp.x * 0.025, m)
	# ---- step 1
	_title.position = Vector2(side, m)
	_title.size = Vector2(vp.x * 0.5, _fs * 2.6)
	_subtitle.position = Vector2(side, m + _fs * 2.5)
	_subtitle.size = Vector2(vp.x * 0.5, _fs * 1.6)
	var gw := _fs * 6.5
	_gender_box.position = Vector2(vp.x - side - gw * 2.0, m + _fs * 0.4)
	_gender_box.size = Vector2(gw * 2.0, _fs * 2.4)
	for b in _gender_buttons:
		(b as Button).custom_minimum_size = Vector2(gw, _fs * 2.4)
	var top := m + _fs * 3.2
	# A larger Interface scale gives the text more of the height: the figures give way, a little.
	var fig_bottom := vp.y * 0.6 - maxf(_fs - vp.y / 54.0, 0.0) * 8.0
	# The view runs a little below the label line so the podium ring is not cut off.
	var fig_h := (fig_bottom - top) / 1.06
	var fig_w := minf(vp.x * 0.25, fig_h * 0.58)
	var spread := minf(vp.x * 0.27, fig_w * 1.25)
	var bottom_bar := vp.y - m - _fs * 2.6
	for i in _cards.size():
		var cx := vp.x * 0.5 + (i - (_cards.size() - 1) * 0.5) * spread
		var rect := Rect2(cx - fig_w * 0.5, top, fig_w, fig_h * 1.12)
		if i < STAGE.FIGURES:
			stage.place_figure(i, rect)
		var card: Control = _cards[i]
		card.position = Vector2(cx - spread * 0.5, top)
		card.size = Vector2(spread, fig_h * 1.06 + _fs * 5.3)
		var nl := card.get_node("Name") as Label
		nl.position = Vector2(0, fig_h * 1.06 + _fs * 0.1)
		nl.size = Vector2(spread, _fs * 2.2)
		var st := card.get_node("Stats") as Label
		st.position = Vector2(0, fig_h * 1.06 + _fs * 2.2)
		st.size = Vector2(spread, _fs * 3.0)
		var hit := card.get_node("Hit") as Button
		hit.position = Vector2(spread * 0.1, 0)
		hit.size = Vector2(spread * 0.8, card.size.y)
	for i in range(_cards.size(), STAGE.FIGURES):
		stage.place_figure(i, Rect2())
	stage.focus_figure(_focus_class, false)
	var desc_w := minf(minf(vp.x - side * 2.0, maxf(vp.x * 0.62, _fs * 24.6)), vp.y * 1.25)
	var desc_top := top + fig_h * 1.06 + _fs * 5.5
	_desc_panel.position = Vector2((vp.x - desc_w) * 0.5, desc_top)
	_desc_panel.size = Vector2(desc_w, maxf(bottom_bar - desc_top - m * 0.4, _fs * 4.0))
	var pad := _fs * 1.0
	var foot_h := _fs * 1.8
	var foot_y := _desc_panel.size.y - pad * 0.6 - foot_h
	_desc_foot.position = Vector2(pad, foot_y)
	_desc_foot.size = Vector2(desc_w - pad * 2.0, foot_h)
	_desc_scroll.position = Vector2(pad, pad * 0.7)
	_desc_scroll.size = Vector2(desc_w - pad * 1.5, maxf(foot_y - pad * 0.9, _fs))
	_desc.custom_minimum_size = Vector2(desc_w - pad * 2.6, 0)
	var bw := _fs * 9.0
	var bh := _fs * 2.5
	_btn_start.position = Vector2(vp.x - side - bw * 1.45, bottom_bar)
	_btn_start.size = Vector2(bw * 1.45, bh)
	_btn_custom.position = Vector2(_btn_start.position.x - bw - _fs * 0.8, bottom_bar)
	_btn_custom.size = Vector2(bw, bh)
	_s1_hints.position = Vector2(side, bottom_bar)
	_s1_hints.size = Vector2(vp.x * 0.4, bh)
	_s1_note.position = Vector2(vp.x * 0.3, bottom_bar - _fs * 2.6)
	_s1_note.size = Vector2(vp.x * 0.7 - side, _fs * 2.4)
	# ---- the editor
	var bar_h := _fs * 2.5
	_back_btn.position = Vector2(side, m * 0.8)
	_back_btn.size = Vector2(_fs * 13.0, bar_h)
	_status.position = Vector2(side + _fs * 14.0, m * 0.8 + bar_h * 0.22)
	_status.size = Vector2(_fs * 18.0, bar_h)
	var pw := clampf(vp.x * 0.34, _fs * 15.0, _fs * 27.0)
	var px := vp.x - side - pw
	_code_btn.size = Vector2(_fs * 9.5, bar_h)
	_code_btn.position = Vector2(vp.x - side - _code_btn.size.x, m * 0.8)
	_rand_btn.size = Vector2(_fs * 9.0, bar_h)
	_rand_btn.position = Vector2(_code_btn.position.x - _rand_btn.size.x - _fs * 0.6, m * 0.8)
	var body_top := m * 0.8 + bar_h + m * 0.6
	var body_bottom := vp.y - m - bh - m * 0.5
	var rw := maxf(clampf(vp.x * 0.15, _fs * 6.5, _fs * 11.0), _fs * 13.5)
	_rail.position = Vector2(side, body_top)
	_rail.size = Vector2(rw, body_bottom - body_top)
	for s in _rail_items:
		(_rail_items[s] as Control).custom_minimum_size = Vector2(rw, _fs * 2.7)
		(_rail_items[s] as RailItem).fs = _fs
	_panel.position = Vector2(px, body_top)
	_panel.size = Vector2(pw, body_bottom - body_top)
	_panel.custom_minimum_size = _panel.size
	var prev := Rect2(side + rw + m * 0.5, body_top - m * 0.3, px - (side + rw + m * 0.5) - m * 0.5, body_bottom - body_top + m * 0.3)
	stage.place_preview(prev)
	_light_btn.size = Vector2(_fs * 11.0, _fs * 2.1)
	_light_btn.position = Vector2(prev.position.x + (prev.size.x - _light_btn.size.x) * 0.5, prev.end.y - _fs * 2.0)
	_turn_hint.position = Vector2(prev.position.x, vp.y - m - bh + bh * 0.25)
	_turn_hint.size = Vector2(prev.size.x, bh)
	_play_btn.size = Vector2(minf(pw, _fs * 22.0), bh)
	_play_btn.position = Vector2(vp.x - side - _play_btn.size.x, vp.y - m - bh)
	_issue.position = Vector2(vp.x * 0.32, vp.y - m - bh)
	_issue.size = Vector2(_play_btn.position.x - vp.x * 0.32 - _fs, bh)
	_hints.position = Vector2(side, vp.y - m - bh)
	_hints.size = Vector2(vp.x * 0.32, bh)
	var box := _dialog.get_node("Box") as PanelContainer
	var dw := minf(vp.x * 0.6, _fs * 29.0)
	box.custom_minimum_size = Vector2(dw, 0)
	box.position = Vector2((vp.x - dw) * 0.5, vp.y * 0.32)
	box.size = Vector2(dw, 0)
	_update_step1()
	if _step == 2:
		_refresh()


# ---------------------------------------------------------------- steps

func _show_step(which: int, animate := true) -> void:
	_step = which
	_step1.visible = which == 1
	_editor.visible = which == 2
	if which == 1:
		stage.set_mode("figures")
		_update_step1()
		_build_figures()
		_btn_start.grab_focus.call_deferred()
	else:
		stage.set_mode("preview")
		_refresh()
		if animate:
			var to := _panel.position
			_panel.position = to + Vector2(_vp().x * 0.04, 0.0)
			_panel.modulate.a = 0.0
			var t := create_tween().set_parallel(true).set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
			t.tween_property(_panel, "position", to, SLIDE)
			t.tween_property(_panel, "modulate:a", 1.0, SLIDE)
			# The preview eases in from where the focused figure stood.
			var pv: Control = stage.preview()
			var final_pos := pv.position
			var final_size := pv.size
			var from: Control = stage.figure(mini(_focus_class, STAGE.FIGURES - 1))
			pv.position = from.position
			pv.size = from.size
			var e := create_tween().set_parallel(true).set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_IN_OUT)
			e.tween_property(pv, "position", final_pos, SLIDE * 1.4)
			e.tween_property(pv, "size", final_size, SLIDE * 1.4)
		_focus_section_control.call_deferred()


func _class_index(row: int) -> int:
	for i in _classes.size():
		if int(_classes[i].get("row", -1)) == row:
			return i
	return -1


func _update_step1() -> void:
	if _classes.is_empty():
		_desc.text = "This install offers no class to create." if _usable else _problem
		_btn_start.disabled = true
		_btn_custom.disabled = true
		return
	var c: Dictionary = _classes[_focus_class]
	var row := int(c.get("row", -1))
	for i in _cards.size():
		var nl := _cards[i].get_node("Name") as Label
		nl.add_theme_color_override("font_color", _c["gold"] if i == _focus_class else _c["text"])
		(_cards[i].get_node("Stats") as Label).add_theme_color_override("font_color", _c["text"] if i == _focus_class else Color(_c["dim"], 0.7))
	for b in _gender_buttons:
		var g := LOGIC.FEMALE if b.name == "Gender%d" % LOGIC.FEMALE else LOGIC.MALE
		(b as Button).set_pressed_no_signal(g == logic.gender())
	_desc.text = _tidy(String(c.get("description", "")))
	_desc_line.text = CLASS_LINE
	var cname := String(c.get("name", ""))
	var same := row == logic.class_row()
	if logic.any_custom() and same:
		_btn_start.text = "Play as %s" % logic.full_name() if logic.full_name() != "" else "Play"
	else:
		_btn_start.text = "Start as %s" % cname
	# Start plays the build for this class; the core must accept it.
	var trial := logic.core_draft()
	trial["class"] = -1 if row == logic.default_class() else row
	var problems: Array = world.creation_check(trial) if world != null and world.has_method("creation_check") else []
	_btn_start.disabled = not problems.is_empty() or not _usable
	_s1_note.text = "" if problems.is_empty() else "%s" % problems[0]
	_show_hints(_s1_hints, [[KEYMAP.CLOSE_PANEL, "Back"], [&"ui_leftright", "Class"], [&"ui_accept", _btn_start.text]])
	stage.focus_figure(_focus_class)


# The three figures: each class in the current portrait's build for that class.
func _build_figures() -> void:
	if not usable():
		return
	for i in mini(_classes.size(), STAGE.FIGURES):
		var row := int(_classes[i].get("row", -1))
		var d := logic.core_draft()
		d["class"] = row
		var v: Dictionary = world.creation_view(d)
		var app := -1
		var tex: Texture2D = null
		var want := logic.portrait_row()
		for p in v.get("portraits", []):
			if int(p.get("row", -2)) == want or app < 0:
				app = int(p.get("appearance", -1))
				tex = stage.portrait_texture(String(p.get("base_resref", "")))
				if int(p.get("row", -2)) == want:
					break
		stage.set_figure_body(i, "%d:%d:%d" % [want, row, logic.gender()], app, tex)


# Content text for a panel: trimmed, with runs of blank lines collapsed to one line break.
static func _tidy(text: String) -> String:
	var out: Array = []
	for line in text.strip_edges().split("
"):
		var l := String(line).strip_edges()
		if l != "":
			out.append(l)
	return "
".join(out)


# The one line a feat row shows: the description's first sentence that is not a heading
# ("Prerequisites:") or a bare value.
static func _summary_of(text: String) -> String:
	for line in text.strip_edges().split("
"):
		var l := String(line).strip_edges()
		if l.length() > 24 and not l.ends_with(":"):
			return l
	return ""


# A feat's name as a list shows it: a proficiency drops the word ("<Kind> Proficiency: <what>"
# reads "<what>" for weapons, "<what> <Kind>" otherwise, so "Heavy Armor"). The detail panel
# keeps the full name.
static func _list_name(feat: String) -> String:
	var at := feat.find(" Proficiency:")
	if at <= 0:
		return feat
	var kind := feat.substr(0, at).strip_edges()
	var what := feat.substr(at + " Proficiency:".length()).strip_edges()
	if what == "":
		return feat
	return what if kind.to_lower() == "weapon" else "%s %s" % [what, kind]


func _set_class_focus(i: int) -> void:
	if i < 0 or i >= _classes.size() or i == _focus_class:
		return
	_focus_class = i
	_hover_sound()
	_update_step1()


func _on_gender(g: int) -> void:
	_click()
	logic.set_gender(g)
	_update_step1()
	_build_figures()


## Step 1 to the editor with the focused class (Customise).
func customise() -> void:
	if not _armed or _busy or _btn_custom.disabled:
		return
	_apply_focused_class()
	_show_step(2)


## Plays the build of the focused class at once (Start as …).
func start_as() -> void:
	if not _armed or _busy or _btn_start.disabled:
		return
	_apply_focused_class()
	play()


func _apply_focused_class() -> void:
	if _focus_class < _classes.size():
		logic.set_class(int(_classes[_focus_class].get("row", -1)))
	var notes := logic.take_notes()
	if not notes.is_empty():
		_note = " ".join(notes)


## Esc: the editor goes back to step 1 (keeping everything), step 1 back to the title.
func back() -> void:
	if _busy:
		return
	if _dialog.visible:
		_close_dialog()
		return
	if _step == 2:
		_focus_class = maxi(_class_index(logic.class_row()), 0)
		_show_step(1)
	else:
		_busy = true
		var t := create_tween()
		t.tween_property(_canvas, "modulate:a", 0.0, SLIDE * 0.7)
		t.tween_callback(func() -> void:
			closed.emit()
			if not hosted:
				_busy = false
				_canvas.modulate.a = 1.0)


## Opens the editor on a section (also the title's `--open=creation/<section>`).
func open_section(s: String) -> void:
	if not LOGIC.SECTIONS.has(s):
		return
	if not is_node_ready():
		_pending_section = s
		return
	if _step != 2:
		_apply_focused_class()
		_show_step(2, false)
	if s != _section:
		_section = s
		_note = "" if _note.begins_with("Code") or _note.ends_with("recommended build.") else _note
	_refresh()
	_scroll.scroll_vertical = 0
	_focus_section_control.call_deferred()


func _next_section(step: int) -> void:
	var i := LOGIC.SECTIONS.find(_section)
	open_section(LOGIC.SECTIONS[posmod(i + step, LOGIC.SECTIONS.size())])
	_hover_sound()


# ---------------------------------------------------------------- refresh

func _queue_refresh() -> void:
	if _refresh_queued:
		return
	_refresh_queued = true
	(func() -> void:
		_refresh_queued = false
		_refresh()).call_deferred()


## Redraws the editor from the core's view of the draft. `rebuild` false keeps the section's
## controls (typing a name, moving across portraits).
func _refresh(rebuild := true) -> void:
	if _step != 2 or logic == null:
		return
	var notes := logic.take_notes()
	if not notes.is_empty():
		_note = " ".join(notes)
	_update_top()
	_update_rail()
	_update_sheet()
	_update_play()
	_update_preview()
	_panel_title.text = SECTION_TITLES[_section].to_upper()
	_explain.text = _help(_section)
	_rec_btn.visible = _section != "summary"
	_rec_btn.disabled = not logic.is_custom(_section)
	_lock_btn.visible = LOGIC.LOCKABLE.has(_section)
	_lock_btn.set_pressed_no_signal(logic.is_locked(_section))
	_note_label.text = _note
	_note_label.visible = _note != ""
	if rebuild:
		_build_section()
	else:
		_update_section_in_place()


func _help(s: String) -> String:
	var text := String(SECTION_HELP.get(s, ""))
	if s == "abilities":
		var pb := logic.point_buy()
		text += "  %d points in all." % int(pb.get("pool", 0))
	return text


func _update_top() -> void:
	_back_btn.text = "‹  %s · %s" % [logic.class_name_of(logic.class_row()), "Female" if logic.gender() == LOGIC.FEMALE else "Male"]
	_status.text = "CUSTOM BUILD" if logic.any_custom() else "RECOMMENDED BUILD"
	_status.add_theme_color_override("font_color", _c["gold"] if logic.any_custom() else _c["dim"])


func _update_rail() -> void:
	for s in _rail_items:
		var item: RailItem = _rail_items[s]
		item.selected = s == _section
		item.custom = logic.is_custom(s)
		item.incomplete = logic.is_incomplete(s)
		item.locked = logic.is_locked(s)
		var bits: Array = []
		if item.custom:
			bits.append("custom")
		if item.incomplete:
			bits.append("not all spent")
		if item.locked:
			bits.append("locked")
		item.tooltip_text = "%s%s" % [SECTION_TITLES[s], (" (%s)" % ", ".join(bits)) if not bits.is_empty() else ""]
		item.queue_redraw()


func _sheet_values() -> Dictionary:
	var sheet: Dictionary = logic.view().get("sheet", {})
	var saves: Array = sheet.get("saves", [0, 0, 0])
	return {
		"vitality": int(sheet.get("vitality", 0)), "defence": int(sheet.get("defence", 0)),
		"force_points": int(sheet.get("force_points", 0)), "melee_attack": int(sheet.get("melee_attack", 0)),
		"ranged_attack": int(sheet.get("ranged_attack", 0)), "base_attack": int(sheet.get("base_attack", 0)),
		"fort": int(saves[0]) if saves.size() > 0 else 0, "reflex": int(saves[1]) if saves.size() > 1 else 0,
		"will": int(saves[2]) if saves.size() > 2 else 0,
	}


# The sheet; a number that changed flashes its difference.
func _update_sheet() -> void:
	var now := _sheet_values()
	for key in now:
		var cell: HBoxContainer = _sheet_cells[key]
		var val := cell.get_node("Value") as Label
		val.text = UI.signed(now[key]) if SIGNED.has(key) else str(now[key])
		if _prev_sheet.has(key) and int(_prev_sheet[key]) != int(now[key]):
			var d := int(now[key]) - int(_prev_sheet[key])
			var delta := cell.get_node("Delta") as Label
			delta.text = UI.signed(d)
			delta.add_theme_color_override("font_color", _c["ok"] if d > 0 else _c["error"])
			delta.modulate.a = 1.0
			var t := delta.create_tween()
			t.tween_interval(1.1)
			t.tween_property(delta, "modulate:a", 0.0, 0.6)
	_prev_sheet = now


func _update_play() -> void:
	var name := logic.full_name()
	_play_btn.text = "Play as %s" % name if name != "" else "Play"
	var problems := logic.issues()
	_play_btn.disabled = not problems.is_empty() or not usable()
	if not usable():
		_issue.text = _problem
	elif problems.is_empty():
		_issue.text = ""
	else:
		_issue.text = String(problems[0]) + ("  (and %d more)" % (problems.size() - 1) if problems.size() > 1 else "")
	_show_hints(_hints, [[KEYMAP.CLOSE_PANEL, "Back"], [&"ui_tabs", "Next section"], [&"ui_recommend", "Recommended"]])


func _update_preview() -> void:
	var p: Control = stage.preview()
	var head := _section == "appearance" or _section == "name"
	stage.frame_preview("head" if head else "body")
	if not _light_overridden:
		p.set_lighting("neutral" if head else "stage")
	_light_btn.text = "Lighting: %s" % p.lighting_name()
	var entry := logic.portrait_entry()
	var tex := stage.portrait_texture(String(entry.get("base_resref", "")))
	stage.set_preview_body(logic.subject_key(), logic.appearance(), tex)


var _light_overridden := false
var _light_section := ""


func _toggle_light() -> void:
	var p: Control = stage.preview()
	p.set_lighting("stage" if p.lighting_name() == "neutral" else "neutral")
	_light_overridden = true
	_light_section = _section
	_light_btn.text = "Lighting: %s" % p.lighting_name()


# ---------------------------------------------------------------- sections

func _build_section() -> void:
	if _light_overridden and _light_section != _section:
		_light_overridden = false
		_update_preview()
	var owner := get_viewport().gui_get_focus_owner()
	var keep := ""
	if owner != null and _content.is_ancestor_of(owner):
		keep = owner.name
	var scroll := _scroll.scroll_vertical
	UI.clear(_content)
	_portrait_tiles = []
	_detail = null
	_name_full = null
	match _section:
		"appearance":
			_section_appearance()
		"abilities":
			_section_abilities()
		"skills":
			_section_skills()
		"feats":
			_section_feats()
		"name":
			_section_name()
		"summary":
			_section_summary()
	_restyle(_content)
	if keep.begins_with("Portrait"):
		# Back on the selected portrait (focus picks one, so never on another).
		keep = "Portrait%d" % logic.portrait_row()
	if keep != "":
		var again := _content.find_child(keep, true, false) as Control
		if again != null:
			again.grab_focus.call_deferred()
	(func() -> void:
		_scroll.scroll_vertical = scroll).call_deferred()


func _update_section_in_place() -> void:
	for t in _portrait_tiles:
		var tile := t as PortraitTile
		tile.selected = tile.row == logic.portrait_row()
		tile.queue_redraw()
	if _name_full != null:
		_name_full.text = logic.full_name() if logic.full_name() != "" else "(no name yet)"
	if _section == "appearance" and _detail != null:
		_detail.text = _portrait_line()


func _focus_section_control() -> void:
	if _step != 2:
		return
	var first: Control = null
	for n in _content.find_children("*", "", true, false):
		var c := n as Control
		if c != null and c.focus_mode == Control.FOCUS_ALL and c.is_visible_in_tree() \
				and not (c is BaseButton and (c as BaseButton).disabled):
			first = c
			if c is PortraitTile and (c as PortraitTile).selected:
				break
			if c is FeatRow and (c as FeatRow).state == "chosen":
				break
			if not (c is PortraitTile) and not (c is FeatRow):
				break
	if first != null:
		first.grab_focus()


func _heading(text: String) -> Label:
	var l := _label(text.to_upper(), 0.78, 650.0, _c["dim"], 0.16)
	return l


func _row_box() -> HBoxContainer:
	var h := HBoxContainer.new()
	h.add_theme_constant_override("separation", int(_fs * 0.5))
	return h


func _small_button(text: String, node_name: String, on: Callable, disabled: bool) -> Button:
	var b := _button(text, on)
	b.name = node_name
	b.disabled = disabled
	b.custom_minimum_size = Vector2(_fs * 2.3, _fs * 2.0)
	return b


func _portrait_line() -> String:
	var list := logic.portraits()
	var at := 0
	for i in list.size():
		if int(list[i].get("row", -2)) == logic.portrait_row():
			at = i + 1
	return "Portrait %d of %d  ·  %s" % [at, list.size(), PERMANENT.to_lower()]


func _section_appearance() -> void:
	var list := logic.portraits()
	if list.is_empty():
		_content.add_child(_label("This install has no portrait for this gender.", 0.95, 500.0, _c["warn"]))
		return
	var grid := GridContainer.new()
	grid.name = "Portraits"
	var inner := _panel.size.x - _fs * 3.4
	var cols := clampi(int(inner / (_fs * 5.6)), 3, 6)
	grid.columns = cols
	var gap := int(_fs * 0.4)
	grid.add_theme_constant_override("h_separation", gap)
	grid.add_theme_constant_override("v_separation", gap)
	var side := floorf((inner - gap * (cols - 1)) / cols)
	for p in list:
		var tile := PortraitTile.new()
		tile.row = int(p.get("row", -1))
		tile.name = "Portrait%d" % tile.row
		tile.c = _c
		tile.tex = stage.portrait_texture(String(p.get("base_resref", "")))
		tile.selected = tile.row == logic.portrait_row()
		tile.custom_minimum_size = Vector2(side, side)
		tile.tooltip_text = "Portrait %d" % (list.find(p) + 1)
		tile.pressed.connect(_pick_portrait.bind(tile.row, true))
		tile.focus_entered.connect(_pick_portrait.bind(tile.row, false))
		grid.add_child(tile)
		_portrait_tiles.append(tile)
	_content.add_child(grid)
	_detail = _label(_portrait_line(), 0.88, 500.0, _c["dim"])
	_content.add_child(_detail)
	var body := stage.body_info(logic.appearance())
	if not body.is_empty() and not bool(body.get("head_cached", true)):
		_content.add_child(_label("The head model is not in the asset cache: run cotoroid-cli --profile %s assets build." % profile_id,
				0.82, 500.0, _c["warn"]))


# Click or keyboard focus picks a portrait (hover only highlights it).
func _pick_portrait(row: int, clicked: bool) -> void:
	if row == logic.portrait_row():
		return
	if clicked:
		_click()
	logic.set_portrait(row)
	_refresh(false)


func _section_abilities() -> void:
	var pb := logic.point_buy()
	var head := _row_box()
	var left := int(pb.get("left", 0))
	var pts := _label("Points left  %d of %d" % [left, int(pb.get("pool", 0))], 1.0, 600.0, _c["gold"] if left > 0 else _c["text"])
	pts.name = "PointsLeft"
	head.add_child(pts)
	_content.add_child(head)
	var grid := GridContainer.new()
	grid.name = "Abilities"
	grid.columns = 6
	grid.add_theme_constant_override("h_separation", int(_fs * 0.7))
	grid.add_theme_constant_override("v_separation", int(_fs * 0.3))
	for a in 6:
		var e := logic.ability(a)
		var name_l := _label(LOGIC.ABILITY_NAMES[a], 1.0, 600.0, _c["text"])
		name_l.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		grid.add_child(name_l)
		var score := _label(str(int(e.get("score", 0))), 1.35, 700.0, _c["text"])
		score.custom_minimum_size = Vector2(_fs * 2.0, 0)
		score.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		grid.add_child(score)
		var mod := _label("(%s)" % UI.signed(int(e.get("modifier", 0))), 0.95, 500.0, _c["dim"])
		mod.custom_minimum_size = Vector2(_fs * 2.6, 0)
		grid.add_child(mod)
		var on_minus := func() -> void:
			logic.lower_ability(a)
			_ability_focus = a
			_queue_refresh()
		var minus := _small_button("-", "AbilityMinus%d" % a, on_minus, not bool(e.get("can_lower", false)))
		minus.tooltip_text = "Lower %s" % LOGIC.ABILITY_NAMES[a]
		grid.add_child(minus)
		var on_plus := func() -> void:
			logic.raise_ability(a)
			_ability_focus = a
			_queue_refresh()
		var plus := _small_button("+", "AbilityPlus%d" % a, on_plus, not bool(e.get("can_raise", false)))
		plus.tooltip_text = "Raise %s" % LOGIC.ABILITY_NAMES[a]
		grid.add_child(plus)
		var cost := int(e.get("raise_cost", -1))
		var next := _label("next %d" % cost if cost > 0 else "highest", 0.82, 500.0, _c["dim"])
		next.custom_minimum_size = Vector2(_fs * 4.0, 0)
		grid.add_child(next)
		for b in [minus, plus]:
			(b as Button).focus_entered.connect(_show_ability.bind(a))
			(b as Button).mouse_entered.connect(_show_ability.bind(a))
	_content.add_child(grid)
	_content.add_child(_rule())
	_detail = _label("", 0.9, 500.0, _c["text"])
	_detail.name = "Detail"
	_detail.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_content.add_child(_detail)
	_show_ability(_ability_focus)


# What an ability is used by: the skills keyed on it (the core's list), and the numbers its
# next modifier step changes, asked of the core with that score.
func _show_ability(a: int) -> void:
	if _detail == null or not is_instance_valid(_detail):
		return
	_ability_focus = a
	var used: Array = logic.view().get("ability_used_by", [])
	var skills_of: Array = used[a] if a < used.size() else []
	var lines: Array = ["%s %d (%s)" % [LOGIC.ABILITY_NAMES[a], logic.scores()[a], UI.signed(int(logic.ability(a).get("modifier", 0)))]]
	lines.append("Used by: %s." % (", ".join(skills_of) if not skills_of.is_empty() else "no skill"))
	var score := int(logic.scores()[a])
	var target := score + (2 - posmod(score, 2))
	var trial := logic.core_draft()
	trial["abilities"] = logic.scores()
	trial["abilities"][a] = target
	trial["skills"] = {}
	var after: Dictionary = world.creation_view(trial) if world != null else {}
	var before := _sheet_values()
	var sheet: Dictionary = after.get("sheet", {})
	var saves: Array = sheet.get("saves", [0, 0, 0])
	var now := {
		"vitality": int(sheet.get("vitality", 0)), "defence": int(sheet.get("defence", 0)),
		"melee_attack": int(sheet.get("melee_attack", 0)), "ranged_attack": int(sheet.get("ranged_attack", 0)),
		"fort": int(saves[0]) if saves.size() > 0 else 0, "reflex": int(saves[1]) if saves.size() > 1 else 0,
		"will": int(saves[2]) if saves.size() > 2 else 0,
	}
	var moved: Array = []
	for pair in SHEET:
		if now.has(pair[0]) and int(now[pair[0]]) != int(before[pair[0]]):
			moved.append("%s %s" % [pair[1], UI.signed(int(now[pair[0]]) - int(before[pair[0]]))])
	var sp_now := int(logic.view().get("skill_points", 0))
	var sp_after := int(after.get("skill_points", sp_now))
	if sp_after != sp_now:
		moved.append("Skill points %s" % UI.signed(sp_after - sp_now))
	if not after.is_empty() and target <= 18 + 2:
		lines.append("At %d: %s." % [target, ", ".join(moved) if not moved.is_empty() else "skills that use it gain +1"])
	_detail.text = "\n".join(lines)


func _section_skills() -> void:
	var v := logic.view()
	var left := logic.skill_points_left()
	var pts := _label("Skill points left  %d of %d" % [left, int(v.get("skill_points", 0))], 1.0, 600.0,
			_c["error"] if left < 0 else (_c["gold"] if left > 0 else _c["text"]))
	pts.name = "PointsLeft"
	_content.add_child(pts)
	var grid := GridContainer.new()
	grid.name = "Skills"
	grid.columns = 6
	grid.add_theme_constant_override("h_separation", int(_fs * 0.6))
	grid.add_theme_constant_override("v_separation", int(_fs * 0.25))
	for e in logic.skills():
		var row := int(e.get("row", -1))
		var cls := bool(e.get("class_skill", false))
		var nb := VBoxContainer.new()
		nb.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		nb.add_theme_constant_override("separation", 0)
		nb.add_child(_label(String(e.get("name", "")), 1.0, 600.0, _c["text"]))
		nb.add_child(_label(("class skill · %d per rank" if cls else "cross-class · %d per rank") % int(e.get("cost", 1)),
				0.75, 500.0, _c["accent"] if cls else _c["dim"]))
		grid.add_child(nb)
		var ranks := _label("%d / %d" % [int(e.get("ranks", 0)), int(e.get("max_rank", 0))], 1.05, 650.0, _c["text"])
		ranks.custom_minimum_size = Vector2(_fs * 3.4, 0)
		ranks.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		grid.add_child(ranks)
		var on_minus := func() -> void:
			logic.remove_rank(row)
			_skill_focus = row
			_queue_refresh()
		var minus := _small_button("-", "SkillMinus%d" % row, on_minus, not logic.can_remove_rank(row))
		grid.add_child(minus)
		var on_plus := func() -> void:
			logic.add_rank(row)
			_skill_focus = row
			_queue_refresh()
		var plus := _small_button("+", "SkillPlus%d" % row, on_plus, not logic.can_add_rank(row))
		grid.add_child(plus)
		var total := _label("= %s" % UI.signed(int(e.get("total", 0))), 1.0, 650.0, _c["gold"])
		total.custom_minimum_size = Vector2(_fs * 2.6, 0)
		total.tooltip_text = "Ranks plus the %s modifier" % LOGIC.ABILITY_NAMES[clampi(int(e.get("key_ability", 0)), 0, 5)]
		grid.add_child(total)
		var key := _label(LOGIC.ABILITY_SHORT[clampi(int(e.get("key_ability", 0)), 0, 5)], 0.75, 600.0, _c["dim"])
		grid.add_child(key)
		for b in [minus, plus]:
			(b as Button).focus_entered.connect(_show_skill.bind(row))
			(b as Button).mouse_entered.connect(_show_skill.bind(row))
	_content.add_child(grid)
	_content.add_child(_rule())
	_detail = _label("", 0.88, 450.0, _c["text"])
	_detail.name = "Detail"
	_detail.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_content.add_child(_detail)
	if _skill_focus < 0 and not logic.skills().is_empty():
		_skill_focus = int(logic.skills()[0].get("row", -1))
	_show_skill(_skill_focus)


func _show_skill(row: int) -> void:
	if _detail == null or not is_instance_valid(_detail):
		return
	_skill_focus = row
	var e := logic.skill_entry(row)
	if e.is_empty():
		_detail.text = ""
		return
	_detail.text = "%s\n%s" % [String(e.get("name", "")).to_upper(), String(e.get("description", "")).strip_edges()]


func _section_feats() -> void:
	_content.add_child(_heading("Granted by your class"))
	for g in logic.granted_feats():
		var r := FeatRow.new()
		r.c = _c
		r.name = "Granted%d" % int(g.get("row", -1))
		r.title = _list_name(String(g.get("name", "")))
		r.sub = ""
		r.state = "granted"
		r.icon_tex = _icon(String(g.get("icon", "")))
		r.focus_mode = Control.FOCUS_NONE
		r.custom_minimum_size = Vector2(0, _fs * 1.9)
		r.fs = _fs
		r.mouse_entered.connect(_show_feat.bind(g))
		_content.add_child(r)
	var picks := logic.feat_picks()
	_content.add_child(_heading("Your pick" if picks <= 1 else "Your picks (%d)" % picks))
	for e in logic.feat_candidates():
		var row := int(e.get("row", -1))
		var refusal := String(e.get("refusal", ""))
		var r := FeatRow.new()
		r.c = _c
		r.fs = _fs
		r.name = "Feat%d" % row
		r.title = _list_name(String(e.get("name", "")))
		r.sub = refusal if refusal != "" else _summary_of(String(e.get("description", "")))
		r.state = "chosen" if logic.is_feat_chosen(row) else ("refused" if refusal != "" else "open")
		r.icon_tex = _icon(String(e.get("icon", "")))
		r.custom_minimum_size = Vector2(0, _fs * 3.3)
		r.focus_mode = Control.FOCUS_ALL
		r.tooltip_text = refusal
		r.pressed.connect(func() -> void:
			if refusal != "":
				_note = "%s: %s" % [r.title, refusal]
				_note_label.text = _note
				_note_label.visible = true
				return
			_click()
			_feat_focus = row
			logic.pick_feat(row)
			_queue_refresh())
		r.mouse_entered.connect(_show_feat.bind(e))
		r.focus_entered.connect(_show_feat.bind(e))
		_content.add_child(r)
	_content.add_child(_rule())
	_detail = _label("", 0.88, 450.0, _c["text"])
	_detail.name = "Detail"
	_detail.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_content.add_child(_detail)
	var shown := logic.feat_entry(_feat_focus)
	if shown.is_empty() and not logic.chosen_feats().is_empty():
		shown = logic.feat_entry(int(logic.chosen_feats()[0]))
	if not shown.is_empty():
		_show_feat(shown)


func _show_feat(e: Dictionary) -> void:
	if _detail == null or not is_instance_valid(_detail):
		return
	var refusal := String(e.get("refusal", ""))
	_detail.text = "%s\n%s%s" % [String(e.get("name", "")).to_upper(), String(e.get("description", "")).strip_edges(),
			("\n" + refusal) if refusal != "" else ""]


var _icons := {}


func _icon(resref: String) -> Texture2D:
	return stage.portrait_texture(resref) if resref != "" else null


func _section_name() -> void:
	var grid := GridContainer.new()
	grid.columns = 3
	grid.add_theme_constant_override("h_separation", int(_fs * 0.5))
	grid.add_theme_constant_override("v_separation", int(_fs * 0.5))
	for part in ["first", "last"]:
		grid.add_child(_label("First name" if part == "first" else "Last name", 0.95, 600.0, _c["dim"]))
		var edit := LineEdit.new()
		edit.name = "First" if part == "first" else "Last"
		edit.text = String(logic.draft[part])
		edit.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		edit.custom_minimum_size = Vector2(_fs * 10.0, _fs * 2.2)
		edit.max_length = 32
		edit.text_changed.connect(func(_t: String) -> void:
			logic.set_name_parts(_name_first.text, _name_last.text)
			_refresh(false))
		grid.add_child(edit)
		if part == "first":
			_name_first = edit
		else:
			_name_last = edit
		var on_roll := func() -> void:
			logic.roll_name_part(part)
			_queue_refresh()
		var die := _small_button("Roll", "Roll_%s" % part, on_roll, false)
		die.custom_minimum_size = Vector2(_fs * 4.2, _fs * 2.2)
		die.tooltip_text = "Draw a %s name from the game's name lists" % part
		grid.add_child(die)
	_content.add_child(grid)
	_content.add_child(_rule())
	_content.add_child(_heading("Shown in conversations as"))
	_name_full = _label(logic.full_name() if logic.full_name() != "" else "(no name yet)", 1.5, 650.0, _c["gold"])
	_name_full.name = "FullName"
	_content.add_child(_name_full)
	_content.add_child(_label(PERMANENT, 0.82, 500.0, _c["dim"]))


func _section_summary() -> void:
	_content.add_child(_heading(PERMANENT))
	var lines := [
		["Class", logic.class_name_of(logic.class_row()), ""],
		["Gender", "Female" if logic.gender() == LOGIC.FEMALE else "Male", ""],
		["Portrait", _portrait_line().get_slice("  ·", 0), "appearance"],
		["Name", logic.full_name() if logic.full_name() != "" else "(no name)", "name"],
	]
	for l in lines:
		_content.add_child(_summary_line(l[0], l[1], l[2], true))
	_content.add_child(_rule())
	_content.add_child(_heading("Build"))
	var ab: Array = []
	var scores := logic.scores()
	for a in 6:
		ab.append("%s %d" % [LOGIC.ABILITY_SHORT[a], scores[a]])
	_content.add_child(_summary_line("Abilities", "  ".join(ab), "abilities", false))
	var sk: Array = []
	for e in logic.skills():
		if int(e.get("ranks", 0)) > 0:
			sk.append("%s %d" % [e.get("name", ""), int(e.get("ranks", 0))])
	var left := logic.skill_points_left()
	_content.add_child(_summary_line("Skills", (", ".join(sk) if not sk.is_empty() else "none") +
			("  (%d unspent)" % left if left > 0 else ""), "skills", false))
	var ft: Array = []
	for f in logic.chosen_feats():
		ft.append(_list_name(String(logic.feat_entry(int(f)).get("name", "feat %d" % int(f)))))
	_content.add_child(_summary_line("Feats", "%s  (+%d granted)" % [", ".join(ft) if not ft.is_empty() else "none",
			logic.granted_feats().size()], "feats", false))


func _summary_line(title: String, value: String, edit: String, permanent: bool) -> Control:
	var h := _row_box()
	var t := _label(title, 0.92, 600.0, _c["dim"])
	t.custom_minimum_size = Vector2(_fs * 5.6, 0)
	h.add_child(t)
	var v := _label(value, 1.0, 600.0, _c["gold"] if permanent else _c["text"])
	v.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	v.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	h.add_child(v)
	if edit != "":
		var b := _small_button("Edit", "Edit_%s" % edit, open_section.bind(edit), false)
		b.custom_minimum_size = Vector2(_fs * 4.0, _fs * 1.9)
		h.add_child(b)
	return h


# ---------------------------------------------------------------- actions

func recommend(s: String) -> void:
	if _step != 2 or s == "summary" or not logic.is_custom(s):
		return
	_click()
	logic.recommend(s)
	_note = "%s set to the recommended build." % SECTION_TITLES[s]
	_queue_refresh()


func randomise(kind: String) -> void:
	logic.randomise(kind)
	var locked: Array = []
	for s in LOGIC.LOCKABLE:
		if logic.is_locked(s):
			locked.append(SECTION_TITLES[s])
	_note = "Randomised %s%s." % ["everything" if kind == "everything" else "the look",
			(", except %s (locked)" % ", ".join(locked)) if not locked.is_empty() else ""]
	_queue_refresh()


## Starts the game with the build: the core's check first; the title (or this scene, run on
## its own) does the rest.
func play() -> void:
	if _busy or not usable():
		return
	var problems := logic.check()
	if not problems.is_empty():
		_note = "The build cannot be played: %s" % problems[0]
		if _step == 2:
			_queue_refresh()
		else:
			_s1_note.text = String(problems[0])
		return
	_click()
	var args := logic.args()
	_busy = true
	play_requested.emit(args)
	if not hosted:
		LAUNCH.request_new(profile_id, module, args)
		if change_scene:
			get_tree().change_scene_to_file(LAUNCH.MODULE_SCENE)


func _fill_code_menu() -> void:
	var pop := _code_btn.get_popup()
	pop.clear()
	pop.add_item("Copy build code", 0)
	pop.add_item("Paste build code…", 1)
	pop.add_item("Save as preset", 2)
	var list := CODES.presets()
	if not list.is_empty():
		pop.add_separator("Presets")
		for i in list.size():
			pop.add_item("Load  %s" % list[i]["name"], 100 + i)


func _on_code_menu(id: int) -> void:
	_click()
	match id:
		0:
			var code := CODES.encode(logic.core_draft())
			if DisplayServer.has_feature(DisplayServer.FEATURE_CLIPBOARD):
				DisplayServer.clipboard_set(code)
			_note = "Code copied to the clipboard: %s" % code
			_queue_refresh()
		1:
			_open_dialog()
		2:
			var name := logic.full_name() if logic.full_name() != "" else "Preset %d" % (CODES.presets().size() + 1)
			var problem := CODES.save_preset(name, CODES.encode(logic.core_draft()))
			_note = problem if problem != "" else "Code saved as the preset \"%s\"." % name
			_queue_refresh()
		_:
			var list := CODES.presets()
			var i := id - 100
			if i >= 0 and i < list.size():
				use_code(String(list[i]["code"]))


func _open_dialog() -> void:
	_dialog.visible = true
	var clip := DisplayServer.has_feature(DisplayServer.FEATURE_CLIPBOARD)
	_dialog_edit.text = DisplayServer.clipboard_get().strip_edges() if clip and DisplayServer.clipboard_has() else ""
	_dialog_msg.text = ""
	_dialog_edit.grab_focus.call_deferred()


func _close_dialog() -> void:
	_dialog.visible = false
	_focus_section_control.call_deferred()


func _apply_code() -> void:
	var why := use_code(_dialog_edit.text)
	if why == "":
		_close_dialog()
	else:
		_dialog_msg.text = why


## Applies a build code: "" when taken, else why it was refused (the code's damage, or the
## core's issues with the build in this install).
func use_code(text: String) -> String:
	var got := CODES.decode(text)
	if not bool(got["ok"]):
		return String(got["error"])
	var problems := logic.load_draft(got["draft"])
	if not problems.is_empty():
		return "This install refuses the build: %s" % "; ".join(problems)
	_focus_class = maxi(_class_index(logic.class_row()), 0)
	_note = "Code applied."
	if _step == 2:
		_queue_refresh()
	else:
		_update_step1()
		_build_figures()
	return ""


# ---------------------------------------------------------------- sound

func _click() -> void:
	_sound_ui(SOUND_SELECT)


func _hover_sound() -> void:
	_sound_ui(SOUND_HOVER)


func _on_focus_changed(c: Control) -> void:
	if c != null and is_ancestor_of(c) and _armed:
		_hover_sound()


func _sound_ui(label: String) -> void:
	if _play_ui.is_valid():
		_play_ui.call(label)
		return
	if not _own_world or not _usable or world == null or not world.has_method("gui_sound"):
		return
	var resref := String(world.gui_sound(label))
	if resref == "":
		return
	if not _streams.has(resref):
		_streams[resref] = world.sound_stream(resref) if world.has_method("sound_stream") else null
	var stream: AudioStream = _streams[resref]
	if stream == null:
		return
	if _sound == null:
		_sound = AudioStreamPlayer.new()
		_sound.bus = "SFX"
		add_child(_sound)
	_sound.stream = stream
	_sound.play()


# ---------------------------------------------------------------- input

# Input waits until the keys that opened the creator are up (a held Enter must not start).
func _process(delta: float) -> void:
	if _armed:
		_pad_turn(delta)
		return
	if Input.is_key_pressed(KEY_ENTER) or Input.is_key_pressed(KEY_KP_ENTER) or Input.is_key_pressed(KEY_SPACE) \
			or Input.is_key_pressed(KEY_ESCAPE) or Input.is_mouse_button_pressed(MOUSE_BUTTON_LEFT) or _pad_held():
		return
	_armed = true


# A pad button that opened the creator (A on New Game) is still down.
func _pad_held() -> bool:
	for device in Input.get_connected_joypads():
		for button in [JOY_BUTTON_A, JOY_BUTTON_B, JOY_BUTTON_START]:
			if Input.is_joy_button_pressed(device, button):
				return true
	return false


## Turn the figure with the right stick: dead zone, and radians per second at full push.
const PAD_TURN_DEADZONE := 0.25
const PAD_TURN_RATE := 4.0


# The right stick turns the figure, as Q and E do (a pad only; not while a field is being typed in).
func _pad_turn(delta: float) -> void:
	if _step != 2 or _busy or not PadInput.is_pad() or _typing() or _dialog.visible:
		return
	var x := 0.0
	for device in Input.get_connected_joypads():
		x += Input.get_joy_axis(device, JOY_AXIS_RIGHT_X)
	if absf(x) > PAD_TURN_DEADZONE:
		stage.preview().turn(-x * PAD_TURN_RATE * delta)


func _typing() -> bool:
	return get_viewport().gui_get_focus_owner() is LineEdit


func _input(event: InputEvent) -> void:
	if not (event is InputEventKey or event is InputEventMouseButton or event is InputEventJoypadButton):
		return
	if _busy or not _armed:
		get_viewport().set_input_as_handled()
		return
	if event is InputEventJoypadButton:
		_pad_input(event as InputEventJoypadButton)
		return
	if not (event is InputEventKey) or not event.pressed:
		return
	var key := event as InputEventKey
	if _dialog.visible:
		if KEYMAP.matches(key, KEYMAP.CLOSE_PANEL):
			_close_dialog()
			get_viewport().set_input_as_handled()
		return
	# Tab between sections, and the class keys of step 1, before the GUI's own focus moves.
	if _step == 2 and key.keycode == KEY_TAB:
		_next_section(-1 if key.shift_pressed else 1)
		get_viewport().set_input_as_handled()
	elif _step == 1 and (key.keycode == KEY_LEFT or key.keycode == KEY_RIGHT) and not key.echo:
		_set_class_focus(clampi(_focus_class + (1 if key.keycode == KEY_RIGHT else -1), 0, _classes.size() - 1))
		get_viewport().set_input_as_handled()


func _unhandled_input(event: InputEvent) -> void:
	if event is InputEventJoypadButton and _armed and not _busy:
		_pad_unhandled(event as InputEventJoypadButton)
		return
	if _busy or not _armed or not (event is InputEventKey):
		return
	var key := event as InputEventKey
	if not key.pressed:
		return
	if KEYMAP.matches(key, KEYMAP.CLOSE_PANEL) and not key.echo:
		back()
		get_viewport().set_input_as_handled()
		return
	if _typing():
		return
	if _step == 1:
		if (key.keycode == KEY_ENTER or key.keycode == KEY_KP_ENTER) and not key.echo:
			start_as()
			get_viewport().set_input_as_handled()
		return
	match key.keycode:
		KEY_R:
			if not key.echo:
				recommend(_section)
		KEY_Q:
			stage.preview().turn(0.12)
		KEY_E:
			stage.preview().turn(-0.12)
		_:
			return
	get_viewport().set_input_as_handled()


# The pad, before the GUI: LB/RB change section (beside Tab), X is the Recommended action (R), the D-pad
# picks a class in step 1, B closes the code dialog. A pad keyboard over a field keeps its own keys.
func _pad_input(button: InputEventJoypadButton) -> void:
	if not button.pressed or PadInput.context() == PadInput.TEXT:
		return
	if _dialog.visible:
		if button.is_action_pressed(&"ui_cancel"):
			_close_dialog()
			get_viewport().set_input_as_handled()
		return
	if _step == 2:
		if button.is_action_pressed(&"ui_page_down"):
			_next_section(1)
		elif button.is_action_pressed(&"ui_page_up"):
			_next_section(-1)
		elif button.button_index == JOY_BUTTON_X and not _typing():
			recommend(_section)
		else:
			return
		get_viewport().set_input_as_handled()
	elif _step == 1:
		if button.is_action_pressed(&"ui_left") or button.is_action_pressed(&"ui_right"):
			_set_class_focus(clampi(_focus_class + (1 if button.is_action_pressed(&"ui_right") else -1), 0, _classes.size() - 1))
			get_viewport().set_input_as_handled()


# After the GUI: A starts in step 1 (Enter's role), B goes back.
func _pad_unhandled(button: InputEventJoypadButton) -> void:
	if not button.pressed or _dialog.visible or PadInput.context() == PadInput.TEXT:
		return
	if button.is_action_pressed(&"ui_cancel"):
		back()
	elif _step == 1 and not _typing() and button.is_action_pressed(&"ui_accept"):
		start_as()
	else:
		return
	get_viewport().set_input_as_handled()


# ---------------------------------------------------------------- drawn controls

## A rail item: the section's name, a bar when it is open, ✎ when custom, a dot when something
## is left to spend, a padlock when locked. The marks are drawn, and the tooltip says them.
class RailItem:
	extends Button
	var caption := ""
	var c := {}
	var fs := 15
	var selected := false
	var custom := false
	var incomplete := false
	var locked := false

	func _init() -> void:
		focus_mode = Control.FOCUS_ALL
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(state, StyleBoxEmpty.new())
		mouse_entered.connect(queue_redraw)
		mouse_exited.connect(queue_redraw)
		focus_entered.connect(queue_redraw)
		focus_exited.connect(queue_redraw)

	func _draw() -> void:
		var r := Rect2(Vector2.ZERO, size)
		var accent: Color = c.get("accent", UI.CYAN)
		var hot := is_hovered() or has_focus()
		if selected:
			draw_colored_polygon(BOX.chamfer(r.grow(-1.0), fs * 0.45), Color(accent.darkened(0.6), 0.75))
			draw_rect(Rect2(0, 0, 3, size.y), accent)
		elif hot:
			draw_colored_polygon(BOX.chamfer(r.grow(-1.0), fs * 0.45), UI.HOVER_FILL)
		if has_focus():
			var pts := BOX.chamfer(r.grow(-1.0), fs * 0.45)
			pts.append(pts[0])
			draw_polyline(pts, accent, 1.4, true)
		var f := UI.font(600.0, fs * 0.08)
		var colour: Color = Color.WHITE if selected else (c.get("text", UI.TEXT) if hot else c.get("dim", UI.DIM))
		draw_string(f, Vector2(fs * 1.0, size.y * 0.5 + fs * 0.36), caption.to_upper(), HORIZONTAL_ALIGNMENT_LEFT,
				size.x - fs * 5.0, int(fs * 0.95), colour)
		var x := size.x - fs * 1.1
		var cy := size.y * 0.5
		if locked:
			_lock(Vector2(x, cy), c.get("dim", UI.DIM))
			x -= fs * 1.3
		if custom:
			_pencil(Vector2(x, cy), c.get("gold", UI.GOLD))
			x -= fs * 1.3
		if incomplete:
			draw_circle(Vector2(x, cy), fs * 0.24, c.get("warn", UI.WARN))

	func _pencil(at: Vector2, col: Color) -> void:
		var s := fs * 0.42
		var a := at + Vector2(-s, s)
		var b := at + Vector2(s * 0.7, -s * 0.7)
		draw_line(a, b, col, 2.2, true)
		draw_line(b, b + Vector2(s * 0.3, -s * 0.3), col, 3.4, true)
		draw_line(a, a + Vector2(-s * 0.15, s * 0.15), col, 1.4, true)

	func _lock(at: Vector2, col: Color) -> void:
		var s := fs * 0.36
		draw_rect(Rect2(at + Vector2(-s, -s * 0.1), Vector2(s * 2.0, s * 1.3)), col)
		draw_arc(at + Vector2(0, -s * 0.15), s * 0.62, PI, TAU, 10, col, 1.6, true)


## A square portrait tile: the portrait texture in a cut-corner frame; hover lights the frame,
## the selected one is gold with corner ticks.
class PortraitTile:
	extends Button
	const PORTRAIT_REST := Color(0.78, 0.82, 0.88)

	var row := -1
	var tex: Texture2D = null
	var selected := false
	var c := {}

	func _init() -> void:
		focus_mode = Control.FOCUS_ALL
		for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(state, StyleBoxEmpty.new())
		mouse_entered.connect(queue_redraw)
		mouse_exited.connect(queue_redraw)
		focus_entered.connect(queue_redraw)
		focus_exited.connect(queue_redraw)

	func _draw() -> void:
		var r := Rect2(Vector2.ZERO, size).grow(-1.0)
		var cut := size.x * 0.1
		var pts := BOX.chamfer(r, cut)
		draw_colored_polygon(pts, UI.DEEP)
		if tex != null:
			draw_texture_rect(tex, r.grow(-size.x * 0.05), false, Color.WHITE if (selected or is_hovered() or has_focus()) else PORTRAIT_REST)
		else:
			UI.draw_glyph(self, "head", r.grow(-size.x * 0.2), Color(UI.STEEL, 0.5), 1.6)
		var accent: Color = c.get("accent", UI.CYAN)
		var line: Color = c.get("line", UI.LINE)
		var w := 1.0
		if selected:
			line = c.get("gold", UI.GOLD)
			w = 2.2
		elif is_hovered() or has_focus():
			line = accent
			w = 1.8
		var closed := pts.duplicate()
		closed.append(pts[0])
		if has_focus():
			draw_polyline(closed, Color(accent, 0.3), w + 4.0, true)
		draw_polyline(closed, line, w, true)
		if selected:
			var t := size.x * 0.14
			var g: Color = c.get("gold", UI.GOLD)
			draw_line(Vector2(r.end.x - t, r.position.y + 2), Vector2(r.end.x - 2, r.position.y + 2), g, 2.0)
			draw_line(Vector2(r.end.x - 2, r.position.y + 2), Vector2(r.end.x - 2, r.position.y + t), g, 2.0)
			draw_line(Vector2(r.position.x + 2, r.end.y - t), Vector2(r.position.x + 2, r.end.y - 2), g, 2.0)
			draw_line(Vector2(r.position.x + 2, r.end.y - 2), Vector2(r.position.x + t, r.end.y - 2), g, 2.0)


## A feat row: icon, name and one line (the description, or the reason it is refused). States:
## "granted" (locked, dim), "open", "chosen" (gold), "refused" (greyed).
class FeatRow:
	extends Button
	var title := ""
	var sub := ""
	var state := "open"
	var icon_tex: Texture2D = null
	var c := {}
	var fs := 15

	func _init() -> void:
		for st in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
			add_theme_stylebox_override(st, StyleBoxEmpty.new())
		mouse_entered.connect(queue_redraw)
		mouse_exited.connect(queue_redraw)
		focus_entered.connect(queue_redraw)
		focus_exited.connect(queue_redraw)

	func _draw() -> void:
		var r := Rect2(Vector2.ZERO, size)
		var accent: Color = c.get("accent", UI.CYAN)
		var gold: Color = c.get("gold", UI.GOLD)
		var hot := (is_hovered() or has_focus()) and state != "granted"
		var bg := Color(UI.DEEP, 0.55)
		if state == "chosen":
			bg = UI.CHOSEN_FILL
		elif hot:
			bg = UI.HOVER_FILL
		draw_rect(r, bg)
		if state == "chosen":
			draw_rect(Rect2(0, 0, maxf(fs * 0.2, 2.0), size.y), gold)
		elif hot:
			draw_rect(Rect2(0, 0, maxf(fs * 0.2, 2.0), size.y), accent)
		if has_focus():
			draw_rect(r.grow(-1.0), accent, false, 1.4)
		var s := size.y - fs * 0.5
		var ib := Rect2(Vector2(fs * 0.65, fs * 0.25), Vector2(s, s))
		var dimmed := state == "refused" or state == "granted"
		if icon_tex != null:
			draw_texture_rect(icon_tex, ib, false, Color(1, 1, 1, 0.45) if state == "refused" else Color.WHITE)
		else:
			draw_rect(ib, UI.DEEP)
			draw_rect(ib, Color(UI.LINE, 0.8), false, 1.0)
		var tx := ib.end.x + fs * 0.65
		var avail := size.x - tx - fs * 0.65
		var f := UI.font(600.0, 0.3)
		var name_col: Color = gold if state == "chosen" else (Color(c.get("dim", UI.DIM), 0.7) if dimmed else c.get("text", UI.TEXT))
		if sub == "" or size.y < fs * 2.8:
			draw_string(f, Vector2(tx, size.y * 0.5 + fs * 0.35), UI.fit(f, fs, title, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, fs, name_col)
			if state == "granted":
				var lf := UI.font(600.0, 1.0)
				var lw := lf.get_string_size("GRANTED", HORIZONTAL_ALIGNMENT_LEFT, -1, int(fs * 0.7)).x
				draw_string(lf, Vector2(size.x - lw - fs * 0.65, size.y * 0.5 + fs * 0.25), "GRANTED", HORIZONTAL_ALIGNMENT_LEFT, -1,
						int(fs * 0.7), Color(c.get("dim", UI.DIM), 0.7))
			return
		draw_string(f, Vector2(tx, size.y * 0.42), UI.fit(f, fs, title, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, fs, name_col)
		var sf := UI.font(500.0, 0.2)
		var ss := int(fs * 0.8)
		var sub_col: Color = c.get("error", UI.ERROR) if state == "refused" else Color(c.get("dim", UI.DIM), 0.95)
		draw_string(sf, Vector2(tx, size.y * 0.42 + fs * 1.1), UI.fit(sf, ss, sub, avail), HORIZONTAL_ALIGNMENT_LEFT, -1, ss, sub_col)
