# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the paused-use toast (scripts/actions_panel.gd): a
# stub world stands in for CotoroidWorld. A use or a cast sent while the clock is held
# shows "Will use when unpaused" once the core accepts it, and only then; a command
# sent with the clock running, a rejected one and one still pending show nothing.
# A friendly item is a free use (ADR-0047): it takes effect at once, so it shows no toast.
# Prints ACTIONS_TOAST_OK.
extends Node

const ACTIONS_PANEL := preload("res://scripts/actions_panel.gd")

var _failures := 0


class StubWorld extends Node:
	var held := false
	var next_id := 1
	var outcomes := {}

	func has_module() -> bool:
		return true

	func dialogue_active() -> bool:
		return false

	func tick() -> int:
		return 0

	func clock_held() -> bool:
		return held

	func item_needs_target(item: int) -> bool:
		return item >= 100

	func use_item(_item: int, _target: int) -> int:
		next_id += 1
		return next_id

	var free_uses := 0

	func use_item_queued(_item: int, _target: int, queue: String) -> int:
		if queue == "free":
			free_uses += 1
		next_id += 1
		return next_id

	const MINE := 50
	var laid: Array = []

	func is_mine(item: int) -> bool:
		return item == MINE

	func lay_mine(item: int) -> int:
		laid.append(item)
		next_id += 1
		return next_id

	func command_reject_reason(_id: int) -> String:
		return "CannotTrap(Untrained)"

	func cast_power(_power: int, _target: int) -> int:
		next_id += 1
		return next_id

	func command_outcome(id: int) -> String:
		return outcomes.get(id, "pending")

	func leader_force_points() -> Array:
		return [10, 10]

	func leader_powers() -> Array:
		return []

	func object_actions(_index: int) -> Array:
		return []


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("actions_toast FAIL: %s" % what)


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var panel: CanvasLayer = ACTIONS_PANEL.new()
	add_child(panel)
	panel.setup(world)

	# The clock runs: an accepted use needs no word.
	world.held = false
	world.outcomes[world.next_id + 1] = "accepted"
	panel.begin_use(5)
	panel._process(0.016)
	_check(panel.toasts_shown() == 0, "no toast when the clock runs")

	# A friendly item is free: sent while held, accepted, and still no toast.
	world.held = true
	var id := world.next_id + 1
	panel.begin_use(5)
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 0 and world.free_uses == 2, "a free item sent while paused shows no toast")

	# Held and accepted: the toast shows, then goes after about two seconds.
	id = world.next_id + 1
	panel._on_cast(3, "Heal", false)
	panel._process(0.016)
	_check(panel.toasts_shown() == 0, "no toast while the outcome is pending")
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 1, "toast once the core accepts a use sent while paused")
	var label: Label = panel._toast
	_check(label.visible and label.text == "Will use when unpaused", "the toast says it will use when unpaused")
	panel._process(1.0)
	_check(label.visible, "still up after a second")
	panel._process(1.5)
	_check(not label.visible, "gone after about two seconds")
	panel._process(0.016)
	_check(panel.toasts_shown() == 1, "the toast is not shown again for the same command")

	# Held and rejected (today's core): no toast.
	id = world.next_id + 1
	panel._on_cast(3, "Heal", false)
	world.outcomes[id] = "rejected"
	panel._process(0.016)
	_check(panel.toasts_shown() == 1 and not label.visible, "a rejected use shows no toast")

	# A power cast while held, accepted: the same toast. A target click too.
	id = world.next_id + 1
	panel._on_cast(3, "Heal", false)
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 2, "a power cast while paused shows the toast")
	panel._process(3.0)
	panel.begin_use(100)
	_check(panel.armed(), "an item that needs a target is armed first")
	id = world.next_id + 1
	_check(panel.on_click(2), "the target click is used")
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 3, "a targeted use while paused shows the toast")

	# A mine is laid, not used. While held it waits like a cast, and a refusal is said in words.
	panel._process(3.0)
	id = world.next_id + 1
	panel.begin_use(world.MINE)
	_check(world.laid == [world.MINE], "a mine from the pack is laid")
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 4, "laying one while paused shows the toast")
	panel._process(3.0)
	id = world.next_id + 1
	panel.begin_use(world.MINE)
	world.outcomes[id] = "rejected"
	panel._process(0.016)
	_check(panel.toasts_shown() == 5 and label.text == "You are not trained for that", "a refusal says why: %s" % label.text)

	# Accepted only after the clock was released: nothing to announce.
	panel._process(3.0)
	id = world.next_id + 1
	panel._on_cast(3, "Heal", false)
	world.held = false
	world.outcomes[id] = "accepted"
	panel._process(0.016)
	_check(panel.toasts_shown() == 5, "no toast when the game went on before the outcome")

	if _failures == 0:
		print("ACTIONS_TOAST_OK")
	get_tree().quit(1 if _failures > 0 else 0)
