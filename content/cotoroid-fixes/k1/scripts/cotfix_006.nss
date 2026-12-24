// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-006 (Cotoroid Fixes, ADR-0063): takes the place of k_pkor_ud_galon, a
// creature's OnUserDefined script (korr_m36aa), which is kept as cotfix_006o.
// The area's GIT places the creature on a non-walkable collision slope 1.2 m
// above the ground, so it stands in the air until it first moves, and it never
// does. The first time its own script runs while it is still on that spot, it
// jumps to its own location: the jump puts a creature on the nearest free
// walkable ground. Then the original runs as before.

void main()
{
    vector vHere = GetPosition(OBJECT_SELF);
    // His GIT point is (119.28, 176.78, 2.91); the sand below is at 1.72 m.
    if (vHere.z > 2.5
        && fabs(vHere.x - 119.28) < 0.5
        && fabs(vHere.y - 176.78) < 0.5)
    {
        JumpToLocation(Location(vHere, GetFacing(OBJECT_SELF)));
    }
    ExecuteScript("cotfix_006o", OBJECT_SELF);
}
