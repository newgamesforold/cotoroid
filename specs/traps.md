<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Mines and traps

Implementation: `crates/cotoroid-core/src/traps.rs` (state, the passive search, the trigger), `use_actions/trap.rs` (disarm, recover, set), `script/trap_routines.rs` (16 new routines), `cotoroid-protocol` (protocol v29). Decision: ADR-0030 amendment 3. Builds on ADR-0030 (locks as a skill-checked interaction), ADR-0042 (`UseSkill`), `specs/skills.md`. Replaces the "not built" notes of `specs/interaction.md` section 11, `specs/items.md` section 10 and deviations #49.
Provisional choices are marked provisional; a behaviour description answers part of them (2026-11-06, ADR-0030 amendment 8). A behaviour description of 2026-11-05 (`specs/skills.md` section 4) replaced the detection roll and the Demolitions roll; the rows below say which numbers now come from a behaviour description.

## 1. What the content says (counts and column names only; profile k1-patched, every module loaded)

- Trap objects (`TrapFlag` set): **122 triggers in 27 modules; no door and no placeable.** All 122 are `TrapOneShot`; 106 are `TrapDetectable` and `TrapDisarmable`; all name a `Faction`; **none names an `OnTrapTriggered` script** (the type's script runs). `TrapDetectDC` is 20 on all 122; `DisarmDC` is 20 to 30.
- By `TrapType` (row of `traps.2da`): 13 of the 14 rows are used by at least one trigger.
- `traps.2da`: 14 rows, columns `label trapscript setdc detectdcmod disarmdcmod trapname resref iconresref name model explosionsound`. Rows 0 to 11 are four kinds (flash stun, fragmentation mine, plasma, poison gas) in three tiers, each tier with its own set, detect and disarm difficulty values; `trapscript` is the generic trap script; `resref` names a trap kit item and `model` a mine model. Rows 12 and 13 (rock falls) have much higher difficulty values, no kit, and name two scripts that **no provider of either profile holds** (16 triggers in four modules): firing them runs nothing (counter `script_missing`).
- Trap kits: 12 items (`resref` of rows 0 to 11), base item `BASE_ITEM_TRAP_KIT` (58), one property `ITEM_PROPERTY_TRAP` (46) whose subtype is the `traps.2da` row.
- The generic trap script (`trapscript` of rows 0 to 11) reads `GetTrapBaseType(OBJECT_SELF)` to pick a damage tier, then walks the creatures in a 3.3 m sphere around `OBJECT_SELF` (`GetFirstObjectInShape`) and hits each one that fails its save, is not a droid (stun) and for which `GetIsNeutral(victim, OBJECT_SELF)` is false. The faction of the trap object therefore decides who is hurt (section 5).
- Call sites over the winning scripts: `GetTrapBaseType` 1 (1 script, the generic trap script); the other trap routines 0; `VersusTrapEffect` 0 (already bound). `ActionUseSkill` 2 sites (not traps).

## 2. State

`TrapState` (a field of `World`, left out of a checkpoint while empty): the `traps.2da` rows (saved with the world, so a restore reads nothing), one `TrapInfo` per trap object, the last trap each party member found, counters. A `TrapInfo` is the content fields (type, detectable, detect DC, disarmable, disarm DC, one-shot, faction) and the run state (armed, flagged, who found it, passive searches made, creator, laid, model, who disarmed it, times fired). A mine is a **trigger object** made at run time (`ObjectCreated`, model from the row, counted in the created objects) with a square area; the trigger phase tests its crossings like any other trigger. The trap scripts of the table load with the module's; the trap kit templates are added to the world's item templates, so a recovery can make the kit.

## 3. The rules as built (provisional except where the content or a behaviour description gives the number)

| Rule | Value |
|---|---|
| Detect | (section 10) every living party member searches each detectable trap on the world tick: **on the move or in combat every 3 s within 3 m, `d10 + Awareness value`**; **standing idle every 0.1 s within 20 m, `d10 + Awareness value + 10`** (`DETECT_CONTEXT_BONUS`); success at **`>= TrapDetectDC`** (no distance term). Only a trap in line of sight is searched (decision 2026-12-05, see the end). The d10 is keyed by trap, observer and draw count on stream 7 of the world seed (no other roll moves). `TrapDetected.bonus` is Awareness + 10 standing idle, Awareness alone otherwise. With the content's `TrapDetectDC` of 20 on all 122 triggers, a standing total reaches it when d10 + Awareness is 10 or more |
| Found | flagged for the whole party: `TrapDetected`, listed in `WorldSnapshot.traps` while armed |
| Disarm | `DisarmTrap` / `UseSkill(Demolitions, trap)`: walk into reach (2.25 m and the actor's personal space from the middle of a mine on the floor: ADR-0030 amendment 34, provisional; 1.5 m from a trapped door or placeable), one attempt: **`S >= DisarmDC`** (2026-11-06; `S` is the roll plus Demolitions, the roll: see below); success: spent, `OnDisarm` queued, `GetLastDisarmed` set; needs a found, armed, `TrapDisarmable` trap |
| Recover | `RecoverTrap` / `ActionUseSkill(..., 101)`: the same walk; needs **`S >= DisarmDC + 10`** (was +5); success disarms and makes the kit of the type's `resref` in the actor's pack; a type with no kit is refused |
| Set | `SetTrap` / `UseSkill(Demolitions, item)`: a trap kit in the pack; `roll + Demolitions (+2 from 5 trained ranks) >= setdc` of its row; success spends one unit and lays a mine at the actor: faction of the actor, `detectdcmod` and `disarmdcmod` of the row as its DCs, live at once (no fuse: armed when registered), square area **4 m by 4 m** (2 m each way; was 3 m) |
| Roll | disarm, recover and set use a **fixed 20 outside combat** (no die is drawn, the trap stream does not move) and one **d20 in combat** (`World::in_combat` of the actor). Laying a mine adds **+2 when the actor has 5 or more trained ranks** of Demolitions (ranks on the sheet, not the derived value; not for disarm or recover); the +2 is in the event's `bonus` |
| Failure | a miss leaves everything and the retry is free (an intermediate failure requests neither success nor the severe event). **Disable** sets the mine off only when `S < DisarmDC - 10`; **Recover** only when `S < DisarmDC + 5`; **no natural-1 rule** for either (2026-11-06). The actor is the entering creature. **Laying** keeps its provisional bad failure (a natural 1, possible only in combat, or a total 5 or more under `setdc`: no behaviour description addresses it): the kit is spent and the mine goes off where the actor stands |
| Skill | Demolitions must have ranks when `skills.2da` says it cannot be used untrained (`Untrained`) |
| Trigger | a trap of the content fires when a party member enters its area; a mine fires when a creature **hostile to it** enters; firing runs the object's `OnTrapTriggered` script, else the type's `trapscript`, with the trap as `OBJECT_SELF` and the creature as the entering object (`TrapTriggered`) |
| Spent | a `TrapOneShot` trap and every mine are spent after the script ran (it still sees itself armed). A spent or disarmed trap that is a **trigger**, the content's or the party's, is **removed from the world** once its script or `OnDisarm` has run, so a script that looks for it by tag finds nothing (ADR-0030 amendment 19). A trapped door or placeable stays, without its trap |

Sub-skills of `ActionUseSkill(Demolitions, ...)`: 0 disarm (an item named: lay), 100 flag (marks a found trap seen), 101 recover, 102 examine (nothing).

## 4. Commands, events, snapshot (protocol v29)

`DisarmTrap`, `RecoverTrap`, `SetTrap` (class Interaction, admissible while paused); `RejectReason::CannotTrap(TrapRefusal)` with `NotATrap`, `NotDetected`, `NotDisarmable`, `NotRecoverable`, `Untrained`, `WrongItem`, `NoScripts`; `UseSkill` on Demolitions is validated by the same function (its refusals map to `SkillRefusal`). Events: `TrapDetected`, `TrapTriggered`; attempts report `SkillUsed` with the new `SkillEffect` values `TrapDisarmed`, `TrapRecovered`, `MineLaid { trap }`, `TrapSetOff`. `ScriptHook::TrapTriggered` and `Disarm` are the hooks `OnTrapTriggered` and `OnDisarm` of doors, placeables and triggers. `WorldSnapshot.traps` lists `TrapView { entity, base_type, disarmable, laid }`.

KotOR II: `AttachMine` (protocol v50) puts a mine on a lock instead of the floor (`specs/interaction.md` section 11). It is not a trap object while it waits.

## 5. Routines

16 trap routines are newly bound: `GetLastDisarmed`, `GetLastTrapDetected`, `GetNearestTrapToObject`, `GetTrapDisarmable`, `GetTrapDetectable`, `GetTrapDetectedBy`, `GetTrapFlagged`, `GetTrapBaseType`, `GetTrapOneShot`, `GetTrapCreator`, `GetTrapKeyTag` (empty: the content names no key), `GetTrapDisarmDC`, `GetTrapDetectDC`, `SetTrapDetectedBy`, `GetIsTrapped`, `SetTrapDisabled`; `VersusTrapEffect` was already bound. The registry has 600 implemented routines (584 before), of which only `GetTrapBaseType` has a call site in the content.

Mine blast (2026-11-06): the content script already asks for line of sight; the engine honours it (section 7).

Factions: a trap of the content takes its `Faction` field (default `STANDARD_FACTION_HOSTILE_1`), a mine takes the faction of its layer. `faction_of` answers for trap objects, so `GetIsNeutral(victim, trap)` in the trap script is meaningful. The generic script hurts every creature in the sphere that the trap's faction does not feel neutral about, friends included: a mine laid by the party can hurt party members standing in its 3.3 m sphere (provisional; the sphere is the script's, not ours).

## 6. Not built

Arming time (fuse) and mine placement limits; a creature other than the party laying mines; hostile creatures setting off the traps of the content (only the party does); detection by a creature in search mode; flagging as an action with a timer; the rock-fall scripts (absent from the install); the arming animation and the sounds of arming and disarming (`explosionsound`); the disarm clip is a Cotoroid choice (2026-11-12: the model's `disablemine`, about 4.6 s on the humanoid models, started once as the 4.5 s wait begins; `DISARM_CLIP`), and so is the laying clip (`setmine`, 2 s, played as the mine is laid, which still takes no time; `SET_CLIP`); the frontend ends either when the actor walks off; the `Faction` values of the 122 triggers are read but not surveyed.

## 7. Behaviour description of 2026-11-06 (ADR-0030 amendment 8)

Approved, medium confidence, unverified fixture. The aim: right to an experienced player, not an exact copy of the original's internals. Protocol v39 is unchanged.

| Rule | Behaviour description | Built |
|---|---|---|
| placement thresholds 15/20/25, detection 20/30/40, disarm 20/25/30; placing uses Demolitions plus 20 outside combat or a d20 in combat, +2 at five trained ranks | as section 3 already holds | no change |
| detection: `Awareness + d10` plus a ten-point context bonus against the threshold; tracked per creature | the bonus's condition and the party policy are not given | no change; the +10 stays the always-on placeholder |
| Disable `S >= D`, set off when `S < D - 10`; Recover `S >= D + 10`, set off when `S < D + 5`; an intermediate failure is free | yes | built (`DISARM_BAD_FAILURE_MARGIN`, `RECOVER_BAD_FAILURE_MARGIN`, `RECOVER_DC_BONUS`) |
| a floor mine is armed when registered and its footprint extends 2 m each way; a one-shot mine is removed after it fires | yes | `MINE_HALF_WIDTH_MM` is 2,000 (4 m square); removal already as built |
| blast: 3.3 m, line of sight, damage chained from target to target, Reflex DC 15/20/25; flash Will DC 15, three rounds; gas by tier | the numbers are the content's script | **no engine change**: the script passes line of sight `TRUE` and radius 3.3 to every shape call and the engine honours the flag; the chaining is the script's. Tested |
| durations, cadence, recovered count, trigger sweep, object lifecycle | unknown | still provisional |

Placement keeps the old bad failure (natural 1 or 5 or more under `setdc`). Tests: `crates/cotoroid-core/tests/traps.rs`.

## 8. Behaviour description, second update of 2026-11-06 (ADR-0030 amendment 8)

Approved, medium confidence, unverified fixture. Protocol v39 unchanged.

| Rule | Behaviour description | Built |
|---|---|---|
| detection bonus | the +10 has an unidentified condition (stationary posture, search mode, a feat, out of combat, other); detection is per creature, a find by one member is not shown to reach the party; cadence and range open | no change; the +10 stays the placeholder; party sharing, 6 m and 2.5 m checks stay provisional |
| chaining | the carry-forward is the trap content's behaviour, not a general engine rule | as built: the script's |
| staged action | Disable and Recover queue a 4.5 s animation action after approach and facing, then resolve; this is configured action-clock time, not click-to-result; a successful recovery gives one kit and queues mine removal | **built**: `DISARM_ANIMATION_TICKS` 270; the actor waits in reach, then the check; exactly one kit; the mine is removed |
| interruption, Set Mine's duration, hostile triggers, edge and sweep | unresolved | **provisional**: a steer, move or replaced queue drops the staged action with no check and no cost (`SkillAction.work_until`, saved, skipped when `None`); Set, Flag and Examine are unstaged; creatures hostile to the mine set it off; a content trap only the party |

Tests: `crates/cotoroid-core/tests/traps.rs`.

## 9. Presentation (2026-11-09)

Until this date a found trap was only in the snapshot: nothing drew it and nothing sent `DisarmTrap` or `RecoverTrap`. The adapter now lists the traps in `WorldSnapshot.traps` with their ground area (`detected_traps`, `stepper/traps.rs`) and sends both commands for the leader (`trap_action`). `trap_markers.gd` draws each as a pulsing floor area, red for a trap, blue-green for the party's own mine; a click in the area, or within 1.5 m of its centre, opens Disarm and Recover in `actions_panel.gd`. Finds and outcomes are toasts from `step_events`. No rule, protocol type or save field changed. Every trap is named "Mine": `TrapRow` carries no name.

## 10. Behaviour description of 2026-11-15 (ADR-0030 amendment 13)

Medium confidence, unverified fixtures. Protocol v39, save schema and converter unchanged. Replaces the earlier model of two searches at 6 m and 2.5 m with +10 out of combat of sections 6 and 8.

| Rule | Behaviour description | Built |
|---|---|---|
| detection | normal: every 3.0 s within 3 m, `1d10`; standing idle (or detect mode 1/2): every 0.1 s within 20 m, `1d10 + 10`; a find by a party member is recorded for every party member | **moving tier every 3.0 s** (a 1.5 s period chosen on 2026-11-15 was withdrawn 2026-12-05), 3 m, `d10 + Awareness`; **standing tier** (no walk, steer or queued path, and not in combat) every 0.1 s, 20 m, `d10 + Awareness + 10`; stateless cadence on the world tick (`tick % period == 0`: 180 and 6 ticks), so no save field; a find flags the trap and puts every party member in `detected_by`. Dice from the trap stream as before. `DETECT_MOVING_*`, `DETECT_STILL_*` in `traps.rs` |
| detect modes 1/2 | no known UI entry | not built; no way in to the long tier but standing still. A creature in combat counts as not standing (provisional) |
| step-on gate | content and laid traps alike fire when the entering creature's reputation toward the placer (laid) or the trap (content) is at most 10, its faction differs from the trap's and it is not immune to traps (`IMMUNITY_TYPE_TRAP`, 5) | **built** (`trap_would_fire_on`): hostile non-party creatures set off content traps; party members only when their faction is hostile to the trap's and different (content `Faction` values are not surveyed: a content trap in a friendly faction no longer fires on the party); a creature with no faction keeps the old rule (party only for content). A forced activation (a bad failure of Disable, Recover or Set) skips reputation and faction but not immunity: an immune actor takes no blast and the check reports `Failed` (counter `forced_immune`) |
| Set Mine | proximity within 1.5 m, then a 2.0 s hold before the mine is registered | **built**: Set uses the Disable/Recover staging (`work_until`, `SET_ANIMATION_TICKS` 120); the mine is laid at the actor's own position, so the proximity is trivially met and there is no walk. The `setmine` clip is cued at the start of the hold (it was at the laying). A replaced queue drops the hold with no check and no kit spent |

Tests: `crates/cotoroid-core/tests/traps.rs`. Outcome changes: the first find comes earlier and from farther away when standing; a creature mid-walk finds less; Set Mine takes 2 s.

## Line of sight for the search (decision 2026-12-05)

No behaviour description addresses sight. Built: a search (either tier) goes ahead only when the searcher has line of sight to the trap's middle (the perception sight rule: eye height at both ends, walls and closed doors block; a trapped door does not hide its own trap). A blocked search draws no die, counts no attempt and is counted as `search_unseen`. A world without a sight index searches as before. Test: the trap-behind-a-wall test in `crates/cotoroid-core/tests/traps.rs`.
