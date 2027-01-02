<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Animation: finding a clip, inheriting it, blending it and choosing a variant

Area: presentation
Games: KotOR I partial (a lasting pose outlives a save Confirmed, the rest Provisional), KotOR II partial (lookup, sampling, playback, script requests, variants, scripted attacks, the parry check and how scene clips and scripted loops play Provisional; pause and resume, hierarchy queries, name reconciliation, head placement, cast phases and bolts not checked)
Last reviewed: 2027-01-02

A model's animations are authored clips. This page covers how the engine picks a clip by name, how a clip is inherited from a parent model, how a sampled value becomes a node's pose, how playing clips blend and advance, how an attack picks one of several variants, and how a paired exchange, a cast and a bolt are presented. How long a scripted animation holds a creature's action queue is on [action-queue.md](../scripts-dialogue/action-queue.md); the layout of the clips in the file is on [models.md](../formats-saves/models.md); combat timing and the deflection window are on [combat-rounds.md](../rules-combat/combat-rounds.md); the length of a cast is on [force-powers.md](../rules-combat/force-powers.md); what the animation hides in the hands is on [held-items.md](held-items.md). Everything here describes ordinary clip playback on creatures. Skin deformation, general retargeting and the physical clock behind an update are not established.

## Summary

- A clip is chosen by name from the model's own clips first, in stored order, then from each parent model, nearest first. A clip named `default` is the last resort and is taken from the last model of the chain. (Both games, Provisional)
- One whole clip is chosen. Missing tracks are not filled in from other models by the lookup. (Both games, Provisional)
- A child node is matched by its numeric identity at its level of the tree, not by name. (Both games, Provisional)
- A clip inherited from a parent has its position values multiplied by the parent chain's scale factors; time is not scaled. (Both games, Provisional)
- A new clip fades in over the clip's own transition time from weight zero; a repeated request for the same clip keeps its phase and weight. (Both games, Provisional)
- An update keeps the pose it last wrote for a node that no clip writes this time; it does not reset to the base pose first. (Both games, Provisional)
- A negative-duration script request asks for an animation state at once and queues nothing. KotOR II accepts more identifiers for it. (Both games, Provisional)
- Choosing among five attack variants never repeats the last index; choosing between two is random. (Both games, Provisional)
- In a paired exchange the defender's pose is picked from the attacker's clip and the defender's wield, and both clips are queued in the same step. (KotOR I, Provisional)
- A cast has a gather, a release with one delivery, and a recovery pose that does not hold the action. (KotOR I, Provisional)

## KotOR I

### Finding a clip by name

Status: Provisional (behaviour description, medium confidence).

1. The model's own clips are scanned in the order they are stored. Letter case in ASCII does not matter. The first match wins, so a duplicate name is shadowed by its earlier twin.
2. If the model has no match, each parent model is tried in turn, nearest first, with the same rule.
3. A clip that a parent has for the requested name beats a clip named `default` that the child has.
4. If no model in the chain has the name, the first `default` clip of the **last** model in the chain is taken, or no clip if it has none. The fallback does not start again from the model that was asked. A model with no parent is its own last model.

The lookup returns one whole clip or none. It does not combine tracks from several models. Which clip a script constant or a game state asks for, special commands and the order of precedence between resource kinds are Unknown.

### How a clip's nodes find their targets

Status: Provisional (behaviour description, medium confidence).

A clip's node tree is walked against the model's own nodes. A clip node matches a model node by numeric identity among the children at the same level. Renaming a node does not change that. A child with no match is left alone by that clip, and so is a node the clip has no tracks for. What else may move such a node is a separate matter, under "Turning a sample into a node's pose".

Names matter only when one model's tree is prepared against another's. Then the root, and each child whose name is found at the same level of the reference tree (ASCII case ignored, names unique there), takes the reference's identity, so the reference's clips fit it. A leaf with no namesake gets an identity the reference does not use. Names and parent links stay as they were. This is not done while a clip plays; when it is done is Unknown. Duplicate names and unmatched subtrees are Unknown.

### Inheritance scale

Status: Provisional (behaviour description, medium confidence).

A clip belongs to a model in the chain. Every position value sampled from an inherited clip, endpoints included, is multiplied by the product of the scale factors of the models passed on the way to the owner. The owner's own factor is left out. A model's own clip has a factor of 1. Sample times are not multiplied. Only finite positive factors and a real owner are covered. Zero or negative factors are Unknown.

### Sampling a track

Status: Provisional (behaviour description, medium confidence).

- Before its first key a track holds its first value, and past its last key it holds its last value. A track with one key gives that value everywhere. These are limits of sampling, not playback wrapping.
- Between two keys a plain track blends linearly by the fraction of the way across the interval, per component.
- A cubic vector track uses four control points: the first key's value, that value plus the first key's outgoing offset, the second key's value plus its incoming offset, and the second key's value. The result is the ordinary cubic Bezier through them at the fraction. Example (made up): keys (0, 0) and (6, 0), outgoing offset (0, 3), incoming offset (0, -3), fraction 0.25 gives (0.9375, 0.84375). The offsets are not derivatives scaled by the interval length. How a scalar cubic track maps its stored rows to controls is Unknown.
- A rotation between two unit quaternions: if their dot product is negative, one endpoint is negated so the shorter way round is taken; at exactly zero both keep their signs. Then it blends by spherical interpolation. Two quaternions with opposite signs are the same orientation. A near-equal shortcut, non-unit input and packed storage are Unknown.
- Zero keys, equal key times and unsorted keys have no stated behaviour.

### Turning a sample into a node's pose

Status: Provisional (behaviour description, medium confidence).

- A newly created node starts with position zero, no rotation and a scale of 1. The base model's own controllers are then applied at time zero at full weight. That gives the starting local pose. It is set up once; it is not rebuilt each update.
- An ordinary position track that is not bound to a reference replaces the node's local translation. The base translation is **not** added a second time. An ordinary rotation track likewise replaces the local rotation instead of turning it by a delta.
- A position track tied to the target node's own base translation scales the sample by the inheritance factor and then adds that base translation. The base translation is the target node's, not the clip owner's, and it is not scaled. With a reference vector `B` and application weight `w` between 0 and 1, the stored value `X` becomes `(1 - w)·X + w·(V + B)`, where `V` is the scaled sample. With no reference, `B` is 0. When two times of the same clip are blended, each is formed with the base added first, then the two are mixed by the fraction.
- At partial weight the stored value moves toward the new one with the matching blend.
- In ordinary play the model is not put back to its base pose before each update. A node or channel that no playing clip drives keeps its last value, unless something else writes it. Whether a missing channel is ever restored is Unknown.

### Where a node ends up

Status: Provisional (behaviour description, medium confidence).

For a node inside a model, the world position and orientation are built from the node outward through its parents. Each step takes a parent's translation, adds the parent's rotation applied to the scaled offset so far, and composes the rotations. A parent's uniform scale therefore acts on its child's offset before the parent's rotation and translation. A node's scale never shifts its own origin, and no scale alters the orientation that comes back. The model's placement is applied once after the root. This describes the queried position and orientation of a node, with positive finite uniform scale. Skin matrices, non-uniform scale and root motion are Unknown.

A head is a separate model attached to a hook node of the body, named `HeadHook`. The head's world placement is the hook's world position and orientation. The head normally follows the body's pose of the same update; when the body does not update, the head may follow an older one. The head's own local chain is composed on that placement, and the hook transform is not added a second time. A missing hook, detaching, replacing and special attachment modes are Unknown.

### Playing clips: phase, weight and transitions

Status: Provisional (behaviour description, medium confidence).

Each playing clip (an *entry* below) has a phase and a weight. Times, phase and clip length share one unit; speed and weight are plain numbers.

- **Advance.** A live entry's phase moves by the elapsed time times its speed, for any speed, zero and negative included.
- **Fade-in.** A new ordinary entry starts at weight zero and rises over the clip's transition time. Phase advances during the fade. The weight rises by the elapsed time over the transition time, capped at 1, and speed does not change that. A transition time of zero or less goes to full weight at once. A request that skips the transition starts at full weight.
- **Repeat request.** An ordinary request for the clip already playing keeps its phase, weight and transition time and takes the new speed and options. A clip that was about to end plays on. Repeating a name does not always restart it, and it does not always do nothing.
- **Loops.** When a looping entry passes its end, the phase drops by one clip length; at exactly the end it stays. At speed below zero it climbs by one length when it passes zero. Only one length is corrected per update, however long the update was.
- **Finite clips.** A finite entry is clamped to the end it crossed. Crossing an end, or an active release, starts the weight fall. With a transition time above zero the weight drops by twice the elapsed time over the transition time; at zero the clip is over. While it stays above zero the fade-in share is added back in the same update, so a normal update ends a net one share lower. With a transition time of zero the clip is over at once, yet still counts at full weight for that update. A clip that is over no longer affects the pose or raises events from the next update on.
- **Start phase.** A requested start phase below zero becomes zero. A positive phase above the clip length has whole lengths taken off until it is at most the length; an exact multiple ends at the length. If the result is zero, the clip starts at its start when played forward and at its end when played backward.
- **Shared phase.** A request can ask to start in step with another clip that is playing. The phase is taken over as it is, without scaling for a different clip length. Which clip it follows is Unknown.
- **One step per update.** A clip on a creature advances at most once per update of that creature, and not at all when no time has passed. A suspended clip stands still: no phase, weight, pose or events. Suspension is not the game pause.

### Holding a stationary idle

Status: Provisional (behaviour description, medium confidence; stationary humanoid with its head in plain play).

While the game is paused by the player, the idle phases, weights and transition times of the body and its head are held while the picture goes on being drawn. When play resumes, each idle carries on from the phase it held before the pause; the paused time adds nothing. Weight and transition time are unchanged at that step. The body and the head may advance by different amounts in that first update. The automatic variation of the idle afterwards is Unknown.

### Script requests and what shows

Status: Provisional (behaviour description, medium confidence).

- A script's queued animation request adds an order to the creature's queue. An immediate one first clears what can be cancelled, then goes to the head. Neither promises that the clip shows at once.
- A creature request with a **negative duration** and an identifier from 0 to 32 asks for the animation state straight away. No order is queued, nothing is cleared and the speed is left alone. Queued and immediate forms behave the same. Whether the pose lasts is Unknown.
- While an animation order is active, the engine asks for its animation state each update at the order's signed speed. When it ends normally on a creature, speed goes back to 1 and the creature's ordinary base state is asked for. When a clear removes it, the order just disappears, and neither the state nor the speed is reset; whatever comes next decides what shows. State choice and blending can delay or change the visible result, so a finished order is not proof of a finished pose.
- Whether a looping or one-shot clip is used is a property of the clip, not of the constant's name. The occupancy rules are on [action-queue.md](../scripts-dialogue/action-queue.md).

### Attack variants and contact presentation

Status: Provisional (behaviour description, medium confidence).

- Where an attack has two variants, the game picks one at random. It is not a fixed alternation by round number. How even the choice is, and whether successive picks are independent, are Unknown.
- Where an attack has five variants and the alternative mode is off, the game picks a variant from 0 to 4 at random, leaving out the variant it used last and any variant the situation rules out. Which attacks have five variants, and the full mapping from weapon, stance, feat and outcome to clips, are Unknown.
- An attack a script orders for a creature goes through the same combat handling as any attack, not only a clip swap. It carries the target, the animation, the result and the damage the script asked for. A creature can have four of these waiting; a fifth is ignored and the four stay. This is no limit on the action queue in general.
- At the moment of contact both fighters must still exist. If either is gone, or the attacker is not a creature, no reaction, voice or contact effect is shown. The attack's outcome in the rules is not cancelled by that.
- Reactions, voices and contact looks are presentation. They never decide whether the hit lands or how hard. That belongs to [combat-rounds.md](../rules-combat/combat-rounds.md). The order of paired exchanges, competing reactions, death precedence, and what plays when a clip is missing are Unknown.

### Which clip an index shows

Status: Provisional (behaviour description, medium confidence).

The five-variant draw excludes indices, not clips. For some wield categories each of the five indices has its own clip. For others the five indices map to only two clips by parity, so two picks in a row can differ in index and still show the same clip. In the ordinary single-saber duel family the five indices give five distinct clips and the exclusion of the last index holds. The ordinary baton family has two choices, picks between them at random and may repeat the one it used last. Which other families use which branch is Unknown, as are the odds and whether picks are independent.

### A paired exchange

Status: Provisional (behaviour description, medium confidence).

- The attacker's clip is resolved first. The defender's dodge, parry or damage pose is then taken from that clip and the defender's wield category. It is not a free random choice among all reactions.
- Both clips are queued in the same step with the same exchange duration. If the exchange names no defender pose, only the attacker's clip is queued. Some branches also need the defender's present state to allow a replacement. Queueing together does not promise that both appear on the same frame.
- Playback rate: one scale, the attacker's clip length divided by the exchange duration, goes to both clips, so the attacker's clip fills the exchange. The defender's clip is not rescaled from its own length. A zero exchange duration gives a zero scale. What the exchange duration is for an ordinary round is Unknown.
- A later, separate request can add a damage response when contact is shown. It looks up both fighters again and checks the target's presentation and state; a missing fighter or an excluded state suppresses it. So not every paired reaction waits for contact, and not every successful contact shows a flinch.

### Scripted attacks

Status: Provisional (behaviour description, medium confidence; an unarmed living target and a humanoid attacker).

- When a script names the attacker's clip, asks for zero damage and a success, an unarmed target gets a defensive ready loop. A requested miss gives it a parry-type pose. Both are queued with the attacker's clip, at the attacker-derived rate. A requested success does not by itself require a flinch.
- Positive requested damage does not replace that ready or parry response. A requested critical result uses the same mapped response; it is not a separate critical flinch.
- A blow that is lethal queues the target's pose first and requests the death presentation before the later contact handling. A target that is already dead refuses the exchange.
- A positive explicit attacker pose is used before the ordinary choice, and the defender's response is mapped from it. Equipping a saber does not turn an explicit baton pose into a saber one.
- If the animation identity has no name, the lookup is retried as the ordinary idle name, so the attacker may show idle instead of an attack. The defender can still get a neutral request.
- If a named request finds no clip in the model's chain, that model fails to admit it; other models that receive the same request may still do so, and nothing else is cleared or replaced by idle.

### A cast: gather, release and recovery

Status: Provisional (behaviour description, medium confidence; ordinary casts of the supported styles).

A cast has three lengths on the creature's action clock: gather `G`, cast `C` and recovery `K`. They are action-clock boundaries; no clip has to finish or fire a marker first.

- While elapsed time is below `G` the gather pose is requested. From `G` the cast is in release processing, which lasts while elapsed time is below `G + C` or delivery has not yet been issued.
- Delivery is issued once per cast and later updates skip it. It can come before `C` ends, and projectile flight and the target's response are handled separately, so `G + C` is not the moment of impact. Starting a cast afresh allows delivery again, so this is not an exactly-once promise across a restart or an interruption.
- After delivery, an update with elapsed time from `G + C` up to below `G + C + K` can request the recovery pose, and that update ends the action. The action is not held for the whole recovery, and the pose need not survive the clean-up.
- With `G` of 0 there is no gather hold.
- The chosen style picks both the gather and the release pose. Jumping casts and some creature styles leave out the release pose but still reach the delivery check.
- For the script-requested saber throw with its weapon equipped: `G` 560 ms, `C` 1940 ms, `K` 500 ms. Normal learning and payment rules still apply.

KotOR II is not checked for cast phases.

### Bolts

Status: Provisional (behaviour description, medium confidence; ordinary ranged exchanges).

- A bolt starts at the firing creature's left or right anchor, as the request says; if that anchor is missing, at the equipped weapon's matching hook. A request with no projectile model draws no bolt; a model that cannot be loaded discards it.
- The muzzle flash is its own request, made after the projectile is admitted. Neither implies the other is on screen in the same frame.
- A hit goes to the resolved target; a miss and a deflection have their own paths and impacts. One request makes at most one projectile.
- A supported ordinary ranged exchange makes two separate projectile requests with one attacker clip. The number of bolts per attack roll is Unknown.
- A deflected bolt stays one projectile across an incoming leg to the defender and an outgoing leg. The outgoing leg ends at a fixed point or at a participant. The defender's deflection pose is requested at most once per bolt, when the present leg has about 110 ms or less to run and the defender's guards allow it; the threshold is a necessary condition, not an exact onset.

**A lasting pose and a save.** Two creatures that lay on the ground, one of them with no action in its list, still lay there right after a load and ten seconds later (Confirmed, `original play`).

## KotOR II

| Part | Status |
| --- | --- |
| Clip lookup, inheritance scale, sampling, reference-bound positions, local pose and retention | Same as KotOR I (Provisional) |
| Playing clips: phase, weight, repeat request, loops, finite clips, start phase, shared phase, one step per update | Same as KotOR I (Provisional) |
| Script requests: queued and immediate forms, state requests during and after an order, cancellation | Same as KotOR I (Provisional) |
| Attack variants (both choice rules), queue of four scripted attacks, contact needing both fighters | Same as KotOR I (Provisional) |
| Index-to-clip mapping, paired exchange, scripted-attack reactions, cast phases, bolts | Not checked |
| Hierarchy position query, name reconciliation, head placement composition | Not checked (the head hangs from the same hook) |
| Pause and resume of the idle | Not checked |

Differences:

- **Direct requests.** A negative-duration creature request is taken directly for identifiers 0 to 46 and for identifiers above 10000, which widens KotOR I's 0 to 32. Everything else about the direct path is as in KotOR I. Field: `last_direct_animation` and `script_animation_rows_above` in `specs/games.md`.
- **Depth limit.** For a model that is far away or small, judged by distance and radius, the deeper nodes of the tree can be left out of an update. They keep their last local values. The thresholds, when the limit is on, and how it looks are Unknown. KotOR I has no such limit that is known.
- **Parry cleanup.** For the two parry and deflection outcomes of the contact step, when the attacker's appearance sets its abort-on-parry property, the rest of the attack's presentation is cancelled; a flag on the request itself can also cancel it. Whether KotOR I does the same for these outcomes is not checked, and so is whether the rest of a round's blows are also dropped.
- **Scene clips on conversation lines.** Lines may name a clip made for one scene by a number, and the number's range tells the kind: 1000 to 1199 and 1200 to 1399 for clips named without a loop letter, 1400 to 1499 and 1600 to 1699 for clips whose name ends in a loop letter (Confirmed, `content structure`). A clip of 1000 to 1199 is hardly ever named again on the next line and is often followed by a looping one, while one of 1400 to 1499 mostly is named again, which fits the first kind playing once (Provisional).
- **A looping pose from a script.** A creature that a script puts into an endless loop, and that takes no part in the conversation that follows, still holds the pose after it (Provisional, `original saves`). Saves hold such a pose without any action in the creature's list, so it seems to outlive a load (Provisional, `original saves`).
- **Contact step.** As in KotOR I, the step looks up both fighters when it runs and shows nothing if one is gone or the attacker is not a creature.

## Edge cases

- A clip named in two models of the chain plays the nearest one; a `default` clip in the asked model never shadows a named clip in a parent.
- A model whose chain has no `default` and no match has no clip: the lookup gives nothing.
- A looping entry with a very long update is corrected by one clip length only.
- A finite entry at zero transition time reaches weight 1 for its last update, then is gone from the next.
- A request to restart a playing clip at a requested phase alone does not restart it.
- A paused idle resumes from its held phase, not from where unpaused time would have put it.
- A creature with four scripted attacks already waiting loses the fifth silently.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Own clips first, first stored match wins, ASCII case ignored | Provisional | Provisional | behaviour description |
| Parent match beats a local `default`; the fallback is the last model's `default` | Provisional | Provisional | behaviour description |
| Nodes pair by numeric identity at the same level | Provisional | Provisional | behaviour description |
| Inherited position values are scaled; time is not | Provisional | Provisional | behaviour description |
| Cubic vector control points and spherical rotation blend | Provisional | Provisional | behaviour description |
| Unreferenced tracks replace the local value; a bound position adds the target's base | Provisional | Provisional | behaviour description |
| A scene clip's number range matches the loop letter of its name | not checked | Confirmed | content structure |
| Scene clips without the loop letter play once | not checked | Provisional | content structure; synthetic test `kotor_ii_gestures_and_poses_have_their_clips` |
| A looping pose from a script outlasts a conversation of others | not checked | Provisional | original saves (the animation of a posed creature after the scene); synthetic test `a_new_line_ends_open_loops_but_not_a_timed_script_loop` |
| A lasting pose from a script outlives a save and a load | Confirmed | Provisional | original play (KotOR I); original saves (KotOR II) |
| Updates keep the previous value of a node nothing writes | Provisional | Provisional | behaviour description |
| World pose of a node, and head placement from the hook | Provisional | Not checked | behaviour description |
| Name reconciliation against a reference hierarchy | Provisional | Not checked | behaviour description |
| Fade-in over the transition time, speed not scaling it | Provisional | Provisional | behaviour description |
| Loop correction of one length; finite release and removal | Provisional | Provisional | behaviour description |
| Repeat request keeps phase, weight and transition | Provisional | Provisional | behaviour description |
| Pause holds idle phases; the paused time adds nothing | Provisional | Not checked | behaviour description |
| Direct request for negative duration, identifiers 0 to 32 | Provisional | not applicable | behaviour description |
| Direct request, identifiers 0 to 46 and above 10000 | not applicable | Provisional | behaviour description |
| End of an order resets speed and asks the base state; a clear resets nothing | Provisional | Provisional | behaviour description |
| Two-variant attack is random; five-variant never repeats the last | Provisional | Provisional | behaviour description |
| Five indices can map to two clips; the baton family may repeat | Provisional | Not checked | behaviour description |
| Defender pose comes from the attacker clip and defender wield; both queued together | Provisional | Not checked | behaviour description |
| One rate scale from attacker clip length over exchange duration | Provisional | Not checked | behaviour description |
| Scripted success maps to a ready loop, a miss to a parry pose, damage and critical add no flinch | Provisional | Not checked | behaviour description |
| An unnamed attack identity plays idle | Provisional | Not checked | behaviour description |
| Cast phases from three action-clock lengths; delivery once, maybe before the cast length ends | Provisional | Not checked | behaviour description |
| Saber throw 560, 1940 and 500 ms | Provisional | Not checked | behaviour description |
| Bolt from the anchor, else the weapon hook; flash separate; two projectile requests per exchange | Provisional | Not checked | behaviour description |
| Deflected bolt keeps one projectile; pose requested within about 110 ms of the end of the leg | Provisional | Not checked | behaviour description |
| Parry and deflection outcomes can cancel the rest of the attack through the appearance's abort property | Not checked | Provisional | behaviour description |
| Scripted attack goes through combat; at most four wait | Provisional | Provisional | behaviour description |
| Contact presentation needs both fighters to exist at that moment | Provisional | Provisional | behaviour description |
| Depth limit for far or small models | Not checked | Provisional | behaviour description |

## In Cotoroid

- Cotoroid does not run the original's pose evaluation. The converter bakes the tracks, the Godot player mixes them, and the core owns timing and ownership: [specs/presentation.md](../../../specs/presentation.md) section 9a. A clip change crossfades over the clip's transition time, and idle phases hold when the clock is held.
- Script animation occupancy, the direct request and its KotOR II widening follow [ADR-0012](../../adr/0012-scheduler-and-script-events.md) amendment 10 and `GameTraits` in [specs/games.md](../../../specs/games.md).
- Attack variants: [ADR-0022](../../adr/0022-combat.md) amendment 4, and [specs/combat.md](../../../specs/combat.md) for scripted attacks and paired exchanges. Cotoroid chooses among the clips the model really has and leaves out the last one, where the original is described as excluding an index; a family of only two clips may repeat ([ADR-0036](../../adr/0036-combat-reactions.md) amendment 5).
- Paired reactions, scripted-attack responses and the deflection pose follow [ADR-0036](../../adr/0036-combat-reactions.md) amendments 5 and 7. Both clips of an exchange play at their natural rate; the original's single rate scale is not applied. The cast clock is in [specs/powers.md](../../../specs/powers.md), bolts in [specs/presentation.md](../../../specs/presentation.md) section 9b, and a deflected bolt's return in [ADR-0022](../../adr/0022-combat.md) amendments 42 and 43 (the damage goes back to the shooter, and the returned bolt is drawn flying back to the shooter).
- A lock attempt on a door or container plays its work clip on the actor ([ADR-0030](../../adr/0030-player-actions.md) amendment 30); the original's hold length is Unknown.

- KotOR II's scene clips without the loop letter play once, after which the actor goes to its idle; those with it loop until the next line or the conversation's end. A loop that a script gave a creature outside the conversation goes on ([ADR-0018](../../adr/0018-dialogue-runtime.md) amendments 49 and 52).

## Open questions

- (KotOR II) Does a scene clip without the loop letter hold its last frame or give way to the idle when it ends?
- (KotOR II) Seen in play: does a looping pose from a script outlive a load?
- (Both games) Does a looping pose from a script outlive an area change?
- (Both games) What is the physical clock behind an update, and what do menus, dialogue waits, focus loss and slow motion do to it?
- (Both games) Which constant or game state asks for which clip, and what happens when the clip is missing?
- (Both games) How do gait, speed, stride and root motion work together, and which layer owns which node during idle, locomotion, scripts, dialogue, combat and death?
- (Both games) Does a missing channel ever return to its base value?
- (Both games) Which families use which variant branch, and how do competing reactions and death precedence work?
- (KotOR I) What is the exchange duration of an ordinary round, and so how fast is each clip played?
- (KotOR I) How many bolts does an attack roll show, and where does a deflected bolt's outgoing leg end in ordinary play?
- (KotOR II) Do the index mapping, paired exchange, scripted-attack reactions, cast phases and bolts match KotOR I, and does a parry drop the remaining blows of a round or only their presentation?
- (KotOR I) When is one model's tree prepared against another's by name?
- (KotOR II) Does the hierarchy position query, name reconciliation, head placement and the idle pause match KotOR I?
- (KotOR II) What are the thresholds of the depth limit, and what does it change on screen?
