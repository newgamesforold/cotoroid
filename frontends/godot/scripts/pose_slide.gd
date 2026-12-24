# SPDX-License-Identifier: GPL-3.0-or-later
#
# The slide between pose loops. Some placeable models
# show a state with one-frame `animloop*` clips, each holding one pose: the Hrakert Rift kolto
# pods keep one level of kolto per loop, and the panel's scripts play the loop of the new level.
# Their MDL transition time is 0, so the change cut from one level to the next at the moment
# the conversation's camera cut to the pod, and nothing was seen to move. A change from one
# such pose loop to another crossfades over SECONDS instead, so the level visibly rises or
# falls. Presentation only: the core's cue and its timing are unchanged.
extends RefCounted

const CLIP_SHARE := preload("res://scripts/clip_share.gd")

## How long the slide takes (seconds; provisional, the owner's call, not from research).
const SECONDS := 2.0
## The longest clip that counts as a pose (seconds): these models' pose loops are one 30 fps
## frame long; a real loop (the sharks' 20 s swim) is far longer.
const MAX_POSE_LENGTH := 0.05


## Whether `clip` of `player` is a pose loop: an `animloop*` clip no longer than one frame.
static func is_pose(player: AnimationPlayer, clip: String) -> bool:
	if player == null or not clip.begins_with("animloop") or not player.has_animation(clip):
		return false
	var anim := player.get_animation(clip)
	return anim != null and anim.length <= MAX_POSE_LENGTH


## The blend into `clip` when `player` steps to it from the pose loop it has now: SECONDS when
## both are pose loops (the same loop again, as when a cue ends into the rest it set, keeps a
## slide under way going), else -1.0 (the caller's usual blend).
static func blend(player: AnimationPlayer, clip: String) -> float:
	if player == null:
		return -1.0
	var from := CLIP_SHARE.clip_name(player.assigned_animation)
	if from == "" or not is_pose(player, from) or not is_pose(player, clip):
		return -1.0
	return SECONDS
