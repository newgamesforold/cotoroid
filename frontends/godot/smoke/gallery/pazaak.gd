# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Pazaak screen in the interface gallery (smoke/ui_gallery.gd), with an invented match.
extends RefCounted

const PANEL := preload("res://scripts/pazaak_panel.gd")


class FakeWorld:
	extends RefCounted
	var stage := "wager"
	var refuse := false
	var second_game := false

	func has_module() -> bool:
		return true

	func pazaak_open() -> bool:
		return true

	func pazaak_serial() -> int:
		return 1

	func pazaak_cards_held() -> Array:
		var out: Array = []
		for k in range(1, 7):
			out.append({"kind": "plus", "value": k, "text": "+%d" % k})
		for k in range(1, 5):
			out.append({"kind": "minus", "value": k, "text": "-%d" % k})
		out.append({"kind": "flip", "value": 1, "text": "+/-1"})
		out.append({"kind": "flip", "value": 2, "text": "+/-2"})
		if second_game:
			out.append_array(special_cards())
		return out

	## KotOR II's special cards.
	func special_cards() -> Array:
		var help := "Flip 2 and 4: changes the sign of every 2 and 4 on your table, then counts 1."
		return [{"kind": "tiebreaker", "value": 1, "text": "+/-1T", "help": help},
				{"kind": "double", "value": 0, "text": "x2", "help": help},
				{"kind": "flip_two_four", "value": 1, "text": "2&4", "help": help},
				{"kind": "flip_three_six", "value": 1, "text": "3&6", "help": help},
				{"kind": "variable", "value": 2, "text": "+/-1/2", "help": help}]

	func pazaak_side_deck() -> Array:
		var out: Array = []
		for k in range(1, 7):
			out.append({"kind": "plus", "value": k})
		if second_game:
			out = out.slice(0, 5) + special_cards()
		return out

	func pazaak_log() -> Array:
		return ["Set 2 begins.", "The opponent draws 7.", "You draw 6.", "You play +3."]

	func pazaak_result(_id: int) -> Dictionary:
		if refuse:
			return {"state": "refused", "reason": "card_already_played", "text": "You have already played a card this turn."}
		return {"state": "pending"}

	func pazaak_last_end() -> Dictionary:
		return {}

	func pazaak_wager(_n: int) -> int:
		return 1

	func pazaak_end_turn() -> int:
		return 1

	func pazaak_stand() -> int:
		return 1

	func pazaak_quit() -> int:
		return 1

	func pazaak_play_card_as(_s: int, _m: bool, _two: bool) -> int:
		return 1

	func pazaak_choose_side_deck(_i: PackedInt32Array) -> void:
		pass

	func pazaak_view() -> Dictionary:
		var table := func(cards: Array, total: int, sets: int, standing: bool) -> Dictionary:
			var list: Array = []
			for c in cards:
				list.append({"text": c[0], "from_hand": c[1]})
			return {"cards": list, "total": total, "sets_won": sets, "standing": standing}
		var hand: Array = [
			{"kind": "plus", "value": 3, "text": "+3", "used": true},
			{"kind": "minus", "value": 2, "text": "-2", "used": false},
			{"kind": "flip", "value": 1, "text": "+/-1", "used": false},
			{"kind": "plus", "value": 5, "text": "+5", "used": false},
		]
		var mine: Array = [["6", false], ["8", false], ["+3*", true]]
		if second_game:
			hand = special_cards().filter(func(c: Dictionary) -> bool: return c["kind"] != "flip_two_four")
			for c in hand:
				c["used"] = false
			mine = [["6", false], ["10", false], ["+1T*", true]]
		return {"stage": stage, "set": 2, "wager": 50, "credits": 640, "opponent_deck": 10, "tutorial": false,
				"max_bet": 200, "max_wager": 300, "last_set": "none", "opponent_hand_left": 3,
				"can_end_turn": stage == "player_turn", "can_stand": stage == "player_turn", "can_play_card": stage == "player_turn",
				"opponent": table.call([["7", false], ["4", false], ["5", false]], 16, 1, false),
				"player": table.call(mine, 17, 0, false),
				"hand": hand}


static func views() -> Array:
	return ["wager", "match", "refused", "wager_special", "match_special"]


static func open(view: String, host: Node) -> Node:
	var world := FakeWorld.new()
	world.stage = "wager" if view.begins_with("wager") else "player_turn"
	world.second_game = view.ends_with("_special")
	world.refuse = view == "refused"
	var panel := PANEL.new()
	panel.setup(world)
	host.add_child(panel)
	if view == "refused":
		# The panel reads the answer after its first frame.
		host.get_tree().create_timer(0.3).timeout.connect(func() -> void:
			if is_instance_valid(panel):
				panel.play_card(1, false))
	return panel
