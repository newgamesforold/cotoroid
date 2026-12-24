# SPDX-License-Identifier: GPL-3.0-or-later
#
# The clips of a model are shared by every creature that shows it. A model has hundreds of clips
# of about a million keys, some 70 MB, and a crowded area shows a hundred creatures of twenty
# models: with a set of its own for each creature such an area held 8 GB of clips.
#
# Nothing in a clip depends on who plays it but one thing: Godot keeps the loop mode on the clip,
# and one creature may loop a clip another plays once. So a shared clip is never changed. A player
# that wants the other loop mode plays the clip's twin: a copy with that loop mode, made once per
# clip, kept on the clip and put in the player's own TURNED library under the same name.
#
# The rest of the frontend knows clips by the model's names: `clip_name` gives the name of what a
# player has assigned, `for_looping` the name to play a clip under. Presentation only.
extends RefCounted

## Set on an animation library whose clips several players share (creature_model.gd `share_clips`).
const SHARED_META := "cotoroid_shared"
## The library of the twins a player plays.
const TURNED := "turned"
const PREFIX := TURNED + "/"
## Set on a shared clip: its twin.
const TWIN_META := "cotoroid_twin"


## The model's name of the clip `playing` (an AnimationPlayer's assigned or current animation).
static func clip_name(playing: String) -> String:
	return playing.trim_prefix(PREFIX)


## The name under which `player` plays `clip` with the loop mode wanted. A clip that is the
## player's own is set to that loop mode; a shared one is left alone, and its twin is used.
static func for_looping(player: AnimationPlayer, clip: String, looping: bool) -> String:
	var anim := player.get_animation(clip) if player.has_animation(clip) else null
	var mode := Animation.LOOP_LINEAR if looping else Animation.LOOP_NONE
	if anim == null or anim.loop_mode == mode:
		return clip
	if "/" in clip or not player.has_animation_library("") or not player.get_animation_library("").has_meta(SHARED_META):
		anim.loop_mode = mode
		return clip
	if not player.has_animation_library(TURNED):
		player.add_animation_library(TURNED, AnimationLibrary.new())
	var turned := player.get_animation_library(TURNED)
	if not turned.has_animation(clip):
		turned.add_animation(clip, twin_of(anim, mode))
	return PREFIX + clip


## The copy of the shared clip `anim` with loop mode `mode` (made at the first call).
static func twin_of(anim: Animation, mode: Animation.LoopMode) -> Animation:
	if anim.has_meta(TWIN_META):
		return anim.get_meta(TWIN_META)
	var twin := clone_clip(anim)
	twin.loop_mode = mode
	anim.set_meta(TWIN_META, twin)
	return twin


## A copy of `a` made with `copy_track`, which keeps the key times as they are (`Resource.duplicate`
## rounds them to 32 bits, a change of under a microsecond) and, unlike `duplicate`, runs on
## several threads at once.
static func clone_clip(a: Animation) -> Animation:
	var b := Animation.new()
	b.resource_name = a.resource_name
	b.length = a.length
	b.loop_mode = a.loop_mode
	b.step = a.step
	for i in a.get_track_count():
		a.copy_track(i, b)
	for m in a.get_meta_list():
		if m != TWIN_META:
			b.set_meta(m, a.get_meta(m))
	for marker in a.get_marker_names():
		b.add_marker(marker, a.get_marker_time(marker))
		b.set_marker_color(marker, a.get_marker_color(marker))
	return b
