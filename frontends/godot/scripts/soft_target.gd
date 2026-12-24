# SPDX-License-Identifier: GPL-3.0-or-later
#
# The soft target of Mouse look and the gamepad (control_style.gd): which creature, door or
# placeable the centre of the screen means when the cursor is hidden. Pure functions over candidate
# rows the module scene measures each frame (module.gd `_soft_candidates`), so the choice is tested
# headlessly (smoke/soft_target_smoke.gd).
#
# A candidate row: {"index": int, "off": float, "dist": float, "hostile": bool}
#   off   how far its centre is drawn from the screen centre, in screen heights (0 = dead centre)
#   dist  metres from the leader
# Only entities the core offers an affordance for are candidates (the frontend never widens that set).
#
# The rule, in order:
#   1. A target the player locked (next/previous target, F or a bumper) stays while it is a candidate
#      within LOCK_KEEP_OFF, so cycling is not undone by the next frame.
#   2. What the exact centre ray hits (the Cursor hover at the screen centre) wins: precise aim.
#   3. Else the best score inside the cone (hostiles get a wider cone, a longer reach and a small
#      bonus); the previous target is kept unless another beats it by STICKY_MARGIN, so the outline
#      does not flicker between two neighbours.
extends RefCounted

## Cone half-widths, in screen heights from the centre.
const CONE_HOSTILE := 0.30
const CONE_OTHER := 0.18
## Reach from the leader, metres.
const REACH_HOSTILE := 30.0
const REACH_OTHER := 10.0
## A locked target is dropped once it is drawn this far from the centre.
const LOCK_KEEP_OFF := 0.6
## How much better (lower) another score must be to take over from the previous target.
const STICKY_MARGIN := 0.12
## Score weights: screen offset matters most, then distance; a hostile is preferred a little.
const W_OFF := 4.0
const W_DIST := 1.0 / 25.0
const HOSTILE_BONUS := 0.15


static func score(row: Dictionary) -> float:
	var s := float(row["off"]) * W_OFF + float(row["dist"]) * W_DIST
	if bool(row["hostile"]):
		s -= HOSTILE_BONUS
	return s


static func eligible(row: Dictionary) -> bool:
	var hostile := bool(row["hostile"])
	return float(row["off"]) <= (CONE_HOSTILE if hostile else CONE_OTHER) \
		and float(row["dist"]) <= (REACH_HOSTILE if hostile else REACH_OTHER)


static func _row_of(rows: Array, index: int) -> Dictionary:
	if index < 0:
		return {}
	for row in rows:
		if int(row["index"]) == index:
			return row
	return {}


## The chosen entity index, or -1. `centre_hit` is an offered, visible hit on the exact centre
## ray (-1 for none). `previous` is the last frame's choice; `locked` is the player-cycled target.
static func choose(rows: Array, previous: int, locked: int, centre_hit: int) -> int:
	var lock_row := _row_of(rows, locked)
	if not lock_row.is_empty() and float(lock_row["off"]) <= LOCK_KEEP_OFF:
		return locked
	if centre_hit >= 0:
		return centre_hit
	var best := -1
	var best_score := INF
	for row in rows:
		if not eligible(row):
			continue
		var s := score(row)
		# Ties go to the lower index: the same frame always gives the same answer.
		if s < best_score or (s == best_score and int(row["index"]) < best):
			best_score = s
			best = int(row["index"])
	var prev_row := _row_of(rows, previous)
	if best >= 0 and not prev_row.is_empty() and eligible(prev_row) and score(prev_row) <= best_score + STICKY_MARGIN:
		return previous
	return best
