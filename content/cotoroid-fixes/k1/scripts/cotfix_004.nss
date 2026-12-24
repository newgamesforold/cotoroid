// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-004 (Cotoroid Fixes, ADR-0063): takes the place of k_plev_airouopn2, an
// airlock door's script, which is kept as cotfix_004o.
// When the party suits up, the door's own script takes both weapons out of
// every member's hands (the space suit holds none), and nothing puts them back
// when the suit comes off at the other airlock.
// This pre-hook notes each member's weapons before the original runs, then
// waits until the suit is off (LEV_SPACESUIT false) and has each member
// equip its own weapons again: the main hand first, then the off hand.
// A weapon the party no longer holds, one somebody wears by then, or a hand
// the player has filled meanwhile is left as it is.

int IsWorn(object oItem)
{
    int i;
    for (i = 0; i < GetPartyMemberCount(); i++)
    {
        object oMember = GetPartyMemberByIndex(i);
        if (GetItemInSlot(INVENTORY_SLOT_RIGHTWEAPON, oMember) == oItem
            || GetItemInSlot(INVENTORY_SLOT_LEFTWEAPON, oMember) == oItem)
        {
            return TRUE;
        }
    }
    return FALSE;
}

int CanEquip(object oMember, object oItem, int nSlot)
{
    return GetIsObjectValid(oItem)
        && !GetIsObjectValid(GetItemInSlot(nSlot, oMember))
        && IsObjectPartyMember(GetItemPossessor(oItem))
        && !IsWorn(oItem);
}

void Restore(object oMember, object oRight, object oLeft, int nTries)
{
    if (!GetIsObjectValid(oMember) || GetIsDead(oMember) || nTries <= 0)
    {
        return;
    }
    if (GetGlobalBoolean("LEV_SPACESUIT"))
    {
        // Still on the hull: look again in a second.
        DelayCommand(1.0, Restore(oMember, oRight, oLeft, 3));
        return;
    }
    int bRight = CanEquip(oMember, oRight, INVENTORY_SLOT_RIGHTWEAPON);
    int bLeft = CanEquip(oMember, oLeft, INVENTORY_SLOT_LEFTWEAPON);
    if (!bRight && !bLeft)
    {
        return;
    }
    if (bRight)
    {
        AssignCommand(oMember, ActionEquipItem(oRight, INVENTORY_SLOT_RIGHTWEAPON, TRUE));
    }
    if (bLeft)
    {
        AssignCommand(oMember, ActionEquipItem(oLeft, INVENTORY_SLOT_LEFTWEAPON, TRUE));
    }
    // A member busy with something else may drop the request: try again.
    DelayCommand(1.0, Restore(oMember, oRight, oLeft, nTries - 1));
}

void main()
{
    // The original suits the party up only when the player has the suit and
    // is not wearing it yet; otherwise it changes nobody's weapons.
    if (GetIsObjectValid(GetItemPossessedBy(GetFirstPC(), "lev40_spacesuit"))
        && !GetGlobalBoolean("LEV_SPACESUIT"))
    {
        int i;
        for (i = 0; i < GetPartyMemberCount(); i++)
        {
            object oMember = GetPartyMemberByIndex(i);
            object oRight = GetItemInSlot(INVENTORY_SLOT_RIGHTWEAPON, oMember);
            object oLeft = GetItemInSlot(INVENTORY_SLOT_LEFTWEAPON, oMember);
            if (GetIsObjectValid(oRight) || GetIsObjectValid(oLeft))
            {
                // The original suits up 1 s from now; the first look comes
                // well after that, once the suit is on.
                DelayCommand(5.0, Restore(oMember, oRight, oLeft, 3));
            }
        }
    }
    ExecuteScript("cotfix_004o", OBJECT_SELF);
}
