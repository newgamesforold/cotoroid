# SPDX-License-Identifier: GPL-3.0-or-later
#
# The commands of the combat interface (ADR-0047
# section 7), sent for the leader through the adapter. Presentation only: this decides which
# queue mode a click or a key asks for, never whether it is allowed; the core accepts or
# refuses every command, and a refusal is shown here in a few words.
#
#   * a plain click on a hostile stays Attack with Replace (`world.interact`, the core's own
#     default action); Shift+click queues an attack that fights until its target is dead, after
#     the attack in progress;
#   * a plain pick of a feat is `ModeAttack` with Replace, like the click: until the swing has
#     begun (also while paused) another pick or click replaces it, and after its round the
#     attack goes on on that target (ADR-0047 amendment 2);
#   * Shift+pick sends a feat as an *order*, which queues ahead of the attack and hands back to
#     it; a power and a thrown item are always orders;
#   * a friendly item (medpac, stim, shield) is *free*: it takes effect at once and leaves
#     every queue alone, once a round in combat (the core says "ItemThisRound" otherwise);
#     with the setting combat/item_mode = "action" it is an order in a fight, like a throw
#     (every place an item is used goes through `item`, so the setting applies everywhere);
#   * Backspace removes the last order, Shift+Backspace all of them.
extends RefCounted

const SETTINGS := preload("res://scripts/settings.gd")

var world: Object
## A Callable(text: String, bad: bool) the HUD gives to show a short line, or invalid.
var notice := Callable()
## The command id of the last friendly item sent (-1 if none yet), for the "will use" toast.
var last_item_id := -1

# Command ids waiting for their outcome: {id, frames, what}.
var _watching: Array = []

const WATCH_FRAMES := 180

# How the core's refusals read (substring of the reason text -> sentence).
const REJECT_TEXT := {
	"NotOnFloor": "Can't throw there",
	"ItemThisRound": "One item each round",
	"NotFree": "That item cannot be used on the spot",
	"OrdersFull": "Four orders are queued already",
	"NotPossessed": "No such item left",
	"NotUsable": "That item cannot be used",
	"DroidOnly": "Only a droid can use that; switch to the droid",
	"NotForDroids": "A droid cannot use that",
	"SelfOnly": "That can only be used on yourself",
	"Dead": "Cannot do that now",
	"NotHostile": "Not an enemy",
	"ModeUnavailable": "Not with this weapon",
	"NotEnoughForcePoints": "Not enough Force points",
	"ForbiddenEquipment": "Can't be used in armour",
	"MissingEquipment": "Needs a lightsaber",
	"DroidsOnly": "That power works on droids only",
	"NotOnDroids": "That power does not work on droids",
	"stealth_blocked": "Cannot enter stealth now",
}


func _init(w: Object = null) -> void:
	world = w


# ---- sending ----

## The ordinary click on entity `index`: Attack with Replace (the core's default action), or
## Attack appended when `shift`. Returns the command id, or -1.
func attack(index: int, shift: bool = false) -> int:
	if index < 0:
		return -1
	if shift and world.has_method("attack_queued"):
		return _sent(world.attack_queued(index, "order"), "Attack")
	return _sent(world.interact(index), "Attack")


## The leader's stealth mode on or off: skill `skill` (the Stealth row) used on the leader. The core
## toggles it or refuses (in combat, in a conversation, no ranks or no stealth field generator).
func stealth(skill: int) -> int:
	return _sent(world.use_skill(skill, -1), "stealth")


## A thrown item at a place on the floor, as an order.
func item_at(item_id: int, point: Vector3) -> int:
	return _sent(world.use_item_at_queued(item_id, point, "order"), "item")


## A feat (attack mode) on `index`: with `order` (Shift) queued ahead of the attack; without it
## it replaces the attack that has not started.
func mode(word: String, index: int, order: bool) -> int:
	if order and world.has_method("mode_attack_queued"):
		return _sent(world.mode_attack_queued(word, index, "order"), word)
	return _sent(world.mode_attack(word, index), word)


## A Force power at `index` (below 0: the leader itself): an order, or the old replace.
func power(spell: int, index: int, order: bool) -> int:
	if order and world.has_method("cast_power_queued"):
		return _sent(world.cast_power_queued(spell, index, "order"), "power")
	return _sent(world.cast_power(spell, index), "power")


## Whether a friendly item used now is sent as an order (the "Takes an action" setting, and the
## leader is in a fight). Out of a fight it is always the free use.
func item_takes_action() -> bool:
	if str(SETTINGS.get_value(SETTINGS.COMBAT_ITEM_MODE)) != "action":
		return false
	if not world.has_method("combat_status"):
		return false
	for row in world.combat_status():
		if bool(row.get("leader", false)):
			return bool(row.get("in_combat", false))
	return false


## An item. A friendly one (`hostile` false) is free: at once, on `index` (below 0: the
## leader), or, with the "Takes an action" setting and in a fight, an order like a throw. A
## hostile one (thrown) is an order aimed at `index`.
func item(item_id: int, index: int, hostile: bool) -> int:
	if hostile:
		if world.has_method("use_item_queued"):
			return _sent(world.use_item_queued(item_id, index, "order"), "item")
		return _sent(world.use_item(item_id, index), "item")
	if world.has_method("use_item_queued"):
		var queue := "order" if item_takes_action() else "free"
		last_item_id = _sent(world.use_item_queued(item_id, index, queue), "item", true)
		return last_item_id
	return _sent(world.use_item(item_id, index), "item")


## Lays the mine `item_id` where the leader stands. Not watched here: whoever sends it says why it was
## refused, in the words of the trap menu.
func lay(item_id: int) -> int:
	last_item_id = int(world.lay_mine(item_id))
	return last_item_id


## Removes one order of the leader (the action id of its chip), or -1 for all.
func clear_order(action: int, actor: int = -1) -> int:
	if not world.has_method("clear_orders"):
		return -1
	return int(world.clear_orders(actor, action))


## Backspace: the last order of the leader. Returns whether there was one.
func clear_last(rows: Array) -> bool:
	for row in rows:
		if row.get("leader", false):
			var orders: Array = row.get("orders", [])
			if orders.is_empty():
				return false
			clear_order(int(orders.back()["action"]))
			return true
	return false


## Shift+Backspace: every order of the leader.
func clear_all() -> void:
	clear_order(-1)


# ---- watching ----

func _sent(id: int, what: String, watch_it := true) -> int:
	if id >= 0 and watch_it:
		_watching.append({"id": id, "frames": 0, "what": what})
	return id


## Reads the outcomes of the commands sent and says why a refused one was refused.
func update() -> void:
	for n in range(_watching.size() - 1, -1, -1):
		var w: Dictionary = _watching[n]
		var outcome: String = world.command_outcome(int(w["id"]))
		w["frames"] = int(w["frames"]) + 1
		if outcome == "rejected":
			_watching.remove_at(n)
			_say(reject_text(world.command_reject_reason(int(w["id"])) if world.has_method("command_reject_reason") else ""), true)
		elif outcome != "pending" or int(w["frames"]) > WATCH_FRAMES:
			_watching.remove_at(n)


## A refusal's words; "" for a reason this does not name (nothing is shown for it).
static func reject_text(reason: String) -> String:
	for key in REJECT_TEXT:
		if reason.contains(key):
			return REJECT_TEXT[key]
	return ""


func _say(text: String, bad: bool) -> void:
	if text != "" and notice.is_valid():
		notice.call(text, bad)
