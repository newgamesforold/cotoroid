# SPDX-License-Identifier: GPL-3.0-or-later
#
# The effects board's catalogue (smoke/effects_board.gd): every new effect, one entry each, in
# order. Names and wording are the board's own; nothing here is game content.
#
# An entry: id, group, title, checks (check ids), kind (how the board
# drives it: "status", "beam", "hit", "grenade", "visual", "cast", "model"), arg (the look list, beam style, hit type,
# grenade family, {effect, ticks, on} of a script visual effect, or the spells.2da row of a power cast for
# real, smoke/effects_board_casts.gd, or the {model, clip, mode, every, speed, dist, bodies} of an emitter model) and look (what to look for).
extends RefCounted

const GROUPS := ["Force powers, cast", "Status looks", "Beams", "Typed hits", "Grenades", "Force and feats", "Shields", "Emitters"]

## Damage-type bits (the board's world table, effects_board_world.gd) for each typed hit.
const HIT_BITS := {
	"fire": 256, "cold": 32, "electrical": 128, "ion": 2048, "sonic": 1024, "acid": 16,
	"dark_side": 512, "light_side": 64, "neutral": 1,
}


static func entries() -> Array:
	var out: Array = []
	var status := [
		["stasis", "Stasis", [], "Ice-blue crystal shell, a bright band sliding DOWN (it slid up before), glints hanging still. Held pose under it."],
		["stun", "Stun", [], "Crackling arcs over the body and sparks spitting off it."],
		["sleep", "Sleep", [], "A lavender glow breathing slowly, its bands sinking (holding looks flow down)."],
		["force_held", "Held by the Force", [], "Force blue (deeper, not white): a blue rim, a band spiralling round the body and the air shimmering behind it (refraction, Medium effects and up)."],
		["fear", "Fear", [], "A dark violet glow with a quick, uneasy pulse, flowing down."],
		["confused", "Confused", [], "Yellow motes circling the head, the body glowing only faintly; flows down."],
		["poison", "Poison", [], "Dark bile green: fainter near-black veins seeping down from the chest under a dull olive rim, motes dripping; a flare on each tick (every 2 s here). Evil enough? Still easy to read underneath?"],
		["rooted", "Rooted", [], "An earthy green-brown glow, motes clinging round the feet."],
		["slow", "Slow", [], "Slate grey with a dull violet edge (blue is now the Force's), ripples sinking, motes falling."],
		["haste", "Haste", [], "A warm amber glow, quick rings, motes streaming up fast."],
		["static", "Psychic static", [], "A grey-white crackle on the head only (head found from its hook), with a flicker of static round it; the body below the shoulders stays clear."],
		["weakened", "Weakened", [], "A faint red glow only, no motes."],
		["strengthened", "Strengthened", [], "A faint gold glow only, flowing up, no motes."],
	]
	for s in status:
		out.append({"id": "status_" + s[0], "group": "Status looks", "title": s[1], "checks": s[2], "kind": "status", "arg": [s[0]], "look": s[3]})
	out.append({"id": "status_combo", "group": "Status looks", "title": "Stun + poison + slow", "checks": [], "kind": "status",
		"arg": ["stun", "poison", "slow"], "look": "Three conditions on one creature: only two show (stun and poison, the world's order), the third is dropped. Too much colour, or enough?"})
	var beams := [
		["lightning", "Lightning beam", [], "A white-hot core in a blue bloom, short forks flickering off it, the path re-forming piece by piece, a light flashing the floor, arcs crawling over the target."],
		["flame", "Flame beam", [], "A spray of fire from the attacker to the target, not a blue bolt."],
		["cold", "Cold ray", [], "An ice stream."],
		["ion", "Ion ray", [], "Not lightning: separate cyan-teal packets travelling a straight line, thin filaments corkscrewing round it, an EMP ring and crawling filaments at the target."],
		["stun", "Stun ray", [], "Slower uneven pulses, all running toward the victim, twisting round the ray; reads as a volume from any angle."],
		["drain", "Drain Life", [], "No solid beam: soft red streaks (not balls) torn from the victim stream back to the caster along curved paths."],
	]
	for b in beams:
		out.append({"id": "beam_" + b[0], "group": "Beams", "title": b[1], "checks": b[2], "kind": "beam", "arg": b[0], "look": b[3]})
	var hits := [
		["fire", "Fire hit", [], "An orange number and a typed fire burst."],
		["cold", "Cold hit", [], "An icy number and a cold burst."],
		["electrical", "Electrical hit", [], "A blue-white number and an electric burst."],
		["ion", "Ion hit", [], "A cyan number and an ion burst."],
		["sonic", "Sonic hit", [], "A violet number and a ring thrown out flat."],
		["acid", "Acid hit", [], "A green number and an acid burst."],
		["dark_side", "Dark side hit", [], "The same burst as the other hits, in black-red, and a dark crimson number."],
		["light_side", "Light side hit", [], "A golden number and burst."],
		["neutral", "Power hit (not elemental)", [], "Non-elemental effect damage: a white number and a modest neutral impact."],
		["poison_tick", "Poison tick", [], "Universal effect damage: a number and NO impact at all (the poison look's flare is the only cue; see the status entry)."],
	]
	for h in hits:
		out.append({"id": "hit_" + h[0], "group": "Typed hits", "title": h[1], "checks": h[2], "kind": "hit", "arg": h[0], "look": h[3]})
	var grenades := [
		["frag", "Fragmentation grenade", "A fireball, a shockwave, sparks and debris of mixed sizes flying every way and tumbling (all grenades)."],
		["thermal", "Thermal detonator", "A bigger, hotter fireball."],
		["plasma", "Plasma grenade", "A plasma burst, brighter and more blue-white than a thermal."],
		["cryo", "Cryoban grenade", "A freezing burst: ice, mist, glints, no fireball."],
		["ion", "Ion grenade", "Matches the ion ray: a cyan-teal EMP dome and ground ring, filaments crawling over the ground, no forked lightning."],
		["stun", "Stun grenade", "A flash-bang: a white strobe flash, a pressure ring and dust kick, a short haze; no lightning."],
		["sonic", "Sonic grenade", "Rings of sound spreading out."],
		["gas", "Poison gas grenade", "A murky dark yellow-green cloud with dark cores that lingers (about 6 s)."],
		["adhesive", "Adhesive grenade", "A sticky puddle and strands."],
	]
	for g in grenades:
		out.append({"id": "grenade_" + g[0], "group": "Grenades", "title": g[1], "checks": [], "kind": "grenade", "arg": g[0],
			"look": g[2] + " Recognisable without the log? The scorch decal is visual_fx's job and is not drawn on the board."})
	# Script visual effects through the real visual_fx.gd: [id, title, effect number, ticks (0: played
	# once), where ("target": on the target, "source": on the caster, "place": at the caster's feet),
	# look]. The numbers are the standard VFX_* values; the models come from the profile's cache.
	var powers := [
		# (ADR-0062 V4) A script visual with no cast behind it (a cutscene's) draws its power's designed look,
		# target only: what lands on the creature, never a gather, an arm or anything from a caster.
		["push", "Force Push", 1014, 0, "target", "The designed Push hit on the target: no cone from a caster, no magenta stars."],
		["wave_hit", "Force Wave (on each victim)", 1017, 0, "target", "The designed Wave hit on the victim."],
		["wave", "Force Wave (round the caster)", 3001, 0, "place", "The designed Wave ring rolling out from the place."],
		["whirlwind", "Force Whirlwind (on a victim)", 1018, 0, "target", "The designed Whirlwind vortex on the target."],
		["whirlwind_dur", "Force Whirlwind (held, 3 s)", 2007, 180, "target", "The designed vortex holding the target for 3 s, then ending."],
		["choke", "Choke", 1004, 0, "target", "The designed Choke collar at the throat, not a pop."],
		["mind_1", "Valor (first rank)", 1031, 0, "target", "The designed Valor look on the target, not a pop."],
		["mind_2", "Knight Valor", 1033, 0, "target", "The designed Knight Valor look, a step stronger."],
		["mind_3", "Master Valor", 1034, 0, "target", "The designed Master Valor look, the strongest."],
		["fear", "Fear", 1041, 0, "target", "The designed Fear wisps at the head (the lasting fear look is the status entry)."],
		["horror", "Horror", 1042, 0, "target", "The designed Horror look on the target."],
		["insanity", "Insanity", 1043, 0, "target", "The designed Insanity look on the target."],
		["suppress", "Force Suppression", 1032, 0, "target", "The designed Suppression hit on the target."],
		["breach", "Force Breach", 1012, 0, "target", "The designed Breach hit on the target."],
		["heal", "Heal", 1019, 0, "source", "The designed Heal bloom on the healed creature (Grrrwahrr's heal), no caster gather."],
		["cure", "Cure (no Force power behind it)", 1005, 0, "source", "Unchanged: a medpac or plot script's Cure row keeps its own look; only Force Cure draws the designed one."],
		["jump", "Force Jump (landing)", 1002, 0, "source", "The designed landing where the jumper lands."],
		["repair", "Droid repair kit", 1048, 0, "source", "A pop on the user (no family: unchanged)."],
		["droid_disable", "Droid disabled", 1007, 0, "target", "The designed Droid Disable crackle on the droid."],
		["droid_kill", "Droid destroyed (no Force power behind it)", 1008, 0, "target", "Unchanged: a scripted droid death keeps its explosion; only Destroy Droid draws the designed one."],
		["lightning_l", "Force Lightning on a victim (3 s)", 1021, 180, "target", "The designed lightning crawling over the victim for 3 s, no bolts from anyone's hands."],
		["lightning_s", "Shock on a victim (2 s)", 1028, 120, "target", "The designed Shock crawl on the victim for 2 s."],
		["hold", "Hold (5 s)", 2008, 300, "target", "The designed Stasis hold on the creature for 5 s, then it ends."],
		["drain", "Drain on a victim (2 s)", 1009, 120, "target", "The designed Drain on the victim, no stream back to a caster."],
		["death_field", "Death Field on a victim", 1006, 0, "target", "The designed Death Field on the victim."],
		["afflict", "Affliction (5 s)", 1003, 300, "target", "The designed Affliction sap on the creature for 5 s."],
		["aura", "Force Aura (5 s)", 1011, 300, "source", "The designed Aura shell round the creature for 5 s."],
		["armour", "Force Armour (5 s)", 1010, 300, "source", "The designed Armour shell round the creature, ending after 5 s."],
		["shield", "Force Shield (5 s)", 1015, 300, "source", "The designed Shield shell round the creature, ending after 5 s."],
		["resist_e", "Resist Elements (5 s)", 1025, 300, "source", "The designed Resist look on the creature for 5 s."],
		["resist_f", "Resist Force (5 s)", 1026, 300, "source", "The designed Resist Force look for 5 s."],
		["resist_p", "Resist Poison (5 s)", 1027, 300, "source", "The designed Resist look for 5 s."],
		["speed", "Burst of Speed (5 s)", 2004, 300, "source", "The designed Speed look on the creature for 5 s."],
		["knight_speed", "Knight Speed (5 s)", 2031, 300, "source", "The designed Knight Speed look for 5 s."],
	]
	for p in powers:
		out.append({"id": "vfx_" + p[0], "group": "Force and feats", "title": p[1], "checks": [], "kind": "visual",
			"arg": {"effect": p[2], "ticks": p[3], "on": p[4]}, "look": p[5]})
	var feats := [
		["power_attack", "Power Attack (saber)", 4027, "A pop on the attacker, gone in about a second."],
		["power_attack_m", "Master Power Attack (saber)", 4028, "A stronger pop."],
		["critical", "Critical Strike (saber)", 4025, "A pop."],
		["flurry", "Flurry (saber)", 4030, "A pop, not a stream winding up the body."],
		["whirlwind", "Whirlwind (saber)", 4031, "A pop, not a stream."],
		["power_blast", "Power Blast", 4013, "A pop."],
		["rapid_shot", "Rapid Shot", 4022, "A pop, not a stream."],
		["multi_shot", "Multi Shot", 4016, "A pop, not a stream."],
		["sniper", "Sniper Shot", 4038, "A pop."],
		["deflect", "Blaster bolt deflected", 4023, "Sparks off the blade (unchanged: was a burst before)."],
		["saber_sparks", "Saber sparks", 4004, "Sparks (unchanged)."],
	]
	for f in feats:
		out.append({"id": "vfx_" + f[0], "group": "Force and feats", "title": f[1], "checks": [], "kind": "visual",
			"arg": {"effect": f[2], "ticks": 0, "on": "source"}, "look": f[3]})
	# Energy shields (fx-redesign 4.2): the content effect rows of the shield looks, played on the caster
	# for 10 s, with the shield's data in `shield` (what it soaks, whether it ever runs out: the
	# board sends it as the core's ForceShield effect would) and a hit on it every 1.2 s from the
	# other body. "current" draws the content model; "new" draws the hex shield. The masks are
	# DAMAGE_TYPE_* bits: every non-physical type, and that plus the physical ones.
	var energy_mask := 8176
	var shields := [
		["shield_a", "Energy shield (blue row)", 2040, {"mask": energy_mask, "permanent": false}, "Soaks energy only: cyan hex cells wrapped round the body, raising from the belt, a scan line, ripples where hit, a collapse at 10 s."],
		["shield_b", "Energy shield (green row)", 2044, {"mask": energy_mask, "permanent": false}, "Same hex shield as the blue row: the look follows what it soaks, not the row."],
		["shield_c", "Energy shield (red row)", 2045, {"mask": energy_mask, "permanent": false}, "Same hex shield again."],
		["shield_all", "Energy shield (soaks all damage)", 2047, {"mask": energy_mask + 7, "permanent": true}, "White-cyan and denser cells: it soaks everything and never runs out."],
	]
	for sh in shields:
		out.append({"id": "vfx_" + sh[0], "group": "Shields", "title": sh[1], "checks": [], "kind": "visual",
			"arg": {"effect": sh[2], "ticks": 600, "on": "source", "shield": sh[3]}, "look": sh[4]})
	# Every Force power cast for real by a Jedi at an inert Sith (smoke/effects_board_casts.gd). The
	# numbers are the rows of the standard FORCE_POWER_* constants; the order is the board's.
	var casts := [
		[23, "Force Push"], [27, "Force Whirlwind"], [26, "Force Wave"],
		[46, "Stun"], [29, "Stasis"], [44, "Stasis Field"],
		[6, "Affect Mind"], [14, "Dominate Mind"],
		[16, "Fear"], [30, "Horror"], [31, "Insanity"],
		[45, "Slow"], [7, "Affliction"], [38, "Plague"],
		[9, "Choke"], [32, "Kill"], [11, "Death Field"], [15, "Drain Life"],
		[50, "Wound"], [43, "Shock"], [35, "Force Lightning"], [25, "Force Storm"],
		[28, "Heal"], [10, "Cure"],
		[42, "Energy Resistance"], [40, "Improved Energy Resistance"], [41, "Resist Force"], [20, "Force Immunity"],
		[48, "Force Suppression"], [19, "Force Breach"],
		[8, "Burst of Speed"], [34, "Knight Speed"], [37, "Master Speed"],
		[18, "Force Aura"], [24, "Force Shield"], [17, "Force Armour"],
		[22, "Force Valor"], [33, "Knight Valor"], [36, "Master Valor"],
		[49, "Throw Lightsaber"], [4, "Advanced Throw Lightsaber"],
		[12, "Disable Droid"], [13, "Destroy Droid"], [47, "Droid Stun"],
	]
	for c in casts:
		out.append({"id": "cast_%d" % c[0], "group": "Force powers, cast", "title": c[1], "checks": [], "kind": "cast",
			"arg": c[0], "look": "The whole cast: the caster's clip, what travels, what lands, the target's reaction and any lasting look."})
	# Emitter models (v0.4.0): a content model from the profile's cache run through the real
	# emitter path (builder instance, EMITTERS.bind and drive, as module.gd does). arg: {model, clip (looped on the
	# model's player), mode ("still", "sweep": the model circles, "fly": shot along the stage like a bolt, at
	# `speed` m/s), every (seconds between replays, 0 once), dist (camera distance), bodies (draw the two
	# bodies)}. The models were picked by scanning the cached emitters' own fields (counts only here).
	var em := "Emitters"
	var models := [
		# [id, title, checks, arg, look]
		["grav_jet", "Water jet falls back (plc_fntnsht01)", [], {"model": "plc_fntnsht01", "dist": 5.0},
			"Positive mass on camera-facing droplets: they leave the jet, slow, and arc back DOWN. B off: the earlier look, for comparison."],
		["grav_embers", "Sparks arc and drop (v_rancorexp_imp)", [], {"model": "v_rancorexp_imp", "clip": "impact", "every": 3.0, "dist": 6.0},
			"Positive mass: the sparks thrown out fall in arcs, not straight lines. Replays every 3 s."],
		["grav_rocks", "Thrown debris falls (v_damagetat)", [], {"model": "v_damagetat", "every": 3.0, "dist": 6.0},
			"Positive mass (heavy): chunks flung up and out come down fast. Replays every 3 s."],
		["rise_junk", "Smoke drifts up from a wrecked speeder (plc_jnkspdr1)", [], {"model": "plc_jnkspdr1", "dist": 5.0},
			"Negative mass: the smoke rises, slowly and turning, not hanging in place or sinking. B off: the earlier look."],
		["rise_smoke", "Smoke drifts up from a second wreck (plc_jnkspdr2)", [], {"model": "plc_jnkspdr2", "dist": 5.0},
			"Negative mass: a lazy plume rising and spreading, not hanging in place or falling."],
		["rise_bubbles", "Bubbles rise off a diving suit (watersuit)", [], {"model": "watersuit", "dist": 4.0},
			"Negative mass: bubbles float UP from the suit and thin out."],
		["drag_bugs", "Insect swarm slows as it flies (plc_buzzbugs)", [], {"model": "plc_buzzbugs", "clip": "on", "dist": 5.0},
			"A point-to-point emitter with drag 0.9: the bugs fly out fast and settle, drag acting. B off: the earlier look."],
		["drag_waves_a", "Sea waves, the big sea model (m26aa_se2)", [], {"model": "m26aa_se2", "clip": "animloop1", "dist": 24.0},
			"The wave_* foam sheets (drag 0.6, point to point): they roll in at a believable pace and slow near the end. The whole sea model (78 emitters), recentred; zoom with the wheel."],
		["drag_waves_b", "Sea waves, a smaller sea model (m26ae_se2)", [], {"model": "m26ae_se2", "clip": "animloop1", "dist": 18.0},
			"The same foam rule on a smaller sea model (41 emitters)."],
		["spin_gas", "Gas cloud turns (v_grnpois_fnf)", [], {"model": "v_grnpois_fnf", "clip": "impact", "every": 4.0, "dist": 6.0},
			"particlerot -2 as radians per second: the cloud puffs turn slowly, the same way, not a jitter. Replays every 4 s."],
		["spin_smoke", "Smoke turns as it rises (plc_cjar5)", [], {"model": "plc_cjar5", "dist": 5.0},
			"particlerot 1.5: smoke puffs turn about their view axis as they rise."],
		["spin_whirl", "Whirlwind swirl (v_whwind_dur)", [], {"model": "v_whwind_dur", "clip": "impact", "every": 4.0, "dist": 5.0},
			"particlerot 1: the swirl sprites turn at about a sixth of a turn per second."],
		["blur_bolt_b", "Blaster bolt, blue, at game speed (w_laserfire_b)", [], {"model": "w_laserfire_b", "mode": "fly", "speed": 42.0, "bodies": true},
			"motion_blur: a streak lagging BEHIND the bolt, longer the faster it goes (42 m/s here, about 0.3 s across the stage; Space repeats it)."],
		["blur_bolt_r", "Blaster bolt, red, at game speed (w_laserfire_r)", [], {"model": "w_laserfire_r", "mode": "fly", "speed": 42.0, "bodies": true},
			"The same streak rule on the red bolt."],
		["blur_bolt_slow", "Bolt with a particle trail, slowed (w_laserfire)", [], {"model": "w_laserfire", "mode": "fly", "speed": 10.0, "bodies": true},
			"The bolt model with a motion_blur fountain trail (blur 1), flown at 10 m/s so the streak can be watched."],
		["linked_flame", "Flame ribbon from a moving point (v_flame_dur)", [], {"model": "v_flame_dur", "mode": "sweep", "dist": 5.0},
			"A fountain with render linked: its particles join into a ribbon that follows the point as it circles. B off: loose particles."],
		["linked_fl_sbr", "Linked flame, melee (v_fl_m_sbr)", [], {"model": "v_fl_m_sbr", "clip": "impact", "mode": "sweep", "every": 4.0, "dist": 5.0},
			"Render linked on a moving point: a ribbon, not separate sprites."],
		["linked_fl_stf", "Linked flame, staff (v_fl_m_stf)", [], {"model": "v_fl_m_stf", "clip": "impact", "mode": "sweep", "every": 4.0, "dist": 5.0},
			"The same ribbon rule on the staff row."],
		["wz_holo1", "Hologram pedestal, lit (plc_holoart1)", [], {"model": "plc_holoart1", "clip": "on", "dist": 4.0},
			"aligned_to_world_z must be UNCHANGED by v0.4.0: the standing figure faces you as you orbit, upright, the same with B on and off."],
		["wz_holo2", "Hologram pedestal, the other (plc_holoart2)", [], {"model": "plc_holoart2", "clip": "on", "dist": 4.0},
			"The same unchanged check on the second pedestal."],
		["wz_starmap", "Star map display (plc_starmap)", [], {"model": "plc_starmap", "clip": "on", "dist": 8.0},
			"The star map's symbols (aligned_to_world_z singles) draw as before: B on and off look the same."],
	]
	for m in models:
		out.append({"id": "model_" + m[0], "group": em, "title": m[1], "checks": m[2], "kind": "model", "arg": m[3], "look": m[4]})
	return out
