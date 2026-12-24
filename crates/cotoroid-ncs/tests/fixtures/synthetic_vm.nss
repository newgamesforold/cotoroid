// SPDX-License-Identifier: GPL-3.0-or-later
// Synthetic, hand-written registry for the NCS VM tests.
// Every name below is invented; none of it comes from a real game script.
// Routine ids are the declaration order (0, 1, 2, ...): keep the order.

int VM_FALSE = 0;
int VM_TRUE = 1;
int VM_SEVEN = 7;
float VM_HALF = 0.5;
string VM_WORD = "word";
vector VM_UNIT = [1.0, 1.0, 1.0];

// 0
void VmNoop();
// 1
int VmAdd(int nA, int nB);
// 2
float VmScale(float fValue, float fFactor = 2.0);
// 3
string VmEcho(string sText = "dflt");
// 4
object VmPick(object oWho = OBJECT_SELF);
// 5
vector VmShift(vector vFrom, vector vBy = [1.0, 2.0, 3.0]);
// 6
effect VmMakeEffect(int nKind = VM_SEVEN);
// 7
event VmMakeEvent(int nNumber);
// 8
location VmMakeLocation(vector vPos, float fFacing);
// 9
talent VmMakeTalent(int nId);
// 10
void VmLater(float fSeconds, action aWork);
// 11
void VmAssign(object oTarget, action aWork);
// 12
void VmDo(action aWork);
// 13
int VmTakeEffect(effect eEffect);
// 14
object VmInvalidDefault(object oWho = OBJECT_INVALID);
// 15
int VmFlags(int nA, int nB = VM_TRUE, float fC = VM_HALF, string sD = VM_WORD);
// 16
void VmTakeAll(int nA, float fB, string sC, object oD, vector vE, effect eF, event eG, location lH, talent tI);
