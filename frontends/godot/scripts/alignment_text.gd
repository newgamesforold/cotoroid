# SPDX-License-Identifier: GPL-3.0-or-later
#
# The words for alignment shifts and mastery (ADR-0052). A placeholder until the owner
# describes the original's cue: one line of its own on the HUD.
extends RefCounted

const MASTERY := {
	"light_guardian": "Light side mastery: +3 Strength",
	"light_consular": "Light side mastery: +3 Charisma",
	"light_sentinel": "Light side mastery: +3 Constitution",
	"dark_guardian": "Dark side mastery: +1d8 weapon damage",
	"dark_consular": "Dark side mastery: +50 Force points",
	"dark_sentinel": "Dark side mastery: immune to poison",
}


## The line for a mastery word, "" for none.
static func mastery(word: String) -> String:
	return MASTERY.get(word, "")


## The line for a notice of the adapter, "" when the notice is of another kind.
static func notice(kind: String, reason: String) -> String:
	match kind:
		"alignment_changed":
			return "You moved closer to the %s side of the Force" % reason
		"mastery_gained":
			return mastery(reason)
		"mastery_lost":
			return "%s side mastery lost" % reason.get_slice("_", 0).capitalize()
	return ""
