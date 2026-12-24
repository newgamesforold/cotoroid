// SPDX-License-Identifier: GPL-3.0-or-later
//
// Palette of the effects redesign, linear-free
// display values as in scripts/fx_redesign/fx_palette.gd (keep the two in step). A shader that
// takes a colour as a `source_color` uniform should get it from fx_palette.gd; these constants are
// for shaders that mix fixed tokens themselves. `#include "res://scripts/fx_redesign/shaders/fx_palette.gdshaderinc"`.

const vec3 FXP_FORCE_CORE = vec3(0.2275, 0.4196, 1.0);         // #3A6BFF
const vec3 FXP_FORCE_RIM = vec3(0.4980, 0.6510, 1.0);          // #7FA6FF
const vec3 FXP_FORCE_DEEP = vec3(0.0784, 0.1608, 0.4784);      // #14297A
const vec3 FXP_LIGHT_HEART = vec3(1.0, 0.8510, 0.5412);        // #FFD98A
const vec3 FXP_LIGHT_WHITE = vec3(1.0, 0.9569, 0.8627);        // #FFF4DC
const vec3 FXP_DARK_INK = vec3(0.0392, 0.0118, 0.0235);        // #0A0306
const vec3 FXP_DARK_BLOOD = vec3(0.3529, 0.0235, 0.0706);      // #5A0612
const vec3 FXP_DARK_CRIMSON = vec3(0.7529, 0.0941, 0.1647);    // #C0182A
const vec3 FXP_SITH_CORE = vec3(0.9176, 0.9412, 1.0);          // #EAF0FF
const vec3 FXP_SITH_BLOOM = vec3(0.3608, 0.4902, 1.0);         // #5C7DFF
const vec3 FXP_MIND_LIGHT = vec3(0.6235, 0.7216, 1.0);         // #9FB8FF
const vec3 FXP_MIND_DARK = vec3(0.3569, 0.1647, 0.5490);       // #5B2A8C
const vec3 FXP_TECH_SHIELD = vec3(0.2784, 0.8784, 1.0);        // #47E0FF
const vec3 FXP_ION = vec3(0.3020, 0.9490, 0.9020);             // #4DF2E6
const vec3 FXP_STUN_WHITE = vec3(0.8471, 0.9569, 1.0);         // #D8F4FF
const vec3 FXP_STASIS_ICE = vec3(0.6039, 0.8471, 1.0);         // #9AD8FF
const vec3 FXP_ELEC = vec3(0.8118, 0.8784, 1.0);               // #CFE0FF
const vec3 FXP_HASTE_AMBER = vec3(1.0, 0.7020, 0.2784);        // #FFB347
const vec3 FXP_VALOR_GOLD = vec3(1.0, 0.7804, 0.2510);         // #FFC740
const vec3 FXP_WEAK_RED = vec3(1.0, 0.3529, 0.3020);           // #FF5A4D
const vec3 FXP_POISON_BILE = vec3(0.3608, 0.4196, 0.1216);     // #5C6B1F
const vec3 FXP_POISON_VEIN = vec3(0.0235, 0.0627, 0.0118);     // #061003
const vec3 FXP_SLOW_SLATE = vec3(0.4980, 0.5216, 0.5608);      // #7F858F
const vec3 FXP_SLOW_EDGE = vec3(0.4196, 0.2784, 0.6);          // #6B4799
const vec3 FXP_FIRE = vec3(1.0, 0.4157, 0.1020);               // #FF6A1A
const vec3 FXP_COLD = vec3(0.5490, 0.8196, 1.0);               // #8CD1FF
const vec3 FXP_ACID = vec3(0.6078, 0.9098, 0.2118);            // #9BE836
const vec3 FXP_SONIC = vec3(0.7882, 0.7608, 0.8784);           // #C9C2E0
const vec3 FXP_DUST = vec3(0.5412, 0.4980, 0.4392);            // #8A7F70
