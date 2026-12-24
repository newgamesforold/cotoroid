// SPDX-License-Identifier: GPL-3.0-or-later
// Synthetic, hand-written fixture for the cotoroid-ncs tests.
// Every name below is invented; none of it comes from a real game script.
#define SYNTH_COUNT 12
#define synth_int int

/* A block comment
   spanning several lines, with a fake prototype inside:
   int Hidden(int nNever);
*/

int    SYNTH_FALSE = 0;
int SYNTH_TRUE=1;
int SYNTH_NO = SYNTH_FALSE; // trailing comment on a constant line
int SYNTH_FLAG_A = 0x00000001;
int SYNTH_NEG = -5;
float SYNTH_HALF = 0.5;
float  SYNTH_RATIO         = 1.67f;
float SYNTH_NEG_F = -1.5;
float SYNTH_LEAD = .25;
string SYNTH_GREETING = "hello \"synth\"";
string SYNTH_EMPTY = "";
vector SYNTH_ORIGIN = [0.0,0.0,0.0];
vector SYNTH_UP = [0.0, 1, -2.5];
object SYNTH_NOBODY = 0x7F000000;
object SYNTH_ALIAS = SYNTH_NOBODY;

// ---- routines ----

void Alpha();
int AddNumbers(int nA, int nB);
int SynthObjectCount(object oArea = SYNTH_NOBODY);
float Scale(float fValue, float fFactor=1.0, float fBias = -0.5);
string Greet(string sName="", string sSuffix = "!");
vector Move(vector vFrom=[0.0,0.0,0.0], vector vBy = [1.0, 2.0, 3.0]);
void Later(float fSeconds, action aWork);
effect MakeEffect(int nKind, int nAmount = -1);
event MakeEvent(int nNumber); // trailing comment on a prototype
location MakeLocation(vector vPos, float fFacing);
talent MakeTalent(int nId, object oWho = SYNTH_NOBODY);

int
Spread(
    int nA,
    int nB,
    int nC,
    int nD,
    int nE,
    int nF, int nG = 7
);
