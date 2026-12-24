# SPDX-License-Identifier: GPL-3.0-or-later
#
# The contract of a family of designed looks (8.1 M0).
# A family is one script in `scripts/fx_redesign/families/` that extends this file; the registry
# (fx_registry.gd) finds it by scanning that folder, so adding a family edits no other file.
#
#   extends "res://scripts/fx_redesign/fx_family.gd"
#   const LOOK := preload("res://scripts/fx_redesign/families/my_family_look.gd")   # optional
#   func id() -> String: return "mind"
#   func power_looks() -> Dictionary: return {"FORCE_POWER_AFFECT_MIND": "affect_mind"}
#   func make_cast_look(look: String, kit: Node) -> Node3D: return MyLook.new(look)
#
# Keys are the profile's `nwscript.nss` constant names: `FORCE_POWER_*` for casts (from
# `CastStarted.spell` through `world.spell_constant_name`) and `VFX_*` for script visuals played
# with no cast (`world.visual_effect_name`). Never a row number. A name no family claims keeps
# today's drawing. Two families claiming the same name: the first by file name wins, the other is
# counted (`fx_registry.stats().conflicts`) and warned about.
#
# A look the family returns is a Node3D extending fx_look.gd; the runner (power_fx.gd) adds it to
# the tree and calls its phase callbacks. Helper scripts a family needs (its own look classes) live
# beside it in a sub-folder of `families/` (the scan reads only the folder's own .gd files, not
# sub-folders) or in its own file whose name starts with "_" (skipped by the scan).
extends RefCounted


## A short id for reports (the board's `designed=` field uses the look id, not this).
func id() -> String:
	return "family"


## FORCE_POWER_* constant name -> look id. Exact names.
func power_looks() -> Dictionary:
	return {}


## VFX_* constant name -> look id, for script visuals with no cast (Force Jump). Exact names; for
## a pattern override `visual_look`.
func visual_looks() -> Dictionary:
	return {}


## (ADR-0062 V4) The visual rows (VFX_* names, a `visualeffects.2da` label or `nwscript.nss` constant)
## and beams this family draws with one of its power looks when no live cast of that power is behind
## them, in cutscenes and other scripts:
##   {"VFX_IMP_HEAL": {"look": "heal", "power": "FORCE_POWER_HEAL"},
##    "VFX_IMP_CURE": {"look": "cure", "power": "FORCE_POWER_CURE", "causes": ["FORCE_POWER_CURE"]}}
## `look` is a look id `make_cast_look` makes; `power` the FORCE_POWER_* name whose side and phases it
## takes; `causes` (optional) limits it to visuals one of these powers' impact scripts plays, so a row
## shared with items or plot scripts keeps its own drawing for them. The look is made with
## `cast.target_only` true for a visual on a creature or at a place (no caster: no gather, no arm, no
## hand bolts; `fx_look.target_only()`), and as an ordinary cast from the beam's source to its target
## for a beam (`cast.from_beam` true).
func row_looks() -> Dictionary:
	return {}


## The look id for a VFX_* name, "" for none. Default: `visual_looks()` by exact name.
func visual_look(vfx_name: String) -> String:
	return str(visual_looks().get(vfx_name, ""))


## Metres round the caster within which a script visual on another creature (or at a place) during
## the cast counts as this cast's and is replaced (an area power's victims). 0: only the caster,
## the target and the creatures the cast's own effects land on.
func claim_radius(_look: String) -> float:
	return 0.0


## Status looks (status_looks.gd STYLES ids) this look stands in for on a creature it holds, while
## it holds (brief 1.5: Whirlwind replaces `force_held`). Exposed by power_fx.replaced_looks().
func replaces_status_looks(_look: String) -> PackedStringArray:
	return PackedStringArray()


## Status looks (status_looks.gd STYLES ids) this look adds on a creature it holds, while it holds it, where
## the core gives none (brief 12: Affliction's poison). Default none.
func adds_status_looks(_look: String) -> PackedStringArray:
	return PackedStringArray()


## Whether this look also replaces the script beams (`EffectBeam`) of the cast. Default false.
func replaces_beams(_look: String) -> bool:
	return false


## The look node of a cast (fx_look.gd), or null to keep today's drawing for this cast.
func make_cast_look(_look: String, _kit: Node) -> Node3D:
	return null


## The look node of a script visual with no cast (fx_look.gd), or null.
func make_visual_look(_look: String, _kit: Node) -> Node3D:
	return null
