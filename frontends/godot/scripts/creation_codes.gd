# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build codes and saved presets of the character creator.
#
#
# A build code is the creator's draft (the adapter contract's dictionary: class, gender,
# portrait, abilities, skills, feats, name) as JSON with sorted keys, deflate-compressed and
# base64-encoded behind a short prefix. It says nothing the run header does not. Decoding
# treats the text as untrusted input: a bad prefix, bad base64, a stream that does not
# inflate, inflates too far, is not JSON or has wrong types is refused with a reason and never
# raises. Whether the build is legal *in this install* is the core's question
# (CotoroidWorld.creation_check, through creation_logic.gd `load_draft`).
#
# Presets are named codes in a ConfigFile (`user://character_presets.cfg`, section
# "presets"). Presentation only: nothing here is core state, a hash or a save.
extends RefCounted

const PREFIX := "KCC1-"
const VERSION := 1
const PRESETS_PATH := "user://character_presets.cfg"
const SECTION := "presets"
## Longest code text and largest inflated JSON accepted.
const MAX_CODE := 4096
const MAX_JSON := 8192
## Longest name part kept from a code (the core refuses long names anyway).
const MAX_NAME := 64


## The code of a draft (creation_logic.gd `core_draft()`).
static func encode(draft: Dictionary) -> String:
	var skills: Array = []
	var rows: Array = Dictionary(draft.get("skills", {})).keys()
	rows.sort()
	for row in rows:
		skills.append([int(row), int(draft["skills"][row])])
	var data := {
		"v": VERSION,
		"class": int(draft.get("class", -1)),
		"gender": int(draft.get("gender", 1)),
		"portrait": int(draft.get("portrait", -1)),
		"abilities": Array(draft.get("abilities", [])).map(func(x): return int(x)),
		"skills": skills,
		"feats": Array(draft.get("feats", [])).map(func(x): return int(x)),
		"first": String(draft.get("first", "")),
		"last": String(draft.get("last", "")),
	}
	var bytes := JSON.stringify(data, "", true).to_utf8_buffer()
	return PREFIX + Marshalls.raw_to_base64(bytes.compress(FileAccess.COMPRESSION_DEFLATE))


## {ok, draft, error}: the draft a code holds, or why it is not a code.
static func decode(text: String) -> Dictionary:
	var code := text.strip_edges().replace("\n", "").replace("\r", "").replace(" ", "")
	if code.length() > MAX_CODE:
		return _bad("The code is too long.")
	if not code.begins_with(PREFIX):
		return _bad("This is not a character build code (it should start with %s)." % PREFIX)
	var body := code.substr(PREFIX.length())
	if body == "" or not _is_base64(body):
		return _bad("The code is damaged (not base64).")
	var packed := Marshalls.base64_to_raw(body)
	if packed.is_empty():
		return _bad("The code is damaged (empty).")
	# A zlib stream starts with a deflate method byte and a checksummed second byte.
	if packed.size() < 6 or (packed[0] & 0x0F) != 8 or (packed[0] * 256 + packed[1]) % 31 != 0:
		return _bad("The code is damaged (it does not unpack).")
	var raw := packed.decompress_dynamic(MAX_JSON, FileAccess.COMPRESSION_DEFLATE)
	if raw.is_empty():
		return _bad("The code is damaged (it does not unpack).")
	var parsed: Variant = JSON.parse_string(raw.get_string_from_utf8())
	if not parsed is Dictionary:
		return _bad("The code is damaged (no build inside).")
	var d := parsed as Dictionary
	if not _num(d.get("v")) or int(d["v"]) != VERSION:
		return _bad("The code is from another version of the creator.")
	var draft := {
		"class": _int_or(d.get("class"), -1),
		"gender": _int_or(d.get("gender"), 1),
		"portrait": _int_or(d.get("portrait"), -1),
		"abilities": [], "skills": {}, "feats": [],
		"first": _text(d.get("first")), "last": _text(d.get("last")),
	}
	var abilities: Variant = d.get("abilities", [])
	if not abilities is Array or not (abilities.is_empty() or abilities.size() == 6):
		return _bad("The code's abilities are damaged.")
	for a in abilities:
		if not _num(a):
			return _bad("The code's abilities are damaged.")
		draft["abilities"].append(int(a))
	var skills: Variant = d.get("skills", [])
	if not skills is Array or skills.size() > 64:
		return _bad("The code's skills are damaged.")
	for pair in skills:
		if not pair is Array or pair.size() != 2 or not _num(pair[0]) or not _num(pair[1]):
			return _bad("The code's skills are damaged.")
		draft["skills"][int(pair[0])] = int(pair[1])
	var feats: Variant = d.get("feats", [])
	if not feats is Array or feats.size() > 16:
		return _bad("The code's feats are damaged.")
	for f in feats:
		if not _num(f):
			return _bad("The code's feats are damaged.")
		draft["feats"].append(int(f))
	return {"ok": true, "draft": draft, "error": ""}


static func _bad(why: String) -> Dictionary:
	return {"ok": false, "draft": {}, "error": why}


static func _num(v: Variant) -> bool:
	return (v is float or v is int) and is_finite(float(v)) and absf(float(v)) < 1.0e6 and float(v) == floorf(float(v))


static func _int_or(v: Variant, fallback: int) -> int:
	return int(v) if _num(v) else fallback


static func _text(v: Variant) -> String:
	return String(v).substr(0, MAX_NAME) if v is String else ""


static func _is_base64(s: String) -> bool:
	if s.length() % 4 != 0:
		return false
	for i in s.length():
		var c := s.unicode_at(i)
		var ok := (c >= 65 and c <= 90) or (c >= 97 and c <= 122) or (c >= 48 and c <= 57) \
				or c == 43 or c == 47 or (c == 61 and i >= s.length() - 2)
		if not ok:
			return false
	return true


# ---------------------------------------------------------------- presets

## [{name, code}] in the file's order (empty when there is no file).
static func presets(path := PRESETS_PATH) -> Array:
	var cfg := ConfigFile.new()
	if cfg.load(path) != OK or not cfg.has_section(SECTION):
		return []
	var out: Array = []
	for key in cfg.get_section_keys(SECTION):
		var code: Variant = cfg.get_value(SECTION, key, "")
		if code is String:
			out.append({"name": key, "code": code})
	return out


## Saves (or replaces) a preset; returns "" or the problem.
static func save_preset(name: String, code: String, path := PRESETS_PATH) -> String:
	var key := name.strip_edges().replace("=", "").replace("[", "").replace("]", "").replace("\"", "")
	if key == "":
		return "A preset needs a name."
	var cfg := ConfigFile.new()
	cfg.load(path)
	cfg.set_value(SECTION, key, code)
	var err := cfg.save(path)
	return "" if err == OK else "The presets file could not be written (error %d)." % err


static func delete_preset(name: String, path := PRESETS_PATH) -> void:
	var cfg := ConfigFile.new()
	if cfg.load(path) != OK or not cfg.has_section_key(SECTION, name):
		return
	cfg.erase_section_key(SECTION, name)
	cfg.save(path)
