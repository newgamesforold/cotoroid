# SPDX-License-Identifier: GPL-3.0-or-later
#
# The level-up wizard (protocol v21, ADR-0038). A workspace screen
# (specs/ui-design-language.md section 6) laid out like character creation's editor: a step
# indicator in the top bar, one step at a time as a card on the left (a list with plus and
# minus, the points left), what the level gives and what is picked so far on the right, and
# Back / Auto-fill / Next (Confirm on the summary, the primary action) under them; a refusal
# shows in the footer's message line.
# Presentation only: every list, cost, cap and pick count is what the core
# answers (CotoroidWorld.level_up_options is Query::LevelUpOptions, built from
# the same checks the LevelUp command validates with), and the level is taken by
# CotoroidWorld.level_up, which queues CoreCommand::LevelUp. The core accepts or
# refuses it; a refusal is shown with the core's LevelUpRefusal and nothing is
# applied here.
#
# Steps, each shown only when the level has something to choose: class (more than
# one), ability point (when the level grants one), skills, feats, powers, then the
# summary. Back / Next walk the steps; every step has "Auto-fill the rest", which
# sends LevelUpChoices { fill_automatic: true, .. } at once with the picks made so
# far (the automatic policy spends what is left); the summary's Confirm sends the
# picks exactly as made. Esc or Cancel closes the screen and nothing is sent.
#
# Help for choosing: under the list of the class, ability, skills, feats and powers pages a fixed-height
# detail pane names the highlighted row and describes it (hover or keyboard focus moves it; the first row
# at first; it survives the rebuild after each toggle and resets on a page change). Descriptions come
# from the content through CotoroidWorld.class_description, skill_description, feat_description and
# power_description (the talk table; empty when none), the feat chain from feat_requires and
# feat_successor, the Force point cost from power_cost, a skill's key ability from skill_key_ability, and
# the feats the character has from character_sheet. The ability page does D20 arithmetic on the base
# scores: modifier = (score - 10) / 2 rounded down. Every call is guarded with has_method, so a
# world without them just shows less. Nothing here states a rules effect in its own words.
#
# The wizard keeps its own counts (points left, rank caps, feat and power picks
# left; the Draft class below) so that it never sends a pick the options rule out;
# the core still validates everything. Limit of the query (ADR-0038 decision 2): it
# takes only the actor, and that is the rule: a feat whose prerequisite is a skill rank or a feat
# picked in this same level is not offered until the next level; the core checks the same values.
#
# Works for the player and for party members: the actor is the packed handle of
# CotoroidWorld.party_members. When the actor still has a level pending after one
# was taken, the wizard starts over for the next level; otherwise it closes.
#
# Opening it holds the core's clock (CotoroidWorld.set_inventory_open, the hold of
# the inventory and store panels). The scene (module.gd) opens it from the
# character sheet's Level up button and reacts to `closed`.
extends CanvasLayer

const KEYMAP := preload("res://scripts/keymap.gd")
const PAD_HUB := preload("res://scripts/pad_hub.gd")

# The wizard closed; `actor` is the packed handle it was open for.
signal closed(actor: int)
# A level was taken (the core accepted the command).
signal level_taken(actor: int)

const UI := preload("res://scripts/ui_kit.gd")
const MODEL_VIEW := preload("res://scripts/inv_model_view.gd")
# The six abilities in the core's ABILITY_* order (an engine constant, not content).
const ABILITY_NAMES := ["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"]
const SAVE_NAMES := ["Fortitude", "Reflex", "Will"]
## What each ability does, by the core's rules (combat attack_modifiers, derived values, saves,
## level-up). Only the modifier counts, and it moves on even scores.
const ABILITY_EFFECTS := [
	"Each modifier point adds 1 to melee attack and 1 to melee damage.",
	"Each modifier point adds 1 to ranged attack, Defense (armour may cap it), Reflex saves and initiative.",
	"Each modifier point adds 1 hit point per level, past levels included, and 1 to Fortitude saves.",
	"Each modifier point adds half a skill point per later level, rounded down, and 1 to the healing of Repair.",
	"Each modifier point adds 1 to Will saves, the DC of your Force powers and the healing of Treat Injury, and 1 Force point per Jedi level.",
	"Each modifier point adds 1 Force point per Jedi level.",
]


# The picks made so far and the counts that keep them legal. Layout-free: nothing
# here touches a node, so the screen's look can change without touching it.
class Draft:
	extends RefCounted
	var options: Dictionary
	var class_index := 0
	# skill row -> ranks added in this level
	var skills := {}
	# ability index -> points added
	var abilities := {}
	# feat rows in the order picked
	var feats: Array = []
	# power rows
	var powers: Array = []

	func _init(o: Dictionary) -> void:
		options = o

	func cls() -> Dictionary:
		return options["classes"][class_index]

	func class_row() -> int:
		return int(cls()["class"]["row"])

	func set_class(index: int) -> void:
		if index != class_index:
			class_index = index
			reset()

	func reset() -> void:
		skills.clear()
		abilities.clear()
		feats.clear()
		powers.clear()

	# ---- skills ----
	func skill_entry(row: int) -> Dictionary:
		for e in cls()["skills"]:
			if int(e["skill"]["row"]) == row:
				return e
		return {}

	func points_spent() -> int:
		var total := 0
		for row in skills:
			total += int(skills[row]) * int(skill_entry(row).get("cost", 0))
		return total

	func points_left() -> int:
		return int(cls()["skill_points"]) - points_spent()

	func added(row: int) -> int:
		return int(skills.get(row, 0))

	func can_add_rank(row: int) -> bool:
		var e := skill_entry(row)
		if e.is_empty():
			return false
		return int(e["ranks"]) + added(row) < int(e["max_rank"]) and points_left() >= int(e["cost"])

	func add_rank(row: int) -> bool:
		if not can_add_rank(row):
			return false
		skills[row] = added(row) + 1
		return true

	func remove_rank(row: int) -> bool:
		if added(row) <= 0:
			return false
		skills[row] = added(row) - 1
		if skills[row] == 0:
			skills.erase(row)
		return true

	# ---- ability point ----
	func ability_points_left() -> int:
		var spent := 0
		for a in abilities:
			spent += int(abilities[a])
		return int(options["ability_points"]) - spent

	func add_ability(a: int) -> bool:
		if ability_points_left() <= 0 or a < 0 or a > 5:
			return false
		abilities[a] = int(abilities.get(a, 0)) + 1
		return true

	func remove_ability(a: int) -> bool:
		if int(abilities.get(a, 0)) <= 0:
			return false
		abilities[a] = int(abilities[a]) - 1
		if abilities[a] == 0:
			abilities.erase(a)
		return true

	# ---- feats ----
	func feat_entry(row: int) -> Dictionary:
		for e in cls()["feats"]:
			if int(e["feat"]["row"]) == row:
				return e
		return {}

	# Whether `rows` can all be taken: a feat that only a regular pick takes (X), one
	# that only a bonus pick takes (Y) and one that either takes (Z) fit the picks
	# left when X <= regular, Y <= bonus and X + Y + Z <= regular + bonus.
	func feats_fit(rows: Array) -> bool:
		var picks: Array = cls()["feat_picks"]
		var only_regular := 0
		var only_bonus := 0
		var either := 0
		for row in rows:
			var e := feat_entry(int(row))
			if e.is_empty():
				return false
			if e["regular"] and not e["bonus"]:
				only_regular += 1
			elif e["bonus"] and not e["regular"]:
				only_bonus += 1
			elif e["regular"] and e["bonus"]:
				either += 1
			else:
				return false
		return only_regular <= int(picks[0]) and only_bonus <= int(picks[1]) \
			and only_regular + only_bonus + either <= int(picks[0]) + int(picks[1])

	func can_pick_feat(row: int) -> bool:
		if feats.has(row):
			return false
		var trial := feats.duplicate()
		trial.append(row)
		return feats_fit(trial)

	# Whether a feat pick is still unspent although a listed feat could take it. The
	# core refuses such a level (every pick is spent before the level is
	# committed and none carries over, unless no legal feat is left).
	func feat_pick_spendable() -> bool:
		var picks: Array = cls()["feat_picks"]
		if feats.size() >= int(picks[0]) + int(picks[1]):
			return false
		for e in cls()["feats"]:
			if can_pick_feat(int(e["feat"]["row"])):
				return true
		return false

	# Why the level cannot be committed yet ("" when it can): the ability point and the
	# spendable feat picks must be spent; skill points and powers may be kept.
	func unspent_reason() -> String:
		if ability_points_left() > 0:
			return "Spend the ability point before confirming."
		if feat_pick_spendable():
			return "Spend every feat pick before confirming."
		return ""

	# What a greyed feat still needs, in words ("" when it is not greyed).
	func needs_text(e: Dictionary) -> String:
		var n: Dictionary = e.get("needs", {})
		match String(n.get("kind", "")):
			"level":
				return "needs character level %d" % int(n["value"])
			"ability":
				var a := int(n["ability"])
				return "needs %s %d" % [ABILITY_NAMES[a] if a >= 0 and a < 6 else "an ability score", int(n["minimum"])]
			"attack_bonus":
				return "needs base attack bonus %d" % int(n["value"])
			"skill":
				var s := skill_entry(int(n["row"]))
				return "needs a rank in %s" % (String(s["skill"]["text"]) if not s.is_empty() else "a skill")
		return ""

	func toggle_feat(row: int) -> bool:
		if feats.has(row):
			feats.erase(row)
			return true
		if not can_pick_feat(row):
			return false
		feats.append(row)
		return true

	# The feats in the order that makes the core spend the right pick kinds: the
	# ones only a regular pick takes, then the ones only a bonus pick takes, then
	# the ones either takes (LevelUp spends a regular pick before a bonus pick).
	func feats_in_send_order() -> Array:
		var first: Array = []
		var second: Array = []
		var third: Array = []
		for row in feats:
			var e := feat_entry(int(row))
			if e["regular"] and not e["bonus"]:
				first.append(row)
			elif e["bonus"] and not e["regular"]:
				second.append(row)
			else:
				third.append(row)
		return first + second + third

	# ---- powers ----
	func can_pick_power(row: int) -> bool:
		return (not powers.has(row)) and powers.size() < int(cls()["power_picks"])

	func toggle_power(row: int) -> bool:
		if powers.has(row):
			powers.erase(row)
			return true
		if not can_pick_power(row):
			return false
		powers.append(row)
		return true

	# ---- the command ----
	func skill_pairs() -> PackedInt32Array:
		var out := PackedInt32Array()
		var rows := skills.keys()
		rows.sort()
		for row in rows:
			out.append(int(row))
			out.append(int(skills[row]))
		return out

	func ability_pairs() -> PackedInt32Array:
		var out := PackedInt32Array()
		var which := abilities.keys()
		which.sort()
		for a in which:
			out.append(int(a))
			out.append(int(abilities[a]))
		return out

	# Queues LevelUp on `world` for `actor` with the picks so far. Returns the
	# command id, or -1 (nothing was queued).
	func send(world, actor: int, fill_automatic: bool) -> int:
		return world.level_up(
			actor, class_row(), skill_pairs(), PackedInt32Array(feats_in_send_order()),
			PackedInt32Array(powers), ability_pairs(), fill_automatic
		)


# A CotoroidWorld (untyped so that smoke/screens_smoke.gd can pass a stand-in).
var world

const PAGE_NAMES := {
	"class": "Class", "ability": "Ability", "skills": "Skills", "feats": "Feats",
	"powers": "Powers", "summary": "Summary",
}

var _open := false
var _actor := -1
var _draft: Draft
var _page := ""
var _root: Control
# The whole screen: smoke tests and the scene find the wizard's controls under it.
var _body: Control
var _steps: HBoxContainer
var _stage: VBoxContainer
var _message_label: Label
var _list_scroll: ScrollContainer
# The character's 3D model, kept between rebuilds; icon textures by file path.
var _model_pane: Control
var _model: Control
var _icons := {}
var _message := ""
var _message_error := false
var _waiting := false
var _command := -1
var _taken_count := 0
# New classes are listed only on request: the core accepts a new class at any
# level, but whether the original's level-up screen ever offers one is open
# (the Jedi classes come with the story).
var _show_new_classes: bool = "--level-up-new-classes" in OS.get_cmdline_user_args()
# The detail pane under the list: the highlighted row's key ("feat:12"), the keys of the page's rows
# in order, and the pane's labels (rebuilt with the page).
var _help_key := ""
var _help_keys: Array = []
var _help_title: Label
var _help_body: Label
var _help_extra: Label


# A closed screen keeps its model pane out of the tree, so freeing the screen would not free it.
func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and is_instance_valid(_model_pane) and _model_pane.get_parent() == null:
		_model_pane.free()


func setup(w) -> void:
	world = w
	name = "LevelUpScreen"
	# Above the sheet and the log, under the pause menu.
	layer = 12
	var made: Dictionary = UI.workspace("Level up", close)
	_root = made["root"]
	_body = _root
	_root.visible = false
	add_child(_root)
	var cancel: Button = made["close_button"]
	cancel.text = "Cancel"
	cancel.name = "Cancel"
	_steps = HBoxContainer.new()
	_steps.name = "Steps"
	UI.gap(_steps, 0.4)
	made["top"].add_child(_steps)
	UI.key_hints(made["hints"], [[&"ui_updown", "Move"], [&"ui_accept", "Select"], [KEYMAP.CLOSE_PANEL, "Cancel"]])
	_message_label = made["message"]
	_stage = made["body"]
	_build_model_pane()


func is_open() -> bool:
	return _open


func page() -> String:
	return _page


func actor() -> int:
	return _actor


func message() -> String:
	return _message


func taken_count() -> int:
	return _taken_count


func draft() -> Draft:
	return _draft


# Opens the wizard for `who` (a packed handle from party_members). False when it
# cannot open: it is open already, there is no world, a conversation is going, or
# the core says no level is waiting for that character (message() has the words).
func open(who: int) -> bool:
	if _open or world == null:
		return false
	if world.dialogue_active():
		_message = "Not during a conversation."
		return false
	var options: Dictionary = world.level_up_options(who)
	if not options.get("ok", false):
		_message = options.get("text", "No level is waiting.")
		return false
	_open = true
	_actor = who
	_waiting = false
	world.input_release_all()
	world.set_inventory_open(true)
	PAD_HUB.hold(self, true)
	_model.set_active(true)
	_root.visible = true
	_start(options, "")
	return true


func close() -> void:
	if not _open:
		return
	_open = false
	_waiting = false
	world.set_inventory_open(false)
	PAD_HUB.hold(self, false)
	_model.set_active(false)
	_root.visible = false
	var who := _actor
	_actor = -1
	closed.emit(who)


func _start(options: Dictionary, note: String) -> void:
	_draft = Draft.new(options)
	_message = note
	_message_error = false
	_page = ""
	_show(_pages()[0])


# The steps this level has, in order.
func _pages() -> Array:
	var pages: Array = []
	var options: Dictionary = _draft.options
	var cls: Dictionary = _draft.cls()
	var held := 0
	for c in options["classes"]:
		if int(c["held_levels"]) > 0:
			held += 1
	if held > 1 or (options["classes"].size() > held and _show_new_classes):
		pages.append("class")
	if int(options["ability_points"]) > 0:
		pages.append("ability")
	if int(cls["skill_points"]) > 0 and not cls["skills"].is_empty():
		pages.append("skills")
	if int(cls["feat_picks"][0]) + int(cls["feat_picks"][1]) > 0 and not cls["feats"].is_empty():
		pages.append("feats")
	if int(cls["power_picks"]) > 0 and not cls["powers"].is_empty():
		pages.append("powers")
	pages.append("summary")
	return pages


# Rebuilds the screen on `page_name`: the step indicator, the page on the left, what the level
# gives and what is picked so far on the right, then Back / Auto-fill / Next (or Confirm).
func _show(page_name: String) -> void:
	var keep := UI.focused_name(_root) if page_name == _page else ""
	if page_name != _page:
		_help_key = ""
	_page = page_name
	_help_keys = []
	_help_title = null
	_help_body = null
	_help_extra = null
	if _model_pane.get_parent() != null:
		_model_pane.get_parent().remove_child(_model_pane)
	UI.clear(_steps)
	UI.clear(_stage)
	_list_scroll = null
	_build_steps()
	var panes := HBoxContainer.new()
	panes.size_flags_vertical = Control.SIZE_EXPAND_FILL
	UI.gap(panes, 1.0)
	_stage.add_child(panes)
	var left: Array = UI.card()
	var left_card: Control = left[0]
	left_card.name = "Page"
	left_card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	left_card.size_flags_stretch_ratio = 1.5
	panes.add_child(left_card)
	var column: VBoxContainer = left[1]
	match page_name:
		"class":
			_page_class(column)
		"ability":
			_page_ability(column)
		"skills":
			_page_skills(column)
		"feats":
			_page_feats(column)
		"powers":
			_page_powers(column)
		_:
			_page_summary(column)
	if not _help_keys.is_empty():
		_build_help(column)
	panes.add_child(_level_card())
	_stage.add_child(_nav())
	_message_label.text = _message
	_message_label.add_theme_color_override("font_color", UI.ERROR if _message_error else UI.OK)
	_restore_focus.call_deferred(keep)


# Where the player is in the level: a chip per step, the current one chosen.
func _build_steps() -> void:
	var pages := _pages()
	var at := pages.find(_page)
	for i in pages.size():
		var chip := PanelContainer.new()
		var current: bool = i == at
		if current:
			UI.frame(chip, UI.CHOSEN_FILL, UI.GOLD, 1.0, 0.3, 0.35)
		else:
			UI.frame(chip, UI.DEEP, Color(UI.LINE, 0.6), 1.0, 0.3, 0.35)
		var colour := UI.GOLD if current else (UI.TEXT if i < at else UI.DIM)
		chip.add_child(UI.text("%d  %s" % [i + 1, PAGE_NAMES[pages[i]]], "small", colour))
		_steps.add_child(chip)


# Back on the left, Auto-fill and the step's main action on the right.
func _nav() -> HBoxContainer:
	var pages := _pages()
	var at := pages.find(_page)
	var bar := HBoxContainer.new()
	bar.name = "Footer"
	UI.gap(bar, 0.5)
	var back := UI.button("Back", _on_back, _waiting or at <= 0)
	back.name = "Back"
	UI.min_size(back, 7.0)
	back.alignment = HORIZONTAL_ALIGNMENT_CENTER
	bar.add_child(back)
	var space := Control.new()
	space.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	bar.add_child(space)
	var auto := UI.button("Auto-fill the rest", _on_auto, _waiting)
	auto.name = "AutoFill"
	auto.alignment = HORIZONTAL_ALIGNMENT_CENTER
	bar.add_child(auto)
	if _page == "summary":
		var confirm := UI.primary("Confirm", _on_confirm, _waiting or _draft.unspent_reason() != "")
		confirm.name = "Confirm"
		UI.min_size(confirm, 8.0)
		bar.add_child(confirm)
	else:
		var next := UI.primary("Next", _on_next, _waiting)
		next.name = "Next"
		UI.min_size(next, 8.0)
		bar.add_child(next)
	return bar


# Focus goes back to the control that had it (or its pair, a + that has just run out); on a new
# step it goes to the first live control of the page, else to the step's main action.
func _restore_focus(keep: String) -> void:
	var target: Control = null
	if keep != "":
		target = _root.find_child(keep, true, false) as Control
		if target is BaseButton and (target as BaseButton).disabled:
			var pair := keep.replace("Plus", "Minus") if keep.contains("Plus") else keep.replace("Minus", "Plus")
			target = _root.find_child(pair, true, false) as Control
	if target == null or (target is BaseButton and (target as BaseButton).disabled):
		target = null
		if _list_scroll != null:
			for c in _list_scroll.find_children("*", "BaseButton", true, false):
				if not (c as BaseButton).disabled:
					target = c
					break
	if target == null:
		target = _root.find_child("Confirm" if _page == "summary" else "Next", true, false) as Control
	UI.focus(target)


# ---- the cards: layout only ----

# The head of a page card: its title and help on the left, the count that matters on the right.
func _page_head(column: VBoxContainer, title: String, help: String, counter := "", caption := "", colour := UI.TEXT) -> void:
	var head := HBoxContainer.new()
	UI.gap(head, 1.0)
	var words := VBoxContainer.new()
	UI.gap(words, 0.15)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.add_child(UI.text(title, "name", UI.GOLD, true))
	if help != "":
		words.add_child(UI.text(help, "small", UI.DIM, true))
	head.add_child(words)
	if counter != "":
		var count := UI.stat(counter, caption, colour)
		count.name = "Counter"
		head.add_child(count)
	column.add_child(head)
	column.add_child(UI.rule())


# A scrolling list under a page head; rows go into the returned box.
func _page_list(column: VBoxContainer) -> VBoxContainer:
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.name = "List"
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(scroll)
	_list_scroll = scroll
	var content := VBoxContainer.new()
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(content, 0.25)
	scroll.add_child(content)
	return content


# A small "-" or "+" button of a row.
func _step_button(content_text: String, button_name: String, on_press: Callable, disabled: bool) -> Button:
	var b := UI.button(content_text, on_press, disabled)
	b.name = button_name
	b.alignment = HORIZONTAL_ALIGNMENT_CENTER
	UI.min_size(b, 2.6, 2.0)
	return b


# What this level gives and what has been picked so far: the running sheet of the wizard.
func _level_card() -> Control:
	var o: Dictionary = _draft.options
	var c: Dictionary = _draft.cls()
	var card: Array = UI.card()
	var panel: Control = card[0]
	panel.name = "ThisLevel"
	panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	panel.size_flags_stretch_ratio = 1.0
	var split := HBoxContainer.new()
	UI.gap(split, 1.0)
	split.size_flags_vertical = Control.SIZE_EXPAND_FILL
	card[1].add_child(split)
	var column := VBoxContainer.new()
	UI.gap(column, 0.5)
	column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	# Scrolls when the window is short for the unit (720p at a large Interface scale).
	var column_scroll := ScrollContainer.new()
	column_scroll.follow_focus = true
	column_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column_scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	column_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	column_scroll.add_child(column)
	split.add_child(column_scroll)
	UI.rejoin(split, _model_pane)
	_show_model()
	column.add_child(UI.text("Level %d" % o["new_level"], "name"))
	column.add_child(UI.text("Now level %d. %s, class level %d." % [o["level"], c["class"]["text"], c["class_level"]], "small", UI.DIM, true))
	column.add_child(UI.rule())
	column.add_child(UI.section("This level gives"))
	var gains := HBoxContainer.new()
	UI.gap(gains, 1.0)
	for g in [["+%d" % c["hit_points"], "Hit points"], ["+%d" % c["force_points"], "Force points"], [UI.signed(int(c["attack_bonus"])), "Attack"]]:
		var st := UI.stat(g[0], g[1], UI.OK)
		st.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		gains.add_child(st)
	column.add_child(gains)
	var saves := HBoxContainer.new()
	UI.gap(saves, 1.0)
	for i in 3:
		var st := UI.stat(UI.signed(int(c["saves"][i])), SAVE_NAMES[i])
		st.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		saves.add_child(st)
	column.add_child(saves)
	column.add_child(UI.rule())
	column.add_child(UI.section("Your picks"))
	var pages := _pages()
	if pages.has("ability"):
		var left := _draft.ability_points_left()
		column.add_child(_pick_line("Ability points left", str(left), left))
	if pages.has("skills"):
		var left := _draft.points_left()
		column.add_child(_pick_line("Skill points left", "%d of %d" % [left, c["skill_points"]], left))
	if pages.has("feats"):
		var total := int(c["feat_picks"][0]) + int(c["feat_picks"][1])
		column.add_child(_pick_line("Feats chosen", "%d of %d" % [_draft.feats.size(), total], total - _draft.feats.size()))
	if pages.has("powers"):
		var total := int(c["power_picks"])
		column.add_child(_pick_line("Powers chosen", "%d of %d" % [_draft.powers.size(), total], total - _draft.powers.size()))
	if pages == ["summary"]:
		column.add_child(UI.empty("Nothing to choose at this level."))
	var granted := PackedStringArray()
	for g in c["granted_feats"]:
		granted.append(g["text"])
	if not granted.is_empty():
		column.add_child(UI.rule())
		column.add_child(UI.section("Granted by the class"))
		for g in granted:
			column.add_child(UI.text(g, "body", Color(0, 0, 0, 0), true))
	return panel


# One "label ... value" line; the value is gold while something is left to spend.
func _pick_line(label_text: String, value: String, left: int) -> HBoxContainer:
	var row := HBoxContainer.new()
	var name_label := UI.text(label_text, "body")
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(name_label)
	row.add_child(UI.text(value, "body", UI.GOLD if left > 0 else UI.TEXT))
	return row


# ---- the detail pane: what the highlighted row is ----

# Registers a row of the page under `key` and makes `top` and every control inside it that takes the
# mouse, or the keyboard, move the detail pane to it.
func _follow(top: Control, key: String) -> void:
	_help_keys.append(key)
	var targets: Array = [top]
	targets.append_array(top.find_children("*", "Control", true, false))
	for c in targets:
		var ctrl: Control = c
		if ctrl.mouse_filter != Control.MOUSE_FILTER_IGNORE:
			ctrl.mouse_entered.connect(_set_help.bind(key))
		if ctrl.focus_mode != Control.FOCUS_NONE:
			ctrl.focus_entered.connect(_set_help.bind(key))


# The pane under the list: the row's name, its description in a fixed-height scrolling area, and
# a few lines of facts. It starts on the first row, or on the row that was highlighted before a rebuild.
func _build_help(column: VBoxContainer) -> void:
	column.add_child(UI.rule())
	_help_title = UI.text("", "name", UI.GOLD)
	_help_title.name = "HelpTitle"
	_help_title.clip_text = true
	_help_title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	column.add_child(_help_title)
	var scroll := ScrollContainer.new()
	scroll.follow_focus = true
	scroll.name = "HelpScroll"
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	UI.min_size(scroll, 0.0, 8.5)
	var words := VBoxContainer.new()
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UI.gap(words, 0.3)
	scroll.add_child(words)
	_help_body = UI.text("", "body", UI.TEXT, true)
	_help_body.name = "HelpBody"
	_help_body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.add_child(_help_body)
	_help_extra = UI.text("", "small", UI.DIM, true)
	_help_extra.name = "HelpExtra"
	_help_extra.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	words.add_child(_help_extra)
	column.add_child(scroll)
	if not _help_keys.has(_help_key):
		_help_key = _help_keys[0]
	_refresh_help()


func _set_help(key: String) -> void:
	if key == _help_key:
		return
	_help_key = key
	_refresh_help()


func _refresh_help() -> void:
	if _help_title == null or not is_instance_valid(_help_title):
		return
	var content := _help_content(_help_key)
	_help_title.text = String(content.get("title", ""))
	_help_body.text = String(content.get("body", ""))
	_help_extra.text = "\n".join(PackedStringArray(content.get("lines", [])))


# The highlighted row's key, title and body, for the smoke test.
func help_key() -> String:
	return _help_key


func help_title() -> String:
	return _help_title.text if _help_title != null else ""


func help_body() -> String:
	return _help_body.text if _help_body != null else ""


func help_extra() -> String:
	return _help_extra.text if _help_extra != null else ""


# Content text for a panel: trimmed, with runs of blank lines collapsed.
static func _tidy(text: String) -> String:
	var out: Array = []
	for line in text.strip_edges().split("\n"):
		var l := String(line).strip_edges()
		if l != "":
			out.append(l)
	return "\n".join(out)


# `world.<method>(row)` as tidy text; empty when the world has no such call or no text.
func _described(method: String, row: int) -> String:
	if world == null or not world.has_method(method):
		return ""
	return _tidy(String(world.call(method, row)))


func _help_content(key: String) -> Dictionary:
	var parts := key.split(":")
	if parts.size() != 2:
		return {}
	var row := int(parts[1])
	var lines: Array = []
	match parts[0]:
		"class":
			var c: Dictionary = _draft.options["classes"][row]
			lines.append("Class level %d after this level, %d held." % [int(c["class_level"]), int(c["held_levels"])])
			return {"title": c["class"]["text"], "body": _described("class_description", int(c["class"]["row"])), "lines": lines}
		"ability":
			return _ability_help(row)
		"skill":
			var e := _draft.skill_entry(row)
			if e.is_empty():
				return {}
			var key_ability := _key_ability(row)
			if key_ability >= 0:
				lines.append("Key ability: %s." % ABILITY_NAMES[key_ability])
			var add := _draft.added(row)
			lines.append("Ranks: %d%s of %d. Costs %d per rank." % [e["ranks"], (" +%d" % add) if add > 0 else "", e["max_rank"], e["cost"]])
			return {"title": e["skill"]["text"], "body": _described("skill_description", row), "lines": lines}
		"feat":
			var e := _draft.feat_entry(row)
			if e.is_empty():
				return {}
			if world.has_method("feat_requires"):
				var needs: PackedStringArray = world.feat_requires(row)
				if not needs.is_empty():
					lines.append("Requires: %s." % ", ".join(needs))
			if world.has_method("feat_successor"):
				var next := String(world.feat_successor(row))
				if next != "":
					lines.append("Next in its chain: %s." % next)
			if e["bonus"] and not e["regular"]:
				lines.append("Takes a bonus pick only.")
			var why: String = _draft.needs_text(e)
			if why != "":
				lines.append("Not yet: %s." % why)
			return {"title": e["feat"]["text"], "body": _described("feat_description", row), "lines": lines}
		"power":
			var title := ""
			for p in _draft.cls()["powers"]:
				if int(p["row"]) == row:
					title = p["text"]
			if world.has_method("power_cost"):
				var cost := int(world.power_cost(row))
				if cost >= 0:
					lines.append("Force points: %d." % cost)
			return {"title": title, "body": _described("power_description", row), "lines": lines}
	return {}


func _key_ability(skill_row: int) -> int:
	if world != null and world.has_method("skill_key_ability"):
		return int(world.skill_key_ability(skill_row))
	return -1


# The D20 modifier of a score: (score - 10) / 2, rounded down.
static func _modifier(score: int) -> int:
	return floori((score - 10) / 2.0)


func _ability_help(a: int) -> Dictionary:
	var base: PackedInt32Array = _draft.options["abilities"]
	var now := int(base[a]) + int(_draft.abilities.get(a, 0))
	var lines: Array = []
	lines.append("Score %d, modifier %s." % [now, UI.signed(_modifier(now))])
	var spent := int(_draft.abilities.get(a, 0))
	if spent > 0:
		lines.append(_change_line("This level's point", int(base[a]), now, a))
	if _draft.ability_points_left() > 0:
		lines.append(_change_line("Another point", now, now + 1, a))
	var used: Array = []
	for e in _draft.cls()["skills"]:
		if _key_ability(int(e["skill"]["row"])) == a:
			used.append(e["skill"]["text"])
	if world.has_method("skill_key_ability"):
		lines.append("Used by: %s." % (", ".join(used) if not used.is_empty() else "no skill"))
	return {"title": ABILITY_NAMES[a], "body": ABILITY_EFFECTS[a], "lines": lines}


# What moving a score from `from` to `to` does: the D20 modifier moves on even scores only, so an
# odd step says which score pays off.
func _change_line(what: String, from: int, to: int, a: int) -> String:
	var gain := _modifier(to) - _modifier(from)
	if gain == 0:
		return "%s: score %d, no change yet. Score %d raises the modifier to %s." % [
			what, to, to + 1, UI.signed(_modifier(to + 1))
		]
	return "%s: score %d, modifier %s: %s." % [what, to, UI.signed(_modifier(to)), _gain_words(a, gain)]


# The gains of `gain` modifier points in ability `a`, in the words of the core's rules.
func _gain_words(a: int, gain: int) -> String:
	var n := "+%d" % gain
	match a:
		0:
			return "%s melee attack, %s melee damage" % [n, n]
		1:
			return "%s ranged attack, %s Defense (armour may cap it), %s Reflex, %s initiative" % [n, n, n, n]
		2:
			return "+%d hit points, %s Fortitude" % [gain * _levels_after(), n]
		3:
			return "more skill points from the next level, %s to Repair healing" % n
		4:
			return "%s Will, %s to your Force power DCs, %s to Treat Injury healing, %s Force point per Jedi level" % [n, n, n, n]
		_:
			return "%s Force point per Jedi level" % n


# The character's levels once this one is taken: a Constitution point counts for every one.
func _levels_after() -> int:
	var held := 0
	for c in _draft.options["classes"]:
		held += int(c["held_levels"])
	return held + 1


# The feats the character has already, at the top of the feats list.
func _known_feats(content: VBoxContainer) -> void:
	if world == null or not world.has_method("character_sheet"):
		return
	var sheet: Dictionary = world.character_sheet(_actor)
	var names: Array = []
	for f in sheet.get("feats", []):
		names.append(String(f["text"]))
	if names.is_empty():
		return
	var box := VBoxContainer.new()
	box.name = "KnownFeats"
	UI.gap(box, 0.15)
	box.add_child(UI.section("Feats you already have"))
	box.add_child(UI.text(", ".join(names), "small", UI.DIM, true))
	content.add_child(box)


# ---- pages: layout only ----

func _page_class(column: VBoxContainer) -> void:
	_page_head(column, "Class", "Take this level in which class?")
	var content := _page_list(column)
	var classes: Array = _draft.options["classes"]
	for i in classes.size():
		var c: Dictionary = classes[i]
		if int(c["held_levels"]) == 0 and not _show_new_classes and i != _draft.class_index:
			continue
		var line := "%s   class level %d, held %d" % [c["class"]["text"], c["class_level"], c["held_levels"]]
		var b := UI.tab(line, _on_class.bind(i), i == _draft.class_index)
		b.name = "Class%d" % i
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
		b.clip_text = true
		b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var line_box := HBoxContainer.new()
		UI.gap(line_box, 0.5)
		line_box.add_child(UI.well(_icon("class", int(c["class"]["row"]))))
		line_box.add_child(b)
		_follow(line_box, "class:%d" % i)
		content.add_child(line_box)


func _page_ability(column: VBoxContainer) -> void:
	var left := _draft.ability_points_left()
	_page_head(column, "Ability point", "Raise one ability. It stays raised.", str(left), "Points left", UI.GOLD if left > 0 else UI.TEXT)
	var content := _page_list(column)
	var base: PackedInt32Array = _draft.options["abilities"]
	for a in 6:
		var add := int(_draft.abilities.get(a, 0))
		var panel := UI.row_frame(add > 0)
		var row := HBoxContainer.new()
		UI.gap(row, 0.5)
		panel.add_child(row)
		var name_label := UI.text(ABILITY_NAMES[a], "body")
		name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(name_label)
		var value := UI.text("%d%s" % [base[a], (" +%d" % add) if add > 0 else ""], "value", UI.GOLD if add > 0 else UI.TEXT)
		value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		UI.min_size(value, 5.0)
		row.add_child(value)
		row.add_child(_step_button("-", "AbilityMinus%d" % a, _on_ability.bind(a, -1), add <= 0))
		row.add_child(_step_button("+", "AbilityPlus%d" % a, _on_ability.bind(a, 1), left <= 0))
		_follow(panel, "ability:%d" % a)
		content.add_child(panel)


func _page_skills(column: VBoxContainer) -> void:
	var cls: Dictionary = _draft.cls()
	var left := _draft.points_left()
	_page_head(column, "Skills", "Class skills cost less and go higher than cross-class skills.", str(left), "Points left of %d" % cls["skill_points"], UI.GOLD if left > 0 else UI.TEXT)
	var content := _page_list(column)
	for group in [[true, "Class skills"], [false, "Cross-class skills"]]:
		var shown := false
		for e in cls["skills"]:
			if bool(e["class_skill"]) != group[0]:
				continue
			if not shown:
				shown = true
				content.add_child(UI.section(group[1]))
			content.add_child(_skill_row(e))
	var reset := UI.button("Reset skills", _on_reset_skills, _draft.skills.is_empty())
	reset.name = "ResetSkills"
	reset.alignment = HORIZONTAL_ALIGNMENT_CENTER
	reset.size_flags_horizontal = Control.SIZE_SHRINK_END
	column.add_child(reset)


func _skill_row(e: Dictionary) -> PanelContainer:
	var row_id: int = e["skill"]["row"]
	var add := _draft.added(row_id)
	var panel := UI.row_frame(add > 0)
	var row := HBoxContainer.new()
	UI.gap(row, 0.5)
	panel.add_child(row)
	row.add_child(UI.well(_icon("skill", row_id)))
	var words := VBoxContainer.new()
	UI.gap(words, 0.0)
	words.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var title := UI.text(e["skill"]["text"], "body")
	title.clip_text = true
	title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	words.add_child(title)
	words.add_child(UI.text("costs %d per rank" % e["cost"], "small"))
	row.add_child(words)
	var ranks := UI.text("%d%s / %d" % [e["ranks"], (" +%d" % add) if add > 0 else "", e["max_rank"]], "body", UI.GOLD if add > 0 else UI.TEXT)
	ranks.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	UI.min_size(ranks, 5.0)
	row.add_child(ranks)
	row.add_child(_step_button("-", "SkillMinus%d" % row_id, _on_skill.bind(row_id, -1), add <= 0))
	row.add_child(_step_button("+", "SkillPlus%d" % row_id, _on_skill.bind(row_id, 1), not _draft.can_add_rank(row_id)))
	_follow(panel, "skill:%d" % row_id)
	return panel


func _page_feats(column: VBoxContainer) -> void:
	var cls: Dictionary = _draft.cls()
	var picks: Array = cls["feat_picks"]
	var total := int(picks[0]) + int(picks[1])
	var left := total - _draft.feats.size()
	_page_head(column, "Feats", "%d regular and %d bonus picks. A feat that only a bonus pick takes says so." % [picks[0], picks[1]],
			"%d / %d" % [_draft.feats.size(), total], "Chosen", UI.GOLD if left > 0 else UI.TEXT)
	var content := _page_list(column)
	_known_feats(content)
	for e in cls["feats"]:
		var row_id: int = e["feat"]["row"]
		var chosen: bool = _draft.feats.has(row_id)
		var label: String = e["feat"]["text"]
		if e["bonus"] and not e["regular"]:
			label += "  (bonus feat)"
		var greyed: bool = not e["regular"] and not e["bonus"]
		if greyed:
			var why: String = _draft.needs_text(e)
			label += "  (%s)" % why if why != "" else "  (not yet)"
		var box := CheckBox.new()
		box.text = label
		# A long name shortens with an ellipsis (the full name is the tooltip), so the list never sets the width.
		box.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		box.clip_text = true
		box.tooltip_text = box.text
		box.button_pressed = chosen
		box.disabled = greyed or ((not chosen) and (not _draft.can_pick_feat(row_id)))
		box.name = "Feat%d" % row_id
		box.toggled.connect(_on_feat.bind(row_id))
		var panel := UI.row_frame(chosen)
		var line_box := HBoxContainer.new()
		UI.gap(line_box, 0.5)
		line_box.add_child(UI.well(_icon("feat", row_id)))
		box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line_box.add_child(box)
		panel.add_child(line_box)
		_follow(panel, "feat:%d" % row_id)
		content.add_child(panel)


func _page_powers(column: VBoxContainer) -> void:
	var cls: Dictionary = _draft.cls()
	var total := int(cls["power_picks"])
	var left := total - _draft.powers.size()
	_page_head(column, "Force powers", "Choose the powers this level teaches.",
			"%d / %d" % [_draft.powers.size(), total], "Chosen", UI.GOLD if left > 0 else UI.TEXT)
	var content := _page_list(column)
	for p in cls["powers"]:
		var row_id: int = p["row"]
		var chosen: bool = _draft.powers.has(row_id)
		var box := CheckBox.new()
		box.text = p["text"]
		box.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		box.clip_text = true
		box.tooltip_text = box.text
		box.button_pressed = chosen
		box.disabled = (not chosen) and (not _draft.can_pick_power(row_id))
		box.name = "Power%d" % row_id
		box.toggled.connect(_on_power.bind(row_id))
		var panel := UI.row_frame(chosen)
		var line_box := HBoxContainer.new()
		UI.gap(line_box, 0.5)
		line_box.add_child(UI.well(_icon("power", row_id)))
		box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		line_box.add_child(box)
		panel.add_child(line_box)
		_follow(panel, "power:%d" % row_id)
		content.add_child(panel)


func _page_summary(column: VBoxContainer) -> void:
	var o: Dictionary = _draft.options
	var c: Dictionary = _draft.cls()
	_page_head(column, "Summary", "Confirm sends exactly these picks. Auto-fill the rest also lets the automatic policy spend what is left.")
	var content := _page_list(column)
	var unspent: String = _draft.unspent_reason()
	if unspent != "":
		var warn := UI.text(unspent, "body", UI.GOLD, true)
		warn.name = "UnspentNote"
		content.add_child(warn)
	_summary_section(content, "Class", ["%s, class level %d" % [c["class"]["text"], c["class_level"]]])
	if int(o["ability_points"]) > 0:
		var parts: Array = []
		for a in _draft.abilities:
			parts.append("%s +%d" % [ABILITY_NAMES[int(a)], _draft.abilities[a]])
		_summary_section(content, "Ability point", parts, "Points left: %d" % _draft.ability_points_left())
	var skill_parts: Array = []
	for row in _draft.skills:
		skill_parts.append("%s +%d" % [_draft.skill_entry(int(row))["skill"]["text"], _draft.skills[row]])
	_summary_section(content, "Skills", skill_parts, "Points left: %d" % _draft.points_left())
	var feat_parts: Array = []
	for row in _draft.feats:
		feat_parts.append(_draft.feat_entry(int(row))["feat"]["text"])
	_summary_section(content, "Feats", feat_parts)
	var power_parts: Array = []
	for p in c["powers"]:
		if _draft.powers.has(int(p["row"])):
			power_parts.append(p["text"])
	_summary_section(content, "Powers", power_parts)
	var granted: Array = []
	for g in c["granted_feats"]:
		granted.append(g["text"])
	if not granted.is_empty():
		_summary_section(content, "Granted", granted)


# A section of the summary: a heading and one row per pick, or "None".
func _summary_section(content: VBoxContainer, title: String, lines: Array, note := "") -> void:
	var head := HBoxContainer.new()
	var heading := UI.section(title)
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	head.add_child(heading)
	if note != "":
		head.add_child(UI.text(note, "small"))
	content.add_child(head)
	if lines.is_empty():
		content.add_child(UI.empty("None"))
	for line in lines:
		var panel := UI.row_frame(false)
		panel.add_child(UI.text(String(line), "body", UI.TEXT, true))
		content.add_child(panel)


# ---- the buttons: bookkeeping and commands only ----

func _on_class(index: int) -> void:
	_draft.set_class(index)
	_message = ""
	_show("class")


func _on_ability(a: int, step: int) -> void:
	if step > 0:
		_draft.add_ability(a)
	else:
		_draft.remove_ability(a)
	_show("ability")


func _on_skill(row: int, step: int) -> void:
	if step > 0:
		_draft.add_rank(row)
	else:
		_draft.remove_rank(row)
	_show("skills")


func _on_reset_skills() -> void:
	_draft.skills.clear()
	_show("skills")


func _on_feat(_on: bool, row: int) -> void:
	_draft.toggle_feat(row)
	_show("feats")


func _on_power(_on: bool, row: int) -> void:
	_draft.toggle_power(row)
	_show("powers")


func _on_back() -> void:
	var pages := _pages()
	var at := pages.find(_page)
	if at > 0:
		_message = ""
		_show(pages[at - 1])


func _on_next() -> void:
	var pages := _pages()
	var at := pages.find(_page)
	if at >= 0 and at < pages.size() - 1:
		_message = ""
		_show(pages[at + 1])


func _on_confirm() -> void:
	var unspent: String = _draft.unspent_reason()
	if unspent != "":
		_message = unspent
		_message_error = true
		_show(_page)
		return
	_send(false)


func _on_auto() -> void:
	_send(true)


func _send(fill_automatic: bool) -> void:
	if _waiting:
		return
	_command = _draft.send(world, _actor, fill_automatic)
	if _command < 0:
		_message = "The picks could not be sent."
		_message_error = true
		_show(_page)
		return
	_waiting = true
	_message = "Sending..."
	_message_error = false
	_show(_page)


func _process(_delta: float) -> void:
	if not _open or not _waiting:
		return
	var result: Dictionary = world.level_up_result(_command)
	var state: String = result.get("state", "pending")
	if state == "pending":
		return
	_waiting = false
	if state == "accepted":
		_on_taken()
		return
	# Refused: nothing was applied; the screen stays as it was, with the core's words.
	_message = result.get("text", "The level was refused.")
	if _message == "":
		_message = "The level was refused (%s)." % result.get("reason", state)
	_message_error = true
	_show(_page)


func _on_taken() -> void:
	_taken_count += 1
	level_taken.emit(_actor)
	# Another level may be waiting for the same character: start over for it.
	var reached := int(_draft.options["new_level"])
	var next: Dictionary = world.level_up_options(_actor)
	if next.get("ok", false):
		_start(next, "Level %d reached. Another level is waiting." % reached)
	else:
		close()


# Keys come through `_unhandled_key_input` (the key handler of old, which tests call), the pad through `_unhandled_input`.
func _unhandled_key_input(event: InputEvent) -> void:
	_handle_unhandled(event)


func _unhandled_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		_handle_unhandled(event)


func _handle_unhandled(event: InputEvent) -> void:
	if not _open:
		return
	if PAD_HUB.cancel(event) or (event is InputEventKey and event.pressed and not event.echo and KEYMAP.matches(event, KEYMAP.CLOSE_PANEL)):
		close()
		get_viewport().set_input_as_handled()


# ---- the model and the icons ----

# The character's model in a framed pane, as the inventory shows it; empty when the scene gives
# no model builder.
func _build_model_pane() -> void:
	_model_pane = Control.new()
	_model_pane.name = "ModelPane"
	_model_pane.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_model_pane.size_flags_stretch_ratio = 0.7
	UI.min_size(_model_pane, 7.0)
	var frame := Panel.new()
	UI.frame(frame, Color(UI.DEEP, 0.5), Color(UI.LINE, 0.7), 1.2, 1.1, 0.0)
	frame.set_anchors_preset(Control.PRESET_FULL_RECT)
	frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_model_pane.add_child(frame)
	_model = MODEL_VIEW.new()
	_model.set_anchors_preset(Control.PRESET_FULL_RECT)
	_model_pane.add_child(_model)


func _show_model() -> void:
	var host := get_parent()
	var entity := -1
	if world.has_method("party_members"):
		for m in world.party_members():
			if m["actor"] == _actor:
				entity = int(m["entity"])
	var key := "%d/%d" % [entity, int(_draft.options["level"])]
	_model.set_subject(key, func() -> Node3D:
		if host == null or entity < 0 or not host.has_method("build_preview_body"):
			return null
		return host.build_preview_body(entity))


# The texture of the icon file `world.<kind>_icon(row)` names; null when there is none.
func _icon(kind: String, row: int) -> Texture2D:
	return UI.row_icon(world, kind, row, _icons, true)
