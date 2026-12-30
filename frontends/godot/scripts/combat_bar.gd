# SPDX-License-Identifier: GPL-3.0-or-later
#
# The action bar's slots and the quick items (ADR-0047).
# Pure data, no nodes: the HUD draws it.
#
# Automatic layout, until a character is customised: Attack, one slot per attack mode (feat)
# the leader has (greyed when the weapon in hand does not fit it), then one slot per Force
# power the leader knows, in the order the core's `Query::Powers` gives, while keys remain
# (ten slots hold keys action_bar_1..10). A character who knows no power has no Force slots at
# all. Powers past the tenth slot are in the K panel (K). Slots hold their position: a layout
# is built once per leader and kept while any party member is in combat, and rebuilt only
# between fights when what the leader knows has changed.
#
# Customised layout (the bar picker, bar_picker.gd): each character has ten slots, each holding
# an id ("attack", "mode:<word>", "power:<spell>") or nothing. The stored layout is used
# exactly: slots show up to the last filled one, empty ones between are dim placeholders that
# keep their key, so a position never shifts. An id the character cannot use now (a mode they
# lack, a power they no longer know) keeps its place, greyed, with the label it had. A power
# learned afterwards takes the first empty slot, once: a per-character "seen" list stops one
# the player removed from coming back. The bar only chooses which already-legal command a key
# sends; the core still accepts or refuses it. An explicit edit applies at once, in a fight
# too; only the automatic reshuffling waits.
#
# Storage is a frontend preference, not a save: `user://action_bars.cfg` (ConfigFile), a
# section per character ("player" for the player character, else the member's tag). A missing,
# corrupt or malformed file or section is ignored and that character gets the automatic layout.
# `path` is injectable so smokes never touch the real file.
#
# Quick items come from `world.quickbar()` and are grouped by the core's `group` word and nothing
# else: no item is named here. There is one slot per group, in a fixed order: healing (V), stims
# (B, T in Classic), grenades (G), shields (H), other (no key). A group appears once an item of it
# has been seen this session, and then keeps its place: when all its items run out the slot is
# greyed with a count of 0, so slots never shuffle. A slot shows and uses its default item: the
# one the player chose (set_quick_default, stored per party in the "quick" section of the same
# file, never per character), else the first item in the core's order that is in stock. A chosen
# item that runs out is remembered; the slot falls to the next in stock and returns to the chosen
# one when it is restocked. The slot also lists all its members for the HUD's hover row.
#
# A slot offers only the items the leader's body can use: each row's `body` ("droid", "living"
# or "" for anyone, the base item's `droidorhuman`, the same rule in both games) against
# `world.leader_is_droid()`. So a droid leading gets the repair kits on V and the living the
# medpacs, and a droid's slot B (stims, for the living only) stays greyed. A pick of an item made
# for one body is stored for that body ("healing/droid", "healing/living"), a pick of an item for
# anyone under the group; the body's own pick wins. A slot with nothing the leader can use keeps
# its place, greyed, with `fits` false.
#
# Force powers are grouped by line the same way (ADR-0047 amendment 7): the core gives each
# power a `line` (the first power of its `spells.2da` prerequisites chain) and a `tier`, and the
# bar has one slot per line, id "power:<line>". The slot casts its default: the tier the player
# chose for that character (set_power_default, stored in the "power_lines" section as
# "<character>/<line>"), else the highest tier known. The slot lists the line's powers, lowest
# tier first, for the HUD's hover column, which puts the best at the bottom, next to the slot.
# An older stored id naming a higher tier is read as its line.
extends RefCounted

const MAX_KEYED := 10

const MODE_LABELS := {
	"flurry": "Flurry",
	"rapid-shot": "Rapid Shot",
	"power-attack": "Power Attack",
	"critical-strike": "Crit. Strike",
	"sniper-shot": "Sniper Shot",
	"power-blast": "Power Blast",
}

const DEFAULT_PATH := "user://action_bars.cfg"

## The file the stored layouts live in. Set it before the first use (a smoke points it elsewhere).
var path := DEFAULT_PATH

# {leader entity index: {"sig": String, "slots": Array}}: the automatic layouts.
var _layouts := {}
# The stored layouts: {character key: {"slots": 10 ids ("" for empty), "seen": [power ids], "labels": {id: label}}}.
var _custom := {}
var _loaded := false
# The quick-item slots seen so far: the members, each {"key": "base:power", "group", "base_item", "power", "item", "hostile", "thrown", "self_only", "name", "icon", "count"}
var _quick: Array = []
# The chosen default per group: {group: member key "base:power"}, and per group and body
# ("healing/droid", "healing/living") for an item made for one body.
var _quick_choice := {}
# Whether the leader was a droid at the last `quick_items`.
var _leader_droid := false
# The chosen tier per character and power line: {"<character>/<line>": spell}.
var _power_choice := {}

const POWER_SECTION := "power_lines"


## Forgets every automatic layout (a new module or a restore). Customised layouts are stored
## preferences and stay.
func reset() -> void:
	_layouts = {}
	_quick = []


# ---- the action bar ----

## The character key a stored layout is filed under: "player" for the player character, else
## the member's tag (an entity number for a member with none).
static func character_key(row: Dictionary) -> String:
	if bool(row.get("player", false)):
		return "player"
	var tag := str(row.get("tag", ""))
	return tag if tag != "" else "member-%d" % int(row.get("entity", -1))


## The slots of `leader`'s bar. Each: {"id", "kind" ("attack"|"mode"|"power"|"empty"), "label",
## "key_index" (1-based, 0 when it has no key), "mode" or "spell", "hostile", "cost",
## "enabled", "icon"}. `in_combat` freezes an automatic layout and keeps a new power out of a
## customised one. `key` is the character's key (character_key): with a stored layout the bar
## is that layout exactly, else the automatic one.
func slots(world: Object, leader: int, in_combat: bool, key := "") -> Array:
	if key != "" and not _data(key).is_empty():
		return _custom_slots(world, key, in_combat, false)
	return _auto_slots(world, leader, in_combat, key)


## Exactly ten slots, empty placeholders included (the picker's row).
func ten(world: Object, leader: int, key: String, in_combat: bool) -> Array:
	var out: Array
	if not _data(key).is_empty():
		out = _custom_slots(world, key, in_combat, true)
	else:
		out = _auto_slots(world, leader, in_combat, key).duplicate()
	while out.size() < MAX_KEYED:
		out.append(_empty(out.size() + 1))
	return out.slice(0, MAX_KEYED)


func _auto_slots(world: Object, leader: int, in_combat: bool, key := "") -> Array:
	var modes: Array = world.attack_modes()
	var powers := bar_powers(world)
	var lines := power_lines(powers)
	var sig := _signature(modes, powers)
	var kept: Dictionary = _layouts.get(leader, {})
	if kept.is_empty() or (kept["sig"] != sig and not in_combat):
		kept = {"sig": sig, "slots": _build(modes, lines, key)}
		_layouts[leader] = kept
	# Live flags on the frozen layout.
	var by_mode := {}
	for m in modes:
		by_mode[m["mode"]] = m
	var by_line := {}
	for g in lines:
		by_line[int(g["line"])] = g
	for s in kept["slots"]:
		match s["kind"]:
			"attack":
				s["enabled"] = true
				s["icon"] = world.leader_weapon_icon()
			"mode":
				var m: Dictionary = by_mode.get(s["mode"], {})
				s["enabled"] = not m.is_empty() and bool(m["fits"])
			"power":
				# The line's default can change (a tier chosen or learned) without a rebuild.
				var g: Dictionary = by_line.get(int(s.get("line", s["spell"])), {})
				if g.is_empty():
					s["enabled"] = false
				else:
					var fresh := _line_entry(key, g)
					for field in ["spell", "label", "cost", "hostile", "enabled", "blocked", "icon", "members"]:
						s[field] = fresh[field]
	return kept["slots"]


func _signature(modes: Array, powers: Array) -> String:
	var parts: PackedStringArray = []
	for m in modes:
		parts.append(str(m["mode"]))
	parts.append("|")
	for p in powers:
		parts.append(str(int(p["spell"])))
	return ",".join(parts)


func _build(modes: Array, lines: Array, key: String) -> Array:
	var out: Array = [{"id": "attack", "kind": "attack", "label": "Attack", "hostile": true, "enabled": true, "icon": ""}]
	for m in modes:
		out.append(_mode_entry(m))
	for g in lines:
		if out.size() >= MAX_KEYED:
			break
		out.append(_line_entry(key, g))
	for i in out.size():
		out[i]["key_index"] = i + 1 if i < MAX_KEYED else 0
	return out


func _mode_entry(m: Dictionary) -> Dictionary:
	return {"id": "mode:%s" % m["mode"], "kind": "mode", "mode": m["mode"], "label": MODE_LABELS.get(m["mode"], m["mode"]),
		"hostile": true, "enabled": bool(m["fits"]), "icon": str(m.get("icon", ""))}


func _power_entry(p: Dictionary) -> Dictionary:
	return {"id": "power:%d" % int(p["spell"]), "kind": "power", "spell": int(p["spell"]), "label": str(p["label"]),
		"hostile": bool(p["hostile"]), "cost": int(p["cost"]), "enabled": bool(p["affordable"]) and str(p.get("blocked", "")) == "", "blocked": str(p.get("blocked", "")),
		"icon": str(p.get("icon", ""))}


## The line a power row belongs to: the core's `line`, else the power itself.
static func line_of(p: Dictionary) -> int:
	return int(p.get("line", p["spell"]))


## The leader's powers that can go on a bar or the Force wheel: all but those only a conversation
## checks for (`conversation`, ADR-0047 amendment 8), which do nothing when cast.
static func bar_powers(world: Object) -> Array:
	return world.leader_powers().filter(func(p: Dictionary) -> bool: return not bool(p.get("conversation", false)))


## Power rows grouped by line, the lines in the order their first power comes in `powers`:
## [{"line", "members": the rows, lowest tier first}].
static func power_lines(powers: Array) -> Array:
	var order: Array = []
	var by := {}
	for p in powers:
		var l := line_of(p)
		if not by.has(l):
			by[l] = []
			order.append(l)
		by[l].append(p)
	var out: Array = []
	for l in order:
		var members: Array = by[l]
		members.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			return [int(a.get("tier", 0)), int(a["spell"])] < [int(b.get("tier", 0)), int(b["spell"])])
		out.append({"line": l, "members": members})
	return out


# A line's slot: the default member's fields, id "power:<line>", and every member (lowest tier
# first) as a power entry with its "tier".
func _line_entry(key: String, g: Dictionary) -> Dictionary:
	var members: Array = g["members"]
	var e := _power_entry(_line_default(key, int(g["line"]), members))
	e["id"] = "power:%d" % int(g["line"])
	e["line"] = int(g["line"])
	var listed: Array = []
	for m in members:
		var me := _power_entry(m)
		me["tier"] = int(m.get("tier", 0))
		listed.append(me)
	e["members"] = listed
	return e


# A line's default: the tier chosen for this character while they know it, else the highest.
func _line_default(key: String, line: int, members: Array) -> Dictionary:
	_ensure_loaded()
	var want := int(_power_choice.get(_choice_key(key, line), -1))
	for m in members:
		if int(m["spell"]) == want:
			return m
	return members[members.size() - 1]


func _choice_key(key: String, line: int) -> String:
	return "%s/%d" % [_clean(key if key != "" else "player"), line]


## Makes power `spell` the default of line `line` on character `key`'s bar, and stores it.
func set_power_default(key: String, line: int, spell: int) -> void:
	_ensure_loaded()
	_power_choice[_choice_key(key, line)] = spell
	save()


## The tier chosen for a line (-1 when none was).
func power_default(key: String, line: int) -> int:
	_ensure_loaded()
	return int(_power_choice.get(_choice_key(key, line), -1))


func _empty(key_index: int) -> Dictionary:
	return {"id": "", "kind": "empty", "label": "", "hostile": false, "enabled": false, "icon": "", "key_index": key_index, "custom": true}


## The label of power `spell` in the leader's list, else "Power".
func power_label(world: Object, spell: int) -> String:
	for p in world.leader_powers():
		if int(p["spell"]) == spell:
			return str(p["label"])
	return "Power"


# ---- what can go on the bar ----

## Everything the leader can put on the bar, in order: Attack, every attack mode they have
## ("fits" false when the weapon in hand does not suit it), then one entry per power line they
## know (showing character `key`'s default tier). Each entry is a slot dictionary plus "section"
## ("attack", "force_hostile" or "force_support").
func catalog(world: Object, key := "") -> Array:
	var out: Array = []
	out.append({"id": "attack", "kind": "attack", "label": "Attack", "hostile": true, "enabled": true,
		"icon": str(world.leader_weapon_icon()), "section": "attack", "fits": true})
	for m in world.attack_modes():
		var e := _mode_entry(m)
		e["section"] = "attack"
		e["fits"] = bool(m["fits"])
		out.append(e)
	for g in power_lines(bar_powers(world)):
		var e := _line_entry(key, g)
		e["section"] = "force_hostile" if bool(e["hostile"]) else "force_support"
		e["fits"] = true
		out.append(e)
	return out


## Whether an id is well formed: "attack", "mode:<word>" or "power:<number>". {} when not,
## else {"kind", "mode" or "spell"}.
static func parse_id(id: String) -> Dictionary:
	if id == "attack":
		return {"kind": "attack"}
	if id.begins_with("mode:") and id.length() > 5:
		return {"kind": "mode", "mode": id.substr(5)}
	if id.begins_with("power:") and id.substr(6).is_valid_int():
		return {"kind": "power", "spell": id.substr(6).to_int()}
	return {}


# ---- a customised layout ----

func is_custom(key: String) -> bool:
	return not _data(key).is_empty()


func _custom_slots(world: Object, key: String, in_combat: bool, full: bool) -> Array:
	var d := _data(key)
	var known := {}
	for e in catalog(world, key):
		known[e["id"]] = e
	var changed := _lines_from_tiers(world, d)
	if not in_combat:
		# A line learned since: the first empty slot, once. A higher tier of a line already
		# seen adds nothing: the line's slot takes it as its default.
		for p in bar_powers(world):
			var pid := "power:%d" % line_of(p)
			if not d["seen"].has(pid):
				d["seen"].append(pid)
				changed = true
				var free: int = d["slots"].find("")
				if free >= 0 and not d["slots"].has(pid):
					d["slots"][free] = pid
	for id in d["slots"]:
		if id != "" and known.has(id) and d["labels"].get(id, "") != known[id]["label"]:
			d["labels"][id] = known[id]["label"]
			changed = true
	if changed:
		save()
	var last := MAX_KEYED - 1
	if not full:
		last = -1
		for i in MAX_KEYED:
			if d["slots"][i] != "":
				last = i
	var out: Array = []
	for i in last + 1:
		var id: String = d["slots"][i]
		var s: Dictionary
		if id == "":
			s = _empty(i + 1)
		elif known.has(id):
			s = known[id].duplicate()
		else:
			s = _absent(id, str(d["labels"].get(id, "")))
		s["key_index"] = i + 1
		s["custom"] = true
		out.append(s)
	return out


# A stored id naming a power that is not the first of its line (a layout from before lines were
# grouped) becomes its line's id; a second slot of the same line is emptied, and so is one that
# holds a conversation power (a layout from before those were left out). True when changed.
func _lines_from_tiers(world: Object, d: Dictionary) -> bool:
	var line_of_spell := {}
	var talk := {}
	for p in world.leader_powers():
		line_of_spell[int(p["spell"])] = line_of(p)
		if bool(p.get("conversation", false)):
			talk[int(p["spell"])] = true
	var changed := false
	for i in MAX_KEYED:
		var parsed := parse_id(str(d["slots"][i]))
		if parsed.get("kind", "") != "power" or not line_of_spell.has(int(parsed["spell"])):
			continue
		if talk.has(int(parsed["spell"])):
			d["slots"][i] = ""
			changed = true
			continue
		var lid := "power:%d" % int(line_of_spell[int(parsed["spell"])])
		if lid != d["slots"][i]:
			d["slots"][i] = "" if d["slots"].has(lid) else lid
			changed = true
	return changed


# An id the character cannot use now keeps its place, greyed, with the label it had.
func _absent(id: String, label: String) -> Dictionary:
	var parsed := parse_id(id)
	var s := {"id": id, "kind": parsed.get("kind", "attack"), "enabled": false, "hostile": true, "icon": "", "label": label}
	if label == "":
		s["label"] = MODE_LABELS.get(parsed.get("mode", ""), "Power" if s["kind"] == "power" else "Attack")
	for k in ["mode", "spell"]:
		if parsed.has(k):
			s[k] = parsed[k]
	return s


## The ten ids of a character's bar as it stands ("" for an empty slot).
func layout(world: Object, leader: int, key: String, in_combat: bool) -> Array:
	var out: Array = []
	for s in ten(world, leader, key, in_combat):
		out.append(s["id"])
	return out


# Makes the character's bar a stored one (from what it shows now) so that an edit has
# something to change. The powers known now count as seen.
func _begin(world: Object, leader: int, key: String, in_combat: bool) -> Dictionary:
	var d := _data(key)
	if not d.is_empty():
		return d
	d = {"slots": layout(world, leader, key, in_combat), "seen": [], "labels": {}}
	for p in bar_powers(world):
		var pid := "power:%d" % line_of(p)
		if not d["seen"].has(pid):
			d["seen"].append(pid)
	for e in catalog(world, key):
		d["labels"][e["id"]] = e["label"]
	_custom[_clean(key)] = d
	return d


## Puts `id` in slot `slot` (0-based). An id already on the bar moves; whatever the slot held
## leaves the bar. False for a bad slot or id. Written at once; applies in a fight too.
func assign(world: Object, leader: int, key: String, slot: int, id: String, in_combat := false) -> bool:
	if slot < 0 or slot >= MAX_KEYED or parse_id(id).is_empty():
		return false
	var d := _begin(world, leader, key, in_combat)
	var at: int = d["slots"].find(id)
	if at >= 0:
		d["slots"][at] = ""
	d["slots"][slot] = id
	for e in catalog(world, key):
		if e["id"] == id:
			d["labels"][id] = e["label"]
	save()
	return true


## Swaps slots `a` and `b`; with one empty the other moves.
func swap(world: Object, leader: int, key: String, a: int, b: int, in_combat := false) -> bool:
	if a < 0 or b < 0 or a >= MAX_KEYED or b >= MAX_KEYED:
		return false
	var d := _begin(world, leader, key, in_combat)
	var held: String = d["slots"][a]
	d["slots"][a] = d["slots"][b]
	d["slots"][b] = held
	save()
	return true


## Empties slot `slot`.
func clear_slot(world: Object, leader: int, key: String, slot: int, in_combat := false) -> bool:
	if slot < 0 or slot >= MAX_KEYED:
		return false
	var d := _begin(world, leader, key, in_combat)
	d["slots"][slot] = ""
	save()
	return true


## Forgets a character's stored layout: the automatic one comes back.
func reset_character(key: String) -> void:
	_ensure_loaded()
	_custom.erase(_clean(key))
	_layouts = {}
	save()


# ---- storage ----

func _clean(key: String) -> String:
	return key.replace("[", "_").replace("]", "_").replace("\n", "_").replace("\r", "_").replace("\"", "_")


func _data(key: String) -> Dictionary:
	_ensure_loaded()
	return _custom.get(_clean(key), {})


func _ensure_loaded() -> void:
	if _loaded:
		return
	_loaded = true
	_custom = {}
	_quick_choice = {}
	_power_choice = {}
	if not FileAccess.file_exists(path):
		return
	var cfg := ConfigFile.new()
	if cfg.load(path) != OK:
		return
	for section in cfg.get_sections():
		if section == QUICK_SECTION:
			for g in QUICK_GROUPS:
				for k in [g, g + "/droid", g + "/living"]:
					var v = cfg.get_value(section, k, "")
					if v is String and v != "":
						_quick_choice[k] = v
			continue
		if section == POWER_SECTION:
			for k in cfg.get_section_keys(section):
				var v = cfg.get_value(section, k, -1)
				if v is int and v >= 0:
					_power_choice[k] = v
			continue
		var d := _read_section(cfg, section)
		if not d.is_empty():
			_custom[section] = d


# One stored character, or {} when it is malformed.
func _read_section(cfg: ConfigFile, section: String) -> Dictionary:
	if not cfg.has_section_key(section, "slots"):
		return {}
	var stored = cfg.get_value(section, "slots")
	if not (stored is Array) or stored.size() > MAX_KEYED:
		return {}
	var slots: Array = []
	for i in MAX_KEYED:
		var id = stored[i] if i < stored.size() else ""
		if not (id is String):
			return {}
		if id != "" and (parse_id(id).is_empty() or slots.has(id)):
			return {}
		slots.append(id)
	var seen: Array = []
	var stored_seen = cfg.get_value(section, "seen", [])
	if stored_seen is Array:
		for id in stored_seen:
			if id is String and not parse_id(id).is_empty():
				seen.append(id)
	var labels := {}
	var stored_labels = cfg.get_value(section, "labels", {})
	if stored_labels is Dictionary:
		for id in stored_labels:
			if id is String and stored_labels[id] is String:
				labels[id] = stored_labels[id]
	return {"slots": slots, "seen": seen, "labels": labels}


## Writes every stored layout. A write that fails is ignored: the bar still works this run.
func save() -> void:
	_ensure_loaded()
	var cfg := ConfigFile.new()
	for key in _custom:
		if key == QUICK_SECTION or key == POWER_SECTION:
			continue
		cfg.set_value(key, "slots", _custom[key]["slots"])
		cfg.set_value(key, "seen", _custom[key]["seen"])
		cfg.set_value(key, "labels", _custom[key]["labels"])
	for g in _quick_choice:
		cfg.set_value(QUICK_SECTION, g, _quick_choice[g])
	for k in _power_choice:
		cfg.set_value(POWER_SECTION, k, _power_choice[k])
	cfg.save(path)


# ---- quick items ----

## The groups in slot order, with their key index (V 1, B 2, G 3, H 4, none 0).
const QUICK_GROUPS := ["healing", "stims", "grenades", "shields", "mines", "other"]
const QUICK_KEY_INDEX := {"healing": 1, "stims": 2, "grenades": 3, "shields": 4, "mines": 0, "other": 0}
const QUICK_SECTION := "quick"
const MINE_BASE := -1   # the base item of a mine's entry: the item's own is not needed


## The group an entry belongs to: the core's word, else a guess from its flags.
static func quick_group_of(e: Dictionary) -> String:
	var g := str(e.get("group", ""))
	if QUICK_GROUPS.has(g):
		return g
	if bool(e.get("healing", false)):
		return "healing"
	if bool(e.get("hostile", false)) and bool(e.get("thrown", false)):
		return "grenades"
	return "other"


## Updates the quick slots from the query and returns them: one per group seen so far, in the
## fixed group order. Each has "group", "key_index", "members" (the group's items the leader's
## body can use, in data order, each with "key", "count", "item", "body", ...), "total", "fits"
## (false when the leader can use none of them), and the default member's fields copied flat
## ("key", "item", "name", "icon", "count", "hostile", "thrown", "power", "base_item"). A slot
## that does not fit shows its first item with a count of 0.
func quick_items(world: Object) -> Array:
	_ensure_loaded()
	_leader_droid = world.has_method("leader_is_droid") and bool(world.leader_is_droid())
	var live := {}
	for e in world.quickbar() + _mine_entries(world):
		var key := "%d:%d" % [int(e["base_item"]), int(e["power"])]
		live[key] = true
		var found := false
		for m in _quick:
			if m["key"] == key:
				m["count"] = int(e["count"])
				m["item"] = int(e["item"])
				m["name"] = str(e["name"])
				m["icon"] = str(e["icon"])
				m["body"] = str(e.get("body", ""))
				found = true
		if not found:
			_quick.append({"key": key, "group": quick_group_of(e), "base_item": int(e["base_item"]),
				"power": int(e["power"]), "count": int(e["count"]), "item": int(e["item"]),
				"hostile": bool(e["hostile"]), "thrown": bool(e["thrown"]),
				"self_only": bool(e.get("self_only", false)), "body": str(e.get("body", "")),
				"name": str(e["name"]), "icon": str(e["icon"])})
	for m in _quick:
		if not live.has(m["key"]):
			m["count"] = 0
	var out: Array = []
	for g in QUICK_GROUPS:
		var seen: Array = _quick.filter(func(m: Dictionary) -> bool: return m["group"] == g)
		if seen.is_empty():
			continue
		# The core's order (base item, then power), whatever order the kinds were first seen in.
		seen.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			return [int(a["base_item"]), int(a["power"])] < [int(b["base_item"]), int(b["power"])])
		var members: Array = seen.filter(func(m: Dictionary) -> bool: return fits_body(m, _leader_droid))
		var total := 0
		for m in members:
			total += int(m["count"])
		var slot := {"group": g, "key_index": int(QUICK_KEY_INDEX[g]), "members": members, "total": total,
			"fits": not members.is_empty()}
		var d: Dictionary = _default_member(g, members) if not members.is_empty() else seen[0]
		for field in ["key", "base_item", "power", "item", "name", "icon", "count", "hostile", "thrown", "self_only"]:
			slot[field] = d[field]
		if members.is_empty():
			slot["count"] = 0
		slot["healing"] = g == "healing"
		out.append(slot)
	return out


# The mines of the pack as quick entries: they have no power, so their type stands for it.
func _mine_entries(world: Object) -> Array:
	if not world.has_method("mines"):
		return []
	return world.mines().map(func(m: Dictionary) -> Dictionary:
		return {"base_item": MINE_BASE, "power": int(m["trap_type"]), "count": int(m["count"]), "item": int(m["item"]),
			"hostile": false, "thrown": false, "self_only": true, "body": "", "group": "mines",
			"name": str(m["name"]), "icon": str(m["icon"])})


## Whether a member's item fits the leader's body: an item for anyone always, one made for
## droids only a droid, one for the living only the living.
static func fits_body(m: Dictionary, droid: bool) -> bool:
	var body := str(m.get("body", ""))
	return body == "" or (body == "droid") == droid


## Whether the leader was a droid at the last `quick_items`.
func leader_droid() -> bool:
	return _leader_droid


# The stored key of a group's pick for the leader's body.
func _body_choice_key(group: String) -> String:
	return group + ("/droid" if _leader_droid else "/living")


# The default of a group: the stored choice while it has stock (the body's own pick first, then
# the group's), else the first member with stock, else the stored choice (or the first member)
# greyed.
func _default_member(group: String, members: Array) -> Dictionary:
	var chosen: Dictionary = {}
	for want in [str(_quick_choice.get(_body_choice_key(group), "")), str(_quick_choice.get(group, ""))]:
		for m in members:
			if m["key"] == want:
				if int(m["count"]) > 0:
					return m
				if chosen.is_empty():
					chosen = m
	for m in members:
		if int(m["count"]) > 0:
			return m
	return chosen if not chosen.is_empty() else members[0]


## Makes member `key` ("base:power") the group's default, and stores it: for the leader's body
## when the item is made for one body, else for the group (and the body's own pick is dropped,
## so the new one shows). The leader is the one of the last `quick_items`, which built the row
## the pick came from.
func set_quick_default(group: String, key: String) -> void:
	_ensure_loaded()
	if not QUICK_GROUPS.has(group):
		return
	var body := ""
	for m in _quick:
		if m["key"] == key:
			body = str(m.get("body", ""))
	if body == "":
		_quick_choice[group] = key
		_quick_choice.erase(_body_choice_key(group))
	else:
		_quick_choice[group + "/" + body] = key
	save()


## The stored default of a group for the leader's body ("" when none was chosen).
func quick_default_key(group: String) -> String:
	_ensure_loaded()
	return str(_quick_choice.get(_body_choice_key(group), _quick_choice.get(group, "")))


## The quick slot a key index (1 V, 2 B, 3 G, 4 H) belongs to, or {}.
func quick_for_key(world: Object, key_index: int) -> Dictionary:
	for q in quick_items(world):
		if int(q["key_index"]) == key_index:
			return q
	return {}


# ---- activating ----

## What pressing slot `slot` does on `target` (an entity index, or -1 for none): sends the
## command through `commands` and returns "sent", or "arm" when it needs a target the player
## has not picked, or "" when it did nothing. `shift` makes an attack or a feat join the queue;
## without it they replace an attack that has not started (ADR-0047 amendment 2). Powers are
## orders anyway.
func activate(slot: Dictionary, target: int, shift: bool, commands: RefCounted) -> String:
	match slot["kind"]:
		"attack":
			if target < 0:
				return "arm"
			return "sent" if commands.attack(target, shift) >= 0 else ""
		"mode":
			if target < 0:
				return "arm"
			return "sent" if commands.mode(str(slot["mode"]), target, shift) >= 0 else ""
		"power":
			if not bool(slot["hostile"]):
				# A help power is cast on the leader itself.
				return "sent" if commands.power(int(slot["spell"]), -1, true) >= 0 else ""
			if target < 0:
				return "arm"
			return "sent" if commands.power(int(slot["spell"]), target, true) >= 0 else ""
	return ""


## What pressing quick slot `q` does: a friendly item is used on `target_member` (-1: the
## leader) at once; a mine is laid where the leader stands; a hostile (thrown) one is always aimed first ("arm"), so that its reach shows.
func activate_quick(q: Dictionary, commands: RefCounted, target_member: int = -1) -> String:
	if int(q["count"]) <= 0:
		return ""
	if str(q["group"]) == "mines":
		return "sent" if commands.lay(int(q["item"])) >= 0 else ""
	if not bool(q["hostile"]):
		return "sent" if commands.item(int(q["item"]), target_member, false) >= 0 else ""
	return "arm"
