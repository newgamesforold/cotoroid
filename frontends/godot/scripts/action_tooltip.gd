# SPDX-License-Identifier: GPL-3.0-or-later
#
# The hover tooltip of an action: the action bar's slots (Attack, the attack modes, the Force
# powers) and the menu over a hostile target (Attack, the modes, the skills). Pure text builders in
# the item tooltip's look (item_tooltip.gd shows the panel): the name in gold, a kind line in cyan,
# then what the action does, read from the content's own description (feats.2da, spells.2da and
# skills.2da through the talk table; CotoroidWorld.feat_description, power_description,
# skill_description). Nothing here decides an outcome; the hit chance and damage stay in the
# target panel. A missing description (no content, or a blank cell) leaves the first two lines.
extends RefCounted

const TIP := preload("res://scripts/item_tooltip.gd")

## What the plain Attack does (the game has no description of its own for it).
const ATTACK_TEXT := "Attack the target with the weapon in hand. The hit chance and damage show in the target panel."


## The tooltip: `title`, the `kind` line, the `description` and a `note` (each skipped when empty).
static func bbcode(title: String, kind: String, description: String, note := "") -> String:
	var parts: Array[String] = ["[b][color=%s]%s[/color][/b]" % [TIP.GOLD_HEX, TIP.escape(title)]]
	if kind != "":
		parts[0] += "\n[color=%s]%s[/color]" % [TIP.CYAN_HEX, TIP.escape(kind.to_upper())]
	var desc := TIP.full_description(description)
	if desc != "":
		parts.append("[color=#c8d8e8]%s[/color]" % TIP.escape(desc))
	if note != "":
		parts.append("[color=%s]%s[/color]" % [TIP.WARN_HEX, TIP.escape(note)])
	return "\n\n".join(parts)


## The plain Attack's tooltip.
static func attack_tip() -> String:
	return bbcode("Attack", "Basic attack", ATTACK_TEXT)


## Attack mode `mode` (the word attack_modes rows carry), shown as `label`: its rank, melee or
## ranged, the description of the rank's feat, and a note when the weapon in hand does not fit.
static func mode_tip(world: Object, mode: String, label: String) -> String:
	var row := {}
	if world != null and world.has_method("attack_modes"):
		for m in world.attack_modes():
			if str(m["mode"]) == mode:
				row = m
				break
	if row.is_empty():
		return bbcode(label, "Attack mode", "")
	var ranged := bool(row.get("ranged", false))
	var kind := "Attack mode · rank %d · %s" % [int(row.get("rank", 1)), "ranged" if ranged else "melee"]
	var desc := _described(world, "feat_description", int(row.get("feat", -1)))
	var note := "" if bool(row.get("fits", true)) else "Needs a %s weapon in hand" % ("ranged" if ranged else "melee")
	return bbcode(label, kind, desc, note)


## Force power `spell`, shown as `label`, costing `cost` Force points (below 0: unknown).
static func power_tip(world: Object, spell: int, label: String, cost: int, affordable := true, blocked := "") -> String:
	var kind := "Force power" if cost < 0 else "Force power · %d FP" % cost
	var note := blocked_text(blocked)
	if note == "" and not affordable:
		note = "Not enough Force points"
	return bbcode(label, kind, _described(world, "power_description", spell), note)


## Skill `skill` (its row in skills.2da), shown as `label`, with an optional `note` (a state or why
## it cannot be used now) and `kind` line.
static func skill_tip(world: Object, skill: int, label: String, note := "", kind := "Skill") -> String:
	return bbcode(label, kind, _described(world, "skill_description", skill), note)


static func _described(world: Object, method: String, row: int) -> String:
	if world == null or row < 0 or not world.has_method(method):
		return ""
	return String(world.call(method, row))


## Why a power cannot be used now, from the adapter's `blocked` cause ("armour", "saber"); "" for none.
static func blocked_text(blocked: String) -> String:
	match blocked:
		"armour":
			return "Can't be used in armour"
		"saber":
			return "Needs a lightsaber"
	return ""
