# SPDX-License-Identifier: GPL-3.0-or-later
#
# The flags word of an emitter. Until converter
# v18 the word was read from inside the depth-texture name (the value 0x4C4C55 is the bytes "ULL\0" of
# "NULL"), so no bit meant anything. v18 reads it from its place: after render_order (u16),
# frame_blending (u8), the depth texture name (32 bytes) and one pad byte, 224 bytes into the header;
# the K1CP models give 47 distinct words, all inside bits 0x0FFF but for six emitters with 0x1000.
#
# The bit names are KotOR.js's list (enums/odyssey/OdysseyModelEmitterFlag.ts, GPL-3.0, studied for what
# the data means, no code ported). What each bit does is from KotOR.js's emitter
# (three/odyssey/OdysseyEmitter3D.ts); no research spec covers the emitter header, so every reading
# is provisional (not yet confirmed against the original game). K1CP counts over the 9,479
# emitters of every container (a shadowed copy counts), `formats scan`:
#
#   bit    name           emitters  here
#   0x001  p2p                150   ACTED: with p2p_sel clear it is the attraction ("gravity") type, the only one that applies `drag`
#   0x002  p2p_sel          9,244   read with p2p (set = bezier, clear = gravity, as reone reads it; with no p2p it
#                                   changes nothing that is known)
#   0x004  affected_wind      165   counted only: needs the area's WindPower at the emitter; grass has it
#   0x008  tinted             749   counted only: needs the area's ambient colour at the emitter
#   0x010  bounce             534   counted only: needs the floor under each particle
#   0x020  random           6,693   ACTED: a flipbook starts at a random frame (fountains with a sheet)
#   0x040  inherit          2,054   ACTED: a `normal` fountain's particles ride the emitter
#   0x080  inherit_vel         13   counted only
#   0x100  inherit_local    6,308   already so: particles of the other render modes stay where born
#   0x200  splat                4   counted only
#   0x400  inherit_part        47   counted only
#   0x800  depth_texture        0   counted only (soft particles; no emitter sets it)
#   0x1000 unknown              6   counted only
#
# A cache of converter v17 or older has no `depth_texture` key and a wrong word: nothing is read from it
# and the emitter is counted in `flags_old_cache`.
extends RefCounted

const NAMES := {
	0x001: "p2p", 0x002: "p2p_sel", 0x004: "affected_wind", 0x008: "tinted", 0x010: "bounce",
	0x020: "random", 0x040: "inherit", 0x080: "inherit_vel", 0x100: "inherit_local", 0x200: "splat",
	0x400: "inherit_part", 0x800: "depth_texture", 0x1000: "unknown_0x1000",
}
const P2P := 0x001
const P2P_SEL := 0x002
const BOUNCE := 0x010
const RANDOM := 0x020
const INHERIT := 0x040
const INHERIT_LOCAL := 0x100


## The flags word, or 0 for a cache that wrote the wrong one (converter v17 and older).
static func bits(e: Variant) -> int:
	if not (e is Dictionary) or not e.has("depth_texture"):
		return 0
	return int(e.get("flags", 0))


## Whether the particles of this emitter ride along when the emitter moves: INHERIT in the `normal`
## render mode (KotOR.js). The other modes keep the world (what INHERIT_LOCAL asks for), as drawn before.
static func rides(e: Variant) -> bool:
	return (bits(e) & INHERIT) != 0 and str(e.get("render", "normal")) == "normal"


## Whether a flipbook starts at a random frame.
static func random_start(e: Variant) -> bool:
	return (bits(e) & RANDOM) != 0


## Adds the set bits of `e` to the integer stats `flag_seen.<name>` (emitters that set it), and `flags_old_cache` when the
## word cannot be trusted. Returns the word.
static func count(e: Variant, stats: Dictionary) -> int:
	if not (e is Dictionary):
		return 0
	if not e.has("depth_texture"):
		stats["flags_old_cache"] = int(stats.get("flags_old_cache", 0)) + 1
		return 0
	var word := bits(e)
	for bit in NAMES:
		if word & bit:
			_add(stats, "flag_seen." + NAMES[bit])
	if word & ~0x1FFF:
		_add(stats, "flag_seen.unknown_high")
	return word


## Adds one to `flag_acted.<name>` in `stats` (flat integer keys, which creature_model.gd sums) when bit `name` changed how an emitter is drawn.
static func acted(stats: Dictionary, name: String) -> void:
	if stats.has("emitters"):
		_add(stats, "flag_acted." + name)


static func _add(stats: Dictionary, key: String) -> void:
	stats[key] = int(stats.get(key, 0)) + 1


## Whether the emitter is a point-to-point attraction ("gravity") emitter: P2P set and P2P_SEL clear.
## Only these apply `drag`; standard emitters and bezier point-to-point ones (P2P_SEL set, as reone reads
## the bit: `p2p && !p2pBezier` is its gravity type) ignore it. 0 bits (a cache of converter v17 or older) is none.
static func p2p_gravity(e: Variant) -> bool:
	var word := bits(e)
	return (word & P2P) != 0 and (word & P2P_SEL) == 0


## Whether the emitter is a bezier point-to-point one (P2P and P2P_SEL both set).
static func p2p_bezier(e: Variant) -> bool:
	var word := bits(e)
	return (word & P2P) != 0 and (word & P2P_SEL) != 0
