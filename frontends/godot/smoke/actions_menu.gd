# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the attack-mode menu and the skill buttons (scripts/actions_panel.gd):
# a stub world stands in for CotoroidWorld and records the
# commands the buttons send. The menu over a hostile target lists Attack, the attack modes
# the leader has for the weapon in hand (a mode of the other kind is left out) and the
# skill buttons; the powers panel lists the same modes and arms them for a target click.
# The left-hand lines of the inventory panel are checked as well. Prints ACTIONS_MENU_OK.
extends Node

const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")
const INVENTORY_PANEL := preload("res://scripts/inventory_panel.gd")

var _failures := 0


class StubWorld extends Node:
	var modes: Array = []
	var attackable := {3: true, 5: true}
	var calls: Array = []
	var next_id := 1

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func tick() -> int:
		return 0

	func clock_held() -> bool:
		return false

	func command_outcome(_id: int) -> String:
		return "accepted"

	func entity_tag(index: int) -> String:
		return "target%d" % index

	func leader_force_points() -> Array:
		return [10, 10]

	func leader_powers() -> Array:
		return []

	var trained := true

	func leader_works_on_mines() -> bool:
		return trained

	func trap_action(word: String, index: int) -> int:
		return _record([word, index])

	var locked: Array = []

	func object_actions(_index: int) -> Array:
		return locked

	func entity_kind(_index: int) -> String:
		return "door"

	func attach_mine(item: int, target: int) -> int:
		return _record(["attach_mine", item, target])

	func attack_modes() -> Array:
		return modes

	## Synthetic descriptions for the menu's hover text (action_tooltip.gd).
	func feat_description(row: int) -> String:
		return "Feat text %d" % row

	func skill_description(row: int) -> String:
		return "Skill text %d" % row

	func is_attackable(index: int) -> bool:
		return attackable.get(index, false)

	func _record(call: Array) -> int:
		calls.append(call)
		next_id += 1
		return next_id

	func interact(index: int) -> int:
		return _record(["interact", index])

	func mode_attack(mode: String, target: int) -> int:
		return _record(["mode_attack", mode, target])

	func use_skill(skill: int, target: int) -> int:
		return _record(["use_skill", skill, target])


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("actions_menu FAIL: %s" % what)


func _texts(box: Container) -> Array:
	var out: Array = []
	for child in box.get_children():
		if child is Button:
			out.append(child.text)
	return out


func _button(box: Container, text: String) -> Button:
	for child in box.get_children():
		if child is Button and child.text == text:
			return child
	return null


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var panel: CanvasLayer = ACTIONS_PANEL.new()
	add_child(panel)
	panel.setup(world)

	# The leader has Flurry (melee, rank 2), Rapid Shot (ranged) and Power Attack (melee) and
	# holds a melee weapon: the core says which fit.
	world.modes = [
		{"mode": "flurry", "rank": 2, "fits": true, "ranged": false, "feat": 9},
		{"mode": "rapid-shot", "rank": 1, "fits": false, "ranged": true},
		{"mode": "power-attack", "rank": 1, "fits": true, "ranged": false},
	]
	var entries: Array = panel.mode_entries()
	_check(entries.size() == 2, "two modes fit the weapon in hand, got %d" % entries.size())
	_check(entries[0]["mode"] == "flurry" and entries[1]["mode"] == "power-attack", "the modes keep the core's order")

	# A locked door in KotOR II: the mine the core offers stands beside Security and Bash.
	world.locked = [
		{"action": "security", "available": true},
		{"action": "bash", "available": false},
		{"action": "mine", "available": true, "item": 8, "name": "Plasma Mine", "opens": false},
	]
	_check(panel.offer(4), "a locked door opens the menu")
	var lock_texts := _texts(panel._choice_rows)
	_check(lock_texts == ["Try to open", "Security", "Bash", "Blast with Plasma Mine (too weak)", "Cancel"], "the menu names the mine: %s" % [lock_texts])
	_button(panel._choice_rows, "Blast with Plasma Mine (too weak)").pressed.emit()
	_check(world.calls.back() == ["attach_mine", 8, 4], "the entry sends the mine: %s" % [world.calls.back()])
	_check(not panel.choice_visible(), "and closes the menu")
	world.locked = []

	# The menu over a mine: both choices are greyed out for a leader without the training, and
	# for a mine nobody can disarm.
	var mine := {"id": 6, "name": "Frag Mine", "disarmable": true, "recoverable": true}
	for case in [[true, true], [false, true], [true, false]]:
		world.trained = case[0]
		mine["disarmable"] = case[1]
		_check(panel.offer_trap(mine), "a mine opens the menu")
		for text in ["Disarm", "Recover"]:
			_check(_button(panel._choice_rows, text).disabled == not (case[0] and case[1]), "%s with training and a mine that can be disarmed: %s" % [text, case])
	world.trained = true
	mine["disarmable"] = true
	panel.offer_trap(mine)
	_button(panel._choice_rows, "Recover").pressed.emit()
	_check(world.calls.back() == ["recover", 6], "Recover sends its command: %s" % [world.calls.back()])

	# The menu over a hostile target.
	_check(not panel.offer_attack(4), "no menu over a target that is not attackable")
	_check(not panel.choice_visible(), "and no panel")
	_check(panel.offer_attack(3), "the menu opens over an attackable target")
	_check(panel.choice_visible(), "the menu is shown")
	var texts := _texts(panel._choice_rows)
	_check(
		texts == ["Attack", "Flurry (rank 2)", "Power Attack (rank 1)", "Computer Use", "Cancel"],
		"the menu lists Attack, the fitting modes and the skills: %s" % [texts]
	)
	_check(_button(panel._choice_rows, "Rapid Shot (rank 1)") == null, "a mode of the other kind is not offered")
	# Each choice says on hover what it does: the mode's feat text, the skill's text, a line for Attack.
	var flurry_tip := String(_button(panel._choice_rows, "Flurry (rank 2)")._tip.call())
	_check(flurry_tip.contains("Feat text 9") and flurry_tip.contains("RANK 2 · MELEE"), "a mode's hover text is its feat's description: %s" % flurry_tip)
	var skill_tip := String(_button(panel._choice_rows, "Computer Use")._tip.call())
	_check(skill_tip.contains("Skill text 0"), "a skill's hover text is its description: %s" % skill_tip)
	_check(String(_button(panel._choice_rows, "Attack")._tip.call()).contains("weapon in hand"), "Attack says what it does")

	_button(panel._choice_rows, "Flurry (rank 2)").pressed.emit()
	_check(world.calls.back() == ["mode_attack", "flurry", 3], "Flurry sends ModeAttack at the target: %s" % [world.calls])
	_check(not panel.choice_visible(), "the menu closes on a choice")

	panel.offer_attack(3)
	_button(panel._choice_rows, "Power Attack (rank 1)").pressed.emit()
	_check(world.calls.back() == ["mode_attack", "power-attack", 3], "Power Attack sends its mode")

	panel.offer_attack(3)
	_check(_button(panel._choice_rows, "Treat Injury") == null and _button(panel._choice_rows, "Repair") == null, "Treat Injury and Repair are not offered")
	panel.offer_attack(5)
	_button(panel._choice_rows, "Computer Use").pressed.emit()
	_check(world.calls.back() == ["use_skill", 0, 5], "Computer Use sends UseSkill (skill 0)")

	panel.offer_attack(3)
	_button(panel._choice_rows, "Attack").pressed.emit()
	_check(world.calls.back() == ["interact", 3], "Attack is the ordinary click (the core's default action)")

	var sent := world.calls.size()
	panel.offer_attack(3)
	_button(panel._choice_rows, "Cancel").pressed.emit()
	_check(not panel.choice_visible() and world.calls.size() == sent, "Cancel sends nothing")

	# The Ctrl click opens the menu over a hostile; a plain click on a creature does not.
	_check(panel.on_click(3, true), "a menu click on an attackable target is used")
	_check(panel.choice_visible(), "and shows the menu")
	panel._close_choice()
	_check(not panel.on_click(3, false), "a plain click leaves the ordinary Attack to the world")
	_check(not panel.on_click(4, true), "a menu click on a target that is not attackable is not used")

	# The powers panel: the same modes, armed for the next target click.
	panel.toggle_powers()
	var power_texts := _texts(panel._powers_rows)
	_check(
		"Flurry (rank 2)" in power_texts and "Power Attack (rank 1)" in power_texts and not ("Rapid Shot (rank 1)" in power_texts),
		"the powers panel lists the fitting modes: %s" % [power_texts]
	)
	_check("Computer Use" in power_texts and not ("Treat Injury" in power_texts) and not ("Repair" in power_texts), "and the skill buttons (Computer Use only)")
	_button(panel._powers_rows, "Flurry (rank 2)").pressed.emit()
	_check(panel.armed(), "a mode button arms a target click")
	var before := world.calls.size()
	_check(panel.on_click(5), "the target click is used")
	_check(world.calls.size() == before + 1 and world.calls.back() == ["mode_attack", "flurry", 5], "it sends ModeAttack: %s" % [world.calls.back()])
	_check(not panel.armed(), "and disarms")
	_button(panel._powers_rows, "Computer Use").pressed.emit()
	panel.on_click(5)
	_check(world.calls.back() == ["use_skill", 0, 5], "an armed skill sends UseSkill at the click")

	# No mode, no section.
	world.modes = []
	panel._fill_powers()
	power_texts = _texts(panel._powers_rows)
	_check(not ("Flurry (rank 2)" in power_texts), "no modes held: no mode buttons")
	panel.offer_attack(3)
	_check(_texts(panel._choice_rows) == ["Attack", "Computer Use", "Cancel"], "the menu without modes")

	# The left hand of the equipment list.
	_check(INVENTORY_PANEL.off_hand_line("item") == "", "an equipped left item is in the equipment rows")
	_check(INVENTORY_PANEL.off_hand_line("empty") == "  Left hand: (empty)", "an empty left hand is said so")
	_check(INVENTORY_PANEL.off_hand_line("double").contains("double weapon"), "the other end of a double weapon is said so")
	_check(INVENTORY_PANEL.slot_label("leftweapon") == "Left hand", "the left-weapon slot reads as the left hand")
	_check(INVENTORY_PANEL.slot_label("rightweapon") == "Right hand", "the right-weapon slot reads as the right hand")
	_check(INVENTORY_PANEL.slot_label("belt") == "belt", "other slots keep the core's name")

	if _failures == 0:
		print("ACTIONS_MENU_OK")
	get_tree().quit(1 if _failures > 0 else 0)
