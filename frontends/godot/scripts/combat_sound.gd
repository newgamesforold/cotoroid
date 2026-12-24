# SPDX-License-Identifier: GPL-3.0-or-later
#
# Combat sounds: plays the sounds the
# content resolver chose (`world.combat_fx_ex`, in `info.fx` of every `cue` of
# scripts/combat_fx.gd) through the audio frontend's SFX path. Presentation
# only. The cues arrive on the presentation clock (they pause with the effects
# when the core's clock is held), so nothing here keeps time.
#
# Cue to sound list (first non-empty list wins; the resolver lowercases resrefs):
#   shot      shot_sounds
#   swing     swing_sounds (already picked by weapon size), swing_short_sounds,
#             swing_long_sounds
#   hit       melee: hit_sounds; ranged: impact_sounds, then hit_sounds
#   critical  melee: critical_sounds, then hit_sounds; ranged: impact_sounds
#   parry     melee: parry_sounds, then clash_sounds; ranged (a deflected bolt):
#             defender_parry_sounds, then defender_clash_sounds
#   miss      miss_sounds (no table has any, so usually silent: the swing played)
#
# One variant is chosen from the list by a deterministic integer hash of the
# action id, the round, the hit tick and the cue kind: the same fight sounds the
# same every run, and no gameplay or global RNG is involved.
extends Node

const KIND_CODES := {
	"shot": 1, "swing": 2, "hit": 3, "critical": 4, "parry": 5, "miss": 6,
}

## What plays the sound: an object with `play_combat_cue(resref, position)`.
var sink: Object
## Cues that started a sound / found no sound to play (the smoke reads these).
var played := 0
var silent := 0


func setup(fx_node: Object, audio_sink: Object) -> void:
	sink = audio_sink
	if fx_node != null and fx_node.has_signal("cue"):
		fx_node.cue.connect(_on_cue)


func _on_cue(kind: String, position: Vector3, info: Dictionary) -> void:
	var resref := resref_for(kind, info)
	if resref.is_empty() or sink == null:
		silent += 1
		return
	if bool(sink.play_combat_cue(resref, position)):
		played += 1
	else:
		silent += 1


## The resref a cue plays ("" for none). Pure: the same input gives the same
## answer.
static func resref_for(kind: String, info: Dictionary) -> String:
	var fx: Variant = info.get("fx", {})
	if not fx is Dictionary or fx.is_empty():
		return ""
	var ranged := bool(info.get("ranged", false))
	var keys: Array = []
	match kind:
		"shot":
			keys = ["shot_sounds"]
		"swing":
			keys = ["swing_sounds", "swing_short_sounds", "swing_long_sounds"]
		"hit":
			keys = ["impact_sounds", "hit_sounds"] if ranged else ["hit_sounds"]
		"critical":
			keys = ["impact_sounds"] if ranged else ["critical_sounds", "hit_sounds"]
		"parry":
			keys = ["defender_parry_sounds", "defender_clash_sounds"] if ranged \
				else ["parry_sounds", "clash_sounds"]
		"miss":
			keys = ["miss_sounds"]
		_:
			return ""
	for key in keys:
		var list: Variant = fx.get(key)
		if list != null and list.size() > 0:
			return pick(list, variant_hash(kind, info))
	return ""


static func pick(list: Variant, hash_value: int) -> String:
	if list == null or list.size() == 0:
		return ""
	return str(list[hash_value % list.size()])


## Deterministic, non-negative mix of the action id, round, hit tick and kind.
static func variant_hash(kind: String, info: Dictionary) -> int:
	var h := int(info.get("action", 0)) * 73856093
	h = h ^ (int(info.get("round", 0)) * 19349663)
	h = h ^ (int(info.get("hit_tick", 0)) * 83492791)
	h = h ^ (int(KIND_CODES.get(kind, 0)) * 2654435761)
	h = (h ^ (h >> 15)) & 0x7fffffff
	return h
