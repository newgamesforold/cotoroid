# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the item notices (scripts/item_notices.gd): a stub world stands in for
# CotoroidWorld. Nothing is taken while the HUD is blocked (a conversation) or while a line waits
# for room: those notices stay with the world, which folds them (the adapter's
# group_item_notices). Once free they show as named lines, at most MAX_LINES at a time, and fade
# after SHOW_SECONDS. Prints ITEM_NOTICES_OK.
extends Node

const ITEM_NOTICES := preload("res://scripts/item_notices.gd")

var _failures := 0


class StubWorld extends Node:
	var queue: Array = []

	func take_item_notices() -> Array:
		var out := queue
		queue = []
		return out


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		push_error("item_notices: " + what)


func _row(kind: String, line: String) -> Dictionary:
	return {"kind": kind, "name": "", "count": 1, "line": line}


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var notices = ITEM_NOTICES.new()
	notices.setup(world)
	var blocked := [true]
	notices.blocked_of = func() -> bool: return blocked[0]
	add_child(notices)

	world.queue = [_row("received", "Received: Lightsaber Crystal")]
	notices.update(0.1)
	_check(notices.lines().is_empty(), "nothing shows while a conversation has the screen")
	_check(world.queue.size() == 1, "nothing is taken while blocked: the world folds the backlog")

	blocked[0] = false
	world.queue.append_array([
		_row("lost", "Lost: Datapad"),
		_row("credits_received", "Received 50 credits"),
		_row("received", "Received: Medpac ×2"),
		_row("lost_many", "Lost 30 items: Blaster, Datapad and 28 more"),
	])
	notices.update(0.1)
	var shown: Array = notices.lines()
	_check(shown.size() == ITEM_NOTICES.MAX_LINES, "at most MAX_LINES show, got %d" % shown.size())
	_check(shown[0] == "Received: Lightsaber Crystal", "oldest first, names the item: %s" % str(shown))
	_check(notices.waiting() == 1, "the fifth waits its turn")

	world.queue = [_row("received", "Received: Stim")]
	notices.update(0.1)
	_check(world.queue.size() == 1, "nothing is taken while a line waits for room")

	notices.update(ITEM_NOTICES.SHOW_SECONDS + ITEM_NOTICES.FADE_SECONDS + 0.1)
	shown = notices.lines()
	_check(
		shown == ["Lost 30 items: Blaster, Datapad and 28 more"],
		"the first four fade, the grouped line shows: %s" % str(shown)
	)
	notices.update(0.1)
	shown = notices.lines()
	_check(shown.size() == 2 and shown[1] == "Received: Stim", "then the next is taken: %s" % str(shown))
	_check(notices.counters()["shown"] == 6, "six shown")

	if _failures == 0:
		print("ITEM_NOTICES_OK")
	get_tree().quit(1 if _failures > 0 else 0)
