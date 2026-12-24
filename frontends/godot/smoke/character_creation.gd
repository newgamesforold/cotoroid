# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the character creator scene (scenes/character_creation.tscn) inside the
# title scene, against a stand-in world (smoke/creation_fake_world.gd): no install, no game
# files. New Game opens the creator on the female scout's class; Esc goes back to the title;
# "Start as" (Enter) puts a launch request whose player equals the default build plus a
# name; a custom build (an ability, a skill, the feat, a typed name) reaches the request; an
# illegal build disables Play with the reason; state survives randomising, walking every
# section, going back to step 1 and forward again; Tab, Shift+Tab and R; the preview's framing
# follows the section; a build code pasted in the editor round-trips and a bad one is refused.
# One `character_creation: name=value` line per check; CHARACTER_CREATION_OK when all passed.
#   godot --headless --path frontends/godot res://smoke/character_creation.tscn -- --settings=<file>
extends Node

const TITLE := preload("res://scripts/title.gd")
const LAUNCH := preload("res://scripts/launch.gd")
const SETTINGS := preload("res://scripts/settings.gd")
const FAKE := preload("res://smoke/creation_fake_world.gd")
const LOGIC := preload("res://scripts/creation_logic.gd")
const CODES := preload("res://scripts/creation_codes.gd")
# The creator's seed, pinned so every run randomises the same build. With a random seed 2 to 3 runs in
# a hundred had Randomise land the abilities on the default class's recommended scores, which the
# draft keeps as "not custom", so the class change below rightly moved them to the new class's.
const SEED := 7

var _failed := 0


func _ready() -> void:
	SETTINGS.parse_args(OS.get_cmdline_user_args())
	_run.call_deferred()


func _check(name: String, ok: bool, detail: Variant = "") -> void:
	print("character_creation: %s=%s" % [name, "pass" if ok else "FAIL %s" % str(detail)])
	if not ok:
		_failed += 1


func _same(a: Variant, b: Variant) -> bool:
	return JSON.stringify(a, "", true) == JSON.stringify(b, "", true)


func _pad(button: int) -> InputEventJoypadButton:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button
	ev.pressed = true
	return ev


func _key(code: Key, shift := false) -> InputEventKey:
	var ev := InputEventKey.new()
	ev.keycode = code
	ev.pressed = true
	ev.shift_pressed = shift
	return ev


func _frames(n := 3) -> void:
	for i in n:
		await get_tree().process_frame


func _title() -> Node:
	var title := TITLE.new()
	title.use_cmdline = false
	title.change_scene = false
	title.assume_usable = true
	title.new_game_override = "syn_mod"
	title.world_override = FAKE.new()
	title.creation_seed_override = SEED
	title.profile = "k1-patched"
	title.fade_in = 0.05
	add_child(title)
	return title


func _armed(node: Node) -> void:
	for i in 600:
		if node.is_armed():
			return
		await get_tree().process_frame


func _open(title: Node) -> Node:
	await _armed(title)
	title.activate("new")
	var c: Node = title.creator
	if c != null:
		await _armed(c)
		await _frames()
	return c


func _free(node: Node) -> void:
	node.queue_free()
	await _frames(2)


func _run() -> void:
	SETTINGS.load_file()
	LAUNCH.take_request()
	await _opens_and_esc()
	await _start_as()
	await _custom_build()
	await _illegal()
	await _state_survives()
	await _keys_and_framing()
	await _codes()
	if _failed == 0:
		print("CHARACTER_CREATION_OK")
	get_tree().quit(0 if _failed == 0 else 1)


func _opens_and_esc() -> void:
	var title := _title()
	await _armed(title)
	_check("creation_available", title.creation_available())
	var c := await _open(title)
	_check("new_game_opens_creator", c != null and c.step() == 1, c)
	if c == null:
		await _free(title)
		return
	_check("no_request_yet", not LAUNCH.has_request())
	_check("menu_hidden", not title._ui.visible)
	_check("focus_female_scout", c.focused_class_row() == FAKE.DEFAULT_CLASS and c.logic.gender() == LOGIC.FEMALE,
			[c.focused_class_row(), c.logic.gender()])
	_check("start_label", c.start_text() == "Start as Ranger", c.start_text())
	_check("step1_cards", c._cards.size() == 3)
	var card_stats := (c._cards[1] as Control).get_node("Stats") as Label
	var ranger: Dictionary = c._classes[1]
	_check("card_numbers_per_level", card_stats.text == "Vitality 8 per level  ·  %d starting feats\nSkill points %d to start, then %d per level" % [
		int(ranger["granted_feats"]), int(ranger["skill_points"]), int(ranger["skill_points_per_level"])], card_stats.text)
	_check("one_feat_singular", c.class_numbers_text({"hit_die": 6, "granted_feats": 1, "skill_points": 4, "skill_points_per_level": 1}).contains("1 starting feat\n"))
	_check("backdrop_opaque_over_title", is_equal_approx(float((c.stage._backdrop.material as ShaderMaterial).get_shader_parameter("alpha")), 1.0))
	_check("figure_rings_smaller", is_equal_approx(c.stage.figure(0).floor_size(), c.stage.FIGURE_FLOOR) and c.stage.FIGURE_FLOOR < c.stage.preview().floor_size(),
		[c.stage.figure(0).floor_size(), c.stage.preview().floor_size()])
	# Left / Right move the class; Esc goes back to the title.
	c._input(_key(KEY_LEFT))
	_check("left_moves_class", c.focused_class_row() == 0 and c.start_text() == "Start as Trooper", c.start_text())
	c._input(_key(KEY_RIGHT))
	c._unhandled_input(_key(KEY_ESCAPE))
	await _frames(30)
	_check("esc_back_to_title", title.creator == null and title._ui.visible and title.page() == "", title.creator)
	_check("esc_no_request", not LAUNCH.has_request())
	await _free(title)


func _start_as() -> void:
	var title := _title()
	var c := await _open(title)
	var draft: Dictionary = c.logic.core_draft()
	var expected: Dictionary = c.world.creation_args(draft)
	_check("default_draft_plus_name", draft["class"] == -1 and draft["abilities"].is_empty() and draft["skills"].is_empty()
			and draft["feats"].is_empty() and draft["portrait"] == -1 and draft["first"] != "", draft)
	var started: Array = []
	title.started.connect(func(kind): started.append(kind))
	c._unhandled_input(_key(KEY_ENTER))
	var req := LAUNCH.take_request()
	_check("start_as_request", req.get("kind", "") == "new" and req.get("module", "") == "syn_mod" and started == ["new"], req)
	var player: Dictionary = req.get("player", {})
	_check("start_as_player_is_default_plus_name", _same(player, expected), [player, expected])
	_check("start_as_player_fields", player.get("pc_class", ["x"]).is_empty() and player.get("pc_skill", ["x"]).is_empty()
			and player.get("pc_feat", ["x"]).is_empty() and player.get("pc_abilities", "x") == ""
			and player.get("pc_name", "") == "%s:%s" % [draft["first"], draft["last"]] and player.get("pc_creation", false) == true, player)
	await _free(title)


func _custom_build() -> void:
	var title := _title()
	var c := await _open(title)
	c.customise()
	await _frames()
	_check("customise_opens_editor", c.step() == 2 and c.section() == "appearance", [c.step(), c.section()])
	c.open_section("abilities")
	await _frames()
	var minus: Button = c._content.find_child("AbilityMinus0", true, false)
	var plus: Button = c._content.find_child("AbilityPlus2", true, false)
	_check("ability_buttons", minus != null and plus != null)
	if minus != null and plus != null:
		minus.pressed.emit()
		await _frames()
		plus = c._content.find_child("AbilityPlus2", true, false)
		plus.pressed.emit()
		await _frames()
	_check("ability_changed", c.logic.scores() == [11, 16, 13, 14, 14, 8], c.logic.scores())
	_check("rail_custom_mark", c._rail_items["abilities"].custom and c._status.text == "CUSTOM BUILD")
	c.open_section("skills")
	await _frames()
	var skill_minus: Button = c._content.find_child("SkillMinus0", true, false)
	if skill_minus != null:
		skill_minus.pressed.emit()
		await _frames()
	var skill_plus: Button = c._content.find_child("SkillPlus5", true, false)
	_check("skill_plus_disabled_without_points", skill_plus != null and skill_plus.disabled)
	c._content.find_child("SkillMinus2", true, false).pressed.emit()
	await _frames()
	c._content.find_child("SkillPlus5", true, false).pressed.emit()
	await _frames()
	_check("skill_changed", c.logic.skill_ranks(0) == 3 and c.logic.skill_ranks(5) == 1, [c.logic.skill_ranks(0), c.logic.skill_ranks(5)])
	c.open_section("feats")
	await _frames()
	var feat: Button = c._content.find_child("Feat13", true, false)
	var refused: Button = c._content.find_child("Feat14", true, false)
	if refused != null:
		refused.pressed.emit()
		await _frames()
	_check("refused_feat_not_taken", c.logic.chosen_feats() == [10] and c.note_text().contains("Needs"), [c.logic.chosen_feats(), c.note_text()])
	if feat != null:
		feat.pressed.emit()
		await _frames()
	_check("feat_changed", c.logic.chosen_feats() == [13], c.logic.chosen_feats())
	c.open_section("name")
	await _frames()
	var first: LineEdit = c._content.find_child("First", true, false)
	var last: LineEdit = c._content.find_child("Last", true, false)
	first.text = "Dala"
	first.text_changed.emit("Dala")
	last.text = "Ren"
	last.text_changed.emit("Ren")
	await _frames()
	_check("name_typed", c.logic.full_name() == "Dala Ren" and c.play_text() == "Play as Dala Ren", c.play_text())
	# A typed name starts with a capital in what is shown and what is committed.
	c.logic.set_name_parts("dala", "ren")
	_check("name_capitalised", c.logic.full_name() == "Dala ren" and c.logic.core_draft()["first"] == "Dala" and c.logic.core_draft()["last"] == "ren", c.logic.core_draft())
	c.logic.set_name_parts("Dala", "Ren")
	await _frames()
	_check("play_enabled", c.play_enabled(), c.play_reason())
	c.open_section("summary")
	await _frames()
	var edit: Button = c._content.find_child("Edit_skills", true, false)
	_check("summary_edit_links", edit != null)
	if edit != null:
		edit.pressed.emit()
		await _frames()
	_check("summary_edit_opens", c.section() == "skills", c.section())
	var expected: Dictionary = c.world.creation_args(c.logic.core_draft())
	c._play_btn.pressed.emit()
	var req := LAUNCH.take_request()
	var player: Dictionary = req.get("player", {})
	_check("custom_request", _same(player, expected), [player, expected])
	_check("custom_values", player.get("pc_abilities", "") == "11,16,13,14,14,8" and player.get("pc_feat", []) == PackedStringArray(["13"])
			and player.get("pc_name", "") == "Dala:Ren" and " ".join(player.get("pc_skill", PackedStringArray())).contains("5:1")
			and player.get("pc_creation", false) == true, player)
	await _free(title)


func _illegal() -> void:
	var title := _title()
	var c := await _open(title)
	c.customise()
	c.open_section("name")
	await _frames()
	var first: LineEdit = c._content.find_child("First", true, false)
	var last: LineEdit = c._content.find_child("Last", true, false)
	first.text = ""
	first.text_changed.emit("")
	last.text = ""
	last.text_changed.emit("")
	await _frames()
	_check("illegal_play_disabled", not c.play_enabled(), c.play_text())
	_check("illegal_reason_shown", c.play_reason().contains("name"), c.play_reason())
	_check("illegal_rail_dot", c._rail_items["name"].incomplete)
	c._play_btn.pressed.emit()
	_check("illegal_no_request", not LAUNCH.has_request())
	first.text = "Abcdefghijklmnopqrstuvwxyz"
	first.text_changed.emit(first.text)
	await _frames()
	_check("long_name_refused", not c.play_enabled() and c.play_reason().contains("18"), c.play_reason())
	await _free(title)


func _state_survives() -> void:
	var title := _title()
	var c := await _open(title)
	c.customise()
	await _frames()
	c.randomise("everything")
	await _frames()
	c.open_section("feats")
	await _frames()
	var before: Dictionary = c.logic.snapshot()
	for s in LOGIC.SECTIONS:
		c.open_section(s)
		await _frames()
	for i in 7:
		c._input(_key(KEY_TAB))
		await _frames(1)
	c._unhandled_input(_key(KEY_ESCAPE))
	await _frames()
	_check("esc_editor_to_step1", c.step() == 1 and title.creator == c)
	_check("step1_shows_play_as", c.start_text().begins_with("Play as") or not c.logic.any_custom(), c.start_text())
	c.customise()
	await _frames()
	_check("state_survives", _same(before, c.logic.snapshot()), [before, c.logic.snapshot()])
	_check("state_back_in_editor", c.step() == 2)
	# A class change on step 1 keeps portrait, name and abilities. Randomised abilities equal to
	# the recommended ones are not custom and follow the class, so the seed must give custom ones.
	_check("randomised_abilities_custom", c.logic.is_custom("abilities"), c.logic.scores())
	c.back()
	await _frames()
	var portrait: int = c.logic.portrait_row()
	var name: String = c.logic.full_name()
	var scores: Array = c.logic.scores()
	c._input(_key(KEY_LEFT))
	c.customise()
	await _frames()
	_check("class_change_keeps", c.logic.class_row() != FAKE.DEFAULT_CLASS and c.logic.portrait_row() == portrait
			and c.logic.full_name() == name and c.logic.scores() == scores,
			[c.logic.class_row(), [portrait, c.logic.portrait_row()], [name, c.logic.full_name()], [scores, c.logic.scores()]])
	_check("class_change_legal", c.logic.issues().is_empty(), c.logic.issues())
	await _free(title)


func _keys_and_framing() -> void:
	var title := _title()
	var c := await _open(title)
	c.customise()
	await _frames()
	var p: Control = c.stage.preview()
	_check("appearance_head_neutral", p.framing() == "head" and p.lighting_name() == "neutral", [p.framing(), p.lighting_name()])
	c._input(_key(KEY_TAB))
	await _frames()
	_check("tab_next", c.section() == "abilities" and p.framing() == "body" and p.lighting_name() == "stage", c.section())
	c._input(_key(KEY_TAB, true))
	await _frames()
	_check("shift_tab_back", c.section() == "appearance", c.section())
	c._input(_key(KEY_TAB, true))
	await _frames()
	_check("shift_tab_wraps", c.section() == "summary", c.section())
	# Portraits: focus picks, the preview's subject follows.
	c.open_section("appearance")
	await _frames()
	var tile: Button = c._content.find_child("Portrait202", true, false)
	tile.grab_focus()
	await _frames()
	_check("portrait_focus_picks", c.logic.portrait_row() == 202 and p.subject_key() == "202:1:1", [c.logic.portrait_row(), p.subject_key()])
	_check("portrait_in_place", c._content.find_child("Portrait202", true, false) == tile)
	_check("cache_fallback_line", c.stage._preview_fallback.visible and String((c.stage._preview_fallback.get_node("Line") as Label).text).contains("assets build"),
			c.stage._preview_fallback.visible)
	tile.mouse_entered.emit()
	_check("hover_does_not_pick", c.logic.portrait_row() == 202)
	# R puts the section back.
	c._unhandled_input(_key(KEY_R))
	await _frames()
	_check("r_recommended", c.logic.portrait_row() == 200 and not c.logic.is_custom("appearance"), c.logic.portrait_row())
	# Q / E turn the preview.
	var yaw: float = p._yaw
	c._unhandled_input(_key(KEY_Q))
	_check("q_turns", p._yaw > yaw)
	# The pad: RB / LB change section (beside Tab), X is Recommended (the R key).
	c._input(_pad(JOY_BUTTON_RIGHT_SHOULDER))
	await _frames()
	_check("pad_rb_next_section", c.section() == "abilities", c.section())
	c._input(_pad(JOY_BUTTON_LEFT_SHOULDER))
	await _frames()
	_check("pad_lb_previous_section", c.section() == "appearance", c.section())
	tile = c._content.find_child("Portrait202", true, false)
	tile.grab_focus()
	await _frames()
	_check("pad_portrait_picked", c.logic.portrait_row() == 202, c.logic.portrait_row())
	c._input(_pad(JOY_BUTTON_X))
	await _frames()
	_check("pad_x_recommended", c.logic.portrait_row() == 200 and not c.logic.is_custom("appearance"), c.logic.portrait_row())
	# Randomise with a lock.
	c.open_section("name")
	await _frames()
	c._lock_btn.button_pressed = true
	await _frames()
	var name: String = c.logic.full_name()
	c.randomise("look")
	await _frames()
	_check("lock_kept_name", c.logic.full_name() == name and c._rail_items["name"].locked)
	await _free(title)


func _codes() -> void:
	var title := _title()
	var c := await _open(title)
	c.customise()
	await _frames()
	_check("bad_code_refused", c.use_code("nonsense") != "")
	var illegal := {"class": 0, "gender": 1, "portrait": -1, "abilities": [18, 18, 18, 18, 18, 18], "skills": {}, "feats": [],
			"first": "A", "last": ""}
	var why: String = c.use_code(CODES.encode(illegal))
	_check("illegal_code_refused_with_reason", why.contains("refuses") and why.contains("30"), why)
	var good := {"class": 2, "gender": 0, "portrait": 101, "abilities": [], "skills": {}, "feats": [], "first": "Kael", "last": "Orlo"}
	_check("good_code_applied", c.use_code(CODES.encode(good)) == "" and c.logic.class_row() == 2 and c.logic.gender() == 0
			and c.logic.portrait_row() == 101 and c.logic.full_name() == "Kael Orlo")
	# The paste box: Esc closes it, a bad code shows why.
	c._open_dialog()
	c._dialog_edit.text = "KCC1-%%%"
	c._apply_code()
	_check("dialog_shows_reason", c._dialog.visible and c._dialog_msg.text != "", c._dialog_msg.text)
	c._input(_key(KEY_ESCAPE))
	_check("dialog_esc", not c._dialog.visible and c.step() == 2)
	await _free(title)
