<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Interface and ambience: bubbles, interface sounds, day and night, cameras, procedural textures, flares and emitters

Area: presentation
Games: KotOR I partial (all Provisional but the tutorial popup table and the button placeholder count), KotOR II partial (the tutorial popup table, button placeholders, and that the same keys exist; the colour of grass and heat haze Provisional; other behaviour not checked)
Last reviewed: 2027-01-02

Besides the world itself, the games show spoken text over heads, play sounds for the interface and the room, pick background music by the hour, set the camera, animate textures and draw flares and particles. These are small rules that a player notices when they are missing. Lighting and effect looks are on their own pages: [lighting.md](lighting.md), [visual-effects.md](visual-effects.md).

## Summary

- Only one bark bubble is on screen. A new bark replaces the old one at once. (KotOR I, Provisional)
- Rumble produces neither controller vibration nor screen shake on the PC release. (KotOR I, Provisional)
- Room reverb has 24 presets. Larger values fall back to the first, and a change glides over one second. (KotOR I, Provisional)
- With dawn and dusk hours equal, which is the usual case, the module is always in day. (KotOR I, Provisional)
- An interface sound index that is out of range or missing plays nothing and raises no error. (KotOR I, Provisional)

## KotOR I

### Barks

Showing a bark that has text and a speaker drops the bark on screen and puts the new one in its place; barks never stack or queue. The panel's height follows the number of wrapped lines.

- The bubble lasts `0.11 s` per character plus `1.0 s` (for ASCII text; how other text is counted is Unknown).
- The voice line starts with the bubble. The timer counts down only on frames shorter than 1.5 s. The bubble stays while the voice plays or the timer is above zero.
- If the speaker is a real object and gets 6 m or more away, the bubble goes at once. A flag on the call turns this check off.
- Where on the screen the bubble sits depends on the interface layout and is Unknown.

### Rumble

Rumble patterns asked for by scripts, creature settings or footstep settings do nothing on the PC release: no controller vibration and no camera or screen shake.

### Tutorial popups

A tutorial request pauses the game as soon as it opens and resumes it on close. The popup may show an icon and then pages one message at a time. While a further message exists the button reads "next"; on the last page it reads "OK" or "close".

A script asks for a popup by number; 0 to 2 stand for three named rows of `tutorial.2da`. A message can name a key by a placeholder in angle brackets, called after a row of `keymap.2da`. One conversation reply names an Xbox button by placeholder; what the PC release shows for it is Unknown.

### Video effects

A placed camera or a script can pick a video effect from the video-effects table. A negative number clears both the scan-noise and the colour saturation. A non-negative one turns scan noise on when the row's scan-noise column is set, and when the saturation column is set applies the row's red, green, blue modulation and saturation. How the scan lines and the saturation look pixel for pixel is Unknown.

### Interface sounds

A named sound row plays when the player clicks, equips, opens or the like. An index of -1, an index at or beyond the end of the loaded table, or an entry with no sound plays nothing and raises no error. Equipping into an empty slot and swapping out an occupied slot play different sounds. Which sound goes with which button on every screen is Unknown.

### Room reverb

A room's environment-audio value from 0 to 23 picks one of 24 hardware reverb presets. A value of 24 or more, including the larger values some modules carry, picks preset 0 (generic). When the player moves between rooms the reverb parameters glide linearly over one second, with each frame's time step capped at 0.1 s. Voice playback applies room reverb only when the sound hardware supports it.

### Footstep and fall sounds

- The footstep table gives three sample variants for each of nine surface kinds, plus a pitch offset, a rolling flag, a rumble pattern and cut-off, and three Force sound columns. The Force columns are never played, not even during Force Speed.
- When a creature falls or collapses, the impact sound comes from the appearance's sound set, not from pitched footsteps. The set has a column each for dirt, hard ground, metal and water, chosen by the walkmesh surface under the body.

### Day and night

The module holds a dawn hour, a dusk hour and the current hour. A script query reports the phase as a number: day is 1, night 2, dawn 3 and dusk 4. If the dawn and dusk hours are equal (the usual case), the phase is always day. Otherwise the phase is dawn at the dawn hour, dusk at the dusk hour, day between them and night outside. An area carries a day-and-night switch, a day and a night music track and a day and a night ambient sound; scripts can query the phase and change the music and ambient sounds. How fast the clock advances in play is Unknown.

### Grass and wind

An area carries grass colours (diffuse and ambient), a density, a quad size, a texture name (default "grass"), four corner probabilities and a wind power of 0, 1 or 2. Wind is forced to 0 when the area's no-wind flag is set. The client's `Grass` option switches the grass off. The game has no grass emissive property, and an area that supplies one gets no effect from it. How many blades are drawn per square metre and how the wind sways them are Unknown.

### Lens flares and emitters

A light or an emitter's model may define flares through `generateflare`, `flareradius`, `flaresizes`, `flarepositions`, `flarecolorshifts`, `texturenames` and a neighbouring `fadingLight`. An emitter has `spawntype`, `loop`, `deadspace`, `blastRadius`, `blastLength` and `controlptsmoothing`; the names are case-sensitive. How a flare is hidden behind scenery, how many flares are drawn at once, how the emitter properties move particles and what a looping emitter's cycle does are Unknown.

### Procedural textures

A texture description file can make a texture move.

- **Distort.** The settings are `distort`, `distortangle`, `distortionamplitude` and `speed`; they default to 0, 1, 5.0 and 1.0. A grey height image shifts the texture, wrapping around on power-of-two sizes. With `distortangle` 0, both axes shift by the rounded value of `((height - 127) / 128) × amplitude - 0.5`. Otherwise the angle is `height × 2π / 256` and the vertical and horizontal shifts are the rounded `sin` and `cos` of it times the amplitude, minus 0.5.
- **Channel scaling.** `channelscale` and `channeltranslate` can be given as a vector or as per-channel values 0 to 3. Setting any per-channel value makes four of them, each starting at scale 1 and translate 0. A missing channel reads as scale 1 and translate 0.
- **Arturo.** A ripple field, 15 by 15 by default (`arturowidth`, `arturoheight`). Each frame adds `4.0 × dt` to a phase. Each time the phase reaches one it advances the ripple one step and subtracts one. A step sets each cell to half of the sum of its four neighbours minus its value one step ago, wrapping at the edges. When enabled, a random impulse between -128 and 127 is added to one random cell. Heights are shifted up by 127, clamped to 0 to 255, and shifted back.

What these look like on screen is Unknown.

### Death, area effects and creation

- `death effect` takes two integers: whether the death is spectacular, and whether to display feedback. A spectacular death triggers the dramatic death with its knockdown on nearby creatures within 10 m.
- An area visual effect uses the effect's radius from the visual-effects table and notifies nearby party members and the player in range.
- A script can create a creature, an item, a waypoint, a placeable or a store. Only a creature honours "use appear animation". A created placeable takes its state from its template: an inventory selects the open state, and otherwise the animation state 0 to 5 picks the state, with larger values using the default.

### Head tracking and camera styles

- Locking head follow on a creature clears its look-at target so the gaze resets, and unlocking restores it. A tracking head needs its target within range, aims at the target's camera hook on a non-creature or at the target's own hook on a creature, and clamps yaw and pitch by the head-tracking table's limits. It blends head and neck at a 0.25 factor.
- An area's camera style picks a preset from the camera-style table: distance, height and a view angle (with a default). In free look the pitch moves at the table's tilt speed, clamped between the preset pitch minus the look-down limit and plus the look-up limit, and the camera tracks it with exponential smoothing.

## KotOR II

### Tutorial popups

A script asks for a popup by number, which is the row of `tutorial.2da` itself. The table holds one set of messages for the PC and one for the Xbox. A message can name a key by a placeholder in angle brackets, called after a row of `keymap.2da`. Some PC messages and conversation lines name Xbox buttons by placeholder, but the PC release offers none of those lines: each stands behind a condition script that asks whether the game runs on the Xbox. The scripts that open the popups with such a placeholder are named by nothing in the module files. Whether the PC release ever opens them is Unknown.

### Heat haze

Emitters with the blend mode `Punch-Through` and a dotted picture stand behind swoop bikes, over hot vents and in some Force powers. They are said not to be drawn at all: where their dots are, the picture behind them is bent, like hot air. With the option for frame buffer effects off there is neither haze nor dots. (Provisional, `behaviour description`, medium confidence.) KotOR I is said to have the same emitters and the same option (Provisional, `behaviour description`); what it shows with the option off is not checked.

### Grass

KotOR II areas have a third grass colour, emissive, which KotOR I lacks. In pictures of the original a tuft has the colour of its texture times this emissive colour, whatever the light on the floor under it, and shows no tint from the ambient and diffuse grass colours, although areas set them (Provisional, from five areas). Whether fog, the time of day or other lights change it was not checked.

### Everything else

Not checked, with one exception. The same property names exist as keys in KotOR II for lens flares, emitters and the procedural texture settings, and the interface-sound table has the same key. Whether they behave as in KotOR I is Unknown.

## Edge cases

- A bark whose speaker is the invalid object has no distance check.
- An environment-audio value of 24 or more behaves exactly like 0.
- A clamped ripple height never leaves 0 to 255.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| One bubble, timing, 6 m dismissal | Provisional | not checked | behaviour description |
| No rumble or shake on the PC release | Provisional | not checked | behaviour description |
| Tutorial pause and paging | Provisional | not checked | behaviour description |
| Tutorial popup numbers, message columns, key placeholders | Confirmed | Confirmed | content structure |
| One conversation reply holds an Xbox button placeholder | Confirmed | not checked | content structure |
| Conversation lines with an Xbox button placeholder are all behind an Xbox check | not checked | Confirmed | content structure |
| Popups with that placeholder: their scripts are named by nothing in the module files | not checked | Confirmed | content structure |
| Video effect clear and apply | Provisional | not checked | behaviour description |
| Interface sounds ignore bad indexes | Provisional | not checked | behaviour description |
| Reverb presets, fallback, one-second glide | Provisional | not checked | behaviour description |
| Force footstep columns never played; fall sounds by surface | Provisional | not checked | behaviour description |
| Day and night phase rule | Provisional | not checked | behaviour description |
| Grass and wind properties | Provisional | not checked | behaviour description |
| Grass has the colour of its texture times the area's emissive grass colour, unlit by the floor | No such property (Provisional) | Provisional | original saves (screenshots); content structure; behaviour description |
| `Punch-Through` emitters bend the picture behind them and are not drawn | Provisional (what shows with the option off: not checked) | Provisional | behaviour description |
| Flare and emitter property names | Provisional | Provisional (key names only) | behaviour description; content structure |
| Procedural texture rules | Provisional | Provisional (key names only) | behaviour description; content structure |
| Interface-sound table key exists | Provisional | Provisional (key only) | content structure |
| Appear animation creature-only; placeable state | Provisional | not checked | behaviour description |
| Head tracking and camera style rules | Provisional | not checked | behaviour description |

## In Cotoroid

Cotoroid's presentation state, barks, reverb, grass and head turning are in [specs/presentation.md](../../../specs/presentation.md) and [ADR-0029](../../adr/0029-presentation-state.md); the grass view is in [ADR-0039](../../adr/0039-area-lighting-view.md). For the Xbox button placeholder in conversations, see [ADR-0029](../../adr/0029-presentation-state.md) amendment 27.

## Open questions

- (KotOR II) Does the game use the area's ambient and diffuse grass colours anywhere, and do fog, the time of day or other lights change the colour of grass?
- (KotOR I) What do the scan-noise lines, saturation, `distort` and `arturo` look like pixel for pixel?
- (KotOR I) How are lens flares hidden behind scenery, and how many are drawn at once?
- (KotOR I) Do `Punch-Through` emitters bend the picture behind them as well, and what shows with frame buffer effects off?
- (KotOR I) How do the emitter properties `deadspace`, `blastRadius`, `blastLength` and `controlptsmoothing` move particles?
- (KotOR I) How fast does the module clock advance in play?
- (KotOR I) How many blades does the grass draw per square metre, and how does the wind sway them?
- (KotOR I) Which interface-sound row goes with each button on every screen?
- (KotOR I) What does the PC release show where a text holds a placeholder for an Xbox button?
- (KotOR II) Does the PC release ever open the popups with an Xbox button placeholder?
- (KotOR II) Does any of this behave as in KotOR I?
