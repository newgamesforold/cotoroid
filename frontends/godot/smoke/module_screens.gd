# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check of the level-up wizard, the character sheet and the journal in the
# real module scene (protocol v21). Loads scenes/module.tscn with the
# same user args as the other module smokes (--content=<dir> --cache=<dir>
# --module=<m>, or --profile=<p> --module=<m>), always with --hold-clock=1, sends
# real key events through the viewport (Input.parse_input_event, so the order of the
# panels' own Esc handling and module.gd's is the engine's) and prints one
# `screens_module: name=value` line per observation.
#
# Synthetic mode (--content): the module has the synthetic rules tables, a player
# with one level pending and a party member with one pending (tests/screens_fixture).
#   party               the party has two members and both have a level pending
#   follower_pick with the orbit camera placed so the party member
#                       stands between it and the leader, a click on the member does
#                       not pick it; from the side, beside the leader, it does
#   mark                the "level up available" mark shows in the play view
#   sheet_opens         C opens the character sheet, the clock stands still
#   refusal_via_adapter a pick the level does not allow (an ability point at a level
#                       that grants none) is refused by the core as bad_ability and
#                       nothing changes
#   wizard_opens        the sheet's Level up button opens the wizard (the sheet shuts)
#   player_levelled     the wizard's Confirm took the level: the sheet is back, level
#                       and pending as the core says, the skill ranks and the power
#                       picked are on the sheet, no tick passed
#   member_levelled     the same for the party member, with "Auto-fill the rest"
#   mark_gone           the mark is hidden once nobody has a level pending
#   esc_closes_sheet    Esc closes the sheet and does not open the pause menu
#   journal             J opens the journal with both quests, the finished one last
#   esc_priority        Esc closes the journal; the next Esc opens the pause menu
# Real-content mode (--profile=k1-patched --force-xp=T:AMOUNT): gives the player experience
# at tick T, holds the clock (as an open screen does), reads the options, takes the
# level through the adapter with only auto-fill, and prints `k1cp_level: ...` with the
# tick and the saved-state hash to compare with the CLI's `--level-up auto` run.
extends Node

var _main: Node3D
var _world: CotoroidWorld
var _profile := ""
var _force_tick := -1
var _force_amount := 0


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--profile="):
			_profile = arg.get_slice("=", 1)
		elif arg.begins_with("--force-xp="):
			var spec := arg.get_slice("=", 1)
			_force_tick = spec.get_slice(":", 0).to_int()
			_force_amount = spec.get_slice(":", 1).to_int()
	_main = load("res://scenes/module.tscn").instantiate()
	add_child(_main)
	_run.call_deferred()


func _say(name: String, value: Variant) -> void:
	print("screens_module: %s=%s" % [name, value])


func _frames(n: int) -> void:
	for i in n:
		await get_tree().physics_frame


func _tap(code: Key) -> void:
	var down := InputEventKey.new()
	down.keycode = code
	down.pressed = true
	Input.parse_input_event(down)
	await _frames(2)
	var up := InputEventKey.new()
	up.keycode = code
	up.pressed = false
	Input.parse_input_event(up)
	await _frames(2)


func _press(node: Node, name: String) -> bool:
	var b := node.find_child(name, true, false)
	if b == null or not (b is Button) or b.disabled:
		return false
	b.emit_signal("pressed")
	return true


func _run() -> void:
	await _frames(3)
	if not _main.get("loaded"):
		printerr("module_screens: module did not load")
		get_tree().quit(3)
		return
	_world = _main.get_node("World")
	if _profile != "":
		await _real_content()
	else:
		await _synthetic()
	get_tree().quit(0)


func _sheet_of(actor: int) -> Dictionary:
	return _world.character_sheet(actor)


func _wait_until_closed(screen: Node, limit := 120) -> void:
	for i in limit:
		if not screen.is_open():
			return
		await get_tree().physics_frame


# Puts the orbit camera at `yaw` (pitch level, `distance` from the leader) and clicks
# the member's centre: the picked entity index, or -1.
func _pick_from(member: int, yaw: float, distance: float) -> int:
	_main.set("_yaw", yaw)
	_main.set("_pitch", 0.0)
	_main.set("_distance", distance)
	await _frames(3)
	var camera: Camera3D = _main.get_node("Camera3D")
	var centre: Vector3 = _world.interpolated_position(member) + Vector3(0.0, 1.2, 0.0)
	if camera.is_position_behind(centre):
		return -2
	return _main.pick_entity(camera.unproject_position(centre))


func _follower_pick(member: int) -> void:
	var leader: int = _world.leader_index()
	var gap: Vector3 = _world.interpolated_position(member) - _world.interpolated_position(leader)
	gap.y = 0.0
	# The camera sits at target + (sin yaw, ., cos yaw) * distance (module.gd _update_camera).
	var behind := atan2(gap.x, gap.z)
	var far := gap.length() + 4.0
	var blocked: int = await _pick_from(member, behind, far)
	var beside: int = await _pick_from(member, behind + PI / 2.0, far)
	_say("follower_pick", "gap=%.2f behind_member=%s beside_member=%s" % [gap.length(), blocked == member, beside == member])


func _synthetic() -> void:
	var members: Array = _world.party_members()
	var pending := 0
	for m in members:
		if int(m["pending_level"]) > 0:
			pending += 1
	_say("party", "members=%d pending=%d" % [members.size(), pending])
	await _follower_pick(int(members[1]["entity"]))
	var player: int = members[0]["actor"]
	var member: int = members[1]["actor"]
	var sheet = _main._sheet
	var wizard = _main._levelup
	var pause = _main._pause

	# The mark shows in the play view while a level is pending.
	await _frames(CHARACTER_POLL + 5)
	_say("mark", "visible=%s actor_is_leader=%s" % [sheet.mark_visible(), sheet.mark_actor() == player])

	# C opens the sheet; the clock stands still while it is open.
	await _tap(KEY_C)
	var opened: bool = sheet.is_open()
	# Counted from the moment the sheet is up (a tick may run before the key arrives).
	var tick := _world.tick()
	await _frames(60)
	_say("sheet_opens", "open=%s actor_is_leader=%s held_ticks=%d mark_hidden=%s" % [
		opened, sheet.actor() == player, _world.tick() - tick, not sheet.mark_visible()
	])

	# The core refuses a pick the level does not allow, and nothing changes.
	var before := _sheet_of(player)
	var id := _world.level_up(player, -1, PackedInt32Array(), PackedInt32Array(), PackedInt32Array(), PackedInt32Array([0, 1]), false)
	await _frames(4)
	var result := _world.level_up_result(id)
	var after := _sheet_of(player)
	_say("refusal_via_adapter", "state=%s reason=%s sentence=%s same_level=%s same_hp=%s" % [
		result["state"], result["reason"], result["text"] != "", after["level"] == before["level"], after["max_hit_points"] == before["max_hit_points"]
	])

	# The Level up button opens the wizard for the leader.
	_press(sheet._body, "LevelUp")
	_say("wizard_opens", "wizard=%s sheet_shut=%s actor_ok=%s page=%s" % [
		wizard.is_open(), not sheet.is_open(), wizard.actor() == player, wizard.page()
	])
	var level_before: int = before["level"]
	var ranks_before := _skill_ranks(before)
	var power_count_before: int = before["powers"].size()
	# Walk the steps like a person: a rank in the first skill that takes one, the first
	# feat, the first power.
	var steps := 0
	while wizard.page() != "summary" and steps < 12:
		steps += 1
		match wizard.page():
			"skills":
				for e in wizard.draft().cls()["skills"]:
					if _press(wizard._body, "SkillPlus%d" % int(e["skill"]["row"])):
						break
			"feats":
				for e in wizard.draft().cls()["feats"]:
					var box = wizard._body.find_child("Feat%d" % int(e["feat"]["row"]), true, false)
					if box != null and not box.disabled:
						box.button_pressed = true
						break
			"powers":
				for p in wizard.draft().cls()["powers"]:
					var box = wizard._body.find_child("Power%d" % int(p["row"]), true, false)
					if box != null and not box.disabled:
						box.button_pressed = true
						break
		_press(wizard._body, "Next")
	var picked_skills: int = wizard.draft().skills.size()
	var picked_powers: int = wizard.draft().powers.size()
	_press(wizard._body, "Confirm")
	await _wait_until_closed(wizard)
	await _frames(3)
	var level_after := _sheet_of(player)
	_say("player_levelled", "level=%d->%d pending=%s sheet_back=%s actor_ok=%s skills_picked=%d ranks=%d->%d powers=%d->%d ticks=%d" % [
		level_before, level_after["level"], level_after["pending_level"], sheet.is_open(), sheet.actor() == player,
		picked_skills, ranks_before, _skill_ranks(level_after), power_count_before, level_after["powers"].size(),
		_world.tick() - tick
	])
	_say("player_picks_taken", "skills_ok=%s powers_ok=%s" % [
		_skill_ranks(level_after) >= ranks_before + picked_skills, level_after["powers"].size() == power_count_before + picked_powers
	])

	# The party member, through the selector, with "Auto-fill the rest".
	var member_before := _sheet_of(member)
	_press(sheet._body.find_child("Members", true, false), "Member2")
	_press(sheet._body, "LevelUp")
	var member_wizard: bool = wizard.is_open() and wizard.actor() == member
	_press(wizard._body, "AutoFill")
	await _wait_until_closed(wizard)
	await _frames(3)
	var member_after := _sheet_of(member)
	_say("member_levelled", "wizard_for_member=%s level=%d->%d pending=%s sheet_back=%s actor_ok=%s" % [
		member_wizard, member_before["level"], member_after["level"], member_after["pending_level"], sheet.is_open(), sheet.actor() == member
	])

	# Esc closes the sheet and does not open the pause menu; the mark is gone.
	await _tap(KEY_ESCAPE)
	_say("esc_closes_sheet", "sheet_shut=%s pause=%s" % [not sheet.is_open(), pause.is_open()])
	await _frames(CHARACTER_POLL + 5)
	_say("mark_gone", "%s" % (not sheet.mark_visible()))
	var runs: bool = await _runs()
	_say("hold_released", "ticks_run_again=%s" % runs)

	# The journal: J opens it, Esc closes it, the next Esc is the pause menu's.
	await _tap(KEY_J)
	var journal = _main._journal
	var entries: Array = _world.journal_text()
	var tags := []
	for e in journal.ordered(entries):
		tags.append(e["tag"])
	_say("journal", "open=%s entries=%d order=%s texts=%s" % [
		journal.is_open(), entries.size(), tags, _all_texts(entries)
	])
	await _tap(KEY_ESCAPE)
	var journal_shut: bool = not journal.is_open()
	var menu_while: bool = pause.is_open()
	await _tap(KEY_ESCAPE)
	_say("esc_priority", "journal_shut=%s menu_after_first=%s menu_after_second=%s" % [journal_shut, menu_while, pause.is_open()])
	await _tap(KEY_ESCAPE)


const CHARACTER_POLL := 15


func _skill_ranks(sheet: Dictionary) -> int:
	var total := 0
	for k in sheet["skills"]:
		total += int(k["ranks"])
	return total


func _all_texts(entries: Array) -> String:
	var parts := PackedStringArray()
	for e in entries:
		parts.append("%s|%s" % [e["name"], e["text"]])
	return ";".join(parts)


# Whether core ticks pass again once no screen is open.
func _runs() -> bool:
	var start := _world.tick()
	await _frames(30)
	return _world.tick() > start


func _real_content() -> void:
	if _force_tick < 0:
		printerr("module_screens: --force-xp=T:AMOUNT is needed with --profile")
		get_tree().quit(3)
		return
	var members: Array = _world.party_members()
	var player: int = members[0]["actor"]
	# The scene schedules the experience itself (module.gd, --force-xp).
	_say("k1cp_party", "members=%d forced=%d" % [members.size(), _force_amount])
	# Run until the experience has landed, then hold the clock as an open screen does.
	while _world.tick() < _force_tick + 2:
		await get_tree().physics_frame
	_world.set_inventory_open(true)
	await _frames(2)
	var tick := _world.tick()
	var sheet := _sheet_of(player)
	_say("k1cp_pending", "level=%d pending=%d" % [sheet["level"], sheet["pending_level"]])
	var options := _world.level_up_options(player)
	if not options["ok"]:
		_say("k1cp_options", "refused=%s" % options["refusal"])
		get_tree().quit(4)
		return
	var named := 0
	var skills := 0
	var feats := 0
	var powers := 0
	for c in options["classes"]:
		skills += c["skills"].size()
		feats += c["feats"].size()
		powers += c["powers"].size()
		for s in c["skills"]:
			named += 1 if s["skill"]["name"] != "" else 0
	_say("k1cp_options", "level=%d new_level=%d ability_points=%d classes=%d skills=%d skills_named=%d feats=%d powers=%d" % [
		options["level"], options["new_level"], options["ability_points"], options["classes"].size(), skills, named, feats, powers
	])
	var id := _world.level_up(player, -1, PackedInt32Array(), PackedInt32Array(), PackedInt32Array(), PackedInt32Array(), true)
	var result := _world.level_up_result(id)
	for i in 30:
		if result["state"] != "pending":
			break
		await get_tree().physics_frame
		result = _world.level_up_result(id)
	var after := _sheet_of(player)
	_say("k1cp_level", "state=%s tick=%d held_tick=%s level=%d pending=%d max_hp=%d max_fp=%d feats=%d powers=%d skill_ranks=%d hash=%s" % [
		result["state"], _world.tick(), _world.tick() == tick, after["level"], after["pending_level"], after["max_hit_points"],
		after["max_force_points"], after["feats"].size(), after["powers"].size(), _skill_ranks(after), _world.snapshot_hash()
	])
	_world.set_inventory_open(false)
