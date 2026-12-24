# SPDX-License-Identifier: GPL-3.0-or-later
#
# Status looks (ADR-0026 amendment 29): a lasting condition a creature is under, shown on its body
# for as long as it holds. The original shows most of them only when a script adds its own visual or
# icon, so an item's poison left a creature looking as it always did; this is this build's own cue.
#
# The core decides nothing here. `world.status_looks()` lists, from the world's effect list, which
# looks each creature shows now; this node draws what is listed and ends what is not. It asks again
# when an event may have changed the list (an effect applied or removed, a death, a module change,
# a restore) and every RECHECK seconds as a backstop. A poison tick (the poisoned creature takes
# effect damage) flares its look.
#
# Styles are rows of STYLES, keyed by the look's name (stepper/status_looks.rs `StatusLook::name`).
# A look the table has no row for is counted (`unstyled`) and warned about once, never drawn with a
# guess. Tiers (scripts/modern_fx.gd): 0 draws nothing (the original's look), 1 the body shell, 2 and
# up adds the particles and extras and, for a style with `refract`, the screen-warp pass. The "Show status effects on characters" setting turns all of it off.
extends Node

const SETTINGS := preload("res://scripts/settings.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const LOOK := preload("res://scripts/status_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")

const RECHECK := 1.0       # seconds between backstop refreshes
const MAX_LOOKS := 48      # looks drawn at once; more are counted, never dropped silently
## Looks drawn on one creature: the world lists a creature's looks by precedence (a creature that
## cannot act first), and only the first ones are drawn so that the colours do not pile up. The
## rest are counted (`per_creature_cap`).
const MAX_PER_CREATURE := 2

## One row per look (the rows from before the
## redesign were removed), drawn by body shell v2 (shaders/status_body_v2.gdshader; keys in status_look.gd). Colours come
## from the palette (fx_palette.gd). Every look: dissolve in 0.3 s / out 0.4 s, idle 25-40 %, a tick
## pulse to 70 %, one anchor on the body. `flow` "down" appears from the top (holds, sapping), "up" from
## the feet (lifting). motes count at tier 3 (half at tier 2, none at tier 1, half as many again at tier 4).
# `envelops`: the look surrounds the whole creature (ice), so the redesigned powers' body aura hides
# under it (brief 10 rule 2; `envelops(index)` below, asked by power_fx.gd).
const STYLES := {
	# Stasis: translucent ice crystal 2 cm out, facets, a band sliding down every 3 s, still glints;
	# shatters at the end (tier 2 and up), frost on the floor, refraction at tier 3.
	"stasis": {
		"colour": PALETTE.STASIS_ICE, "heart": Color(0.85, 0.95, 1.0, 0.25), "pattern": "facets", "anchor": "whole", "flow": "down",
		"grow": 0.02, "idle": 0.32, "breath": 0.1, "pulse_hz": 0.1, "veins": 1.0, "fill": 0.9, "band_period": 3.0, "cell": 7.0,
		"rim": 0.9, "refract": 0.012, "extras": ["frost", "shatter"], "envelops": true,
		"motes": 8, "motes_at": "body", "mote_box": Vector3(0.3, 0.75, 0.3), "mote_rise": 0.02, "mote_spread": 180.0,
		"mote_size": 0.03, "mote_life": 1.6,
	},
	# Stun: three thin rings slide down the body, small arcs jump between them, sparks at the hands.
	"stun": {
		"colour": PALETTE.STUN_WHITE, "pattern": "rings", "anchor": "whole", "flow": "down",
		"idle": 0.4, "breath": 0.15, "pulse_hz": 2.0, "veins": 1.2, "jumps": 8.0, "rim": 0.55, "extras": ["hand_sparks"],
		"motes": 0,
	},
	# Asleep: a breathing glow (0.25 Hz) on the head and chest, slow ripples sinking, three breath motes
	# from the head; the end is one bright breath.
	"sleep": {
		"colour": Color("#B399FF"), "pattern": "ripple", "anchor": "head_chest", "flow": "down",
		"idle": 0.3, "breath": 0.8, "pulse_hz": 0.25, "veins": 0.5, "creep": -0.05, "rim": 0.8, "end_flare": true,
		"motes": 3, "motes_at": "head", "mote_box": Vector3(0.08, 0.05, 0.08), "mote_rise": 0.18, "mote_spread": 20.0,
		"mote_size": 0.07, "mote_life": 3.0,
	},
	# Held by the Force with no designed look of its own: a turning refraction band round the chest, a
	# Force-blue rim, six grit motes orbiting; no body fill. A damage tick tightens the band.
	"force_held": {
		"colour": PALETTE.FORCE_CORE, "edge_colour": Color(PALETTE.FORCE_RIM.r, PALETTE.FORCE_RIM.g, PALETTE.FORCE_RIM.b, 0.5),
		"pattern": "band", "anchor": "whole", "flow": "down", "grow": 0.04, "idle": 0.38, "breath": 0.1, "pulse_hz": 0.5,
		"rim": 0.55, "band_h": 0.1, "tighten": 0.05, "turns": 0.5, "veins": 1.0, "refract": 0.02, "tick": true,
		"motes": 6, "motes_at": "chest", "mote_ring": 0.42, "mote_rise": 0.1, "mote_spread": 5.0, "mote_orbit": 1.2,
		"mote_size": 0.03, "mote_life": 2.0, "mote_color": PALETTE.DUST,
	},
	# Afraid (fear, horror): bruised-violet veins over the head and shoulders, ink tendrils hanging from
	# the shoulders and dripping, a quick 1.8 Hz flutter; it flows down.
	"fear": {
		"colour": PALETTE.MIND_DARK, "dark_colour": PALETTE.DARK_INK, "pattern": "tendrils", "anchor": "head_shoulders", "flow": "down",
		"idle": 0.4, "breath": 0.35, "pulse_hz": 1.8, "veins": 0.9, "creep": -0.35, "dark": 0.8, "rim": 0.6,
		"motes": 4, "motes_at": "throat", "mote_box": Vector3(0.22, 0.05, 0.12), "mote_rise": 0.15, "mote_spread": 20.0, "mote_down": true,
		"mote_gravity": -1.2, "mote_size": 0.05, "mote_life": 1.2,
	},
	# Confused: three yellow motes circling the head on a tilted, wobbling ring (1.6 turns/s), and a faint
	# swirl above; the body shows almost nothing.
	"confused": {
		"colour": Color("#FFD94D"), "pattern": "veins", "anchor": "head", "flow": "up",
		"idle": 0.2, "breath": 0.3, "pulse_hz": 0.9, "veins": 0.3, "creep": -0.12, "rim": 0.5, "extras": ["orbit3", "spiral"],
		"motes": 0,
	},
	# Poisoned (passed in review, unchanged): bile rim, near-black veins seeping down from the chest,
	# drips, a flare on each tick; now it dissolves in and out.
	"poison": {
		"colour": PALETTE.POISON_BILE, "dark_colour": PALETTE.POISON_VEIN, "pattern": "veins", "anchor": "chest_down", "flow": "down",
		"idle": 0.6, "breath": 0.25, "pulse_hz": 0.6, "pulse_to": 1.0, "veins": 0.7, "creep": -0.18, "dark": 0.55, "dark_chest": true,
		"tick": true, "rim": 0.75,
		"motes": 8, "motes_at": "chest", "mote_box": Vector3(0.2, 0.3, 0.15), "mote_rise": 0.04, "mote_spread": 180.0,
		"mote_gravity": -1.6, "mote_size": 0.03, "mote_life": 1.0,
	},
	# Entangled (adhesive): six strands climbing from the floor to the knees, a puddle under the feet,
	# a vein shell on the legs only (tier 1).
	"rooted": {
		"colour": Color(0.6, 0.75, 0.3), "pattern": "veins", "anchor": "legs", "flow": "up",
		"idle": 0.38, "breath": 0.2, "pulse_hz": 0.4, "veins": 0.8, "creep": 0.05, "rim": 0.6, "extras": ["strands", "puddle"],
		"motes": 0,
	},
	# Slowed (passed, unchanged): slate with a violet edge, sinking ripples; heavy dust falls from the hands.
	"slow": {
		"colour": PALETTE.SLOW_SLATE, "edge_colour": Color(PALETTE.SLOW_EDGE.r, PALETTE.SLOW_EDGE.g, PALETTE.SLOW_EDGE.b, 0.8),
		"pattern": "ripple", "anchor": "whole", "flow": "down", "idle": 0.45, "breath": 0.3, "pulse_hz": 0.3, "veins": 0.6, "creep": -0.12,
		"rim": 0.7, "extras": ["hand_dust"],
		"motes": 6, "motes_at": "head", "mote_box": Vector3(0.25, 0.3, 0.25), "mote_rise": 0.03, "mote_gravity": -0.5,
		"mote_size": 0.045, "mote_life": 2.2,
	},
	# Hasted: amber, quick rings climbing, motes streaming up. (The Speed family's trails are a later piece.)
	"haste": {
		"colour": PALETTE.HASTE_AMBER, "pattern": "ripple", "anchor": "whole", "flow": "up",
		"idle": 0.4, "breath": 0.2, "pulse_hz": 1.6, "veins": 0.6, "creep": 0.6, "rim": 0.7,
		"motes": 8, "motes_at": "feet", "mote_box": Vector3(0.22, 0.3, 0.22), "mote_rise": 1.2, "mote_spread": 6.0,
		"mote_size": 0.03, "mote_life": 0.8,
	},
	# Cut off from the Force (psychic static): grey-white screen-noise on the head, 12 Hz, a ring of static motes.
	"static": {
		"colour": Color(0.85, 0.85, 0.9), "pattern": "static", "anchor": "head", "flow": "down",
		"idle": 0.45, "breath": 0.2, "pulse_hz": 1.0, "veins": 1.6, "jumps": 12.0, "rim": 0.5,
		"motes": 8, "motes_at": "head", "mote_ring": 0.26, "mote_rise": 0.0, "mote_spread": 0.0, "mote_orbit": 0.8, "mote_bursts": 0.5,
		"mote_size": 0.035, "mote_life": 0.45,
	},
	# The two quiet looks: a faint rim flowing down (weakened, red) or up (strengthened, gold) at about 20 %.
	"weakened": {
		"colour": PALETTE.WEAK_RED, "pattern": "veins", "anchor": "whole", "flow": "down",
		"idle": 0.22, "breath": 0.2, "pulse_hz": 0.5, "veins": 0.3, "creep": -0.12, "rim": 0.7, "motes": 0,
	},
	"strengthened": {
		"colour": PALETTE.VALOR_GOLD, "pattern": "veins", "anchor": "whole", "flow": "up",
		"idle": 0.22, "breath": 0.2, "pulse_hz": 0.5, "veins": 0.3, "creep": 0.15, "rim": 0.7, "motes": 0,
	},
}

var world: Object
var module: Object
var enabled := true
## Read the setting at each refresh (a change in Settings shows within RECHECK). A smoke test that
## sets `enabled` itself turns this off.
var follow_setting := true
var counts := {"refreshes": 0, "drawn": 0, "ended": 0, "no_body": 0, "unstyled": 0, "over_cap": 0, "flares": 0, "per_creature_cap": 0,
	"replaced": 0, "particles_refused": 0, "dying_cut": 0}
## The redesigned power looks (scripts/fx_redesign/power_fx.gd), or null: a status look a designed look stands
## in for (`replaced_looks`, brief 1.5) is not drawn while it holds. Found by itself when left null: a
## `_power_fx` of the module, or a sibling node of the module.
var power: Node = null
const MAX_DYING := 24      # looks dissolving out at once (redesign); more are cut short and counted
var _dying: Array = []     # nodes ending (redesign): ticked until their dissolve is done
var _live := {}            # "index:look" -> status_look node
var _dirty := true
var _since := 0.0
var _tier_version := -1
var _warned := {}


func setup(core_world: Object, owner_module: Object) -> void:
	world = core_world
	module = owner_module
	name = "StatusLooks"
	enabled = bool(SETTINGS.get_value(SETTINGS.STATUS_LOOKS))
	if world != null and world.has_signal("step_events"):
		world.step_events.connect(_on_step_events, CONNECT_DEFERRED)


## Turns the looks on or off (the setting); off ends every look at once.
func set_enabled(on: bool) -> void:
	follow_setting = false
	enabled = on
	_dirty = true


## Ends everything drawn and draws the list again (after a restore or a module change).
func resync() -> void:
	reset()
	_dirty = true
	refresh()


func reset() -> void:
	for key in _live.keys():
		_end(key, true)
	_free_dying()


func stats() -> Dictionary:
	var out := counts.duplicate()
	out["live"] = _live.size()
	out["dying"] = _dying.size()
	return out


func _free_dying() -> void:
	for node in _dying:
		if is_instance_valid(node):
			(node as Node).queue_free()
	_dying.clear()


## The redesigned power runner, when there is one.
func _power_node() -> Node:
	if power != null and is_instance_valid(power):
		return power
	var found: Variant = null
	if module != null and is_instance_valid(module):
		found = module.get("_power_fx")
		if not (is_instance_valid(found) and found is Node) and module.get_parent() != null:
			for c in module.get_parent().get_children():
				if c.has_method("replaced_looks") and c.has_method("claims_visual"):
					found = c
					break
	if is_instance_valid(found) and found is Node:
		power = found
		return power
	return null


## Whether a look drawn on entity `index` now surrounds it (its style row has `envelops`: stasis
## ice). The redesigned powers' body aura hides meanwhile (brief 10 rule 2; power_fx.gd `envelops`).
func envelops(index: int) -> bool:
	var prefix := "%d:" % index
	for key in _live:
		if not str(key).begins_with(prefix):
			continue
		var node: Variant = _live[key]
		if is_instance_valid(node) and node is Node and bool((node.get("style") as Dictionary).get("envelops", false)):
			return true
	return false


## The node drawing `look` on entity `index`, or null.
func look_node(index: int, look: String) -> Node:
	return _live.get("%d:%s" % [index, look])


func _process(delta: float) -> void:
	var held: bool = world != null and world.has_method("audio_clock_held") and bool(world.audio_clock_held())
	step(delta, held)


## One frame: `delta` seconds of the game clock.
func step(delta: float, held := false) -> void:
	if MODERN_FX.version != _tier_version:
		# The tier changed: the motes come and go with it, so every look is built again.
		_tier_version = MODERN_FX.version
		reset()
		_dirty = true
	_since += delta
	if _dirty or _since >= RECHECK:
		refresh()
	for key in _live.keys():
		var node: Node = _live[key]
		if not is_instance_valid(node):
			_live.erase(key)
			continue
		node.set_held(held)
		if not node.advance(0.0 if held else delta):
			_end(key, true)
	for n in range(_dying.size() - 1, -1, -1):
		var d: Variant = _dying[n]
		if not (is_instance_valid(d) and d is Node):
			_dying.remove_at(n)
			continue
		d.set_held(held)
		if not d.advance(0.0 if held else delta):
			_dying.remove_at(n)
			(d as Node).queue_free()


## Draws what `world.status_looks()` lists and ends what it does not.
func refresh() -> void:
	_dirty = false
	_since = 0.0
	counts["refreshes"] += 1
	if follow_setting:
		enabled = bool(SETTINGS.get_value(SETTINGS.STATUS_LOOKS))
	var wanted := {}
	var per := {}
	var replaced := {}    # entity -> status looks a designed look stands in for
	var runner: Node = _power_node() if MODERN_FX.redesign() else null
	if enabled and MODERN_FX.at_least(MODERN_FX.LOW) and world != null and world.has_method("status_looks"):
		for v in world.status_looks():
			if not v is Dictionary:
				continue
			var i := int(v.get("index", -1))
			var look := str(v.get("look", ""))
			if i < 0 or look == "":
				continue
			if world.has_method("entity_alive") and not world.entity_alive(i):
				continue
			if runner != null and not replaced.has(i):
				replaced[i] = runner.replaced_looks(i)
			if not STYLES.has(look):
				_draw(i, look)    # counted and warned about, not drawn
				continue
			if replaced.has(i) and look in replaced[i]:
				counts["replaced"] += 1    # a designed look stands in for it (brief 1.5)
				continue
			if int(per.get(i, 0)) >= MAX_PER_CREATURE:
				counts["per_creature_cap"] += 1
				continue
			per[i] = int(per.get(i, 0)) + 1
			wanted["%d:%s" % [i, look]] = [i, look]
		# A designed look may ask for a status look on a creature it holds (brief 12: Affliction's poison).
		if runner != null and runner.has_method("added_looks"):
			var added: Dictionary = runner.added_looks()
			for i in added:
				for look in added[i]:
					var key := "%d:%s" % [int(i), str(look)]
					if wanted.has(key) or not STYLES.has(str(look)):
						continue
					if world.has_method("entity_alive") and not world.entity_alive(int(i)):
						continue
					if int(per.get(i, 0)) >= MAX_PER_CREATURE:
						counts["per_creature_cap"] += 1
						continue
					per[i] = int(per.get(i, 0)) + 1
					wanted[key] = [int(i), str(look)]
	for key in _live.keys():
		if not wanted.has(key):
			_end(key)
	for key in wanted:
		if _live.has(key):
			continue
		_draw(int(wanted[key][0]), str(wanted[key][1]))


func _draw(index: int, look: String) -> void:
	if not STYLES.has(look):
		counts["unstyled"] += 1
		if not _warned.has(look):
			_warned[look] = true
			push_warning("status_looks: no style for look '%s'; counted in stats() as unstyled" % look)
		return
	if _live.size() >= MAX_LOOKS:
		counts["over_cap"] += 1
		if not _warned.has("cap"):
			_warned["cap"] = true
			push_warning("status_looks: more than %d looks at once; counted in stats() as over_cap" % MAX_LOOKS)
		return
	var body: Variant = module.get_entity_node(index) if module != null and module.has_method("get_entity_node") else null
	if not (is_instance_valid(body) and body is Node3D and (body as Node3D).is_inside_tree()):
		counts["no_body"] += 1
		return
	var node: Node3D = LOOK.new()
	add_child(node)
	node.attach(body as Node3D, look, STYLES[look])
	counts["particles_refused"] += int(node.refused)
	_live["%d:%s" % [index, look]] = node
	counts["drawn"] += 1


func _end(key: String, now := false) -> void:
	var node: Variant = _live.get(key)
	_live.erase(key)
	if is_instance_valid(node) and node is Node:
		counts["ended"] += 1
		# The look dissolves out (0.4 s) and is ticked from `_dying` until it is done; at the cap of
		# MAX_DYING it is cut short and counted.
		if not now:
			if _dying.size() < MAX_DYING:
				if node.begin_end():
					_dying.append(node)
					return
			else:
				counts["dying_cut"] += 1
				if not _warned.has("dying"):
					_warned["dying"] = true
					push_warning("status_looks: more than %d looks ending at once; counted in stats() as dying_cut" % MAX_DYING)
		(node as Node).queue_free()


func _on_step_events(events_json: String) -> void:
	var parsed: Variant = JSON.parse_string(events_json)
	if parsed is Array:
		ingest(parsed)


## Marks the list stale on the events that can change it, and flares a poisoned creature's look on
## each poison tick (effect damage to a creature that shows the poison look).
func ingest(events: Array) -> void:
	for event in events:
		if not event is Dictionary or event.is_empty():
			continue
		var kind: String = event.keys()[0]
		match kind:
			"EffectApplied", "EffectRemoved", "Died", "ModuleChanged", "EntityDestroyed":
				_dirty = true
			"Damaged":
				var p: Variant = event[kind]
				if p is Dictionary and str(p.get("cause", "")) == "Effect":
					_flare_ticking(p.get("target", {}))    # every look whose row says a damage tick pulses it


## A damage tick (effect damage) on a creature pulses each of its looks whose row has `tick`.
func _flare_ticking(target: Variant) -> void:
	if not target is Dictionary or world == null or not world.has_method("entity_index_for_id"):
		return
	var i := int(world.entity_index_for_id(int(target.get("index", -1)), int(target.get("generation", -1))))
	for look in STYLES:
		if not bool(STYLES[look].get("tick", false)):
			continue
		var node: Variant = look_node(i, look)
		if is_instance_valid(node) and node is Node:
			node.flare()
			counts["flares"] += 1
