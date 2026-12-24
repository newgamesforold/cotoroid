// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-005 (Cotoroid Fixes, ADR-0063): takes the place of k_plev_playpron2,
// a script that stages a creature's death scene (lev_m40ad), which is kept as
// cotfix_005o. The original sends the creature to the mark its death scene is
// made for, but it is uncommandable by then, and such a creature refuses every
// jump: it stays where it fell, the shots miss its face, and it swings into
// place when its death clip starts. This pre-hook puts it on the mark itself,
// commandable for that one order, and then runs the original.

void main()
{
    object oSaul = GetObjectByTag("saulkarath402");
    object oMark = GetObjectByTag("lev_saulend_wp");
    if (GetIsObjectValid(oSaul) && GetIsObjectValid(oMark))
    {
        int bCommandable = GetCommandable(oSaul);
        SetCommandable(TRUE, oSaul);
        AssignCommand(oSaul, JumpToLocation(GetLocation(oMark)));
        AssignCommand(oSaul, SetCommandable(bCommandable, oSaul));
    }
    ExecuteScript("cotfix_005o", OBJECT_SELF);
}
