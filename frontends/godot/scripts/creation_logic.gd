# SPDX-License-Identifier: GPL-3.0-or-later
#
# The pure logic of the character creator
# piece e): the draft the core is asked about, the custom and locked flags per section,
# Recommended, Randomise with locks, keeping state across Back and across class and gender
# changes, and trimming skills from the last one spent when Intelligence lowers the budget.
#
# Every rule lives in the core. This script only edits the draft dictionary of the adapter
# contract (CotoroidWorld.creation_view / creation_check / creation_args / random_name, see
# crates/cotoroid-godot/src/world/creation_api.rs) and reads the answers back: a step is
# allowed when the view says so (can_raise, cost, max_rank, refusal), never by arithmetic of
# its own. `world` is untyped, so smoke/creation_smoke.gd checks it against a stand-in.
#
# The draft is kept *normalised*: a section equal to the recommended build is written as the
# contract's "default" value (class -1, portrait -1, abilities [], skills {}, feats []), so
# the core fills it and the run header of an untouched build is the default player's plus a
# name. A section is *custom* when its value is not the default.
#
# The random source is the frontend's (presentation): a RandomNumberGenerator seeded by the
# caller. The core sees only the finished draft, so a random build is as deterministic as a
# typed one once it is played.
extends RefCounted

## The editor's sections, in rail order.
const SECTIONS := ["appearance", "abilities", "skills", "feats", "name", "summary"]
## The sections Randomise can change, and so the ones with a lock.
const LOCKABLE := ["appearance", "abilities", "skills", "feats", "name"]
const ABILITY_NAMES := ["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"]
const ABILITY_SHORT := ["STR", "DEX", "CON", "INT", "WIS", "CHA"]
const MALE := 0
const FEMALE := 1
const INT := 3
## Randomise Everything moves points between abilities this many times at most, starting from
## the class's defaults, so a random spread stays close to the class's own.
const RANDOM_MOVES_MIN := 2
const RANDOM_MOVES_MAX := 7

## CotoroidWorld (with a profile open) or a stand-in with the same calls.
var world: Object
var rng := RandomNumberGenerator.new()
## The contract's draft dictionary, normalised (see the header).
var draft := {}
## section -> true when Randomise must not change it.
var locks := {}

var _view := {}
var _dirty := true
# One entry per skill rank the player bought, in order: the trim takes from the end.
var _skill_order: Array = []
var _notes: Array = []
var _default_class := -1
# Per gender: the portrait chosen and the recommended (first random) name, so a gender switch
# and back restores them.
var _portrait_by_gender := {}
var _default_name := {}
var _name_by_gender := {}


func _init(world_: Object, seed_: int) -> void:
	world = world_
	rng.seed = seed_
	reset(FEMALE)


## A fresh recommended build for `gender`, with a random name.
func reset(gender := FEMALE) -> void:
	draft = {
		"class": -1, "gender": gender, "portrait": -1, "abilities": [], "skills": {}, "feats": [],
		"first": "", "last": "",
	}
	locks = {}
	for s in LOCKABLE:
		locks[s] = false
	_skill_order = []
	_notes = []
	_portrait_by_gender = {}
	_default_name = {}
	_name_by_gender = {}
	_dirty = true
	_default_class = int(view().get("class", -1))
	_default_name[gender] = _roll_name(gender)
	_set_name_parts(_default_name[gender])


# ---------------------------------------------------------------- the core's answers

## The draft as the core takes it: typed values, trimmed name.
func core_draft() -> Dictionary:
	var skills := {}
	for row in draft["skills"]:
		skills[int(row)] = int(draft["skills"][row])
	var abilities: Array = []
	for a in draft["abilities"]:
		abilities.append(int(a))
	var feats: Array = []
	for f in draft["feats"]:
		feats.append(int(f))
	return {
		"class": int(draft["class"]), "gender": int(draft["gender"]), "portrait": int(draft["portrait"]),
		"abilities": abilities, "skills": skills, "feats": feats,
		"first": capitalised(String(draft["first"]).strip_edges()), "last": String(draft["last"]).strip_edges(),
	}


## CotoroidWorld.creation_view of the draft (cached until the draft changes).
func view() -> Dictionary:
	if _dirty:
		var got: Variant = world.creation_view(core_draft()) if world != null and world.has_method("creation_view") else {}
		_view = got if got is Dictionary else {}
		_dirty = false
	return _view


func ok() -> bool:
	return bool(view().get("ok", false))


## The readable issues of the draft (empty = legal), from the view.
func issues() -> Array:
	return view().get("issues", [])


## The final check before Play (CotoroidWorld.creation_check).
func check() -> Array:
	if world == null or not world.has_method("creation_check"):
		return ["The creator cannot check this build."]
	return Array(world.creation_check(core_draft()))


## The `pc_*` values Play hands to LAUNCH.request_new.
func args() -> Dictionary:
	if world == null or not world.has_method("creation_args"):
		return {}
	return world.creation_args(core_draft())


## What a player's state is, for "state survives" checks.
func snapshot() -> Dictionary:
	return {"draft": core_draft(), "locks": locks.duplicate(), "order": _skill_order.duplicate()}


## Notes from the last changes (a class change resetting a pick, a trim), oldest first; clears.
func take_notes() -> Array:
	var out := _notes
	_notes = []
	return out


func _changed() -> void:
	_dirty = true


# ---------------------------------------------------------------- class and gender

func class_row() -> int:
	return int(view().get("class", draft["class"]))


func default_class() -> int:
	return _default_class


func gender() -> int:
	return int(draft["gender"])


## The view's class entry for `row` (empty when not a creation class).
func class_entry(row: int) -> Dictionary:
	for c in view().get("classes", []):
		if int(c.get("row", -2)) == row:
			return c
	return {}


func class_name_of(row: int) -> String:
	return String(class_entry(row).get("name", ""))


## Changes the class. Keeps the portrait, the name and the abilities; re-checks the custom
## skills (dropped where the class has no such skill, capped at the new cap, trimmed to the
## new budget) and the custom feats (dropped when the new class refuses them), with notes.
func set_class(row: int) -> void:
	if row == class_row():
		return
	draft["class"] = -1 if row == _default_class else row
	_changed()
	_recheck_skills(true)
	_recheck_feats("the %s" % class_name_of(class_row()))


## Switches gender. The portrait and a recommended name are per gender, so they are kept for
## the other gender and restored when switching back; a typed name stays.
func set_gender(g: int) -> void:
	g = MALE if g == MALE else FEMALE
	if g == gender():
		return
	var old := gender()
	_portrait_by_gender[old] = int(draft["portrait"])
	var custom_name := is_custom("name")
	if not custom_name:
		_name_by_gender[old] = [draft["first"], draft["last"]]
	draft["gender"] = g
	draft["portrait"] = int(_portrait_by_gender.get(g, -1))
	_changed()
	if not custom_name:
		if not _default_name.has(g):
			_default_name[g] = _roll_name(g)
		_set_name_parts(_name_by_gender.get(g, _default_name[g]))


# ---------------------------------------------------------------- appearance

func portraits() -> Array:
	return view().get("portraits", [])


## The portrait row shown (the first for the gender when the draft names none).
func portrait_row() -> int:
	if int(draft["portrait"]) >= 0:
		return int(draft["portrait"])
	var list := portraits()
	return int(list[0].get("row", -1)) if not list.is_empty() else -1


func portrait_entry(row := -2) -> Dictionary:
	if row == -2:
		row = portrait_row()
	for p in portraits():
		if int(p.get("row", -2)) == row:
			return p
	return {}


## The appearance.2da row of the shown portrait for the class (-1 when none).
func appearance() -> int:
	return int(portrait_entry().get("appearance", -1))


func set_portrait(row: int) -> void:
	var list := portraits()
	var first := int(list[0].get("row", -1)) if not list.is_empty() else -1
	var want := -1 if row == first else row
	if want == int(draft["portrait"]):
		return
	draft["portrait"] = want
	_portrait_by_gender[gender()] = want
	_changed()


## The key of the preview's subject: a portrait, class or gender change rebuilds it.
func subject_key() -> String:
	return "%d:%d:%d" % [portrait_row(), class_row(), gender()]


# ---------------------------------------------------------------- abilities

func point_buy() -> Dictionary:
	return view().get("point_buy", {})


func ability(a: int) -> Dictionary:
	var list: Array = point_buy().get("abilities", [])
	return list[a] if a >= 0 and a < list.size() else {}


func scores() -> Array:
	var out: Array = []
	for a in 6:
		out.append(int(ability(a).get("score", 0)))
	return out


func _explicit_abilities() -> Array:
	if draft["abilities"].is_empty():
		draft["abilities"] = scores()
	return draft["abilities"]


func raise_ability(a: int) -> bool:
	if not bool(ability(a).get("can_raise", false)):
		return false
	var s := _explicit_abilities()
	s[a] = int(s[a]) + 1
	_after_abilities()
	return true


func lower_ability(a: int) -> bool:
	if not bool(ability(a).get("can_lower", false)):
		return false
	var s := _explicit_abilities()
	s[a] = int(s[a]) - 1
	_after_abilities()
	return true


func _after_abilities() -> void:
	var rec: Array = view().get("recommended", {}).get("abilities", [])
	if _same_ints(draft["abilities"], rec):
		draft["abilities"] = []
	_changed()
	_recheck_skills(false)
	_recheck_feats("these abilities")


# ---------------------------------------------------------------- skills

func skills() -> Array:
	return view().get("skills", [])


func skill_entry(row: int) -> Dictionary:
	for e in skills():
		if int(e.get("row", -2)) == row:
			return e
	return {}


func skill_ranks(row: int) -> int:
	return int(skill_entry(row).get("ranks", 0))


func skill_points_left() -> int:
	return int(view().get("skill_points_left", 0))


func can_add_rank(row: int) -> bool:
	var e := skill_entry(row)
	if e.is_empty():
		return false
	return int(e.get("ranks", 0)) < int(e.get("max_rank", 0)) and skill_points_left() >= int(e.get("cost", 1))


func can_remove_rank(row: int) -> bool:
	return skill_ranks(row) > 0


# The skills as an explicit dictionary of every trainable skill (0 ranks included, so that
# "no ranks anywhere" is not the empty, recommended dictionary). Materialising the recommended
# ranks records them in the template's order, so a later trim takes the last of those first.
func _explicit_skills() -> Dictionary:
	if draft["skills"].is_empty():
		var out := {}
		for e in skills():
			out[int(e["row"])] = int(e.get("ranks", 0))
		var rec: Dictionary = view().get("recommended", {}).get("skills", {})
		_skill_order = []
		for row in rec:
			for _i in int(rec[row]):
				_skill_order.append(int(row))
		for row in out:
			var have := _skill_order.count(row)
			for _i in maxi(int(out[row]) - have, 0):
				_skill_order.append(row)
		draft["skills"] = out
	return draft["skills"]


func add_rank(row: int) -> bool:
	if not can_add_rank(row):
		return false
	var s := _explicit_skills()
	s[row] = int(s.get(row, 0)) + 1
	_skill_order.append(row)
	_after_skills()
	return true


func remove_rank(row: int) -> bool:
	if not can_remove_rank(row):
		return false
	var s := _explicit_skills()
	s[row] = int(s.get(row, 0)) - 1
	var at := _skill_order.rfind(row)
	if at >= 0:
		_skill_order.remove_at(at)
	_after_skills()
	return true


func _after_skills() -> void:
	_changed()
	_normalise_skills()


# Back to the empty (recommended) dictionary when the explicit ranks equal the recommended.
func _normalise_skills() -> void:
	if draft["skills"].is_empty():
		return
	var rec: Dictionary = view().get("recommended", {}).get("skills", {})
	for row in draft["skills"]:
		if int(draft["skills"][row]) != int(rec.get(int(row), rec.get(str(row), 0))):
			return
	for row in rec:
		if int(rec[row]) != int(draft["skills"].get(int(row), 0)):
			return
	draft["skills"] = {}
	_skill_order = []
	_changed()


# Custom skills against the class and the budget: a skill the class does not have is
# dropped, ranks above the cap come off, and while the points are overspent ranks come off
# from the last one bought. `class_changed` adds the class to the notes.
func _recheck_skills(class_changed: bool) -> void:
	if draft["skills"].is_empty():
		return
	var s: Dictionary = draft["skills"]
	var lost: Array = []
	for row in s.keys():
		var e := skill_entry(int(row))
		if e.is_empty():
			if int(s[row]) > 0:
				lost.append("%s (not a skill of this class)" % row)
			s.erase(row)
			continue
		var cap := int(e.get("max_rank", 0))
		while int(s[row]) > cap:
			s[row] = int(s[row]) - 1
			var at := _skill_order.rfind(int(row))
			if at >= 0:
				_skill_order.remove_at(at)
			if not lost.has(String(e.get("name", row))):
				lost.append("%s capped at %d" % [e.get("name", row), cap])
	_changed()
	var trimmed := {}
	var guard := 64
	while skill_points_left() < 0 and guard > 0:
		guard -= 1
		var row := -1
		if not _skill_order.is_empty():
			row = int(_skill_order.pop_back())
		else:
			for r in s:
				if int(s[r]) > 0:
					row = int(r)
		if row < 0:
			break
		if int(s.get(row, 0)) <= 0:
			continue
		s[row] = int(s[row]) - 1
		trimmed[row] = int(trimmed.get(row, 0)) + 1
		_changed()
	if not trimmed.is_empty():
		var parts: Array = []
		for row in trimmed:
			parts.append("%s -%d" % [skill_entry(row).get("name", row), trimmed[row]])
		var budget := int(view().get("skill_points", 0))
		var why := "Intelligence %d sets the skill budget to %d points" % [scores()[INT], budget]
		if class_changed:
			why = "The %s has %d skill points" % [class_name_of(class_row()), budget]
		_notes.append("%s: %s (the last ranks bought go first)." % [why, ", ".join(parts)])
	if not lost.is_empty():
		_notes.append("Skills changed for the %s: %s." % [class_name_of(class_row()), ", ".join(lost)])
	_normalise_skills()


# ---------------------------------------------------------------- feats

func feat_candidates() -> Array:
	return view().get("feats", [])


func granted_feats() -> Array:
	return view().get("granted_feats", [])


func chosen_feats() -> Array:
	return view().get("chosen_feats", [])


func feat_picks() -> int:
	return int(view().get("feat_picks", 1))


func feat_entry(row: int) -> Dictionary:
	for e in feat_candidates():
		if int(e.get("row", -2)) == row:
			return e
	return {}


func is_feat_chosen(row: int) -> bool:
	for f in chosen_feats():
		if int(f) == row:
			return true
	return false


## Picks a candidate feat. With one pick (the original's level 1) it replaces the pick; with
## more, it toggles, replacing the last pick when all are used. A refused feat is not taken.
func pick_feat(row: int) -> bool:
	var e := feat_entry(row)
	if e.is_empty() or String(e.get("refusal", "")) != "":
		return false
	var now: Array = []
	for f in (draft["feats"] if not draft["feats"].is_empty() else chosen_feats()):
		now.append(int(f))
	var picks := maxi(feat_picks(), 1)
	if picks <= 1:
		now = [row]
	elif now.has(row):
		now.erase(row)
	elif now.size() < picks:
		now.append(row)
	else:
		now[now.size() - 1] = row
	draft["feats"] = now
	_after_feats()
	return true


func _after_feats() -> void:
	var rec: Array = view().get("recommended", {}).get("feats", [])
	if _same_ints(draft["feats"], rec):
		draft["feats"] = []
	_changed()


# Custom feats the view now refuses (or that are no candidates) are dropped, back to the
# recommended pick when none is left.
func _recheck_feats(what: String) -> void:
	if draft["feats"].is_empty():
		return
	var kept: Array = []
	var lost: Array = []
	for f in draft["feats"]:
		var e := feat_entry(int(f))
		if e.is_empty() or String(e.get("refusal", "")) != "":
			lost.append(String(e.get("name", "feat %d" % int(f))))
		else:
			kept.append(int(f))
	if lost.is_empty():
		return
	draft["feats"] = kept
	_after_feats()
	_notes.append("With %s, %s cannot be taken: the feat pick %s." % [
		what, ", ".join(lost),
		"went back to the recommended one" if draft["feats"].is_empty() else "was reduced"])


# ---------------------------------------------------------------- name

## A typed name with its first letter capitalised; the committed name and the
## one shown use it, the rest of the name is left as typed.
static func capitalised(text: String) -> String:
	return text.substr(0, 1).to_upper() + text.substr(1)


func full_name() -> String:
	var f := capitalised(String(draft["first"]).strip_edges())
	var l := String(draft["last"]).strip_edges()
	return ("%s %s" % [f, l]).strip_edges()


func set_name_parts(first: String, last: String) -> void:
	draft["first"] = first
	draft["last"] = last
	_changed()


## A new random first (or last) name for the gender; keeps the other part.
func roll_name_part(part: String) -> void:
	var got := _roll_name(gender())
	if part == "last":
		draft["last"] = got[1]
	else:
		draft["first"] = got[0]
	_changed()


func _roll_name(g: int) -> Array:
	if world == null or not world.has_method("random_name"):
		return ["", ""]
	var got: Variant = world.random_name(g, rng.randi())
	if not got is Dictionary:
		return ["", ""]
	return [String(got.get("first", "")), String(got.get("last", ""))]


func _set_name_parts(parts: Array) -> void:
	draft["first"] = String(parts[0])
	draft["last"] = String(parts[1])
	_changed()


# ---------------------------------------------------------------- sections

## Whether a section differs from the recommended build (shown as ✎).
func is_custom(section: String) -> bool:
	match section:
		"appearance":
			return int(draft["portrait"]) >= 0
		"abilities":
			return not draft["abilities"].is_empty()
		"skills":
			return not draft["skills"].is_empty()
		"feats":
			return not draft["feats"].is_empty()
		"name":
			var d: Array = _default_name.get(gender(), ["", ""])
			return String(draft["first"]) != String(d[0]) or String(draft["last"]) != String(d[1])
	return false


func any_custom() -> bool:
	for s in LOCKABLE:
		if is_custom(s):
			return true
	return false


## Whether a section has something left to spend or fill (shown as a warning dot; allowed).
func is_incomplete(section: String) -> bool:
	match section:
		"abilities":
			return int(point_buy().get("left", 0)) > 0
		"skills":
			if skill_points_left() <= 0:
				return false
			for e in skills():
				if int(e.get("ranks", 0)) < int(e.get("max_rank", 0)) and int(e.get("cost", 1)) <= skill_points_left():
					return true
			return false
		"feats":
			if chosen_feats().size() >= feat_picks():
				return false
			for e in feat_candidates():
				if String(e.get("refusal", "")) == "" and not is_feat_chosen(int(e.get("row", -1))):
					return true
			return false
		"name":
			return full_name() == ""
	return false


func is_locked(section: String) -> bool:
	return bool(locks.get(section, false))


func set_locked(section: String, on: bool) -> void:
	if LOCKABLE.has(section):
		locks[section] = on


## Puts a section back to the recommended build.
func recommend(section: String) -> void:
	match section:
		"appearance":
			draft["portrait"] = -1
			_portrait_by_gender[gender()] = -1
			_changed()
		"abilities":
			draft["abilities"] = []
			_changed()
			_recheck_skills(false)
			_recheck_feats("these abilities")
		"skills":
			draft["skills"] = {}
			_skill_order = []
			_changed()
		"feats":
			draft["feats"] = []
			_changed()
		"name":
			if not _default_name.has(gender()):
				_default_name[gender()] = _roll_name(gender())
			_set_name_parts(_default_name[gender()])


## Randomise: "everything" (portrait, name, a legal point spread near the class's defaults,
## then the recommended skills and feat for those abilities) or "look" (portrait and name).
## A locked section is never changed.
func randomise(kind: String) -> void:
	if not is_locked("appearance"):
		var list := portraits()
		if not list.is_empty():
			set_portrait(int(list[rng.randi_range(0, list.size() - 1)].get("row", -1)))
	if not is_locked("name"):
		_set_name_parts(_roll_name(gender()))
	if kind != "everything":
		return
	if not is_locked("abilities"):
		_random_abilities()
	if not is_locked("skills"):
		draft["skills"] = {}
		_skill_order = []
		_changed()
	else:
		_recheck_skills(false)
	if not is_locked("feats"):
		draft["feats"] = []
		_changed()
	else:
		_recheck_feats("these abilities")


# From the class's defaults, a few random moves of points from one ability to others, each
# step allowed by the view (can_lower, can_raise, its cost), then any points left spent.
func _random_abilities() -> void:
	draft["abilities"] = []
	_changed()
	_explicit_abilities()
	var moves := rng.randi_range(RANDOM_MOVES_MIN, RANDOM_MOVES_MAX)
	for _m in moves:
		var lowerable: Array = []
		for a in 6:
			if bool(ability(a).get("can_lower", false)):
				lowerable.append(a)
		if lowerable.is_empty():
			break
		var from: int = lowerable[rng.randi_range(0, lowerable.size() - 1)]
		draft["abilities"][from] = int(draft["abilities"][from]) - 1
		_changed()
		_spend_left(from)
	_spend_left(-1)
	_after_abilities()


func _spend_left(not_this: int) -> void:
	for _guard in 40:
		var left := int(point_buy().get("left", 0))
		if left <= 0:
			return
		var raisable: Array = []
		for a in 6:
			var e := ability(a)
			if a != not_this and bool(e.get("can_raise", false)) and int(e.get("raise_cost", -1)) > 0 \
					and int(e.get("raise_cost", -1)) <= left:
				raisable.append(a)
		if raisable.is_empty():
			return
		var to: int = raisable[rng.randi_range(0, raisable.size() - 1)]
		draft["abilities"][to] = int(draft["abilities"][to]) + 1
		_changed()


## Replaces the draft with one from a build code (already decoded; see creation_codes.gd).
## Returns the core's issues with it (empty: taken). A refused draft changes nothing.
func load_draft(d: Dictionary) -> Array:
	var keep := draft.duplicate(true)
	var keep_order := _skill_order.duplicate()
	draft = {
		"class": int(d.get("class", -1)), "gender": FEMALE if int(d.get("gender", FEMALE)) != MALE else MALE,
		"portrait": int(d.get("portrait", -1)), "abilities": Array(d.get("abilities", [])).duplicate(),
		"skills": Dictionary(d.get("skills", {})).duplicate(), "feats": Array(d.get("feats", [])).duplicate(),
		"first": String(d.get("first", "")), "last": String(d.get("last", "")),
	}
	var problems := check()
	if not problems.is_empty():
		draft = keep
		_skill_order = keep_order
		_changed()
		return problems
	if int(draft["class"]) == _default_class:
		draft["class"] = -1
	_skill_order = []
	for row in draft["skills"]:
		for _i in int(draft["skills"][row]):
			_skill_order.append(int(row))
	_portrait_by_gender[gender()] = int(draft["portrait"])
	_changed()
	var rec: Array = view().get("recommended", {}).get("abilities", [])
	if _same_ints(draft["abilities"], rec):
		draft["abilities"] = []
	_after_feats()
	_normalise_skills()
	_changed()
	return []


static func _same_ints(a: Array, b: Array) -> bool:
	if a.size() != b.size():
		return false
	for i in a.size():
		if int(a[i]) != int(b[i]):
			return false
	return true
