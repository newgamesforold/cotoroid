# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the character creator's pure logic (scripts/creation_logic.gd) and build
# codes (scripts/creation_codes.gd) against a stand-in world (smoke/creation_fake_world.gd):
# no module, no content, no game files. Covers: the draft starts as the recommended build;
# custom flags and Recommended; Randomise respects locks and gives legal builds; state
# survives walking the sections; a class change keeps portrait, name and abilities and
# re-checks skills and feats; the Intelligence trim; build codes round-trip and bad codes are
# refused; presets; `creation_args` is what Play hands to LAUNCH.
# One `creation_smoke: name=value` line per check ("pass" or "FAIL ..."); the last line is
# CREATION_SMOKE_OK when every check passed.
#   godot --headless --path frontends/godot res://smoke/creation_smoke.tscn -- [--presets=<file>]
extends Node

const LOGIC := preload("res://scripts/creation_logic.gd")
const CODES := preload("res://scripts/creation_codes.gd")
const FAKE := preload("res://smoke/creation_fake_world.gd")
const LAUNCH := preload("res://scripts/launch.gd")

var _failed := 0
var _world: Node


func _ready() -> void:
	_world = FAKE.new()
	add_child(_world)
	_run.call_deferred()


func _check(name: String, ok: bool, detail: Variant = "") -> void:
	print("creation_smoke: %s=%s" % [name, "pass" if ok else "FAIL %s" % str(detail)])
	if not ok:
		_failed += 1


func _same(a: Variant, b: Variant) -> bool:
	return JSON.stringify(a, "", true) == JSON.stringify(b, "", true)


func _run() -> void:
	_defaults()
	_custom_and_recommended()
	_randomise()
	_state_survives()
	_class_change()
	_int_trim()
	_codes()
	_presets()
	_args()
	if _failed == 0:
		print("CREATION_SMOKE_OK")
	get_tree().quit(0 if _failed == 0 else 1)


func _defaults() -> void:
	var l := LOGIC.new(_world, 7)
	var d := l.core_draft()
	_check("default_draft", d["class"] == -1 and d["portrait"] == -1 and d["abilities"].is_empty()
			and d["skills"].is_empty() and d["feats"].is_empty() and d["gender"] == LOGIC.FEMALE, d)
	_check("default_name", d["first"] != "" and d["last"] != "", d)
	_check("default_class", l.class_row() == FAKE.DEFAULT_CLASS and l.default_class() == FAKE.DEFAULT_CLASS)
	_check("default_not_custom", not l.any_custom())
	_check("default_legal", l.issues().is_empty(), l.issues())
	var rec: Dictionary = l.view()["recommended"]
	var ranks := {}
	for e in l.skills():
		if int(e["ranks"]) > 0:
			ranks[int(e["row"])] = int(e["ranks"])
	_check("default_skills_recommended", _same(ranks, rec["skills"]), [ranks, rec["skills"]])
	_check("default_feat_recommended", _same(l.chosen_feats(), rec["feats"]) and l.chosen_feats() == [10], l.chosen_feats())
	_check("default_portrait_first", l.portrait_row() == 200 and l.subject_key() == "200:1:1", l.subject_key())
	_check("default_scores", l.scores() == [12, 16, 12, 14, 14, 8], l.scores())


func _custom_and_recommended() -> void:
	var l := LOGIC.new(_world, 7)
	var name := l.full_name()
	# Abilities: a point moved from Strength to Constitution.
	var lowered := l.lower_ability(0)
	var raised := l.raise_ability(2)
	_check("abilities_edit", lowered and raised and l.scores()[0] == 11 and l.scores()[2] == 13, l.scores())
	_check("abilities_custom", l.is_custom("abilities") and l.any_custom())
	_check("abilities_cannot_overspend", not l.raise_ability(1), l.point_buy())
	l.recommend("abilities")
	_check("abilities_recommended", not l.is_custom("abilities") and l.scores() == [12, 16, 12, 14, 14, 8])
	# Abilities back to the defaults by hand count as recommended again.
	l.lower_ability(0)
	l.raise_ability(0)
	_check("abilities_back_by_hand", not l.is_custom("abilities"), l.draft["abilities"])
	# Skills.
	var before := l.skill_ranks(0)
	_check("skill_remove", l.remove_rank(0) and l.skill_ranks(0) == before - 1)
	_check("skills_custom", l.is_custom("skills") and l.skill_points_left() == 1)
	_check("skill_add_back", l.add_rank(0) and not l.is_custom("skills"), l.draft["skills"])
	l.remove_rank(0)
	l.recommend("skills")
	_check("skills_recommended", not l.is_custom("skills") and l.skill_ranks(0) == before)
	# Remove every rank: an explicit "none" is not the recommended empty dictionary.
	for e in l.skills():
		while l.remove_rank(int(e["row"])):
			pass
	var total := 0
	for e in l.skills():
		total += int(e["ranks"])
	_check("skills_all_removed", total == 0 and l.is_custom("skills") and l.is_incomplete("skills"), l.draft["skills"])
	l.recommend("skills")
	# Feats.
	_check("feat_pick", l.pick_feat(13) and l.chosen_feats() == [13] and l.is_custom("feats"), l.chosen_feats())
	_check("feat_refused", not l.pick_feat(14) and l.chosen_feats() == [13])
	l.recommend("feats")
	_check("feat_recommended", l.chosen_feats() == [10] and not l.is_custom("feats"))
	# Name.
	l.set_name_parts("Zed", "")
	_check("name_custom", l.is_custom("name") and l.full_name() == "Zed")
	l.set_name_parts("", "")
	_check("name_empty_issue", l.is_incomplete("name") and not l.issues().is_empty(), l.issues())
	l.recommend("name")
	_check("name_recommended", not l.is_custom("name") and l.full_name() == name, l.full_name())
	l.roll_name_part("first")
	_check("name_roll_keeps_last", l.draft["last"] == name.get_slice(" ", 1))
	l.recommend("name")
	# Appearance.
	l.set_portrait(201)
	_check("portrait_custom", l.is_custom("appearance") and l.portrait_row() == 201 and l.subject_key() == "201:1:1")
	l.set_portrait(200)
	_check("portrait_first_is_recommended", not l.is_custom("appearance"))
	_check("custom_cleared", not l.any_custom())


func _randomise() -> void:
	var l := LOGIC.new(_world, 11)
	l.set_name_parts("Kept", "Name")
	l.lower_ability(0)
	l.raise_ability(2)
	var abilities := l.scores()
	l.set_locked("name", true)
	l.set_locked("abilities", true)
	l.randomise("everything")
	_check("locked_name_kept", l.full_name() == "Kept Name", l.full_name())
	_check("locked_abilities_kept", l.scores() == abilities, l.scores())
	_check("locked_random_legal", l.issues().is_empty(), l.issues())
	var illegal := 0
	var varied := {}
	for seed in 25:
		var r := LOGIC.new(_world, 1000 + seed)
		r.randomise("everything")
		var pb := r.point_buy()
		var ok := r.issues().is_empty() and int(pb["left"]) >= 0
		for s in r.scores():
			ok = ok and s >= 8 and s <= 18
		if not ok:
			illegal += 1
		varied[str(r.scores())] = true
	_check("random_always_legal", illegal == 0, illegal)
	_check("random_varies", varied.size() >= 5, varied.size())
	# Look only: abilities, skills and feats stay; the portrait and the name change for some seed.
	var look := LOGIC.new(_world, 3)
	look.pick_feat(13)
	var keep := look.core_draft()
	var changed := false
	for i in 6:
		look.randomise("look")
		var now := look.core_draft()
		_check("look_keeps_build_%d" % i, _same(now["abilities"], keep["abilities"]) and _same(now["skills"], keep["skills"])
				and _same(now["feats"], keep["feats"]), now)
		changed = changed or now["portrait"] != keep["portrait"] or now["first"] != keep["first"]
	_check("look_changes_look", changed)
	# Same seed, same random build.
	var a := LOGIC.new(_world, 42)
	var b := LOGIC.new(_world, 42)
	a.randomise("everything")
	b.randomise("everything")
	_check("random_seeded", _same(a.snapshot(), b.snapshot()))


func _state_survives() -> void:
	var l := LOGIC.new(_world, 5)
	l.randomise("everything")
	l.pick_feat(13 if l.feat_entry(13).get("refusal", "x") == "" else 10)
	var before := l.snapshot()
	# What the editor reads when it walks every section, and the step-1 class and gender
	# switches set to what they already are: nothing may change.
	for s in LOGIC.SECTIONS:
		l.is_custom(s)
		l.is_incomplete(s)
	l.view()
	l.class_entry(l.class_row())
	l.set_class(l.class_row())
	l.set_gender(l.gender())
	_check("state_survives_walk", _same(before, l.snapshot()), [before, l.snapshot()])
	# Gender away and back: the portrait and a recommended name come back.
	var g := LOGIC.new(_world, 5)
	g.set_portrait(202)
	var name := g.full_name()
	g.set_gender(LOGIC.MALE)
	_check("gender_switch_portrait", g.portrait_row() == 100 and g.gender() == LOGIC.MALE, g.portrait_row())
	g.set_gender(LOGIC.FEMALE)
	_check("gender_back_restores", g.portrait_row() == 202 and g.full_name() == name, [g.portrait_row(), g.full_name()])


func _class_change() -> void:
	var l := LOGIC.new(_world, 9)
	l.set_portrait(202)
	l.set_name_parts("Ona", "Vey")
	l.lower_ability(0)
	l.raise_ability(4)
	l.add_rank(5)    # a cross-class rank: makes the skills custom
	l.remove_rank(5)
	l.remove_rank(7)
	l.add_rank(5)
	l.pick_feat(13)
	var abilities := l.scores()
	l.take_notes()
	l.set_class(0)
	var notes := l.take_notes()
	_check("class_change_class", l.class_row() == 0 and l.draft["class"] == 0)
	_check("class_change_keeps", l.portrait_row() == 202 and l.full_name() == "Ona Vey" and l.scores() == abilities,
			[l.portrait_row(), l.full_name(), l.scores()])
	_check("class_change_skills_legal", l.skill_points_left() >= 0, l.skill_points_left())
	var capped := true
	for e in l.skills():
		capped = capped and int(e["ranks"]) <= int(e["max_rank"])
	_check("class_change_skills_capped", capped)
	_check("class_change_feat_kept", l.chosen_feats() == [13], l.chosen_feats())
	_check("class_change_noted", not notes.is_empty(), notes)
	_check("class_change_legal", l.issues().is_empty(), l.issues())
	# A feat the abilities no longer allow goes back to the recommended pick, with a note.
	var f := LOGIC.new(_world, 9)
	f.pick_feat(11)    # Steady Aim needs Dexterity 13
	f.take_notes()
	for i in 4:
		f.lower_ability(1)
	var feat_notes := f.take_notes()
	_check("feat_dropped", not f.chosen_feats().has(11) and not f.is_custom("feats"), f.chosen_feats())
	_check("feat_dropped_noted", not feat_notes.is_empty(), feat_notes)
	_check("feat_dropped_legal", f.issues().is_empty(), f.issues())
	# Back to the default class: the draft's class is the default value again.
	l.set_class(FAKE.DEFAULT_CLASS)
	_check("class_back_default", l.draft["class"] == -1 and l.class_row() == FAKE.DEFAULT_CLASS)


func _int_trim() -> void:
	# The scout's recommended skills spend all 20 points; two ranks of Explosives come off and a
	# cross-class rank of Locks (2 points) is the last one bought.
	var l := LOGIC.new(_world, 13)
	_check("trim_setup", l.skill_points_left() == 0 and int(l.view()["skill_points"]) == 20, l.view()["skill_points_left"])
	l.remove_rank(2)
	l.remove_rank(2)
	_check("trim_bought", l.add_rank(5) and l.skill_ranks(5) == 1 and l.skill_points_left() == 0, [l.skill_ranks(5), l.skill_points_left()])
	l.take_notes()
	l.lower_ability(LOGIC.INT)
	var notes := l.take_notes()
	_check("trim_budget", int(l.view()["skill_points"]) == 16 and l.skill_points_left() == 0, [l.view()["skill_points"], l.skill_points_left()])
	_check("trim_last_first", l.skill_ranks(5) == 0 and l.skill_ranks(7) == 2 and l.skill_ranks(0) == 4, [l.skill_ranks(5), l.skill_ranks(7)])
	_check("trim_noted", notes.size() == 1 and String(notes[0]).contains("Intelligence 13"), notes)
	_check("trim_legal", l.issues().is_empty(), l.issues())
	# Recommended (not custom) skills follow the budget by themselves: no trim, no note.
	var r := LOGIC.new(_world, 13)
	r.lower_ability(LOGIC.INT)
	_check("trim_recommended_follows", r.take_notes().is_empty() and not r.is_custom("skills") and r.skill_points_left() == 0)


func _codes() -> void:
	var l := LOGIC.new(_world, 17)
	l.set_class(2)
	l.set_gender(LOGIC.MALE)
	l.set_portrait(102)
	l.lower_ability(0)
	l.raise_ability(2)
	l.remove_rank(4)
	l.pick_feat(10)
	l.set_name_parts("Tal", "Orr")
	var code := CODES.encode(l.core_draft())
	_check("code_prefix", code.begins_with(CODES.PREFIX) and code.length() < 300, code)
	var back := CODES.decode(code)
	_check("code_decodes", back["ok"], back)
	var other := LOGIC.new(_world, 99)
	var problems := other.load_draft(back["draft"])
	_check("code_loads", problems.is_empty(), problems)
	_check("code_round_trip", _same(other.core_draft(), l.core_draft()), [other.core_draft(), l.core_draft()])
	_check("code_custom_flags", other.is_custom("abilities") and other.is_custom("skills") and other.is_custom("feats")
			and other.is_custom("appearance"), [other.is_custom("abilities"), other.is_custom("skills"), other.is_custom("feats"), other.is_custom("appearance"), other.core_draft()])
	# A default draft's code round-trips to the default draft.
	var plain := LOGIC.new(_world, 1)
	var plain_back := CODES.decode(CODES.encode(plain.core_draft()))
	var plain_other := LOGIC.new(_world, 2)
	plain_other.load_draft(plain_back["draft"])
	_check("code_plain_round_trip", _same(plain_other.core_draft(), plain.core_draft()) and not plain_other.is_custom("skills"))
	# Bad codes are refused with a reason, and change nothing.
	var keep := other.snapshot()
	for bad in ["", "hello", CODES.PREFIX, CODES.PREFIX + "!!!!", CODES.PREFIX + "AAAA", CODES.PREFIX + "aGVsbG8=",
			"KCC1-" + Marshalls.raw_to_base64("[1,2]".to_utf8_buffer().compress(FileAccess.COMPRESSION_DEFLATE)),
			"KCC1-" + Marshalls.raw_to_base64("{\"v\":1,\"abilities\":[1,2]}".to_utf8_buffer().compress(FileAccess.COMPRESSION_DEFLATE)),
			"KCC1-" + Marshalls.raw_to_base64("{\"v\":9}".to_utf8_buffer().compress(FileAccess.COMPRESSION_DEFLATE))]:
		var got := CODES.decode(bad)
		_check("code_bad_refused_%d" % bad.length(), not got["ok"] and String(got["error"]) != "", got)
	# A well-formed code of an illegal build: the core's issues, and the draft stays.
	var illegal := l.core_draft()
	illegal["abilities"] = [18, 18, 18, 18, 18, 18]
	var refused := other.load_draft(CODES.decode(CODES.encode(illegal))["draft"])
	_check("code_illegal_refused", not refused.is_empty() and _same(other.snapshot(), keep), refused)


func _presets() -> void:
	var path := "user://creation_smoke_presets.cfg"
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--presets="):
			path = arg.substr(10)
	DirAccess.remove_absolute(ProjectSettings.globalize_path(path))
	_check("presets_empty", CODES.presets(path).is_empty())
	var l := LOGIC.new(_world, 21)
	var code := CODES.encode(l.core_draft())
	_check("preset_saved", CODES.save_preset("Mine", code, path) == "")
	CODES.save_preset("Other", "KCC1-x", path)
	var list := CODES.presets(path)
	_check("presets_listed", list.size() == 2 and list[0]["name"] == "Mine" and list[0]["code"] == code, list)
	CODES.delete_preset("Other", path)
	_check("preset_deleted", CODES.presets(path).size() == 1)
	_check("preset_needs_name", CODES.save_preset("  ", code, path) != "")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(path))


func _args() -> void:
	var l := LOGIC.new(_world, 23)
	var args := l.args()
	_check("args_from_world", _same(args, _world.creation_args(l.core_draft())), args)
	_check("args_default_plus_name", args["pc_class"].is_empty() and args["pc_skill"].is_empty() and args["pc_feat"].is_empty()
			and args["pc_abilities"] == "" and args["pc_portrait"] == "" and args["pc_gender"] == "1"
			and args["pc_name"] == "%s:%s" % [l.draft["first"], l.draft["last"]] and args["pc_creation"] == true, args)
	l.set_class(0)
	l.pick_feat(10)
	var custom := l.args()
	_check("args_custom", custom["pc_class"] == PackedStringArray(["0"]) and custom["pc_feat"] == PackedStringArray(["10"]), custom)
	LAUNCH.request_new("k1-patched", "syn_mod", custom)
	var req := LAUNCH.take_request()
	_check("args_reach_launch", _same(req["player"], custom) and req["kind"] == "new" and req["module"] == "syn_mod", req)
