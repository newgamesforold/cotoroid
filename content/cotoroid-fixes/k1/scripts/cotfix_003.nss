// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-003 (Cotoroid Fixes, ADR-0063): the two pods of one module's puzzle
// area show how full they are with one-frame loops (animloop01 full,
// higher loops lower), which the panel's scripts play only when a level
// changes. Nothing sets them before that, so both pods first stood in their
// full pose while the puzzle counts them empty, and filling one showed no
// change. This pre-hook of the area's entry script (k_pman_28ad_area) puts
// each pod in the loop its counter says, so the pods show their levels when
// the area is entered, then runs the original (served as cotfix_003o).

void ShowLevel(string sTag, int nLevel, int nLevels)
{
    object oPod = GetObjectByTag(sTag);
    if (!GetIsObjectValid(oPod))
    {
        return;
    }
    if (nLevel < 0)
    {
        nLevel = 0;
    }
    if (nLevel > nLevels)
    {
        nLevel = nLevels;
    }
    AssignCommand(oPod, ActionPlayAnimation(ANIMATION_PLACEABLE_ANIMLOOP01 + nLevels - nLevel, 1.0, 0.0));
}

void main()
{
    ShowLevel("man28_inject", GetGlobalNumber("MAN_VOLUME_A"), 3);
    ShowLevel("man28_contain", GetGlobalNumber("MAN_VOLUME_B"), 5);
    ExecuteScript("cotfix_003o", OBJECT_SELF);
}
