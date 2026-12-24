// SPDX-License-Identifier: GPL-3.0-or-later
// Synthetic engine declarations for the cotoroid-nsc tests. Hand-written; every name is invented
// except the four the compiler treats specially (TRUE, FALSE, OBJECT_SELF, OBJECT_INVALID).

int TRUE = 1;
int FALSE = 0;
object OBJECT_SELF = 0x00000000;
object OBJECT_INVALID = 0x7F000000;
int SYN_SEVEN = 7;
int SYN_MINUS = -5;
int SYN_ALIAS = SYN_SEVEN;
float SYN_HALF = 0.5;
string SYN_WORD = "syn";

void SynNoop();
int SynAdd(int nA, int nB);
void SynLater(float fSeconds, action aWork);
void SynAssign(object oWho, action aWork);
int SynPick(int nA, int nB = 7, int nC = SYN_MINUS);
object SynSelf(object oWho = OBJECT_SELF);
string SynName(int nId);
vector SynVec(float fX = 0.0, float fY = 1.0, float fZ = 2.0);
effect SynEffect(int nKind);
location SynPlace(vector vAt, float fFacing);
void SynTake(string sText, object oWho = OBJECT_INVALID);
