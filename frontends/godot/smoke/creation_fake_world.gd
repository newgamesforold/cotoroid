# SPDX-License-Identifier: GPL-3.0-or-later
#
# A stand-in CotoroidWorld for the character creator's smokes (smoke/creation_smoke.gd and
# smoke/character_creation.gd). It answers the creation calls of the adapter contract
# (creation_view, creation_check, creation_args, creation_header, random_name, player_body,
# gui_icon) from small synthetic tables written here, with the creation rules in miniature:
# point buy 8..18 from 30 points (a step costs the score's modifier, at least 1), skill points
# max(1, base / 2 + Int modifier) x 4, class skills 1 point and cap 4, cross-class 2 and cap 2,
# a fill-to-cap template in a per-class order, one feat pick with a prerequisite, a name of
# at most 18 characters. No game content: every name is invented. It is a Node so the title
# scene can hold it as its world (title.gd `world_override`).
extends Node

var config_file := ""
## Every creation_args call, for the smokes.
var args_calls := 0

# label, name, hit die, skill point base, default abilities (30 points each), class skills,
# recommended skill order, granted feats, recommended feat order.
const CLASSES := [
	{"row": 0, "label": "Soldier", "name": "Trooper", "hit_die": 10, "base": 2,
		"abilities": [16, 14, 14, 10, 12, 10], "class_skills": [1, 2, 7], "reco": [7, 1, 2, 3, 5, 0, 4],
		"granted": [40, 41], "recom": [12, 10, 11]},
	{"row": 1, "label": "Scout", "name": "Ranger", "hit_die": 8, "base": 6,
		"abilities": [12, 16, 12, 14, 14, 8], "class_skills": [0, 1, 2, 3, 7], "reco": [0, 2, 3, 1, 7, 5, 4],
		"granted": [40, 42], "recom": [10, 11, 13]},
	{"row": 2, "label": "Scoundrel", "name": "Rogue", "hit_die": 6, "base": 8,
		"abilities": [10, 14, 12, 14, 10, 16], "class_skills": [1, 2, 4, 5, 6], "reco": [4, 2, 5, 1, 7, 3, 0],
		"granted": [41, 43], "recom": [11, 13, 10]},
]
const DEFAULT_CLASS := 1
# name, key ability
const SKILLS := [
	["Terminals", 3], ["Watchfulness", 4], ["Explosives", 3], ["Mending", 3],
	["Sneaking", 1], ["Locks", 3], ["Talking", 5], ["First Aid", 4],
]
# row -> [name, prerequisite (ability, score) or []]
const FEATS := {
	10: ["Quick Hands", []],
	11: ["Steady Aim", [1, 13]],
	12: ["Heavy Swing", [0, 13]],
	13: ["Iron Will", [4, 13]],
	14: ["Heroic Leap", [0, 17]],
	40: ["Light Armour", []], 41: ["Blasters", []], 42: ["Knives", []], 43: ["Lucky", []],
}
const PORTRAITS := {
	0: [[100, "po_m_a"], [101, "po_m_b"], [102, "po_m_c"]],
	1: [[200, "po_f_a"], [201, "po_f_b"], [202, "po_f_c"], [203, "po_f_d"]],
}
const FIRST := {0: ["Arven", "Dosk", "Kael", "Toma"], 1: ["Ilsa", "Wren", "Nessa", "Vela"]}
const LAST := ["Orlo", "Vant", "Seren", "Taldo"]


## The saves the title lists (none unless a smoke sets them), each with the adapter's run fields
## (`run`, `character`, `class_name`, `level`); `file` is run/name.cotsav. `current` is the run the
## running game saves into.
var saves: Array = []
var current := ""
var run_renames: Array = []
var run_deletes: Array = []
var last := ""


func list_saves(_profile) -> Array:
	return saves


func current_run() -> String:
	return current


func last_error() -> String:
	return last


func delete_saved(_profile, file) -> bool:
	var left: Array = saves.filter(func(r): return r["file"] != file)
	if left.size() == saves.size():
		last = "there is no save %s any more" % file
		return false
	saves = left
	return true


func rename_saved(_profile, _file, _new_name) -> bool:
	return false


func rename_run(_profile, run, new_name) -> bool:
	for row in saves:
		if row["run"] == new_name:
			last = "a run named %s already exists" % new_name
			return false
	for row in saves:
		if row["run"] == run:
			row["run"] = new_name
			row["file"] = "%s/%s.cotsav" % [new_name, row["name"]]
	run_renames.append(new_name)
	return true


func delete_run(_profile, run) -> bool:
	var left: Array = saves.filter(func(r): return r["run"] != run)
	if left.size() == saves.size():
		last = "there is no run %s any more" % run
		return false
	saves = left
	run_deletes.append(run)
	return true


func save_name_problem(name: String) -> String:
	return "no folders in a name" if (name.is_empty() or "/" in name) else ""


func new_game_module() -> String:
	return "syn_mod"


func gui_icon(_resref) -> String:
	return ""


func model_path(_resref) -> String:
	return ""


static func modifier(score: int) -> int:
	return floori((score - 10) / 2.0)


static func step_cost(score: int) -> int:
	return maxi(1, modifier(score))


static func buy_cost(score: int) -> int:
	var total := 0
	for s in range(8, score):
		total += step_cost(s)
	return total


func _class(row: int) -> Dictionary:
	for c in CLASSES:
		if c["row"] == row:
			return c
	return {}


# The draft with defaults for missing or mistyped keys, as the contract says.
func _norm(draft: Dictionary) -> Dictionary:
	var cls := int(draft.get("class", -1)) if draft.get("class", -1) is int else -1
	var c := _class(cls)
	if c.is_empty():
		cls = DEFAULT_CLASS
		c = _class(cls)
	var gender := int(draft.get("gender", 1)) if draft.get("gender", 1) is int else 1
	gender = 0 if gender == 0 else 1
	var portrait := int(draft.get("portrait", -1)) if draft.get("portrait", -1) is int else -1
	var abilities: Array = draft.get("abilities", []) if draft.get("abilities", []) is Array else []
	if abilities.size() != 6:
		abilities = c["abilities"].duplicate()
	var skills: Dictionary = draft.get("skills", {}) if draft.get("skills", {}) is Dictionary else {}
	var feats: Array = draft.get("feats", []) if draft.get("feats", []) is Array else []
	return {
		"class": cls, "c": c, "gender": gender, "portrait": portrait, "abilities": abilities,
		"skills_given": not skills.is_empty(), "skills": skills, "feats_given": not feats.is_empty(),
		"feats": feats, "first": String(draft.get("first", "")), "last": String(draft.get("last", "")),
	}


func _budget(c: Dictionary, abilities: Array) -> int:
	return maxi(1, int(c["base"] / 2) + modifier(int(abilities[3]))) * 4


func _template(c: Dictionary, budget: int) -> Dictionary:
	var out := {}
	var left := budget
	for row in c["reco"]:
		var cls_skill: bool = c["class_skills"].has(row)
		var cost := 1 if cls_skill else 2
		var cap := 4 if cls_skill else 2
		var n := 0
		while n < cap and left >= cost:
			n += 1
			left -= cost
		if n > 0:
			out[row] = n
	return out


func _refusal(row: int, abilities: Array, c: Dictionary) -> String:
	if c["granted"].has(row):
		return "Already granted"
	var pre: Array = FEATS[row][1]
	if not pre.is_empty() and int(abilities[pre[0]]) < int(pre[1]):
		return "Needs %s %d" % [["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"][pre[0]], pre[1]]
	return ""


func _rec_feats(c: Dictionary, abilities: Array) -> Array:
	for row in c["recom"]:
		if _refusal(row, abilities, c) == "":
			return [row]
	return []


func creation_view(draft: Dictionary) -> Dictionary:
	var n := _norm(draft)
	var c: Dictionary = n["c"]
	var abilities: Array = n["abilities"]
	var classes: Array = []
	for k in CLASSES:
		classes.append({
			"row": k["row"], "label": k["label"], "name": k["name"],
			"description": "The %s is an invented class for this test." % k["name"],
			"hit_die": k["hit_die"], "default_abilities": k["abilities"],
			"skill_points": _budget(k, k["abilities"]), "granted_feats": k["granted"].size(),
			"skill_points_per_level": maxi(1, (int(k["base"]) + (int(k["abilities"][3]) - 10) / 2) / 2),
		})
	var portraits: Array = []
	for p in PORTRAITS[n["gender"]]:
		portraits.append({"row": p[0], "base_resref": p[1], "appearance": p[0] * 10 + n["class"]})
	var spent := 0
	var pb_rows: Array = []
	for a in 6:
		spent += buy_cost(int(abilities[a]))
	var left := 30 - spent
	for a in 6:
		var s := int(abilities[a])
		var cost := step_cost(s) if s < 18 else -1
		pb_rows.append({
			"score": s, "modifier": modifier(s), "raise_cost": cost,
			"can_raise": s < 18 and cost <= left, "can_lower": s > 8,
		})
	var budget := _budget(c, abilities)
	var rec_skills := _template(c, budget)
	var ranks: Dictionary = n["skills"] if n["skills_given"] else rec_skills
	var skill_rows: Array = []
	var used := 0
	for row in SKILLS.size():
		var cls_skill: bool = c["class_skills"].has(row)
		var r := int(ranks.get(row, 0))
		used += r * (1 if cls_skill else 2)
		skill_rows.append({
			"row": row, "name": SKILLS[row][0], "description": "Invented skill %d." % row, "icon": "",
			"class_skill": cls_skill, "cost": 1 if cls_skill else 2, "max_rank": 4 if cls_skill else 2,
			"ranks": r, "total": r + modifier(int(abilities[SKILLS[row][1]])), "key_ability": SKILLS[row][1],
		})
	var rec_feats := _rec_feats(c, abilities)
	var chosen: Array = n["feats"] if n["feats_given"] else rec_feats
	var feats: Array = []
	for row in [10, 11, 12, 13, 14]:
		feats.append({"row": row, "name": FEATS[row][0], "description": "Invented feat %d." % row, "icon": "",
			"refusal": _refusal(row, abilities, c)})
	var granted: Array = []
	for row in c["granted"]:
		granted.append({"row": row, "name": FEATS[row][0], "description": "Granted.", "icon": ""})
	var con := modifier(int(abilities[2]))
	var dex := modifier(int(abilities[1]))
	var used_by: Array = []
	for a in 6:
		var names: Array = []
		for row in SKILLS.size():
			if SKILLS[row][1] == a:
				names.append(SKILLS[row][0])
		used_by.append(names)
	return {
		"ok": true, "error": "", "classes": classes, "class": n["class"], "gender": n["gender"],
		"portraits": portraits,
		"point_buy": {"pool": 30, "spent": spent, "left": left, "abilities": pb_rows},
		"recommended": {"abilities": c["abilities"], "skills": rec_skills, "feats": rec_feats},
		"skill_points": budget, "skill_points_left": budget - used, "skills": skill_rows,
		"granted_feats": granted, "feat_picks": 1, "feats": feats, "chosen_feats": chosen,
		"sheet": {
			"vitality": int(c["hit_die"]) + con, "force_points": 0, "defence": 10 + dex,
			"base_attack": 1 if n["class"] == 0 else 0,
			"melee_attack": (1 if n["class"] == 0 else 0) + modifier(int(abilities[0])),
			"ranged_attack": (1 if n["class"] == 0 else 0) + dex,
			"saves": [2 + con, dex + (2 if n["class"] != 0 else 0), modifier(int(abilities[4]))],
		},
		"issues": _issues(n, left, budget - used, chosen),
		"ability_used_by": used_by,
	}


func _issues(n: Dictionary, left: int, skill_left: int, chosen: Array) -> Array:
	var out: Array = []
	for s in n["abilities"]:
		if int(s) < 8 or int(s) > 18:
			out.append("An ability score is outside 8 to 18.")
			break
	if left < 0:
		out.append("The abilities cost %d points more than the 30 to spend." % -left)
	if skill_left < 0:
		out.append("The skills cost %d points more than the budget." % -skill_left)
	for row in n["skills"]:
		var cls_skill: bool = n["c"]["class_skills"].has(int(row))
		if int(n["skills"][row]) > (4 if cls_skill else 2):
			out.append("%s is above its cap." % SKILLS[int(row)][0])
	if chosen.size() > 1:
		out.append("Only one feat can be picked.")
	for f in chosen:
		if not FEATS.has(int(f)) or _refusal(int(f), n["abilities"], n["c"]) != "":
			out.append("The feat pick is not allowed.")
	var name := ("%s %s" % [n["first"].strip_edges(), n["last"].strip_edges()]).strip_edges()
	if name == "":
		out.append("The character needs a name.")
	elif name.length() > 18:
		out.append("The name is longer than 18 characters.")
	var rows: Array = PORTRAITS[n["gender"]].map(func(p): return p[0])
	if n["portrait"] != -1 and not rows.has(n["portrait"]):
		out.append("The portrait is not one for this gender.")
	return out


func creation_check(draft: Dictionary) -> Array:
	return creation_view(draft)["issues"]


func creation_args(draft: Dictionary) -> Dictionary:
	args_calls += 1
	var n := _norm(draft)
	var out := {"pc_creation": true, "pc_gender": str(n["gender"])}
	out["pc_class"] = PackedStringArray([str(n["class"])]) if int(draft.get("class", -1)) >= 0 else PackedStringArray()
	out["pc_portrait"] = str(n["portrait"]) if n["portrait"] >= 0 else ""
	out["pc_abilities"] = ",".join(PackedStringArray(Array(draft.get("abilities", [])).map(func(x): return str(x))))
	var skills := PackedStringArray()
	var rows: Array = Dictionary(draft.get("skills", {})).keys()
	rows.sort()
	for row in rows:
		skills.append("%d:%d" % [int(row), int(draft["skills"][row])])
	out["pc_skill"] = skills
	out["pc_feat"] = PackedStringArray(Array(draft.get("feats", [])).map(func(x): return str(x)))
	var first: String = n["first"].strip_edges()
	var last: String = n["last"].strip_edges()
	out["pc_name"] = first if last == "" else "%s:%s" % [first, last]
	return out


func creation_header(draft: Dictionary) -> String:
	return JSON.stringify(creation_args(draft))


func random_name(gender: int, seed: int) -> Dictionary:
	var r := RandomNumberGenerator.new()
	r.seed = seed
	var firsts: Array = FIRST[0 if gender == 0 else 1]
	return {"first": firsts[r.randi_range(0, firsts.size() - 1)], "last": LAST[r.randi_range(0, LAST.size() - 1)]}


func player_body(appearance: int) -> Dictionary:
	return {"ok": true, "model": "pmb_%d" % appearance, "texture": "", "fallback_model": "pmb",
		"head": "pmh_%d" % appearance, "model_cached": false, "head_cached": false}
