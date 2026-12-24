<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Visual effects: phases, attachment, procedural looks, shields and effect icons

Area: presentation
Games: KotOR I partial (mostly Provisional), KotOR II partial (death rules Provisional; looks on placeables and doors Confirmed; the rest not checked)
Last reviewed: 2026-12-23

A visual effect is a look a script, power or item puts on a creature, object or place: an impact flash, a glow that lasts, a beam between two bodies, a shield shell. The visual-effects table says which models and procedural looks make it up. This page covers how long a look lasts, where it attaches, what the procedural looks are, how a shield look is chosen, what happens to looks at death, and how active effects become icons. What death does to gameplay effects is in [effects.md](../rules-combat/effects.md).

## Summary

- A look is either one-shot or durational. A durational look runs impact, then duration, then cessation on removal. A one-shot look plays its impact only, whatever length the script asked for. (KotOR I, Provisional)
- On a creature, a look can fill three slots at once: head, impact and ground. The ground slot follows the creature's size category. On a place, only one model is used. (KotOR I, Provisional)
- At an ordinary death, a disguise and a fixed set of beam looks stay on the body. Plain visual effects are removed. (Both games, Provisional)
- A placeable keeps a lasting visual effect or beam as an effect, and it is stored in the save. (Both games, Confirmed) A door keeps a lasting visual effect the same way. (KotOR II, Confirmed; KotOR I Unknown)
- A persistent look is not delivered to an observer beyond 252 m. A beam goes only on a creature, a placeable or a door. (KotOR I, Provisional)
- The Character Sheet lists at most ten effect icons, sorted by priority. The party frames show no individual icons. (KotOR I, Provisional)

## KotOR I

### Phases and lifetime

The table gives each look a one-shot or durational flag.

- **One-shot.** Only the impact plays, even when the script applied the effect as temporary or permanent. No duration or cessation phase follows.
- **Durational, applied for a time or for good.** The look stays until the effect expires or is removed. The impact lasts one second (or the length of the impact animation for the one procedural look that uses it). It plays the impact sound once, starts the looping duration sound and may shake the screen, as the shake column says. The model's impact clip plays. After it, the duration look and the looping duration clip run. On removal the cessation look plays for one second, the duration sound stops, the cessation sound plays once and a cessation clip plays once if the model has one. The duration look is stopped then, unless both the duration look and the cessation look are dynamic lights, in which case the duration light stays on.
- **Applied instantly.** A durational look does not persist; what an instant application plays beyond the impact is Unknown.

The cessation node columns of the table (the ones that mirror the impact node columns) are not read. Anything shown at cessation comes from a cessation clip inside the attached impact or duration model.

### Attachment and size buckets

On a creature, the head, impact and ground slots are filled independently from the table's node columns. A node that the target model lacks falls back to the model's root.

The ground slot is chosen by the target's size category (missing, zero or a non-creature counts as 3, medium):

| Category | Node chosen |
| --- | --- |
| Above 4 (huge) | The huge-root node, else the large, else the medium |
| 4 (large) | The large-root node, else the medium |
| 3 or less, down to 1 | The medium-root node |

The small-root node is never used on an attached effect, so tiny and small creatures use the medium one.

On a ground position or an area of effect, one model only is used: the first non-empty node column in the order head, impact, medium root, small root, large root, huge root.

### Procedural looks

A look can name a procedural effect for each phase. Families, by what they do:

- environment-map overlays;
- creature pulse and tint modes, and a creature tint colour;
- dynamic lights in several colours and radii, special vision lights (dark, blind, low-light and ultra vision, darkness), a blind light, and fading lights that reverse at a fixed speed;
- creature opacity (half opacity for three of the modes);
- beams, which attach between source and target and play the casting clip;
- creature visual callbacks, blood colour, projectiles, shade and stone overlays, failure and resistance flashes, and a multi-missile effect;
- additive cycling texture overlays: twelve are picked in order, then the next thirteen after skipping one, and a final one is the stealth overlay;
- Force Speed: a field-of-view widening and a radial blur on the player's camera;
- medal and mask attachments, and a screen and model distortion;
- two values at the top of the range produce no effect when a table gives them; stealth and invisibility can instead show a pulse.

How the pixels look (shader behaviour, the creature visual callbacks, the HUD status widgets) is Unknown.

### Range, beams and concealment

- A persistent look is excluded for observers farther than 252 m. Whether an instant look is cut at that distance, and how a look appears at that range, is Unknown.
- A beam effect admits a creature, a placeable or a door as its target. Other object kinds get no beam.
- A lasting visual effect or beam applied to a placeable is an effect of that object, saved with its duration. (Confirmed) Scripts clear such objects' effects with `ClearAllEffects`. Whether a door keeps one, and whether repeated applications of one look add copies, is Unknown.
- Concealment and invisibility add no visual-effect row of their own.

### Force shields

Applying a Force shield removes any shield already on the target first. The shield table's appearance columns are compared with the target's appearance; a match picks that column's visual effect, and no match picks the table's default look. The effect then creates two paired parts: the look and a damage-resistance effect.

### Death

At an ordinary death (lethal damage, a script death effect, lethal ability loss; not plot-protected, hit-point-floor or immune cases):

- Death spares two kinds of effect by type, the disguise and beams. (The game's death-retention table lists these; its file name suggests the opposite.)
- Spared: the disguise, beam effects, persistent visual effects whose look is one of sixteen fixed beam looks, and effects of two particular duration classes. Removed: effects of the other duration classes, including plain visual effects and beam looks outside the sixteen.
- Fourteen of the sixteen beam looks are durational; two are one-shot.
- The original look comes back only when the disguise is taken off. Death does not take it off, and nothing in the death handling resets the look. The body keeps the disguised appearance until the disguise expires, is removed or the corpse is destroyed.
- A durational beam stays attached after the target or the source dies. The beam checks that its target exists, not that it is alive, and is dropped only when its timer ends, it is removed, the target is destroyed or the target leaves visibility.

How a disguised corpse's model and death pose are drawn, and how a beam looks between the hooks of a dead body, was not seen in play. (Provisional, behaviour description.)

### Effect icons

- Instant applications make no icon. Active icon rows are deduplicated per creature and kept sorted by ascending priority.
- The Character Sheet draws up to ten icons and notes overflow above ten.
- The main HUD party frames draw no individual icon images. They show per-member combat status flags and counts of beneficial and harmful effects.

## KotOR II

Checked for the death rules and for lasting looks on placeables and doors; the rest of the page is not checked for KotOR II.

- The same two types are spared as in KotOR I, and the same duration classes.
- Beam attachments cover two more looks (the two spray beams) than in KotOR I. (Provisional)
- The fixed beam list holds eighteen looks: KotOR I's sixteen plus two spray beams (poison and plasma). Sixteen of the eighteen are durational.
- A disguised body keeps its look after death, and a durational beam stays attached after death, exactly as in KotOR I. The unseen-in-play caveat applies as well.
- A lasting visual effect or beam on a placeable is an effect of that object, saved with its duration. (Confirmed) A door keeps a lasting visual effect the same way (Confirmed); whether it keeps a beam is Unknown. Scripts clear such objects' effects with `ClearAllEffects`.
- A script that applies the same look to a placeable again adds another copy, and the save keeps every copy. (Confirmed)

## Edge cases

- A one-shot look applied as permanent still ends after its impact.
- Applying a second Force shield on a target replaces the first rather than stacking.
- A durational beam on a creature that dies stays attached while the creature's plain looks are removed.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| One-shot versus durational phases and sounds | Provisional | not checked | behaviour description |
| Head, impact and ground slots; size buckets; small root never used | Provisional | not checked | behaviour description |
| Cessation node columns unread | Provisional | not checked | behaviour description |
| Procedural look families | Provisional | not checked | behaviour description |
| 252 m cut for persistent looks; beam target kinds | Provisional | not checked | behaviour description |
| Lasting looks and beams kept on placeables | Confirmed | Confirmed | original saves |
| Lasting visual effects kept on doors | Unknown | Confirmed | original saves |
| Repeated looks on a placeable are all kept | Unknown | Confirmed | original saves |
| Shield replacement and appearance-keyed look | Provisional | not checked | behaviour description |
| Death spares disguise, beams and fixed beam looks | Provisional | Provisional | behaviour description |
| Disguised look and durational beam stay on a body | Provisional | Provisional | behaviour description |
| Effect icons: dedupe, priority, ten on the sheet | Provisional | not checked | behaviour description |

## In Cotoroid

Cotoroid's look pipeline, its row-driven looks and the redesigned effect families are in [specs/presentation.md](../../../specs/presentation.md), [specs/effects.md](../../../specs/effects.md), [ADR-0026](../../adr/0026-effects-and-derived-values.md) (amendment 50 for beam targets and the persistent range, amendment 51 for what stays on a body, amendment 59 for looks on placeables and doors) and [ADR-0062](../../adr/0062-visual-cause-and-row-looks.md).

## Open questions

- (KotOR I) What do the procedural shader looks, the creature visual callbacks and the HUD status widgets show on screen?
- (KotOR I) Is an instant look cut at 252 m, as a persistent one is?
- (KotOR I) Does a door keep a lasting visual effect, and does a placeable keep every copy of a repeated look?
- (Both games) Does a door keep a lasting beam?
- (Both games) Are several copies of one look on one object drawn once or stacked?
- (Both games) Do `GetFirstEffect` and `RemoveEffect` work on a placeable or a door?
- (Both games) How is a disguised corpse drawn, and how does a beam look when its target or source is a corpse or is destroyed?
- (KotOR II) Are phases, attachment, size buckets, shield replacement, the range cut and effect icons the same as in KotOR I?
