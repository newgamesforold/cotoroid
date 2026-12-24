// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-007 (Cotoroid Fixes, ADR-0063): takes the place of k_punk_41aa_ex, an
// area's OnExit script (unk_m41aa), which is kept as cotfix_007o. It calls an
// ambush off whenever the player leaves: the ambushers are destroyed for good
// and the scene after the fight is dropped,
// while the ambush's trigger stays live and later plays its scene with nobody
// in it. Until the player has crossed that trigger (its script sets
// UNK_TEMP11, which nothing else uses) leaving the area changes nothing, so
// the ambush still waits. After that the original runs as before.

void main()
{
    if (GetGlobalBoolean("UNK_TEMP11"))
    {
        ExecuteScript("cotfix_007o", OBJECT_SELF);
    }
}
