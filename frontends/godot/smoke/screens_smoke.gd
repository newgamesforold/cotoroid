# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the level-up wizard, the character sheet and the journal
# against a stand-in world: no module, no content, no game files.
# The three scripts take any object with the calls of CotoroidWorld they use, so
# this checks their own logic (the pick bookkeeping, the steps, the commands they
# send, a refusal that applies nothing, Esc and the keys, the clock hold, the
# mark) without a core. `smoke/module_screens.tscn` runs the real thing.
# One `screens_smoke: name=value` line per observation; the test reads them.
#   godot --headless --path frontends/godot res://smoke/screens_smoke.tscn
extends Node

const LEVEL_UP_SCREEN := preload("res://scripts/level_up_screen.gd")
const UI := preload("res://scripts/ui_kit.gd")
const CHARACTER_SHEET := preload("res://scripts/character_sheet.gd")
const JOURNAL_PANEL := preload("res://scripts/journal_panel.gd")
const KEYMAP := preload("res://scripts/keymap.gd")

const PLAYER := 11
const MEMBER := 22


# The calls the screens make of CotoroidWorld, recorded.
class FakeWorld:
	extends RefCounted
	var talking := false
	var holds: Array = []
	var releases := 0
	var log_serial := 0
	var calls: Array = []
	var next_id := 100
	# What level_up_result answers for every command.
	var result := {"state": "accepted", "reason": "", "text": ""}
	# Whether the character still has a level pending after a taken one.
	var more_levels := false
	var taken := 0
	var members: Array = []
	var sheets := {}
	var options := {}
	var journal: Array = []

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return talking

	func input_release_all() -> void:
		releases += 1

	func set_inventory_open(on: bool) -> void:
		holds.append(on)

	func message_log_serial() -> int:
		return log_serial

	func party_members() -> Array:
		return members

	func character_sheet(actor: int) -> Dictionary:
		return sheets.get(actor, {})

	func level_up_options(actor: int) -> Dictionary:
		if taken > 0 and not more_levels:
			return {"ok": false, "refusal": "no_pending_level", "text": "No level is waiting for this character."}
		return options.get(actor, {"ok": false, "refusal": "no_pending_level", "text": "No level is waiting for this character."})

	func level_up(actor, klass, skills, feats, powers, abilities, fill) -> int:
		next_id += 1
		calls.append({
			"id": next_id, "actor": actor, "class": klass, "skills": skills, "feats": feats,
			"powers": powers, "abilities": abilities, "fill": fill,
		})
		return next_id

	func level_up_result(_id: int) -> Dictionary:
		if result["state"] == "accepted":
			taken += 1
		return result

	func journal_text() -> Array:
		return journal

	# Help for choosing: invented words keyed by row (no game text).
	func feat_description(row: int) -> String:
		return "Invented description of feat %d.\n\nSecond paragraph." % row

	func skill_description(row: int) -> String:
		return "Invented description of skill %d." % row

	func power_description(row: int) -> String:
		return "Invented description of power %d." % row

	func class_description(row: int) -> String:
		return "Invented description of class %d." % row

	func power_cost(row: int) -> int:
		return row - 19

	func skill_key_ability(row: int) -> int:
		return 3 if row == 0 else 1

	func feat_requires(row: int) -> PackedStringArray:
		return PackedStringArray(["Feat R1"]) if row == 11 else PackedStringArray()

	func feat_successor(row: int) -> String:
		return "Feat Either" if row == 10 else ""


func _say(name: String, value: Variant) -> void:
	print("screens_smoke: %s=%s" % [name, value])


func _key(code: Key) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	return ev


func _frames(n: int) -> void:
	for i in n:
		await get_tree().process_frame


func _row(row: int, text: String) -> Dictionary:
	return {"row": row, "label": text.to_lower(), "name_ref": -1, "name": text, "text": text}


func _skill(row: int, text: String, class_skill: bool, ranks: int, cost: int, max_rank: int) -> Dictionary:
	return {"skill": _row(row, text), "class_skill": class_skill, "ranks": ranks, "cost": cost, "max_rank": max_rank}


func _feat(row: int, text: String, regular: bool, bonus: bool) -> Dictionary:
	return {"feat": _row(row, text), "regular": regular, "bonus": bonus}


# Two classes. The first: 4 skill points (one class skill at cost 1 up to 5 ranks,
# one cross-class skill at cost 2 with one rank of room), feat picks 1 regular and
# 1 bonus (two that only a regular pick takes, one that either takes, one that only
# a bonus pick takes), one power pick of two. The second class has nothing to pick.
func _options() -> Dictionary:
	return {
		"ok": true, "refusal": "", "text": "", "actor": PLAYER, "level": 3, "new_level": 4,
		"ability_points": 1, "abilities": PackedInt32Array([10, 12, 14, 8, 10, 10]),
		"classes": [
			{
				"class": _row(1, "Class A"), "held_levels": 3, "class_level": 4,
				"hit_points": 9, "force_points": 2, "attack_bonus": 1, "saves": PackedInt32Array([1, 0, 1]),
				"skill_points": 4,
				"skills": [_skill(0, "Skill A", true, 0, 1, 5), _skill(1, "Skill B", false, 1, 2, 2)],
				"granted_feats": [_row(9, "Granted one")],
				"feat_picks": PackedInt32Array([1, 1]),
				"feats": [
					_feat(10, "Feat R1", true, false), _feat(11, "Feat Either", true, true),
					_feat(12, "Feat Bonus", false, true), _feat(13, "Feat R2", true, false),
					# Listed but greyed: strength 14 is short.
					{"feat": _row(14, "Feat Grey"), "regular": false, "bonus": false,
						"needs": {"kind": "ability", "ability": 0, "minimum": 14}},
				],
				"power_picks": 1, "powers": [_row(20, "Power One"), _row(21, "Power Two")],
			},
			{
				"class": _row(2, "Class B"), "held_levels": 0, "class_level": 1,
				"hit_points": 6, "force_points": 4, "attack_bonus": 0, "saves": PackedInt32Array([0, 0, 0]),
				"skill_points": 2, "skills": [], "granted_feats": [],
				"feat_picks": PackedInt32Array([0, 0]), "feats": [], "power_picks": 0, "powers": [],
			},
		],
	}


func _sheet(actor: int, level: int, pending: int, text_name: String) -> Dictionary:
	var abilities: Array = []
	for i in 6:
		abilities.append({"base": 10 + i, "effective": 11 + i, "modifier": i - 1})
	return {
		"ok": true, "actor": actor, "name": text_name,
		"classes": [{"class": _row(1, "Class A"), "level": level}],
		"level": level, "experience": 3000, "next_level_experience": 6000, "pending_level": pending,
		"abilities": abilities, "hit_points": 12, "max_hit_points": 20, "force_points": 3, "max_force_points": 8,
		"defence": 14, "base_attack_bonus": 2, "melee_attack_bonus": 3, "ranged_attack_bonus": 1,
		"saves": PackedInt32Array([1, 2, 3]),
		"skills": [{"skill": _row(0, "Skill A"), "ranks": 2, "value": 5}],
		"feats": [_row(10, "Feat R1"), _row(11, "Feat Either")],
		"powers": [{"spell": _row(20, "Power One"), "cost": 5}],
		"alignment": 70,
	}


func _members(player_pending: int, member_pending: int) -> Array:
	return [
		{"actor": PLAYER, "entity": 0, "tag": "", "leader": true, "player": true, "alive": true, "pending_level": player_pending},
		{"actor": MEMBER, "entity": 1, "tag": "member_tag", "leader": false, "player": false, "alive": true, "pending_level": member_pending},
	]


func _buttons(node: Node) -> Array:
	return node.find_children("*", "Button", true, false)


func _button(node: Node, text_start: String) -> Button:
	for b in _buttons(node):
		if b.text.begins_with(text_start):
			return b
	return null


func _row_names(node: Node) -> Array:
	var names := []
	for b in node.find_children("*", "Button", true, false):
		names.append(b.text)
	return names


# The big number over `caption` (a kit stat: a value label over an upper-case caption label).
func _stat(node: Node, caption: String) -> String:
	for box in node.find_children("*", "VBoxContainer", true, false):
		var kids := box.get_children()
		if kids.size() >= 2 and kids[0] is Label and kids[1] is Label and (kids[1] as Label).text == caption.to_upper():
			return (kids[0] as Label).text
	return ""


func _labels_text(node: Node) -> String:
	var parts := PackedStringArray()
	for l in node.find_children("*", "Label", true, false):
		parts.append(l.text)
	return "\n".join(parts)


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	_draft()
	await _wizard()
	await _sheet_screen()
	await _journal()
	get_tree().quit(0)


# ---- the pick bookkeeping, without a scene ----

func _draft() -> void:
	var d := LEVEL_UP_SCREEN.Draft.new(_options())
	# Skills: the cross-class skill has room for one rank only (cap), and its cost 2
	# fits the four points; the class skill takes the rest.
	_say("draft_cap", "%s then %s left=%d" % [d.add_rank(1), d.add_rank(1), d.points_left()])
	_say("draft_points", "%s %s then %s left=%d" % [d.add_rank(0), d.add_rank(0), d.add_rank(0), d.points_left()])
	_say("draft_remove", "%s left=%d added=%d" % [d.remove_rank(0), d.points_left(), d.added(0)])
	d.skills.clear()
	_say("draft_no_such_skill", "%s" % d.can_add_rank(99))
	# Ability point: one to spend.
	_say("draft_ability", "%s then %s left=%d" % [d.add_ability(2), d.add_ability(3), d.ability_points_left()])
	_say("draft_ability_bad", "%s" % d.add_ability(9))
	_say("draft_ability_remove", "%s left=%d" % [d.remove_ability(2), d.ability_points_left()])
	# Feats: picks 1 regular + 1 bonus.
	_say("draft_feat_regular_only", "%s then %s" % [d.toggle_feat(10), d.toggle_feat(13)])
	_say("draft_feat_either_fits", "%s" % d.toggle_feat(11))
	_say("draft_feat_over", "%s" % d.can_pick_feat(12))
	d.feats.clear()
	_say("draft_feat_bonus_then_either", "%s %s" % [d.toggle_feat(12), d.toggle_feat(11)])
	_say("draft_feat_order", "%s" % [d.feats_in_send_order()])
	# The either-feat picked first, then a regular-only one: sent first so that the
	# core spends the regular pick on it and the either-feat takes the bonus pick.
	d.feats.clear()
	d.toggle_feat(11)
	d.toggle_feat(10)
	_say("draft_feat_send_order", "%s" % [d.feats_in_send_order()])
	_say("draft_feat_unknown", "%s" % d.can_pick_feat(99))
	# Powers: one pick.
	_say("draft_power", "%s then %s" % [d.toggle_power(20), d.toggle_power(21)])
	_say("draft_power_swap", "%s %s" % [d.toggle_power(20), d.toggle_power(21)])
	# A class change drops the picks.
	d.add_rank(0)
	d.set_class(1)
	_say("draft_class_resets", "%s skills=%d feats=%d powers=%d class=%d" % [d.class_row() == 2, d.skills.size(), d.feats.size(), d.powers.size(), d.class_row()])
	d.set_class(0)
	# What is sent.
	d.add_rank(1)
	d.add_rank(0)
	d.add_rank(0)
	d.add_ability(4)
	d.feats.clear()
	d.powers.clear()
	d.toggle_feat(10)
	d.toggle_power(21)
	var fake := FakeWorld.new()
	var id := d.send(fake, PLAYER, false)
	var call: Dictionary = fake.calls[0]
	_say("draft_send", "id=%s class=%d skills=%s feats=%s powers=%s abilities=%s fill=%s actor_ok=%s" % [
		id == call["id"], call["class"], call["skills"], call["feats"], call["powers"], call["abilities"], call["fill"], call["actor"] == PLAYER
	])


# ---- the wizard ----

func _wizard() -> void:
	var fake := FakeWorld.new()
	fake.options[PLAYER] = _options()
	var screen := LEVEL_UP_SCREEN.new()
	screen.setup(fake)
	add_child(screen)
	# New classes are listed only on request; the class page is walked with them on.
	_say("wiz_new_classes_hidden_by_default", "%s" % (not screen._show_new_classes))
	screen._show_new_classes = true
	var closed := []
	var taken := []
	screen.closed.connect(func(who): closed.append(who))
	screen.level_taken.connect(func(who): taken.append(who))
	await _frames(2)
	_say("wiz_closed_at_start", not screen.is_open())
	# No level waiting for that character: it does not open and says why.
	var refused_open: bool = screen.open(MEMBER)
	_say("wiz_open_refused", "%s holds=%s msg=%s" % [refused_open, fake.holds, screen.message()])
	fake.talking = true
	_say("wiz_not_in_conversation", "%s" % screen.open(PLAYER))
	fake.talking = false
	_say("wiz_opens", "%s holds=%s releases=%d page=%s" % [screen.open(PLAYER), fake.holds, fake.releases, screen.page()])
	_say("wiz_open_twice", "%s" % screen.open(PLAYER))
	_say("wiz_pages", "%s" % [screen._pages()])
	# Class page: choose the second class, which has less to choose.
	(screen._body.find_child("Class1", true, false) as Button).emit_signal("pressed")
	_say("wiz_class_two_pages", "%s" % [screen._pages()])
	(screen._body.find_child("Class0", true, false) as Button).emit_signal("pressed")
	# Walk Next to the ability page and spend the point.
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_page_ability", screen.page())
	# The detail pane: the first row at first, hover and focus move it.
	_say("wiz_help_ability_first", "key=%s title=%s" % [screen.help_key(), screen.help_title()])
	(screen._body.find_child("AbilityPlus3", true, false) as Button).emit_signal("mouse_entered")
	_say("wiz_help_ability_hover", "key=%s title=%s extra=%s" % [screen.help_key(), screen.help_title(), screen.help_extra().replace("\n", " | ")])
	_say("wiz_help_ability_gain", screen._change_line("Another point", 15, 16, 0))
	(screen._body.find_child("AbilityPlus2", true, false) as Button).emit_signal("pressed")
	_say("wiz_ability_spent", "left=%d plus_disabled=%s" % [screen.draft().ability_points_left(), (screen._body.find_child("AbilityPlus3", true, false) as Button).disabled])
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_page_skills", screen.page())
	# Skills: the + of the cross-class skill, twice; the second is disabled by the cap.
	(screen._body.find_child("SkillPlus1", true, false) as Button).emit_signal("pressed")
	_say("wiz_skill_cap_button", "disabled=%s" % (screen._body.find_child("SkillPlus1", true, false) as Button).disabled)
	(screen._body.find_child("SkillPlus0", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("SkillPlus0", true, false) as Button).emit_signal("pressed")
	_say("wiz_skill_points", "left=%d plus_a_disabled=%s" % [screen.draft().points_left(), (screen._body.find_child("SkillPlus0", true, false) as Button).disabled])
	(screen._body.find_child("ResetSkills", true, false) as Button).emit_signal("pressed")
	_say("wiz_skill_reset", "added=%d left=%d" % [screen.draft().skills.size(), screen.draft().points_left()])
	(screen._body.find_child("SkillPlus0", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_page_feats", screen.page())
	_say("wiz_help_feats_first", "key=%s title=%s body=%s" % [screen.help_key(), screen.help_title(), screen.help_body().replace("\n", " / ")])
	(screen._body.find_child("Feat11", true, false) as CheckBox).emit_signal("mouse_entered")
	_say("wiz_help_feats_hover", "key=%s title=%s extra=%s" % [screen.help_key(), screen.help_title(), screen.help_extra().replace("\n", " | ")])
	(screen._body.find_child("Feat12", true, false) as CheckBox).emit_signal("focus_entered")
	_say("wiz_help_feats_focus", "key=%s title=%s extra=%s" % [screen.help_key(), screen.help_title(), screen.help_extra().replace("\n", " | ")])
	# A toggle rebuilds the page; the highlighted row stays.
	(screen._body.find_child("Feat12", true, false) as CheckBox).button_pressed = true
	_say("wiz_help_survives_toggle", "key=%s title=%s picked=%s" % [screen.help_key(), screen.help_title(), screen.draft().feats])
	(screen._body.find_child("Feat12", true, false) as CheckBox).button_pressed = false
	_say("wiz_help_feats_still", "key=%s feats=%s" % [screen.help_key(), screen.draft().feats])
	(screen._body.find_child("Feat10", true, false) as CheckBox).button_pressed = true
	var box13: CheckBox = screen._body.find_child("Feat13", true, false)
	_say("wiz_feat_second_regular_disabled", "%s" % box13.disabled)
	var box14: CheckBox = screen._body.find_child("Feat14", true, false)
	_say("wiz_feat_greyed", "disabled=%s text=%s" % [box14.disabled, box14.text])
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_page_powers", screen.page())
	_say("wiz_help_powers", "key=%s title=%s extra=%s" % [screen.help_key(), screen.help_title(), screen.help_extra()])
	(screen._body.find_child("Power21", true, false) as CheckBox).emit_signal("mouse_entered")
	_say("wiz_help_power_hover", "title=%s body=%s extra=%s" % [screen.help_title(), screen.help_body(), screen.help_extra()])
	(screen._body.find_child("Power21", true, false) as CheckBox).button_pressed = true
	_say("wiz_power_other_disabled", "%s" % (screen._body.find_child("Power20", true, false) as CheckBox).disabled)
	# Back and forth keeps the picks.
	(screen._body.find_child("Back", true, false) as Button).emit_signal("pressed")
	_say("wiz_back", "%s feats=%s" % [screen.page(), screen.draft().feats])
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_page_summary", screen.page())
	var summary := _labels_text(screen._body)
	_say("wiz_summary_lists_picks", "%s" % [summary.contains("Skill A +1") and summary.contains("Feat R1") and summary.contains("Power Two") and summary.contains("Granted one") and summary.contains("Strength") == false and summary.contains("Constitution +1")])
	# A bonus pick is left and a feat could take it: Confirm is off and says why; a
	# click sends nothing. Spending it turns Confirm on.
	var blocked: Button = screen._body.find_child("Confirm", true, false)
	_say("wiz_confirm_blocked", "disabled=%s note=%s sent=%d" % [
		blocked.disabled, (screen._body.find_child("UnspentNote", true, false) as Label).text, fake.calls.size()
	])
	(screen._body.find_child("Back", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Back", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Feat12", true, false) as CheckBox).button_pressed = true
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	_say("wiz_confirm_unblocked", "page=%s disabled=%s note=%s feats=%s" % [
		screen.page(), (screen._body.find_child("Confirm", true, false) as Button).disabled,
		screen._body.find_child("UnspentNote", true, false) != null, screen.draft().feats
	])
	# A refusal: shown in the core's words, nothing applied, the picks are still there.
	fake.result = {"state": "refused", "reason": "bad_skill", "text": "A skill pick is not allowed. (bad_skill)"}
	(screen._body.find_child("Confirm", true, false) as Button).emit_signal("pressed")
	var waiting_disabled: bool = (screen._body.find_child("Confirm", true, false) as Button).disabled
	await _frames(3)
	_say("wiz_confirm_sent", "calls=%d fill=%s class=%d" % [fake.calls.size(), fake.calls[0]["fill"], fake.calls[0]["class"]])
	_say("wiz_waits_with_buttons_off", "%s" % waiting_disabled)
	_say("wiz_refusal_shown", "open=%s page=%s msg=%s picks=%d/%d/%d taken=%d" % [
		screen.is_open(), screen.page(), (screen._body.find_child("Message", true, false) as Label).text,
		screen.draft().skills.size(), screen.draft().feats.size(), screen.draft().powers.size(), fake.taken
	])
	_say("wiz_refusal_nothing_closed", "%s" % [closed.is_empty() and taken.is_empty()])
	# Accepted, and another level is waiting for the same character: it starts over.
	fake.result = {"state": "accepted", "reason": "", "text": ""}
	fake.more_levels = true
	fake.options[PLAYER] = _options()
	(screen._body.find_child("Confirm", true, false) as Button).emit_signal("pressed")
	await _frames(3)
	_say("wiz_next_level", "open=%s page=%s taken=%s msg=%s picks=%d" % [
		screen.is_open(), screen.page(), taken, screen.message(), screen.draft().skills.size()
	])
	# Auto-fill at a step sends at once, with the picks so far and the flag; accepted
	# and nothing more pending: the wizard closes and says which character.
	fake.more_levels = false
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("Next", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("SkillPlus0", true, false) as Button).emit_signal("pressed")
	(screen._body.find_child("AutoFill", true, false) as Button).emit_signal("pressed")
	await _frames(3)
	var last: Dictionary = fake.calls[fake.calls.size() - 1]
	_say("wiz_auto_fill", "fill=%s skills=%s feats=%s powers=%s abilities=%s" % [last["fill"], last["skills"], last["feats"], last["powers"], last["abilities"]])
	_say("wiz_closes_after_the_last_level", "open=%s closed=%s taken=%s holds=%s" % [screen.is_open(), closed, taken, fake.holds])
	# Esc and Cancel send nothing.
	var before := fake.calls.size()
	fake.taken = 0
	fake.options[PLAYER] = _options()
	screen.open(PLAYER)
	screen._unhandled_key_input(_key(KEY_ESCAPE))
	_say("wiz_esc_closes", "open=%s calls_same=%s holds_end=%s" % [screen.is_open(), fake.calls.size() == before, fake.holds[fake.holds.size() - 1]])
	screen.open(PLAYER)
	(screen._body.find_child("Cancel", true, false) as Button).emit_signal("pressed")
	_say("wiz_cancel_closes", "open=%s calls_same=%s closed=%d" % [screen.is_open(), fake.calls.size() == before, closed.size()])
	# A single-class level with nothing to choose goes straight to the summary.
	var lone := _options()
	lone["ability_points"] = 0
	lone["classes"] = [lone["classes"][1]]
	fake.options[MEMBER] = lone
	screen._show_new_classes = false
	screen.open(MEMBER)
	_say("wiz_nothing_to_choose", "%s" % [screen._pages()])
	screen.close()
	screen.queue_free()


# ---- the sheet and the mark ----

func _sheet_screen() -> void:
	var fake := FakeWorld.new()
	fake.members = _members(0, 2)
	fake.sheets[PLAYER] = _sheet(PLAYER, 3, 0, "")
	fake.sheets[MEMBER] = _sheet(MEMBER, 2, 3, "Companion")
	var allowed := [true]
	var sheet := CHARACTER_SHEET.new()
	sheet.setup(fake, func(): return allowed[0])
	add_child(sheet)
	var asked := []
	sheet.level_up_requested.connect(func(who): asked.append(who))
	await _frames(2)
	_say("sheet_key_is_c", "%s" % (KEYMAP.label(KEYMAP.OPEN_CHARACTER) == "C"))
	_say("sheet_closed_at_start", "%s" % [not sheet.is_open()])
	# The mark: the member has a level pending, so after the poll it shows.
	await _frames(CHARACTER_SHEET.POLL_FRAMES + 3)
	_say("mark_shown", "visible=%s actor_ok=%s" % [sheet.mark_visible(), sheet.mark_actor() == MEMBER])
	allowed[0] = false
	await _frames(CHARACTER_SHEET.POLL_FRAMES + 3)
	_say("mark_hidden_while_busy", "%s" % [not sheet.mark_visible()])
	allowed[0] = true
	await _frames(CHARACTER_SHEET.POLL_FRAMES + 3)
	# Pressing the mark opens the sheet on that member.
	sheet._mark.emit_signal("pressed")
	_say("mark_opens_member", "open=%s actor_ok=%s holds=%s releases=%d mark_hidden=%s" % [
		sheet.is_open(), sheet.actor() == MEMBER, fake.holds, fake.releases, not sheet.mark_visible()
	])
	var text := _labels_text(sheet._body)
	_say("sheet_numbers", "%s" % [_stat(sheet._body, "Vitality") == "12 / 20" and _stat(sheet._body, "Force") == "3 / 8" and _stat(sheet._body, "Defence") == "14"
		and text.contains("Experience 3000 of 6000") and text.contains("Level up available: level 3 is waiting")])
	_say("sheet_names", "%s" % [text.contains("Companion") and text.contains("Class A 2")])
	_say("sheet_skill_feat_power", "%s" % [text.contains("Skill A") and text.contains("Feat R1") and text.contains("Feat Either")
		and text.contains("Power One") and text.contains("Cost 5")])
	_say("sheet_alignment_and_saves", "%s" % [text.contains("Alignment 70") and _stat(sheet._body, "Fortitude") == "+1" and _stat(sheet._body, "Will") == "+3"])
	var selector := sheet._body.find_child("Members", true, false)
	var members := _buttons(selector)
	# The chosen member's tab is the one that is on (it was the disabled one before the tabs).
	_say("sheet_selector", "buttons=%d texts=%s disabled=%s" % [members.size(), [members[0].text, members[1].text], [members[0].button_pressed, members[1].button_pressed]])
	# The leader's sheet: the Level up button is off; the member's: on.
	members[0].emit_signal("pressed")
	var lu: Button = sheet._body.find_child("LevelUp", true, false)
	_say("sheet_leader_no_level_up", "actor_ok=%s disabled=%s" % [sheet.actor() == PLAYER, lu.disabled])
	(_buttons(sheet._body.find_child("Members", true, false))[1] as Button).emit_signal("pressed")
	lu = sheet._body.find_child("LevelUp", true, false)
	_say("sheet_member_level_up", "actor_ok=%s disabled=%s text=%s" % [sheet.actor() == MEMBER, lu.disabled, lu.text])
	# The button closes the sheet, releases the hold and asks for the wizard.
	lu.emit_signal("pressed")
	_say("sheet_asks_for_the_wizard", "open=%s asked=%s holds=%s" % [sheet.is_open(), asked, fake.holds])
	# Key and Esc close it; a conversation keeps it shut.
	_say("sheet_reopens", "%s" % sheet.open())
	sheet._unhandled_key_input(_key(KEY_C))
	_say("sheet_key_closes", "%s" % [not sheet.is_open()])
	sheet.open(PLAYER)
	sheet._unhandled_key_input(_key(KEY_ESCAPE))
	_say("sheet_esc_closes", "%s" % [not sheet.is_open()])
	fake.talking = true
	_say("sheet_not_in_conversation", "%s" % sheet.open())
	fake.talking = false
	# The numbers refresh when the core's log moves (a level taken while it is up).
	sheet.open(PLAYER)
	fake.sheets[PLAYER] = _sheet(PLAYER, 4, 0, "")
	fake.log_serial += 1
	await _frames(3)
	_say("sheet_refreshes", "%s" % _labels_text(sheet._body).contains("Level 4"))
	sheet.close()
	_say("sheet_hold_balance", "opens=%d closes=%d" % [fake.holds.count(true), fake.holds.count(false)])
	# A new interface scale while the sheet is closed reaches the model pane it keeps out of the tree.
	UI.set_player_scale(150)
	sheet.open(MEMBER)
	await _frames(2)
	var hint: Label = null
	for l: Label in sheet._model_pane.find_children("*", "Label", true, false):
		hint = l
	var fresh := UI.text("x", "small")
	_say("sheet_pane_follows_scale", hint.get_theme_font_size("font_size") == fresh.get_theme_font_size("font_size"))
	fresh.free()
	sheet.close()
	UI.set_player_scale(100)
	sheet.queue_free()
	# A character without a sheet.
	var bare := FakeWorld.new()
	bare.members = _members(0, 0)
	var empty := CHARACTER_SHEET.new()
	empty.setup(bare)
	add_child(empty)
	empty.open(MEMBER)
	_say("sheet_without_a_sheet", _labels_text(empty._body).contains("no sheet"))
	empty.close()
	empty.queue_free()


# ---- the journal ----

func _entry(tag: String, name: String, text: String, priority: int, ends: bool) -> Dictionary:
	return {"tag": tag, "state": 1, "priority": priority, "name_ref": -1, "name": name, "text_ref": -1, "text": text, "ends_quest": ends}


func _journal() -> void:
	var entries := [
		_entry("z_done", "Finished Z", "ended text", 0, true),
		_entry("b_going", "Going B", "b text", 5, false),
		_entry("a_going", "Going A", "a text", 5, false),
		_entry("c_urgent", "Going C", "c text", 1, false),
		_entry("u_unlisted", "", "", -1, false),
		_entry("a_done", "Finished A", "done a", 3, true),
	]
	var tags := []
	for e in JOURNAL_PANEL.ordered(entries):
		tags.append(e["tag"])
	_say("journal_order", "%s" % [tags])
	var fake := FakeWorld.new()
	fake.journal = entries
	var panel := JOURNAL_PANEL.new()
	panel.setup(fake)
	add_child(panel)
	await _frames(2)
	_say("journal_key_is_j", "%s" % (KEYMAP.label(KEYMAP.OPEN_JOURNAL) == "J"))
	_say("journal_opens", "%s holds=%s releases=%d" % [panel.open(), fake.holds, fake.releases])
	var rows := _row_names(panel._list)
	panel.select("a_going")
	var a_text := _labels_text(panel._card)
	panel.select("u_unlisted")
	var unlisted_text := _labels_text(panel._card)
	_say("journal_text", "%s" % [rows.has("Going A") and rows.has("Finished Z") and rows.has("u_unlisted")
		and a_text.contains("Going A") and a_text.contains("a text")
		and unlisted_text.contains("u_unlisted") and unlisted_text.contains("(no text for this entry)")])
	_say("journal_heading_order", "%s" % [rows])
	panel._unhandled_key_input(_key(KEY_J))
	_say("journal_key_closes", "%s holds=%s" % [not panel.is_open(), fake.holds])
	panel.open()
	panel._unhandled_key_input(_key(KEY_ESCAPE))
	_say("journal_esc_closes", "%s" % [not panel.is_open()])
	fake.talking = true
	_say("journal_not_in_conversation", "%s" % panel.open())
	fake.talking = false
	panel.open()
	fake.journal = [_entry("only_one", "Only one", "text", 0, false)]
	fake.log_serial += 1
	await _frames(3)
	_say("journal_refreshes", "%s" % [_row_names(panel._list) == ["Only one"]])
	panel.close()
	fake.journal = []
	panel.open()
	_say("journal_empty", "%s" % _labels_text(panel._list).contains("No quests yet"))
	panel.close()
	panel.queue_free()
