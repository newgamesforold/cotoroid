# SPDX-License-Identifier: GPL-3.0-or-later
#
# The clock hold on an entity's resting loops (A3): while a panel holds the clock every loop
# freezes where it is, and on release resumes from that phase. Used by module.gd for the body
# and head players of an entity at rest (a cue is held by its own branch).
#
# Only a player that drives a clip this frame is touched. A player the module stopped because
# it has nothing to play (a dead creature's head: the core gives it no clips) keeps its last clip
# assigned, and `play()` would restart that clip: the corpse's head played its idle again after
# the first panel closed.
extends RefCounted


## Pauses (`held`) or resumes the players in `players` whose clip in `driven` (same order) is
## not empty. `applied` says whether an earlier hold paused any of them; returns the new value.
static func apply(players: Array, driven: PackedStringArray, held: bool, applied: bool) -> bool:
	var out := applied
	for k in players.size():
		var player: AnimationPlayer = players[k]
		if player == null or player.assigned_animation == "" or k >= driven.size() or driven[k] == "":
			continue
		if held:
			if player.is_playing():
				player.pause()
				out = true
		elif applied and not player.is_playing():
			player.play()
	if not held:
		out = false
	return out
