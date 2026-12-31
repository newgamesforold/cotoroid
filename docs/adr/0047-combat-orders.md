<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0047: Combat orders, free items, swing release and enemy sighting

- **Title:** The player's feats, powers and throws queue as orders ahead of the attack; friendly items are free once a round; a swing releases the character when its animation ends; the core reports an enemy sighted
- **Status:** Accepted (2026-11-02: one free item per round taking effect at once, and an auto-pause on sighting an enemy as in the original).
- **Date:** 2026-11-02
- **Protocol:** `PROTOCOL_VERSION` 34 → **35**. By ADR-0031 decision 5 every checkpoint, Cotoroid save and playtest recording made under 34 is refused and must be made again.
- **Amends:** ADR-0022 (a player's committed round), ADR-0030 (item use), ADR-0013 (paused commands). The earlier rule is unchanged in wording; the code now does what it says.

## Context

The player has no combat HUD, no way to see a queue, and no way to use a medpac without losing the attack. A click on a second enemy waits for the end of the round, and a killer stands idle until its round ends, though in original play a move starts after the attack animation. No behaviour description covers item use or queue capacity; the behaviour below is a decision informed by player reports and is provisional. It is not a claim about the original.

## Decision

### 1. Orders

`QueueMode` gains `Order`. It is admissible on `Attack` and `ModeAttack` (feats), `CastPower`, `UseItem` and `UseItemAt`.

- **Where they live.** Each creature has an order list of at most `MAX_ORDERS` = 4 (`World`, saved), **outside** its action queue, so a content script's `ClearAllActions` cannot wipe it and works as before. An order is a ready `QueuedAction` with the action id its command was given.
- **Full.** A fifth is refused `RejectReason::OrdersFull`.
- **Feeding.** A new phase runs after the command phase and before the action phase, in entity order. It moves the first order to the **front** of the action queue when all of these hold:
  - the actor is alive, commandable, not staged, and the play context admits player commands;
  - the front of its action queue is empty, or is an uncommitted attack that is not itself an order;
  - if the first order is a plain `Attack`, the front of its action queue is empty.
- **One at a time.** An order that has been fed stays at the front until it ends, so the next waits for it.
- **Hand back.** The attack behind an order is untouched, so it resumes when the order ends. A feat order is one round: `AttackAction::order` makes `after_round` end it with `AttackEndReason::OrderDone`.
- **A plain attack lasts until its target is dead** (decision of 2026-11-02). An `Attack` given with `Order` sets `AttackAction::until_dead`: it waits for the attack in progress to end and then repeats like any attack, with no hand back. Orders behind it wait for it. An order ahead of it goes first as usual, and the attack it interrupts resumes before the plain attack starts. A click (`Replace`) while it is still uncommitted takes it back, and it waits its turn behind the new attack. Shift+click sends this order; `Append` keeps its meaning for other callers.
- **Clearing.**
  - `Replace` on `Attack` or `ModeAttack` replaces the attack and **keeps** orders.
  - Any other `Replace` and a non-`Stop` steer clear orders, and each order dropped is reported as `OrderDropped`.
  - `ClearOrders { actor, action: Option<ActionId> }` removes one order or all of them. It is admissible while paused.
  - A `SetLeader` keeps orders on the character (provisional). Orders are given to the leader only.
- **Failure.** A fed order fails through the events it already has (`CastFailed`, `AttackEnded`), then the next one runs. The frontend shows them, and they count as "order failed" for auto-pause.

### 2. Free items

`QueueMode` gains `Free`, admissible on `UseItem` only.

- **Which items.** Those whose power is not hostile (`item_power_is_hostile` is false). Anything else is refused `CannotUse(UseRefusal::NotFree)`.
- **At once.** Accepted, it takes effect **in the command phase**, also when paused through `apply`: the impact script runs, the item is spent, the activation hook fires, with `CastCompleted` and `ItemUsed` as usual. There is no `CastStarted`, no action, no animation commitment, no range check or approach, and **no change to any queue, round or order**.
- **Once a round.** In combat (`in_combat(actor)`), one per actor per `ROUND_TICKS`, refused `CannotUse(UseRefusal::ItemThisRound)`. **Out of combat there is no limit,** which is what lets the player load out when paused on a sighting.
- **Target.** The actor, or another party member.
- **Content.** Effects still come only from the impact scripts (rule 7).

`UseItem` with `Replace` and `Append` keep their meaning, for scripts and existing callers, and grenades use `Order`.

### 2a. Aiming a throw

A thrown item is always aimed first, so that its reach shows; bar powers still act at once on a target. The frontend sends `UseItem` at an entity or `UseItemAt` at the floor (ADR-0030 amendment 4), both with `Order`. `CombatActionView::point` carries the place, and the plan shows it with its number and its reach.

### 3. Swing release

For an attack with `AttackSource::Player` only; script attacks (enemies, companions under AI, cutscenes) keep the whole round, so nothing changes for them.

- **Release tick.** `min(visual_end_tick, end_tick)` once all of the round's hits have landed, or the tick the last hit lands when the target is dead. A round with no `visual_end_tick` releases at `end_tick`.
- **What releases.** At the release tick, if the attack has a `Deferred` or its target is dead, the round ends as it would have: `CombatRoundEnded`, the `EndRound` hook, then the normal end reason.
- **Rate of attacks.** The tick after the old `end_tick` is kept in `CombatState::next_round_at` (saved). `step_attack` will not start a round before it: an actor in range waits there, using the existing hold. Walking is not gated. So a release never gives more attacks per minute.
- **Casts** remain committed for their whole span. A non-instant cast also waits for `next_round_at` before it starts, so a release gains no time for a power or a thrown item either. Free items are not gated.

### 4. Enemy sighted

`CoreEvent::EnemySighted { tick, hostile, observer, encounter_start }`. After each perception pass, each living hostile newly seen by any party member is reported once, in handle order, `observer` being the first party member seeing it. `encounter_start` is true when no party member saw any living hostile before the pass.

The event changes no state beyond the set it is compared with. **Pausing is presentation** (ADR-0013 decision 6, ADR-0017): the frontend chooses `apply` instead of `step`. The core has no auto-pause. A sighting during a conversation or a cutscene is held by the frontend until control returns, unless a fight has started by then.

### 5. Queries, read-only

- **`CombatStatus`:** per party member, the front action (kind, target, power, mode or item), the attack that resumes behind a running order, the round's start, hit, visual end and end ticks, the orders in order, and the tick the next free item is allowed.
- **`AttackPreview { actor, target, mode }`:** hit chance in per cent, damage range, critical range, and the signed terms behind the chance. It rolls nothing and changes nothing, and must agree with what `start_round` would resolve.
- **`Quickbar { actor }`:** items in the party's possession that have an activation power, by base item with total count, a representative item id, and whether the power is hostile and thrown. Grouped by what the data says, never by named item.
- **`PowerArea { actor, power }`:** the largest sphere a harmful power's impact script searches, as a radius and whether it is centred on the target or the caster, or `None` (no sphere, or a power that is not harmful: a party buff searches far and wide for its friends, which is no blast). The size is an argument the script gives `GetFirstObjectInShape`, in no table, and one script may serve many powers, so the query runs the script on a copy of the world and reads the shapes it searched. The copy is thrown away, so nothing moves in the real world, RNG included. About 4 ms a power; the frontend asks once for each.

## Consequences

- The canonical hash moves. Long recorded runs need re-tuning and their saves remaking.
- `a_replace_during_a_round_switches_after_the_round_d2` and `a_steer_during_a_round_waits_for_its_end` change: they now switch at the end of the clip, with the next round still waiting for the old end tick.
- Free items and the release are **decisions**, not established behaviour of the original, and are provisional. If original play shows otherwise they are deviations from the original, to be gated or not.
- Auto-next (pick a new target after a kill) is frontend-side and sends an ordinary `Attack`.

## Alternatives rejected

- **A separate standing-attack record.** The attack action already repeats until its target is dead, so a second record would only have to be kept in step with it.
- **Orders inside the action queue.** Content's `ClearAllActions` runs each round for companions and would wipe them.
- **A release for all attackers.** It would change every enemy's and companion's timing, with no reason to.
- **Auto-pause in the core.** Rejected already by ADR-0013: it belongs to the frontend's preferences.

## Amendment 1 (2026-11-04): a combat option for friendly items, defaulting to one free

The frontend setting `combat/item_mode` (frontend state, not saved, no protocol change) offers two choices for a friendly item used in combat. "One free per round", the default, keeps section 2: the item is sent as `QueueMode::Free`. "Takes an action" sends it as `QueueMode::Order`, like a grenade, so it uses up a round. The choice applies wherever an item is used (combat bar, actions panel, inventory panel), and only while the leader is in combat; out of combat an item is always sent `Free`, so a load-out while paused on a sighting is unchanged.

Separately, auto-next and the next-target key now keep only hostiles the core reports in line of sight from the leader (`Affordance.line_of_sight`, read through the adapter's `in_line_of_sight`), as well as on screen. With none, the character waits. This is the leader's line, not the party's perception, and no sight range.

## Amendment 2 (2026-11-05): an attack not yet started can be changed; a feat goes back to the default attack; the droid in battle

No protocol change: no type, command or saved field that exists changes meaning on the wire (`DialogHook::by_player` is transient and absent when false). `PROTOCOL_VERSION` stays.

**A plain pick of a feat is a `Replace`.** The bar's feats used to be sent with `Order`, so a second pick stacked and a click left the first one in place, which read as locked in. The frontend now sends a plain pick of a feat as `ModeAttack` with `Replace`, the same as a click on a target; Shift sends it with `Order` as before. Section 1's `Replace` already does the rest: until the round has begun (also through `apply` while paused), a later pick or click replaces the pick, and a committed round stays committed and gives way at its release. Orders, which only Shift now puts there for attacks and feats, are kept by a plain pick. Powers and thrown items are always orders, unchanged: a power can still be removed with its chip or Backspace, but a plain pick does not replace it.

**A feat takes the attack it replaces with it.** A plain feat on another enemy does not hand back to the old target: the character stays on the feat's target. Handing back remains what a Shift feat does.

**A feat order with nothing behind it carries on.** When a feat order's round ends with the target alive and hostile (`before_round` is still the test), and the queue holds nothing else, and the next order is not a plain attack (which needs the front empty), the action stops being an order and fights on as an ordinary attack, under the same action id and with no `AttackEnded`. Otherwise it ends `OrderDone` as in section 1. Only `QueueMode::Order` makes an order, and no script can send one, so content and companion AI are untouched. Cast orders still end when they end.

**The plan.** `MemberCombatView::resumes` also names the attack behind a committed action that has been told to give way (`deferred`), so the plan shows a pick waiting for the swing in progress.

**A click talks during a fight.** The generic creature `OnDialog` script in the content (its user-defined dialogue event) starts a conversation only when `GetLastHostileActor(GetLastSpeaker())` is invalid, dead or out of the speaker's sight, so a click on any such creature silently did nothing once anything had attacked the player and could still be seen. The decision of 2026-11-04 is that ordinary interaction works during a fight. Rule: while a dialogue hook runs because of a player's `Interact` (`DialogHook::by_player`), `GetLastHostileActor` of its speaker answers `OBJECT_INVALID`. Every other test in the script still runs (`SW_FLAG_AI_OFF`, `GetCommandable`, the interrupt flag), and a script's `ActionStartConversation` gets the content's answer as before. For the same click, a running bark gives way before the hook as it already did before a terminal (ADR-0018 amendment 11).

The same script runs in the original, so this is probably a **deviation from the original**, made on that decision and not a fix of a fault; it is provisional. It names no module, tag or script in the engine.

**Hash.** No word of the canonical runs or the bot uses `Order`; only a player's talk that the gate used to refuse can move a hash.

## Amendment 3 (2026-11-08)

`PreviewTermKind` gains `Deflection`, appended; the term's value is what the defender adds to its roll and its `source` is `None`. The hit chance of the preview already counted the deflection roll without naming it. The enum is non-exhaustive and the variant is appended, so `PROTOCOL_VERSION` stays 39 and no save is refused.

## Amendment 4 (2026-11-12): a combat hint while an attack is chosen if it would be wasted on the target

**Query.** `Query::AttackEffectiveness { actor, target, attack }` answers `QueryResult::AttackEffectiveness(Result<EffectivenessView, AttackPreviewRefusal>)`. `attack` is a `HintAttack`: the weapon (with an optional mode), a power (a `spells.2da` row) or an item that casts a power (a grenade). The view gives a `HintVerdict` (`Full`, `Reduced` when at least 50% of the damage would be removed, `Wasted` at 90% or on an immunity; both thresholds provisional), the `HintReason`s (shield, damage immunity, resistance, damage reduction, deflection, Force resistance odds, spell immunity, an effect immunity named by the row's `immunitytype`), the share removed, the expected damage of an average hit for a weapon, and `better`: something the actor carries or knows that would do better (a weapon that passes the main-hand equip check, then a power it can afford, then a quickbar item). Like `AttackPreview`, it rolls nothing and changes nothing. `AttackPreviewRefusal` gains `Unavailable` (a power the actor does not know, an item that is not the party's or casts no power).

**One mitigation pass.** `mitigate_parts` is now `mitigation_plan` (read-only, the stage by stage breakdown) followed by `commit_mitigation`, so the hint and a real hit share one pass. Outcomes are unchanged: a guard test written against the old pass passes on the new one, and every conformance hash stands.

**What is not judged.** A power's or grenade's own damage type and saving throw (a mind power on a droid) live in its impact script. Only the three rows that fill `immunitytype` say anything, so the rest are open. No row, tag or script is named in the engine.

**Frontend.** The setting `combat/hints` (on by default, frontend state, not saved) shows the hint in the target panel while the leader aims an attack, a power or a grenade, and shows a once-per-encounter notice when a companion's attack would be wasted. The canonical runs' fight words take `hints=report` (the default: `HINT:` lines and a count, no order changes) or `hints=act` (equip the better weapon, skip wasted powers and grenades, change target). The bot records an `ineffective_attack` reason and acts only with its `act_on_hints` flag, off by default.

The enums are non-exhaustive and the variants appended, so `PROTOCOL_VERSION` stays 39 and no save is refused.

## Amendment 5 (2026-11-15): post-cast feedback text

**Decision:** the existing pre-cast hint (amendment 4) stays exactly as it is; the finding that the original has no pre-cast hint does not remove it, and `effectiveness.rs` is untouched.

**Post-cast text.** `DisplayFeedBackText(oCreature, nTextConstant)`, called by the power scripts after a block, a Force resistance or a save, now also sends `CoreEvent::FeedbackText { tick, target, row, strref, duration_ticks }` (appended). `row` is the constant, read as the `feedbacktext` row (0 Resisted, 1 Immune, 2 Saved; the reading of the constant as a row is provisional, as no behaviour description gives the nwscript constants); `strref` is 36847 + row for those three rows and 0 otherwise; `duration_ticks` is 5 s at the tick rate (5000 ms). The text is the talk table's, resolved by the frontend (`CotoroidWorld.strref_text`), never stored. The resolution order (immunity, then `ResistForce`, then the save; the AoE powers skip the shared helper) is the content's own, because the scripts make the calls; the engine adds none. The combat log's per-immunity lines (1479..1492, 38598) are not built.

**Frontend.** `combat_fx.gd` shows it as a small floating label over the target for the event's duration, independent of the damage-numbers switch. The additive event leaves `PROTOCOL_VERSION` at 39 and changes no hash (events are not hashed state).

## Amendment 6 (2026-11-18): one quick slot per kind of item, with a default the player picks

**Decision:** the quick items showed one slot per base item and power, so every kind of medpac, stim and grenade had its own slot. They are now grouped: one slot per group, showing a default the player picks from a row that opens when the pointer rests on the slot. The default is per party, the first in the core's order until the player picks one; a picked default that runs out gives way to the next one in the group and comes back when restocked. Keys V (healing), B (stims), G (grenades) and a new H (shields); the other group has no key.

**Query.** `QuickbarEntry` gains `group: QuickGroup` (`Healing`, `Stims`, `Shields`, `Grenades`, `Other`), decided from the data only (`World::quick_group`):

- hostile with a range (thrown, the existing `thrown` test): `Grenades`;
- any other hostile power: `Other`;
- friendly, `spells.2da` `category` in the healing family 0x14xx (0x1408 medpacs, 0x1404 droid repair kits): `Healing`;
- friendly, `category` 0x1808 (enhancement) with a nonzero `exclusion`: `Stims`; with `exclusion` 0: `Shields`;
- anything else, or no table row: `Other`.

In K1CP content this puts the medpac rows, a recovery stim and the droid kits in Healing, the adrenal and combat shot rows in Stims, and the energy shields (with a cloaking device, which shares their category and exclusion) in Shields; grenades have no category and fall to Grenades by the throw test. The entries' order (base item, then power) is unchanged.

The field is part of a query answer only, never saved or hashed, so `PROTOCOL_VERSION` stays 40, as for `healing` (v35) before it. The choice of default and the slot layout are frontend preferences (`user://action_bars.cfg`, section `quick`), not save state; the core still accepts or refuses every `UseItem`.

## Amendment 7 (2026-11-22): Force powers grouped by line, the best defaulting to the bottom

**Decision:** within a power line every tier costs the same Force points (`spells.2da` `forcepoints`), so the bar has one slot per line instead of one per power, like the quick items (amendment 6). The slot casts the line's best tier known. Resting the pointer on it opens a column of the line's tiers above it, lowest at the top and the best at the bottom next to the slot. A click there makes that tier the slot's default without casting it. The choice is kept per character, and a tier no longer known gives way to the best.

**Query.** `PowerView` gains `line: i32` and `tier: u32`, from the `prerequisites` column only (`RulesTables::power_line`): the line is the lowest-numbered power of the chain that names no prerequisite of its own (the power itself when it names none), and the tier is how many powers the chain holds below it. No row is named in the engine. In K1CP content this gives one line for each family of powers whose tiers chain by prerequisite (healing, push, shock, and so on). Both fields are `serde(default)` and part of a query answer only, never saved or hashed, so `PROTOCOL_VERSION` stays 41.

**Frontend.** A line's slot id is `power:<line>`. A stored layout that names a higher tier (made before this amendment) reads as its line, and a second slot of the same line is emptied. A newly learned tier of a line already seen takes no slot; it becomes that line's default. The chosen tiers are a frontend preference (`user://action_bars.cfg`, section `power_lines`, key `<character>/<line>`), not save state. The K panel still lists every power. Test: `a_power_line_is_the_first_power_of_its_prerequisite_chain` (`cotoroid-rules`), the `bar_picker` smoke (`_power_lines`).

## Amendment 8 (2026-12-30): conversation powers are not on the bar

**Decision:** a Force power that only a conversation checks for has no place on the action bar, in its picker or on the Force wheel: cast in the world it does nothing. The core says which powers these are, and the frontends leave them out.

**Query.** `PowerView` gains `conversation: bool`, from the rule that already keeps these powers from companions at level-up (`RulesTables::is_conversation_power`: a Force power whose `spells.2da` `range` is blank). No row is named in the engine. In KotOR I these are Affect Mind and Dominate Mind. KotOR II gives every Force power a range, so nothing changes there. `Query::Powers` still lists the powers, and `CastPower` still accepts them. The field is `serde(default)`, left out while false, and part of a query answer only, never saved or hashed, so `PROTOCOL_VERSION` stays 54.

**Frontends.** Both leave the marked powers out of the automatic bar, the picker and the wheel. A stored layout that holds one has that slot emptied. The list of powers (K) and the character sheet still show them, and conversations are unchanged.

**Not known.** Whether the original's power menu lists these two powers. This is our choice, not a finding about the original.

Tests: `a_power_without_a_range_is_marked_for_conversations` (`cotoroid-core`), the `bar_picker` (`_conversation_powers`) and `force_wheel` smokes, `a_power_for_conversations_leaves_the_bar_that_had_it` (Siloxide frontend).

## Amendment 9 (2026-12-30): a throw is aimed at the floor, and shows whom it would hit

**Decision:** something thrown always goes to a place on the floor (`UseItemAt`), in both frontends: the floor under the pointer, whoever stands there, or the feet of the enemy a shoulder button of the gamepad chose, until the camera turns. The Godot frontend already did this. The Siloxide one sent `UseItem` at a creature under the pointer. While it is aimed, everyone it would hit there is marked with a red ring and disc under their feet, friend and foe alike. Until now only the reach was drawn, and nobody was marked.

**Who is hit.** `World::struck_at(caster, power, place)` runs the power's impact script on a copy of the world, as the reach (`power_area`) and the party tactician (`ai/probe.rs`, ADR-0056) do, with every saving throw failed. The place is where the throw would land (`throw_point`). The answer is the living creatures that lose hit points or are held, and those asked for a saving throw or a Force resistance check: a creature that may save is still in the blast. So it is the content that chooses, for example whether a blast spares friends at the game's difficulty, and no item or power is named in the engine. The real world, its dice and its events do not change.

**What it does not say.** It is the answer for now. People walk while the throw is on its way, and the leader may have to come nearer first.

**Cost.** One run is one copy of the world. The frontends ask through `StrikeWatch` (`cotoroid-frontend`), which asks the core again only when others come into the reach or leave it, and at most every 30 frames while the aim or the world moves. With nobody in reach it does not ask at all.

**Contract.** No command, event or query changes, so `PROTOCOL_VERSION` stays 54, and nothing is saved.

Tests: `who_a_throw_would_hit_is_whom_its_script_harms_there` and `a_blast_that_harms_nobody_strikes_nobody` (`cotoroid-core`), the `combat_hud` smoke, `a_throw_goes_to_the_floor_and_shows_whom_it_would_hit` and `the_shoulder_buttons_aim_a_throw_at_an_enemy` (Siloxide frontend).
