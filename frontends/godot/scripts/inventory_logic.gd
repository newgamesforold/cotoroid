# SPDX-License-Identifier: GPL-3.0-or-later
#
# The pure logic of the inventory screen
# (slice): tabs, sort, search, slot-first filtering, the equip destination, what an
# equip displaces, selection keeping, member and tab cycling, the layout rule. Every
# function is static and takes plain data (the item rows of the adapter's
# `party_pack()` / `member_equipment()` / `item_options()`), so `smoke/inventory_smoke.gd`
# checks them without a world. Nothing here reads or changes the core; nothing names an
# item, a tag or a story: the tabs come from the equip-slot mask and the usable flag only.
extends RefCounted

const UI := preload("res://scripts/ui_kit.gd")

# --- slot numbers (the INVENTORY_SLOT_* constants, crates/cotoroid-core/src/items/slots.rs) ---
const HEAD := 0
const BODY := 1
const HANDS := 3
const RIGHT_WEAPON := 4
const LEFT_WEAPON := 5
const LEFT_ARM := 7
const RIGHT_ARM := 8
const IMPLANT := 9
const BELT := 10
const RIGHT_WEAPON_2 := 18
const LEFT_WEAPON_2 := 19

## The slots the equipment column shows, in order (the creature slots are not a party member's).
const WORN_SLOTS: Array[int] = [HEAD, IMPLANT, BODY, HANDS, LEFT_ARM, RIGHT_ARM, BELT, RIGHT_WEAPON, LEFT_WEAPON]

const WEAPON_MASK := (1 << RIGHT_WEAPON) | (1 << LEFT_WEAPON) | (1 << RIGHT_WEAPON_2) | (1 << LEFT_WEAPON_2)
const ARMOUR_MASK := 1 << BODY
const GEAR_MASK := (1 << HEAD) | (1 << HANDS) | (1 << LEFT_ARM) | (1 << RIGHT_ARM) | (1 << IMPLANT) | (1 << BELT)

## Tabs, in order: [id, label].
const TABS := [
	["all", "All"], ["weapons", "Weapons"], ["armour", "Armour"], ["gear", "Gear"],
	["usable", "Usable"], ["upgrades", "Upgrades"], ["plot", "Plot"], ["other", "Other"],
]

## Sort keys: [id, label].
const SORTS := [["type", "Type"], ["name", "Name"], ["recent", "Recent"]]

const HAND_NAMES := {"rightweapon": "Right hand", "leftweapon": "Left hand",
		"rightweapon2": "Right hand (set 2)", "leftweapon2": "Left hand (set 2)"}

## Titles of the slots for the screen (the core's name when not listed).
const SLOT_TITLES := {"head": "Head", "body": "Body", "hands": "Hands", "leftarm": "Left arm",
		"rightarm": "Right arm", "implant": "Implant", "belt": "Belt", "rightweapon": "Right hand",
		"leftweapon": "Left hand", "rightweapon2": "Right hand (set 2)", "leftweapon2": "Left hand (set 2)"}

const OVERLAY_MAX_WIDTH := 1280.0
const OVERLAY_MAX_HEIGHT := 720.0


# ---------------------------------------------------------------- naming ----

static func slot_label(slot_name: String) -> String:
	return HAND_NAMES.get(slot_name, slot_name)


static func slot_title(slot_name: String) -> String:
	return SLOT_TITLES.get(slot_name, slot_name.capitalize())


## The core's name for an item, else its tag, else its base-item row (as the old panel did).
static func item_name(item: Dictionary) -> String:
	var label: String = item.get("name", "")
	if label == "":
		var tag: String = item.get("tag", "")
		label = tag if tag != "" else "base %d" % int(item.get("base_item", 0))
	return label


## The row text: the name, with the stack count as `xN` when above one and the charges
## left when the item carries any ("Energy Shield  (3 charges)").
static func row_text(item: Dictionary) -> String:
	var label := item_name(item)
	if int(item.get("stack", 1)) > 1:
		label += "  x%d" % int(item["stack"])
	var charges_text := charges_text(item)
	if charges_text != "":
		label += "  (%s)" % charges_text
	return label


## The charges left as words ("1 charge", "3 charges"), empty when the item carries none.
static func charges_text(item: Dictionary) -> String:
	var n := int(item.get("charges", 0))
	if n <= 0:
		return ""
	return "1 charge" if n == 1 else "%d charges" % n


# ------------------------------------------------------------------ tabs ----

## The category an item sorts under (one only): upgrade parts, then the slot mask, then the
## usable flag, then the plot flag. A plot item that can be worn or used keeps that category
## (a disguise is still armour); the Plot tab lists every plot item whatever its category.
static func category(item: Dictionary) -> String:
	if item.get("upgrade", false):
		return "upgrades"
	var mask := int(item.get("equip_slots", 0))
	if mask & WEAPON_MASK:
		return "weapons"
	if mask & ARMOUR_MASK:
		return "armour"
	if mask & GEAR_MASK:
		return "gear"
	if item.get("usable", false):
		return "usable"
	if item.get("plot", false):
		return "plot"
	return "other"


## The tab a slot's items sort under, so choosing a slot first also shows its tab (owner
## the left-hand slot opened the pack on "All").
static func slot_tab(slot: int) -> String:
	if slot < 0 or slot >= 32:
		return "all"
	var bit := 1 << slot
	if bit & WEAPON_MASK:
		return "weapons"
	if bit & ARMOUR_MASK:
		return "armour"
	if bit & GEAR_MASK:
		return "gear"
	return "all"


static func in_tab(item: Dictionary, tab: String) -> bool:
	match tab:
		"all":
			return true
		"usable":
			# Any item that casts a power, whatever else it can do.
			return bool(item.get("usable", false))
		"plot":
			return bool(item.get("plot", false))
		"other":
			return category(item) == "other"
	return category(item) == tab


static func type_rank(item: Dictionary) -> int:
	return ["weapons", "armour", "gear", "usable", "upgrades", "plot", "other"].find(category(item))


static func type_line(item: Dictionary) -> String:
	var line := "Item"
	match category(item):
		"weapons":
			line = "Weapon"
		"armour":
			line = "Armour"
		"gear":
			line = "Gear"
		"usable":
			line = "Usable"
		"upgrades":
			line = "Upgrade"
		"plot":
			line = "Plot item"
	if item.get("usable", false) and category(item) != "usable":
		line += ", usable"
	if item.get("plot", false) and category(item) != "plot":
		line += ", plot item"
	return line


## Items per tab, for the tab labels.
static func tab_counts(items: Array) -> Dictionary:
	var out := {}
	for t in TABS:
		out[t[0]] = 0
	for item in items:
		for t in TABS:
			if in_tab(item, t[0]):
				out[t[0]] += 1
	return out


# ----------------------------------------------------- sort, search, filter ----

## Items with `arrival` (the order they reached the pack) added, so "recent" has a stable key.
## `arrived` is the core's count; items without one come first, in the order the pack lists them.
static func with_arrival(items: Array) -> Array:
	var order := range(items.size())
	order.sort_custom(func(a, b):
		var aa := int(items[a].get("arrived", 0))
		var ba := int(items[b].get("arrived", 0))
		return aa < ba if aa != ba else a < b)
	var out := []
	for item in items:
		out.append((item as Dictionary).duplicate())
	for rank in order.size():
		out[order[rank]]["arrival"] = rank
	return out


## Sorted copy. `key`: type (default), name, recent (newest first); `reverse` flips it. Ties
## keep arrival order, so a sort is stable and a reversed one is its exact mirror.
static func sorted(items: Array, key: String, reverse: bool) -> Array:
	var out := items.duplicate()
	out.sort_custom(func(a, b): return _less(a, b, key))
	if reverse:
		out.reverse()
	return out


static func _less(a: Dictionary, b: Dictionary, key: String) -> bool:
	var an := item_name(a).to_lower()
	var bn := item_name(b).to_lower()
	var aa := int(a.get("arrival", 0))
	var ba := int(b.get("arrival", 0))
	match key:
		"name":
			if an != bn:
				return an < bn
		"recent":
			if aa != ba:
				return aa > ba
		_:
			var ar := type_rank(a)
			var br := type_rank(b)
			if ar != br:
				return ar < br
			if an != bn:
				return an < bn
	return aa < ba


static func matches_query(item: Dictionary, query: String) -> bool:
	var q := query.strip_edges().to_lower()
	return q == "" or item_name(item).to_lower().contains(q)


## The list the middle panel shows: tab, then search, then (slot-first) the slot filter,
## then sort. `slot_filter` -1 for none.
static func visible_items(items: Array, tab: String, query: String, slot_filter: int,
		sort_key: String, reverse: bool) -> Array:
	var kept := []
	for item in items:
		if not in_tab(item, tab) or not matches_query(item, query):
			continue
		if slot_filter >= 0 and not fits_slot(item, slot_filter):
			continue
		kept.append(item)
	return sorted(kept, sort_key, reverse)


## The list a slot chosen first shows (a mask test only; legality for a member is the core's):
## the base item's mask allows `slot`. Either hand lists every weapon, so a two-handed weapon
## shows under the left hand too; Equip then sends it to the right
## hand.
static func fits_slot(item: Dictionary, slot: int) -> bool:
	if slot < 0 or slot >= 32:
		return false
	var mask := int(item.get("equip_slots", 0))
	if is_hand_slot(slot):
		return (mask & WEAPON_MASK) != 0
	return (mask & (1 << slot)) != 0


static func is_hand_slot(slot: int) -> bool:
	return slot >= 0 and slot < 32 and ((1 << slot) & WEAPON_MASK) != 0


## The member can wear the item as the slot chosen first asks: in that slot, or for a hand in
## any slot the core allows (`choose_destination` then picks it). `legal` is `legal_slots`.
static func wearable_for_slot(legal: Array, slot: int) -> bool:
	return not legal.is_empty() if is_hand_slot(slot) else legal.has(slot)


## Slot-first order: items the member can wear in the slot first, the others after (greyed by
## the panel), each group keeping its order. `legal` maps item handle to bool.
static func legal_first(items: Array, legal: Dictionary) -> Array:
	var yes := []
	var no := []
	for item in items:
		if legal.get(int(item["item"]), true):
			yes.append(item)
		else:
			no.append(item)
	return yes + no


# ------------------------------------------------------------ selection ----

## The index of `item` in `items` (rows with an "item" handle), or -1.
static func index_of(items: Array, item: int) -> int:
	for i in items.size():
		if int(items[i]["item"]) == item:
			return i
	return -1


## The handle the selection becomes after the list changed: the same item if it is still
## listed, else -1 (never another item: the screen does not guess).
static func keep_selection(items: Array, selected: int) -> int:
	return selected if index_of(items, selected) >= 0 else -1


## A sensible first selection for a list with nothing selected: the first row, else -1.
static func first_selection(items: Array) -> int:
	return int(items[0]["item"]) if not items.is_empty() else -1


## `index` moved by `step` (+1/-1) around `count` entries; 0 for an empty set.
static func cycle(count: int, index: int, step: int) -> int:
	if count <= 0:
		return 0
	return posmod(index + step, count)


# --------------------------------------------------------- equip destination ----

## The legal slot numbers out of an `item_options()` answer, in the core's order.
static func legal_slots(options: Dictionary) -> Array[int]:
	var out: Array[int] = []
	if not options.get("ok", false):
		return out
	for row in options.get("slots", []):
		if row.get("legal", false):
			out.append(int(row["slot"]))
	return out


## Every slot the item goes in by its kind, legal for the member or not (the comparison shows what
## a member could not wear yet against what they wear there).
static func fitting_slots(options: Dictionary) -> Array[int]:
	var out: Array[int] = []
	if not options.get("ok", false):
		return out
	for row in options.get("slots", []):
		out.append(int(row["slot"]))
	return out


## Where "Equip" sends the item, always shown before the press (-1 when no slot is legal):
## a slot chosen first on the left wins when it is legal; one legal slot is that slot;
## several: the member's explicit choice, else the main hand when the item can go there
## (the default for weapons), else the first legal slot.
static func choose_destination(legal: Array, slot_first: int, explicit: int) -> int:
	if legal.is_empty():
		return -1
	if slot_first >= 0 and legal.has(slot_first):
		return slot_first
	if legal.size() == 1:
		return int(legal[0])
	if explicit >= 0 and legal.has(explicit):
		return explicit
	if legal.has(RIGHT_WEAPON):
		return RIGHT_WEAPON
	return int(legal[0])


## The card line for an off-hand weapon, from the adapter's `member_off_hand_weight`
## ("light", "normal" or "none"). A light one eases the main hand's two-weapon penalty
## by 2 (the core's rule); nothing eases the off hand's own. Empty for "none".
static func off_hand_weight_text(weight: String) -> String:
	match weight:
		"light":
			return "Light in the off hand: main-hand penalty 2 lower when dual-wielding."
		"normal":
			return "Not light in the off hand: full main-hand penalty when dual-wielding."
	return ""


## What putting an item in `slot` displaces. `worn` are the member's equipment rows
## (`slot`, plus the item row); `off_hand` the adapter's off-hand state ("item", "double",
## "empty"); `two_handed` the row's `two_handed` (the core's rule: a weapon that uses both
## hands empties the off hand when it goes in the main hand). Returns {"definite": [rows
## that return to the pack]}.
static func displaced(worn: Array, slot: int, off_hand: String, two_handed := false) -> Dictionary:
	var definite := []
	for row in worn:
		if int(row["slot"]) == slot:
			definite.append(row)
	if slot == RIGHT_WEAPON and two_handed and off_hand == "item":
		for row in worn:
			if int(row["slot"]) == LEFT_WEAPON:
				definite.append(row)
	return {"definite": definite}


## The text listing what an equip displaces, "" when nothing does.
static func displaced_text(d: Dictionary) -> String:
	var lines: Array[String] = []
	if not d["definite"].is_empty():
		var names: Array[String] = []
		for row in d["definite"]:
			names.append(item_name(row))
		lines.append("Returns to the pack: " + ", ".join(names))
	return "\n".join(lines)


## The toast after an equip: names the item and what went back to the pack.
static func equipped_toast(equipped: String, returned: Array) -> String:
	if returned.is_empty():
		return "Equipped %s." % equipped
	return "Equipped %s. Back in the pack: %s." % [equipped, ", ".join(returned)]


static func unequipped_toast(item_label: String) -> String:
	return "%s is back in the pack." % item_label


## Why the core refused an equip, from the command's reject reason (its debug form, such as
## `CannotEquip(InCombat)`). `InCombat` was added within protocol v39.
const EQUIP_REFUSAL_TEXT := {
	"InCombat": "Armour cannot be changed during a fight.",
	"NotProficient": "Not proficient with that.",
	"WrongBody": "That cannot be worn by this character.",
	"ClassLimit": "Not usable by this class.",
	"FeatLimit": "A required feat is missing.",
	"AlignmentLimit": "Not usable at this alignment.",
	"AbilityLimit": "An ability score is too low for it.",
	"OffHandBlocked": "Both hands are in use.",
	"SlotNotAllowed": "It does not go there.",
	"NonEquippable": "That cannot be equipped.",
}


static func equip_refusal_toast(reason: String) -> String:
	for key in EQUIP_REFUSAL_TEXT:
		if reason.contains("(%s)" % key):
			return EQUIP_REFUSAL_TEXT[key]
	return "Cannot equip that."


# ------------------------------------------------------------- summary / layout ----

## The short summary under the equipment, from a `character_sheet()` answer; no deltas.
static func summary_text(sheet: Dictionary) -> String:
	if not sheet.get("ok", false):
		return ""
	return "Defence %d   Attack +%d melee, +%d ranged\nHP %d/%d   FP %d/%d" % [
		int(sheet["defence"]), int(sheet["melee_attack_bonus"]), int(sheet["ranged_attack_bonus"]),
		int(sheet["hit_points"]), int(sheet["max_hit_points"]),
		int(sheet["force_points"]), int(sheet["max_force_points"])]


## A member's label: the sheet's name, else the tag, else "Player".
static func member_label(member: Dictionary, sheet: Dictionary) -> String:
	var n: String = sheet.get("name", "")
	if n != "":
		return n
	var tag: String = member.get("tag", "")
	if tag != "":
		return tag
	return "Player"


## The workspace rectangle and mode for a window of `viewport`: the kit's workspace (the height
## less margins, at most 16:9 wide, centred), and `overlay` true (the right card covers the list)
## at 1280x720 and below.
static func layout(viewport: Vector2) -> Dictionary:
	return {
		"rect": UI.workspace_rect(viewport),
		"overlay": viewport.x <= OVERLAY_MAX_WIDTH or viewport.y <= OVERLAY_MAX_HEIGHT,
	}


# ------------------------------------------------------------ item figures ----
# The card's figures (the adapter's `item_stats`, the core's numbers) and the difference to the
# item worn in the slot the pack item would go to. Pure presentation: the core supplied every
# number, this only lays them out and subtracts.

const GOOD_HEX := "#80ffb3"
const BAD_HEX := "#ff7a6b"


static func fmt_num(v: float) -> String:
	var t := "%.1f" % v
	return t.substr(0, t.length() - 2) if t.ends_with(".0") else t


static func fmt_signed(v: float) -> String:
	return ("+" if v > 0.0 else "") + fmt_num(v)


# One line: {"label", "text", "delta", "good"}; `delta` is "" when there is nothing to compare or
# the values are equal, `good` is 1 (better), -1 (worse) or 0.
static func _row(label: String, text: String, value: float, other: Variant, higher_is_better := true) -> Dictionary:
	var delta := ""
	var good := 0
	if other != null:
		var d := value - float(other)
		if absf(d) >= 0.05:
			delta = fmt_signed(d)
			good = 1 if (d > 0.0) == higher_is_better else -1
	return {"label": label, "text": text, "delta": delta, "good": good}


static func dice_text(stats: Dictionary) -> String:
	var t := "%dd%d" % [int(stats.get("dice_count", 0)), int(stats.get("dice_sides", 0))]
	var bonus := int(stats.get("damage_bonus", 0))
	if bonus != 0:
		t += " %s" % fmt_signed(float(bonus))
	var dice := String(stats.get("damage_bonus_dice", ""))
	if dice != "":
		t += " +%s" % dice
	return t


## The row of a weapon's whole damage in the member's hand (`stats["total"]`, the adapter's
## `weapon_total`) against the worn weapon's; {} without one.
static func total_row(stats: Dictionary, other: Variant) -> Dictionary:
	var t: Dictionary = stats.get("total", {})
	if not bool(t.get("ok", false)):
		return {}
	var text := "%d-%d  (avg %s)" % [int(t["min"]), int(t["max"]), fmt_num(float(t["avg"]))]
	if String(t.get("wielder", "")) != "":
		text += "  with %s" % t["wielder"]
	var o: Dictionary = other.get("total", {}) if other != null else {}
	return _row("Total damage", text, float(t["avg"]), o.get("avg") if bool(o.get("ok", false)) else null)


static func crit_text(stats: Dictionary) -> String:
	var from := int(stats.get("crit_from", 20))
	return ("%d-20" % from if from < 20 else "20") + " x%d" % int(stats.get("crit_multiplier", 2))


## The figure rows of an item against `other` (the worn item it would replace; {} for none).
## Weapons compare with weapons and armour with armour; anything else shows its own figures.
static func stat_rows(stats: Dictionary, other: Dictionary) -> Array:
	var rows: Array = []
	if not bool(stats.get("ok", false)):
		return rows
	var kind := String(stats.get("kind", "item"))
	var same := bool(other.get("ok", false)) and String(other.get("kind", "item")) == kind
	var o: Variant = other if same else null
	# An empty body slot compares as nothing worn: all of the armour is gain.
	if kind == "armour" and other.is_empty():
		o = {"defence": 0, "dex_cap": -1, "empty": true}
	match kind:
		"weapon":
			rows.append(_row("Damage", "%s  (avg %s)" % [dice_text(stats), fmt_num(float(stats["damage_avg"]))],
					float(stats["damage_avg"]), o.get("damage_avg") if o != null else null))
			var total := total_row(stats, o)
			if not total.is_empty():
				rows.append(total)
			var dtype := String(stats.get("damage_type", ""))
			rows.append({"label": "Type", "text": ("%s, %s" % [dtype, "ranged" if stats.get("ranged", false) else "melee"]) if dtype != "" else ("ranged" if stats.get("ranged", false) else "melee"), "delta": "", "good": 0})
			rows.append(_row("Attack", fmt_signed(float(stats.get("attack_bonus", 0))), float(stats.get("attack_bonus", 0)),
					o.get("attack_bonus") if o != null else null))
			var crit := crit_text(stats)
			if not total.is_empty():
				crit += "  (%d-%d damage)" % [int(stats["total"]["crit_min"]), int(stats["total"]["crit_max"])]
			rows.append(_row("Critical", crit, 0.0, null))
		"armour":
			rows.append(_row("Defence", str(int(stats["defence"])), float(stats["defence"]),
					o.get("defence") if o != null else null))
			var cap := int(stats.get("dex_cap", -1))
			# Only two capped armours are compared (no cap is simply better, and has no number).
			var cap_other: Variant = float(o.get("dex_cap")) if o != null and cap >= 0 and int(o.get("dex_cap", -1)) >= 0 else null
			var cap_row := _row("Dexterity cap", "none" if cap < 0 else "+%d" % cap, float(maxi(cap, 0)), cap_other)
			if o != null and not o.get("empty", false) and cap_other == null and (cap < 0) != (int(o.get("dex_cap", -1)) < 0):
				# No cap beats any cap.
				cap_row["delta"] = "no cap" if cap < 0 else "capped"
				cap_row["good"] = 1 if cap < 0 else -1
			rows.append(cap_row)
		_:
			if int(stats.get("attack_bonus", 0)) != 0:
				rows.append(_row("Attack", fmt_signed(float(stats["attack_bonus"])), float(stats["attack_bonus"]), null))
			if int(stats.get("defence_bonus", 0)) != 0:
				rows.append(_row("Defence", fmt_signed(float(stats["defence_bonus"])), float(stats["defence_bonus"]), null))
	if kind == "armour" and int(stats.get("defence_bonus", 0)) != 0:
		rows[0]["text"] += "  (base %d, %s from properties)" % [int(stats.get("base_defence", 0)), fmt_signed(float(stats["defence_bonus"]))]
	return rows



## BBCode for the card: the rows (label dim, delta green or red), then the property lines.
## `other_name` names what is compared against ("" when the slot is empty or nothing is).
static func stats_bbcode(rows: Array, props: Array, other_name: String, other_props: Variant = null,
		signs: Array = [], other_signs: Array = []) -> String:
	var lines: Array[String] = []
	for r in rows:
		var line := "[color=#809cb8]%s[/color]  %s" % [r["label"], r["text"]]
		if r["delta"] != "":
			var hex := GOOD_HEX if int(r["good"]) > 0 else BAD_HEX
			line += "  [color=%s]%s[/color]" % [hex, r["delta"]]
		lines.append(line)
	if other_name != "" and not rows.is_empty():
		lines.append("[color=#809cb8]compared with %s (worn)[/color]" % other_name)
	if other_props == null:
		for p in props:
			lines.append("[color=#809cb8]-[/color] %s" % p)
	else:
		for d in property_diff(props, other_props, signs, other_signs):
			var c := "#809cb8" if int(d["good"]) == 0 else (GOOD_HEX if int(d["good"]) > 0 else BAD_HEX)
			lines.append("[color=#809cb8]-[/color] [color=%s]%s[/color]" % [c, d["text"]])
	return "\n".join(lines)


## BBCode for only what changes from `before` to `stats` (two `item_stats` answers of one item):
## the figure rows whose value or text differs, with their delta, then the property lines that
## come, go or change. "" when nothing changes. The upgrade bench's preview uses it (
## unchanged figures beside the preview were noise).
static func changes_bbcode(stats: Dictionary, before: Dictionary) -> String:
	var was := {}
	for r in stat_rows(before, {}):
		was[r["label"]] = r["text"]
	var rows: Array = []
	for r in stat_rows(stats, before):
		if r["delta"] != "" or String(was.get(r["label"], "")) != String(r["text"]):
			rows.append(r)
	var lines: Array[String] = []
	var figures := stats_bbcode(rows, [], "", [])
	if figures != "":
		lines.append(figures)
	for d in property_diff(stats.get("properties", []), before.get("properties", []),
			stats.get("property_signs", []), before.get("property_signs", [])):
		if int(d["good"]) != 0:
			var c := GOOD_HEX if int(d["good"]) > 0 else BAD_HEX
			lines.append("[color=#809cb8]-[/color] [color=%s]%s[/color]" % [c, d["text"]])
	return "\n".join(lines)


## The row worn in the slot an item would go to, for the comparison line: `options` is the
## `item_options()` answer, `worn` the member's equipment rows, `slot_first` a slot chosen first
## (-1 for none). {} when no slot is legal or the slot is empty.
static func compare_target(options: Dictionary, worn: Array, slot_first: int, explicit := -1) -> Dictionary:
	var dest := choose_destination(legal_slots(options), slot_first, explicit)
	if dest < 0:
		dest = choose_destination(fitting_slots(options), slot_first, explicit)
	if dest < 0:
		return {}
	for r in worn:
		if int(r["slot"]) == dest:
			return r
	return {}


## The property lines of an item against the worn item's (`other_props`, text lines from
## `item_stats`; [] for nothing worn): [{text, good}] with `good` 1 (better), -1 (worse) or 0
## (same). A line ending in a number matches the other's line with the same wording, and shows
## "(was N)"; the wording is the core's, only the trailing number is read here. `signs` and
## `other_signs` are the core's `property_signs` for the two lists (1 a higher number is better,
## -1 a penalty: a higher magnitude is worse, having it is bad, 0 or missing: read as a benefit).
static func property_diff(props: Array, other_props: Array, signs: Array = [], other_signs: Array = []) -> Array:
	var out: Array = []
	var re := RegEx.new()
	re.compile("^(.*?)([+-]?[0-9]+)[ ]*$")
	var other_keys: Dictionary = {}
	var other_left: Array = []  # indices into other_props not yet matched
	for j in other_props.size():
		other_left.append(j)
		var m := re.search(String(other_props[j]))
		if m != null:
			other_keys[j] = [m.get_string(1), int(m.get_string(2))]
	for i in props.size():
		var text := String(props[i])
		var sign_i: int = int(signs[i]) if i < signs.size() else 0
		var same := -1
		for k in other_left.size():
			if String(other_props[other_left[k]]) == text:
				same = k
				break
		if same >= 0:
			other_left.remove_at(same)
			out.append({"text": text, "good": 0})
			continue
		var m := re.search(text)
		var matched := -1
		if m != null:
			for k in other_left.size():
				var ok: Variant = other_keys.get(other_left[k])
				if ok != null and ok[0] == m.get_string(1):
					matched = k
					break
		if matched >= 0:
			var was: int = other_keys[other_left[matched]][1]
			var now := int(m.get_string(2))
			other_left.remove_at(matched)
			var good := 1 if now > was else (-1 if now < was else 0)
			if sign_i < 0:
				good = 1 if absi(now) < absi(was) else (-1 if absi(now) > absi(was) else 0)
			out.append({"text": "%s  (was %d)" % [text, was], "good": good})
		else:
			out.append({"text": "%s  (new)" % text, "good": -1 if sign_i < 0 else 1})
	for j in other_left:
		var sign_j: int = int(other_signs[j]) if j < other_signs.size() else 0
		out.append({"text": "%s  (lost)" % other_props[j], "good": 1 if sign_j < 0 else -1})
	return out
