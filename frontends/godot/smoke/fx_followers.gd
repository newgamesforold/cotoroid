# SPDX-License-Identifier: GPL-3.0-or-later
#
# The followers of the designed looks, for the smokes: a part that asks a function where to be each
# frame (a smoke's or a ring's `follow`, a trail's `source`, the orbiters' `center`) must not outlive
# the node that function was written in. A GDScript lambda that reads a member holds a bare pointer to
# its owner, so calling it once the owner is freed can crash Godot.
# A plain method reference is left out: Godot finds its owner by id and skips the call.
extends RefCounted

const FIELDS := ["follow", "source", "center"]


## Every live part of `power` (power_fx.gd) whose owner is gone or going, as readable lines. Run it
## after each step: the owner is then still queued for deletion, not yet freed.
static func orphans(power: Node) -> PackedStringArray:
	var out := PackedStringArray()
	for look in power.get_children():
		var parts: Variant = look.get("_parts")
		if look.is_queued_for_deletion() or not parts is Array:
			continue
		for p in parts:
			if not is_instance_valid(p) or (p as Node).is_queued_for_deletion():
				continue
			for field in FIELDS:
				var c: Variant = (p as Node).get(field)
				if not c is Callable or not (c as Callable).is_custom():
					continue
				var owner: Object = (c as Callable).get_object()
				if not is_instance_valid(owner) or (owner is Node and (owner as Node).is_queued_for_deletion()):
					out.append("%s: a part's `%s` belongs to a node that is gone" % [look.get("look_id"), field])
	return out
