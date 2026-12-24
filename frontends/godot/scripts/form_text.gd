# SPDX-License-Identifier: GPL-3.0-or-later
#
# The words for a creature's Force forms (protocol v46, ADR-0066): one place for the HUD
# chip, the picker and the character sheet. Presentation only: the core names the forms, says
# which is current and whether it is active (a lightsaber form needs a lightsaber in the right
# hand); nothing here decides a rule. `forms` is the dictionary of CotoroidWorld.forms_of:
# `current` (-1 for none), `active`, `known` (`id`, `name`, `icon`, `lightsaber`, `usable`).
extends RefCounted

const NEEDS_SABER := "needs a lightsaber"


## The known form with id `id`, or {}.
static func find(forms: Dictionary, id: int) -> Dictionary:
	for f in forms.get("known", []):
		if int(f["id"]) == id:
			return f
	return {}


## The name of the current form, "" for none.
static func current_name(forms: Dictionary) -> String:
	var f := find(forms, int(forms.get("current", -1)))
	if f.is_empty():
		return ""
	var n := str(f.get("name", ""))
	return n if n != "" else "Form %d" % int(f["id"])


## The name of form `f` (a `known` entry), falling back to its number.
static func name_of(f: Dictionary) -> String:
	var n := str(f.get("name", ""))
	return n if n != "" else "Form %d" % int(f["id"])


## A short label for a chip with no picture: the first letters of the words of the name.
static func short(name: String) -> String:
	var out := ""
	for w in name.split(" ", false):
		out += w.substr(0, 1).to_upper()
		if out.length() >= 3:
			break
	return out if out != "" else "F"


## The character sheet's line: "Force form: Name" with " (needs a lightsaber)" when it is not active.
static func sheet_line(forms: Dictionary) -> String:
	var n := current_name(forms)
	if n == "":
		return "Force form: none"
	return "Force form: %s%s" % [n, "" if bool(forms.get("active", false)) else " (%s)" % NEEDS_SABER]


## The chip's tooltip; `key` is what else opens the picker ("U", "LT+D-pad Up"), "" or "(unbound)" for nothing.
static func chip_tip(forms: Dictionary, key := "") -> String:
	var n := current_name(forms)
	var how := "Click" if key == "" or key == "(unbound)" else "Click or press %s" % key
	if n == "":
		return "Force form: none. %s to choose one." % how
	var tip := "Force form: %s." % n
	if not bool(forms.get("active", false)):
		tip += " Not active: %s." % NEEDS_SABER
	return tip + " %s to change." % how
