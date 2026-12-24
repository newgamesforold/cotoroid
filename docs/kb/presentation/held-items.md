<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Held items: when a creature's weapon is shown, hidden and lit

Area: presentation
Games: KotOR I partial (all Provisional), KotOR II partial (animation-driven hiding, restoring, hand attachment, blade power ordering, head-accessory replacement and the release after a conversation Provisional; conversation hiding not checked)
Last reviewed: 2026-12-20

A creature carries its equipped weapons in its hands, and the body can show or hide them. Three things decide what the player sees: whether the equipment is attached to the hands at all, whether the animation now playing asks for the held items to be hidden, and whether a conversation has hidden them. This page covers all three, then how a lightsaber's blade is powered and how a head accessory is attached and given back. Conversations: [../scripts-dialogue/conversations.md](../scripts-dialogue/conversations.md). Whether a weapon is drawn or holstered around combat is mostly Unknown.

## Summary

- Whatever sits in a creature's two hand slots goes onto its hand nodes, for the player and for everyone else. The attachment has no combat-only, player-only or pistol-versus-melee condition. (Both games, Provisional)
- An animation can hide the held items. The switch is a column of the animations table (`HideEquippedItems`, 0 or 1), read for the animation actually used after the creature's appearance has mapped the requested one. It is not a flag inside the model. (Both games, Provisional)
- A conversation hides held items only when its held-item option is set. The head-gear option is separate. (KotOR I, Provisional)
- There is no restore event at the end of a hiding clip. Items come back when the next animation starts, if that one does not hide them and the global guard is clear. (Both games, Provisional)
- A blade is powered by a power-up clip followed by a steady powered request, and unpowered by the reverse; asking for the state it already has does nothing. (Both games, Provisional)
- A head accessory is hidden by a conversation only through its own option, and is attached at the head's accessory hook. (KotOR I, Provisional)

## KotOR I

### Which animations hide the held items

Six rows of the unmodified animations table ask for the held items to be hidden in KotOR I: using an item on oneself (the injection clip), unlocking a door, unlocking a container, disarming a mine, setting a mine, and the looping lightsaber throw. The first five are fire-and-forget clips that play once. Casting, talking gestures, sitting, kneeling, meditating, sleeping, the ordinary prone idle, drinking, grenades, computers and treating injuries do not hide. A mod or an override of the table can change single rows.

The table also marks the injection and both unlock clips as stationary: the creature stands still while they play. Whether the mine clips are marked the same way is not stated. (Provisional, `behaviour description`, high confidence for which rows hide, medium for the rest.)

On each animation-state change of an eligible creature, the engine resolves the animation's properties. A column value of 1 asks for held-item hiding. A value of 0, or a failed lookup, asks for nothing.

### Restoring

Hiding started this way has no end-of-clip event. When the creature moves to its next animation (a fire-and-forget clip finishing and handing over to the next queued or default idle one counts, as does any explicit change), the engine reads the incoming animation's column.

- Hiding is active, the incoming animation does not hide, and an extra global guard is clear: the items are released and attached again.
- The incoming animation also hides: the items stay hidden.
- The guard is set: release is skipped even when the incoming animation does not hide. What the guard stands for in play is Unknown.

### Conversations

A conversation hides its participants' held items only when its file's held-item option is set. When the option is clear, no hiding is requested. Setting only the head-gear option does not hide weapons. An item or model that is missing does not come back visibly. Hiding by the conversation category alone, without the option, is not established. (Provisional, behaviour description)

### Ending a conversation

When a conversation ends, hidden held items are given back first and hidden head accessories after them. (Provisional, `behaviour description`, medium; both games for the release itself.)

- Held items: if the creature is in the temporary hiding mode, the temporary hand models are retired and each hand item that still resolves is attached to the hand again. A missing item or model is skipped. The hiding mode ends even when something could not be attached.
- Head accessory: if hidden, the accessory is looked up and attached to the head's accessory hook again. If no identity or model can be found, nothing is attached; the hiding ends either way.
- The release restores attachments, not a pose, a position or a camera. Whether the item shows again also depends on the target model having its hook.
- A creature that has left, or is not a creature, is skipped and the rest go on. Which creatures count as hidden at the start of a conversation is described for KotOR I only; KotOR II is not checked.

### Attachment and drawing

Whenever equipment attachment runs for a creature, whatever is equipped in the right and left hand slots goes onto the matching hand nodes. This holds for the player and for everyone else. A lightsaber's powered state is handled separately; when a blade ignites is Unknown.

For a living humanoid player with a standard blaster pistol in the right-hand slot, no conversation hiding in force and the character idle outside combat, the pistol is already in the hand. Starting a qualified attack keeps the same pistol and its hand pose; combat entry is not its first appearance. This says nothing about other weapons, other bodies, a draw or holster clip, or its length.

### Blade power

Status: Provisional (`behaviour description`, medium; KotOR I and II for the ordering rules, see KotOR II for the differences).

- **Script override.** A script's call that overrides a creature's blade power sends the wanted power state to each hand item, right hand first, with the caller's choice of showing the transition. It gets past the refusal that an active override puts on ordinary item power requests, but other admission rules for powered items stay. The override is kept even if neither item resolves. Switching the override off clears it and by itself asks for neither power-off nor power-on.
- **A change of state.** When the wanted state differs from the retained one, the item gets its power-up clip and then the powered steady request (or its power-down clip and then the off request). Both are at unit rate and start phase zero. When the transition is left out, only the steady request is made. When the wanted state equals the retained one, neither is requested, so repeating the same request does not restart a clip.
- **Combat.** A change of the creature's presentation combat state, for a matching living creature with resolvable items, asks for the new power state of each hand item, right hand first, with transitions. Applying the same state again asks for nothing. That every gameplay combat change makes such a notice, that a blade lights by a deadline, and the other automatic triggers are Unknown.
- **Blade scale.** In the reference profiles of the single, double-bladed and short sabers, the blade parts have scale 0 in the base and off poses and scale 1 in the powered pose. The power-up clip raises it linearly over about 0.8 s of clip time and the power-down clip lowers it over about 0.4 s. The clips key nothing on the hilt, so the hilt keeps its pose. The scale belongs to the blade parts, not to the whole item. Other saber models are not covered.

### Head accessories

Status: Provisional (`behaviour description`, medium).

- A conversation hides a participant's head accessory only when its head-accessory option is set; the held-item option does not stand in for it, and the reverse.
- When a separate head is rebuilt by an appearance update that names a different accessory, the new accessory is attached to the accessory hook of the chosen head and its identity is kept. The accessory is a separate object from the head: attaching it does not replace the head. Whether the old accessory is detached before the new one is attached is Unknown in KotOR I. Which items count as helmets, which head wins when several apply and what happens while a hiding is also in force are Unknown.

### Unknown

- Whether a non-player creature outside combat has its weapon in hand, and whether script or AI equipping, draw clips on entering combat, holstering on leaving it or ready poses differ between a melee weapon and a pistol.
- What lights a blade besides the script override and a combat-presentation change.
- Whether a conversation's hiding has other routes.

## KotOR II

Same as KotOR I (Provisional) for the column, the restore-at-next-animation rule, the guard and the attachment of both hands for every creature. Not checked for KotOR II: conversation hiding and the player's pistol outside combat.

Blade power: same ordering as KotOR I (clip then steady request, nothing on a repeat, right hand first on a combat change). Differences:

- **Sound.** Power-up, power-down and the ambient hum play only when the request does not ask for sound to be suppressed.
- **Restricted mode.** Enabling power while a particular restricted mode is on and its admission condition is unmet switches the item off instead and plays no power-on clips. What the mode is is Unknown.
- **Switching the override off.** Forcing the blade state on both hands works as in KotOR I, but one route for switching the override off leaves the stored override in place, so ordinary power requests are still refused. Which other routes clear it, and whether a script's switch-off takes this route, is Unknown.
- **Not checked:** the blade-scale clips and which conversation entries hide a head accessory.

Head accessories: when the separate head is rebuilt, any old accessory model that can be found is detached first, then the new one is attached at the accessory hook with its default presentation, and its identity kept.

What differs for held items: KotOR II has eight such rows in its unmodified table, the same six plus two talking animations performed lying on the ground (one looping, one fire-and-forget death). The injection and both unlock clips are fire-and-forget, stationary and non-looping there too. Everything else is as in KotOR I, including restoring only at the next animation and the attachment of both hands for every creature.

## Edge cases

- A looping hiding animation (a saber throw; in KotOR II also a talk loop performed lying down) keeps the items hidden for as long as it loops.
- A creature whose next animation also hides never shows its items between the two.
- A missing item or model is not shown after release.
- A mod that changes a column value changes which clips hide the held items.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| The hiding switch is the animations table's `HideEquippedItems` column, read after appearance mapping | Provisional | Provisional | behaviour description |
| Which animation kinds carry 1: six in KotOR I, eight in KotOR II | Provisional | Provisional | behaviour description |
| Injection and unlock clips are stationary, one-shot and hide the items | Provisional | Provisional | behaviour description |
| Restoring happens at the next animation, not at a clip end | Provisional | Provisional | behaviour description |
| A conversation hides held items only with its held-item option | Provisional | not checked | behaviour description |
| Hands are attached for every creature, with no combat or pistol branch | Provisional | Provisional | behaviour description |
| A player pistol is in hand outside combat and through the attack | Provisional | not checked | behaviour description |
| Ending a conversation attaches retained held items and head accessories again; items first | Provisional | Provisional (the release only) | behaviour description |
| Power clip then steady request; no clip on a repeated state | Provisional | Provisional | behaviour description |
| A combat-presentation change asks for each hand item's new power state, right first | Provisional | Provisional | behaviour description |
| Blade scale 0 to 1 over about 0.8 s and 1 to 0 over about 0.4 s in the reference profiles | Provisional | Not checked | behaviour description |
| A conversation hides head accessories only through their own option | Provisional | Not checked | behaviour description |
| New head accessory attached at the accessory hook | Provisional | Provisional (old one detached first) | behaviour description |
| Sound suppression and a restricted-mode power-off on power requests | Not applicable | Provisional | behaviour description |
| One route for switching the override off leaves it in place | Not applicable | Provisional | behaviour description |

## In Cotoroid

Cotoroid hides held items for the conversation option and for the animations the table names, until the next animation that does not hide them, and shows every weapon in hand otherwise. A script's override lights or darkens a blade; otherwise a blade is lit while its creature is in combat or drawn by the player, the power-up and power-down clips scale the blade parts, and the end pose is held instead of playing the steady clips. A head accessory is hung on the head's accessory hook, and a conversation hides it only through its own option. A lock attempt plays its work clip, which hides the held items while it runs ([ADR-0030](../../adr/0030-player-actions.md) amendment 30). The unknown global guard is not built ([specs/presentation.md](../../../specs/presentation.md), rule A8; [ADR-0018](../../adr/0018-dialogue-runtime.md), [ADR-0033](../../adr/0033-actor-staging.md) amendment 5).

## Open questions

- (Both games) What does the global guard that blocks restoring mean in play?
- (Both games) When is a non-player creature's weapon drawn or holstered outside combat, and does a melee weapon differ from a pistol?
- (KotOR I) What do the conversation file's held-item and head-gear options change besides this?
- (KotOR I) What lights a blade apart from a script override and a combat change, and which items count as helmets?
- (KotOR II) Which restricted mode forces a blade off, do the blade-scale clips match KotOR I, and which routes clear the stored override?
- (KotOR II) Does a conversation hide held items under the same option, and is the player's pistol in hand outside combat?
