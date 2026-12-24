// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-002 (Cotoroid Fixes, ADR-0063): the area-edge triggers of two
// modules start their marker's one-liner, which sends the party back, for
// every party member that enters. Only the leader's crossing runs the
// trigger's own script (served as cotfix_002o); a follower's is ignored.
// Anyone else entering runs it as before.

void main()
{
    object oEntering = GetEnteringObject();
    if (IsObjectPartyMember(oEntering) && oEntering != GetPartyMemberByIndex(0))
    {
        return;
    }
    ExecuteScript("cotfix_002o", OBJECT_SELF);
}
