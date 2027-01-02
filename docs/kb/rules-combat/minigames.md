<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Minigames: Pazaak, races, turret sessions and duel forfeits

Area: rules and combat
Games: KotOR I Provisional, KotOR II partial (parts of the Flip 2 and 4 card Confirmed; the rest of the card game, turret aiming, race and turret configuration, race routines, upgrade screen and duel forfeits Provisional; loss thresholds, swoop gear tables and payouts not established)
Last reviewed: 2027-01-02

The games embed small self-contained games in the story: a card game on its own screen, a vehicle race along a track, a gun-turret session against moving fighters and, in KotOR II, duels that a script arms with forfeit conditions. A script starts each one and later reads a small result value, and the story branches on it. This page gives the rules and mechanisms, not who plays, where, or what is won. Related: [script-vm.md](../scripts-dialogue/script-vm.md), [engine-actions.md](../scripts-dialogue/engine-actions.md), [item-use.md](item-use.md), [force-powers.md](force-powers.md).

## Summary

- (KotOR I) The card game is played in sets; three set wins take the match. Scripts read 1 for a won match and 0 for a lost or abandoned one.
- (KotOR I) The card game uses a shared 40-card main deck and a ten-card side deck per player. A hand of four side cards is dealt once per match.
- (KotOR I) A wager is capped by the credits held and is settled before the end script runs.
- (KotOR I) The card opponent follows a fixed rule-based policy; its only chance elements are the deck order and a random profile choice.
- (KotOR I) A race has a countdown, five gears, inertial steering, a clamped corridor, pads and obstacles. Scripts get an elapsed time and compare it themselves.
- (KotOR I) A turret session succeeds when the remaining-fighter count reaches zero and fails when the player is below a hit-point threshold at the moment of a hit.
- (KotOR I) Turret shots leave the gun's muzzle and fly along the gun's fixed line. Nothing re-aims them at the sight.
- (KotOR II) The card game keeps the same match loop and adds five special side cards, a nine-card set win, tiebreaker resolution, a larger set of opponent decks and an automatic stand for the player.
- (KotOR II) Turrets aim as in KotOR I: shots leave the guns' muzzles on fixed lines (with target aiming off), and there is no crosshair. Three campaign swoop tracks and three turret encounters use the same configuration model as KotOR I's.
- (KotOR II) Race routines (jump, force, track position, follower position, destroy), a three-slot upgrade screen and duel forfeit flags exist. The flags raise an area event when a party member breaks one.

All rules on this page are Provisional unless a row says otherwise: none has been observed in live play.

## KotOR I

### Card game: cards

| Item | Rule |
| --- | --- |
| Main deck | Values 1 to 10, four of each, shuffled once and drawn in order. Rebuilt and reshuffled when empty. A new set keeps the draw position. |
| Side card | Plus (adds), minus (subtracts) or reversible (holder picks the sign on play). Values 1 to 6. |
| Side deck | Ten cards, all chosen before the match can begin. |
| Hand | Four cards from the side deck, dealt uniformly without replacement at match start. Each is usable once per match and is never refilled. |
| Opponent deck | Four fixed profiles, chosen by index. A negative selector picks one of the four uniformly before the hand is dealt. |

### Card game: a set

| Step | Rule |
| --- | --- |
| Start | The player moves first in an ordinary set. Tables and standing flags are empty. |
| Turn opening | A side that is not standing gets one automatic face-up draw. |
| Optional play | At most one hand card per turn, sign chosen first if reversible. |
| Close of turn | End turn (play passes) or stand (total frozen for the set). |
| Auto-stand | Exactly 20, or a full table of nine cards. Applies after the draw and after a hand card. |
| Bust | A total over 20 when the turn ends. Both sides stand and the set ends at once. A hand card that brings the total back to 20 or lower before ending the turn prevents it. |
| Result of a set | One side busted: the other takes the set. Both busted: tie. No bust and both standing: the higher total scores. Equal totals tie. |
| Tied set | Nobody scores, the match goes on. |
| Next set | Tables and standing flags clear. Unused hand cards and set scores stay. |
| Match | The first side with three set scores wins. |

### Card game: opponent policy

It is deterministic given the cards. Define a side's effective total as its real total, or a very low number if it is over 20.

| Order | Rule |
| --- | --- |
| 1 | Standing already: do nothing. Otherwise draw. If that draw stands it or decides the set, stop. |
| 2 | If the player stands and the opponent is ahead of the player but not over 20, stand. |
| 3 | Score each unused hand card in slot order (a reversible card tries its minus sign first). Sums over 20 are worst. Two passes give the lowest safe result and the highest. The baseline is the current total, so a card is picked only if it improves on doing nothing. On a tie the later card displaces the earlier only when the earlier is reversible, so fixed-sign cards go first. |
| 4 | Play the highest card when its total is at least 18, no lower than the player's effective total, and one of: it is 20; it is 19 and the lowest safe result is at least 12; the lowest safe result is at least 14. |
| 5 | Still over 20 after step 4: give up the set without spending a card if the opponent has fewer than two set scores, the player's effective total is at least 18 and no hand card beats it; otherwise play the highest card if one exists. |
| 6 | With the total refreshed: if the player stands and the opponent is behind, end the turn. Else if the total is under 18 and the lowest safe result is under 16, end the turn. Otherwise stand. |

A card played in steps 4 or 5 runs the auto-stand check at once.

### Card game: wager and result

| Situation | Outcome |
| --- | --- |
| Script gives a maximum wager | Cap is the smaller of that and the credits held. Cap of zero or less: no prompt, nothing settled. |
| Wager prompt | Starts at 1, steps by one, stays in 1 to cap. |
| Match ends, wager confirmed | Win adds it. Loss removes it, never below zero credits. |
| Order | Result stored, credits settled, then the caller's end script runs. |
| Quit at the wager prompt | Nothing settled, result 0, end script still runs. |
| Experience or items | None from the card game itself. Scripts decide that afterwards. |
| Tutorial mode | Ending a turn at 16 or more, and standing below 14, each ask for confirmation first. |

### Minigame sessions: results

A module can be declared a minigame area, race or turret, by its own configuration. Position and speed use the session's own coordinate unit and speed parameter. Neither is calibrated to metres. Results reach scripts as several separate values:

| Session | Values scripts read |
| --- | --- |
| Race | Elapsed minutes, seconds and hundredths of a second; a completed state; the script's own attempt and tier bookkeeping |
| Turret | Remaining-fighter count; completion flag |

Both may be cleared on return to the world. A script, not the engine, compares a race time with its target and decides what a loss means. A loss can be more than a free retry.

### Race rules

| Topic | Rule |
| --- | --- |
| States | Countdown, ready, gears 1 to 5, finished. Finished is not a sixth gear. |
| Countdown | Steps at about 0.1, 3, 4 and 5 nominal seconds, so a session takes about five seconds to start. The last step starts the race and resets the time origin. Obstacle hits do not reset it. The length of the visible 3-2-1 is not established. |
| Gears | Ready enters gear 1 with a minimum speed and no check. Upshift from gear 1, 2, 3, 4 needs a forward speed above 60, 100, 150, 210 (equal fails). Each gear has a target speed and an acceleration. Changing gear changes those, not the current speed. |
| Forward speed | Moves toward the target by acceleration times step, stopping at it. Above target it decelerates, but an explicit boost may overshoot. Speed 100 moves one path-unit per second. The conversion to coordinate units depends on the track. |
| Steering | Inertial. With held input u in [-1, 1], lateral velocity w, movement scale M and coefficient L: acceleration = L*u - (L/M)*w. Steady state is M*u, release decays with time constant M/L. L follows the lesser of current speed and 300, so low speed steers slowly. No grip model or steering speed loss. |
| Corridor | After the start, lateral offset is clamped to a fixed span about the origin. Clamping adds no bounce or damage. |
| Pads | An eligible contact outside the invulnerability window multiplies acceleration by 1.1 and speed by 1.05, consumes the pad and opens a 0.3 s window. One track configuration skips this in gear 5. Repeated callbacks are not repeated boosts. |
| Obstacles | In a driving gear, an ordinary hit multiplies speed by 0.7 and asks for feedback. No hit-point loss, no clock reset, no gear change, no end of race. |
| Finish | Crossing a fixed forward coordinate enters finish handling. The kept time is the last sample before the crossing, as whole minutes, whole seconds and hundredths of a second (not milliseconds); nothing interpolates to the finish line. |
| Controls (main character) | Left and right steer (A and D). The primary mouse button or W thrusts and upshifts. No jump in KotOR I. Custom bindings and other alternative keys are not established. |
| Sound | Engine pitch request is 1 + M/3 for a meter value M in 0 to 9, accepted from 0.5 to 2.0. Wind volume is speed divided by 4, truncated. |
| Acceleration by attempt | On some tracks a scale on gear acceleration depends on the attempt number. A scale of zero or less counts as 1. |
| Rewards | Some races pay by timed tier once per newly reached tier, not again for faster repeats; a tier can pay credits or racing bonds, and the two are not interchangeable. Experience for tiers is kept apart from both. Amounts are content. Result, payout and story step are separate outcomes. |

### Turret session

| Topic | Rule |
| --- | --- |
| Start | Completion flag clear. Fighter count rises as fighters are made. Fighters follow individually authored paths of different lengths, so there is no shared speed and no common repeat period. |
| Fighter dies | Count falls by one. At zero or less, completion is set and a return is scheduled. |
| Return route | Priority: a practice context, then a random-encounter context, then the story returns. The first two clear their own flag. |
| Player hit | Before the end sequence starts: if hit points are at or above a configured threshold, damage applies. Below it the loss sequence starts. Ordinary loss requests game over after 4 seconds. The practice context has its own failure handling. |
| Not a rule | Failure at zero hit points, or a fixed number of survivable hits. |
| Bank settings | Per bank: damage, speed, lifespan, firing interval. The interval is a cooldown, not a hit rate. |
| Controls (main character) | Mouse aims, primary button fires. |

### Turret: shots

| Topic | Rule |
| --- | --- |
| Origin | A shot is not made at the craft centre or camera. Each bank has a gun attached to a fixed point on the rotating cockpit. When the gun's fire animation reaches its fire event, the shot appears at the gun's muzzle point with the muzzle's orientation. |
| Firing | One fire input fires every bank whose cooldown is zero, together. Banks do not alternate. A bank plays its sound only if one is configured, so a pair may be audible once. |
| Flight | Straight along the spawn orientation at speed times step, until lifespan ends or a hit. No re-aim toward the sight at fire time. |
| Convergence | Only from the fixed pitch and small opposite inward yaw authored on the two gun attach points. The two lines cross at one range ahead. Closer or farther, shots miss to the side by the guns' spacing. |
| Sight | An aim mark is a mesh on the cockpit, drawn in 3D. No 2D crosshair. It sits slightly above the convergence line as seen from the eye. |
| Camera | With rotation on, the camera follows an eye point on the turret that adds a small downward tilt. |
| Hit test | Each step, the closest distance between the shot's moved segment and the target's segment is compared with the sum of the two entities' configured sphere radii. Equal or less is a hit. Mesh bounds do not matter, so a hit sphere can exceed a visible model. |

## KotOR II

### Card game

Status: Provisional (`behaviour description`, medium confidence). Same as KotOR I, and still Provisional: the main deck, the hand of four dealt once, the set loop with its automatic draw, the nine-card table limit, auto-stand at 20, bust handling, three set wins for the match, the wager and its settlement, the result code scripts read, and the opponent's decision thresholds. The tutorial's End turn warning at 16 or more and Stand warning below 14 also stay. What differs:

| Topic | KotOR II |
| --- | --- |
| Side-card types | The fixed plus, fixed minus and reversible cards of KotOR I, and five special types (below) |
| Tiebreaker card | A reversible plus-or-minus 1 that also settles a tie (see Set result) |
| Double | When played, copies the effective value of the card just before it on its owner's table |
| Flip 2 and 4 | When played, every card on its owner's table that counts plus 2 or plus 4 counts minus from then on, reversible, tiebreaker and variable cards included. Cards that already count minus stay as they are. The Flip card itself counts 0 (that plus 2 is turned, minus 2 stays and the card counts 0 is Confirmed, `original play`; the rest was not seen) |
| Flip 3 and 6 | The same for values 3 and 6 |
| Variable | Reversible, with a magnitude of 1 or 2 picked by its holder (1 if left unset) |
| Opponent decks | A table of 15 rows instead of 4. Rows 0 to 3 are KotOR I's. Rows 4 to 9 are testing decks for the special cards and the last five are the campaign's decks, from very easy to very hard. A negative selector picks uniformly across all 15 rows |

Set result:

| Situation | Outcome |
| --- | --- |
| A side fills all nine table slots without busting | It stands, and wins the set once the other side has finished too with fewer than nine cards, whatever the totals |
| Both sides fill nine non-bust cards | Totals decide, then the tiebreaker rule |
| Both stand without a bust and the totals are equal | Exactly one side holding a tiebreaker card wins the set; both or neither is a tie with no point |

Player auto-stand: whenever the opponent stands on a non-bust total below 20 and the player's own total is above the opponent's and also below 20, the player is stood automatically. It is checked after the player's automatic draw, during the player's turn, and after a side card is played.

Tutorial: a warning is also asked for before a side card is played at a total below 13.

**How the special cards are held.** All five special cards are items of one shared base item with no item properties. They are told apart only by their model variation (and so by their template and tag), not by an entry of their own in a table.

**How the opponent plays them.** In both of its modes, whether it is trying to get the highest total or the lowest, the opponent scores every card it could play by the board total that results, and a result over 20 counts as the worst possible. The Tiebreaker card is scored as plus 1 or minus 1, with no extra credit for its tiebreaker property. Double is scored as the total plus the effective value of the last card on the opponent's board. The two Flip cards are scored by working out the flip on the matching cards of its board. The Variable card is tried with all four choices (minus 1, plus 1, minus 2, plus 2). When two plays give exactly the same total, a later one replaces an earlier standard reversible card, so a fixed-sign card or a special card is preferred over an ordinary reversible card. (Provisional, `behaviour description`, medium confidence.)

### Turret

Status: Provisional (`behaviour description`, medium confidence). The aiming model is KotOR I's: each gun model sits on its own mount point of the cockpit, a shot appears at the gun's muzzle with its orientation and flies straight, nothing re-aims it at the sight when it is fired, as long as the session's target-aiming option is off; what happens with it on is not checked, and the hit radius is the configured sphere radius. The camera model attaches to the turret when rotation is on. There is no 2D crosshair; the only reticles defined belong to ordinary combat targeting.

The three turret encounters are configured differently from each other and from KotOR I's: one or two gun banks, no enemies or several, and different bullet speed, lifespan and firing interval; the camera's tilt is about 3 degrees downward in two and level in the third. Those numbers are area and model data. Not established: the loss thresholds, the return routes, whether the cockpit models' fixed gun angles converge as in KotOR I, and whether the swept hit test is the same.

### Race configuration

Status: Provisional (`behaviour description`, medium confidence). The area declares a race with the model KotOR I uses: session type, movement rate, lateral acceleration, bumping and inertia switches, clip planes, field of view, whether the camera rides a rotating attachment, hit points, collision radius, bump damage, invulnerability period, gun and bullet settings, and event scripts for a craft being damaged or destroyed, firing, touching an obstacle or the world, finishing a lap, speeding up and braking. The three campaign swoop tracks all switch bumping and inertia on, share one movement rate and one lateral acceleration, and give the player fewer hit points than KotOR I's races; their obstacle and rival counts differ per track. Not established: gear tables, boost and obstacle multipliers, tier payouts and the rest of the scoring. The routines and bumping rules follow.

### Race routines

Same area-setting field names as KotOR I's races (session type, movement rate, lateral coefficient, acceleration time constant, inertia, bumping, bump plane, minimum and maximum speed). Bumping is on. No jump, gravity or mine field exists. Speed 100 moves one path-unit per second as in KotOR I.

| Routine | State it changes | Guards and edges |
| --- | --- | --- |
| Set jump speed | Stores an upward velocity. Each step: height += v * dt, then v -= 45.8 * dt. | None while airborne: a second call replaces v. Jump ends when height returns to the track level. Steering, acceleration and gear changes continue in the air. Whether a jump may start is content's choice. |
| Apply force | Adds a vector in track axes to the velocity. Its vertical part joins the jump velocity. | Position stays within tunnel bounds. A sideways push fades by the same lateral drag as steering. |
| Track position | Reads only: the world position of the follower's track node. | Excludes the follower's own offset. |
| Set follower position | Stores a persistent offset (bounded by the tunnel) for the follower whose script runs; all velocity is zeroed. | Declared to return a vector, returns none. |
| Destroy object | Removes the object from the session at once. | Nothing stops it targeting the player. Death sound, script or animation: not established. |

Further Provisional rules:

- **Height and contact.** Contact distance counts height, so a high enough jump clears pads, obstacles and mines.
- **Lateral integration.** The step uses four weighted stages. With coefficient 300 and scale 100 the drag is 3 per second. Retention of the old lateral velocity per step is about 0.74 at 0.1 s and 0.90 at 1/30 s. Hitting a bound zeroes lateral velocity. A constant 9.8 per second squared pulls the vertical velocity down and zeroes it at or below height zero. Whether a further decay exists is not established.
- **Jump key.** A minigame action, default space, remappable. A separate action ends the race. Two older movement actions are disabled and are not the jump.
- **Third upgrade slot.** Its level is readable by scripts and fixed at session start. Nothing in the race is known to use it.

Bumping, in order:

| Order | Rule |
| --- | --- |
| Who is tested | Only the player craft, against every other follower, by 3D distance versus summed radii. Trigger followers are always tested. Others only with bumping on. |
| Push | A touch with a non-trigger craft moves the player apart to summed radii plus 1.1, averaged over simultaneous touches, clamped, up to three passes. Trigger touches never push. No speed is exchanged. |
| First pass only | Hit scripts of both craft run. The other craft's damage is settled first: if its invulnerability timer is at or below zero, it takes the player's bump damage (even zero) and restarts its timer. Then, if the player's own timer is at or below zero, the player restarts it at double its period, takes the greatest bump damage among the touched craft, and pauses its speed approach one step. |
| Damage scripts | A craft with one runs it in place of the plain health loss. |
| Sound | None from contact itself. Any sound comes from a hit or damage script. |
| Rivals | No rival steering toward the player is established. Rivals ride their track carriage plus script knockback. Targeting guns exist (aim in a radius, fire when aimed after a cooldown), but shipped races define no complete gun banks. |

### Swoop upgrade screen

| Topic | Rule |
| --- | --- |
| Slots | Engines, accelerators, frames. A part fits only its own group and needs a non-zero level. |
| Initial list | Fitting rows, greyed when the party lacks the part's template item. |
| Tab views | Held parts not fitted in either paired slot, the current part first. |
| Fit | Uses one held item (a single item, or one from a stack). The row is recorded in the slot. |
| Remove | Returns the item and clears the slot. Fitted rows persist with the party table. |

### Duel forfeit conditions

A script stores an integer set of flags for the module, plus a last-violation value. Both are saved with the party.

| Flag | Forbids | Read when | Order inside one act |
| --- | --- | --- | --- |
| 1 | Force powers | A power cast starts, after affordability | single |
| 2 | Items | An item is used (grenade, medical, stimulant, mine kit, item-cast power) | before 128 |
| 4 | Anything in a hand slot | Equip into a hand slot, first weapon set | first of the hand group |
| 8 | Anything but the designated duel sword (matched by tag, case-insensitive) | Same | second |
| 16 | Body armour, robes, clothing | Equip into the body slot. Gauntlets and other slots excluded. | single |
| 32 | Ranged weapons | Hand-slot equip | third |
| 64 | Lightsabers | Hand-slot equip | fourth |
| 128 | Any item except shields | Item use. Exempt when its base-item type is the shield type. | after 2 |

Outcome of a violation:

| Aspect | Rule |
| --- | --- |
| Who | Only party members. |
| Effect | Last-violation becomes the single flag broken. The current area is sent user-defined event 4001, queued for it, not called directly. |
| Repeat | Sent at every offence. The flags stay armed until a script sets them again. |
| Side effects | None on combat or the member. Consequences belong to the area script. |
| Timing | Conditions are read when the act happens. Setting them reads nothing. No periodic scan. Worn gear is judged only when a new equip or weapon choice happens afterwards. |
| Several flags in one act | The first in the order column is reported. Separate acts report separately. |
| Power vs item | A power cast from an item reports the item flags, not 1. A feat-granted power counts only if it starts as an ordinary cast. |
| Second weapon set | Equips there record none of flags 4, 8, 32, 64 at equip or switch time. |
| Natural weapons | No rule beyond occupying a hand slot. |

## Edge cases

- A tied card set gives no point and does not end the match.
- A bust ends the set at once.
- A wager above the credits held is capped, not refused, by the engine rule. A zero cap skips the prompt.
- Obstacle contact and race failure are different events.
- A gear number does not always give the same acceleration across attempts.
- In KotOR II a repeated jump or force request overwrites or adds with no airborne limit, and destroy can remove the player craft.
- A turret fighter count may be cleared on return, so it is not a lifetime kill count.
- A duel condition set over worn gear fires only once gear is changed or a weapon is chosen again.
- A second offence sends a second event.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Card game cards, set and match rules | Provisional | Provisional (same loop; see KotOR II) | behaviour description; synthetic test `three_sets_win_the_match_and_quitting_loses_it` |
| Card opponent policy | Provisional | Provisional (same thresholds; special cards below) | behaviour description; synthetic test `the_opponent_s_choices_are_deterministic` |
| The five special cards share one base item and differ by model variation | Not applicable | Provisional | behaviour description |
| The opponent scores special cards by the resulting total; tiebreaker card scored as plus or minus 1; a later play replaces an earlier standard reversible one on equal totals | Not applicable | Provisional | behaviour description |
| Wager cap, order, quit at wager prompt | Provisional | Provisional (quitting at the prompt: not checked) | behaviour description; synthetic tests `the_stake_is_set_in_the_wager_stage_and_paid_at_the_end`, `quitting_from_the_wager_stage_settles_nothing_and_the_result_is_zero` |
| Tutorial prompts | Provisional | Provisional (one extra prompt) | behaviour description |
| Race gears, steering, corridor, pads, obstacles, finish | Provisional | Not checked | behaviour description; synthetic test `a_policy_finishes_a_synthetic_race` |
| Turret loss, fighter count, return route | Provisional | Not checked | behaviour description; synthetic test `a_policy_finishes_a_synthetic_turret` |
| Turret shot origin, flight, dual banks, hit spheres | Provisional | Provisional (origin, flight and banks; the swept hit test not checked) | behaviour description; synthetic test `a_turret_shot_flies_along_its_gun_s_fixed_line_not_the_aim` |
| Hit accuracy under the sight at short and long range | Unknown | Not checked | — |
| Race routines, bumping | Not declared | Provisional | behaviour description; synthetic test suite `k2_swoop` |
| KotOR II card game: special cards, nine-card win, tiebreaker, 15 deck rows, player auto-stand, extra tutorial prompt | Not applicable | Provisional | behaviour description |
| Flip 2 and 4 turns plus 2, leaves minus 2 and counts 0 | Not applicable | Confirmed | original play; synthetic tests (suite `pazaak`) |
| KotOR II card game keeps the KotOR I loop, wager rules and opponent thresholds | Not applicable | Provisional | behaviour description |
| KotOR II turret aiming (muzzle origin, straight flight, no crosshair, camera hook) | Not applicable | Provisional | behaviour description |
| KotOR II swoop and turret configuration uses KotOR I's field model | Not applicable | Provisional | behaviour description; content structure |
| Race session starts about five seconds in; time kept in hundredths | Provisional | Not checked | behaviour description |
| KotOR II race area setting field names | Not declared | Provisional | content structure |
| Upgrade screen slots and groups | Not declared | Provisional | content structure; behaviour description; synthetic test suite `k2_swoop` |
| Duel flags, event 4001 | Not declared | Provisional | behaviour description; synthetic test `equipping_what_the_conditions_bar_is_a_violation` |

## In Cotoroid

- Real race and turret sessions run in the core. KotOR II's card rules, the special cards included, are built. The card game and a stand-in for sessions that are not played are in [specs/pazaak.md](../../../specs/pazaak.md), [specs/minigame.md](../../../specs/minigame.md), [ADR-0043](../../adr/0043-pazaak.md), [ADR-0049](../../adr/0049-real-minigames.md).
- Race and duel routines exist only for KotOR II: [specs/games.md](../../../specs/games.md).
- (KotOR I) The race's thrust and upshift keys are Space and the primary mouse button; W is the KotOR II jump ([specs/minigame.md](../../../specs/minigame.md), ADR-0049 amendment 15).

## Open questions

- (KotOR I) Does quitting mid-match, after the wager is confirmed, take the wager?
- (KotOR I) What happens on cancelling side-deck selection before the wager prompt?
- (KotOR I) How does a tutorial replay restart, and how does the side deck persist between matches?
- (KotOR I) Is the main-deck order uniform?
- (KotOR I) How do race coordinate units relate to metres and to clock time?
- (KotOR I) What are the fighters' full motion curves and every race-loss route?
- (KotOR I) Do fighters under the sight register hits at short versus long range?
- (KotOR I) How long does the visible countdown last, and does a pause stop the race clock?
- (KotOR II) What are the turret loss thresholds and return routes, and do the cockpit models' fixed gun angles converge as in KotOR I?
- (KotOR II) What are the swoop gear tables, multipliers and payouts?
- (KotOR II) Does an applied force fade by anything beyond the lateral drag?
- (KotOR II) Do rivals fire or steer in shipped races?
- (KotOR II) Does the third upgrade slot affect anything beyond scripts?
- (KotOR II) Does destroying an object play a sound, animation or script?
- (KotOR II) Which base items count as shields for flag 128?
