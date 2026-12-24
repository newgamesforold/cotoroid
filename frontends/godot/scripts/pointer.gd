# SPDX-License-Identifier: GPL-3.0-or-later
#
# Where the player points, for the world: the mouse cursor (Cursor controls), or the centre of the
# screen while Mouse look hides the cursor or a gamepad plays (control_style.gd sets
# `centre`). Code that picks the floor or a creature "under the pointer" asks here instead of
# reading the mouse, so an aimed grenade or a hovered trap follows the reticle in Mouse look.
# Presentation only: nothing here reaches the core.
extends RefCounted

## True while the screen centre is the pointer (control_style.gd keeps it).
static var centre := false


## The pointer's position in `viewport`.
static func position(viewport: Viewport) -> Vector2:
	if centre:
		return viewport.get_visible_rect().size * 0.5
	return viewport.get_mouse_position()
