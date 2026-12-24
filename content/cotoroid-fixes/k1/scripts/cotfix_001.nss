// SPDX-License-Identifier: GPL-3.0-or-later
//
// FIX-001 (Cotoroid Fixes, ADR-0063): takes the place of k_ptar_ramp, a
// ramp's OnUsed script, which is kept as cotfix_001o.
// The ramp's own script answers only once no object has the tag of one slain
// creature. Bodies now lie for 60 s, so when that creature is dead its body is
// taken away first and the ramp's own script runs a moment later, once it is
// gone.
void main()
{
    object oSlain = GetObjectByTag("Calo082");
    if (GetIsObjectValid(oSlain) && GetIsDead(oSlain))
    {
        DestroyObject(oSlain);
        DelayCommand(0.2, ExecuteScript("cotfix_001o", OBJECT_SELF));
        return;
    }
    ExecuteScript("cotfix_001o", OBJECT_SELF);
}
