<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Lighting: lights, ambient, brightness, texture combining and room loops

Area: presentation
Games: KotOR I partial (five Confirmed, the rest Provisional or Unknown), KotOR II partial (far lamps, the shadow flag and its limit, the lightmap product and the area sun's fields Confirmed; the area sun's sum, brightness, room loops, how a shadow light is chosen and changes, and fog Provisional; lamp maths Unknown)
Last reviewed: 2027-01-02

Rooms and creatures are lit by the lights placed in the area, by an area ambient colour and by what the surfaces glow themselves. The player's brightness setting works on the display, not on the lights. This page records how the original combines these. Culling by distance is in [../world-ai/modules-and-areas.md](../world-ai/modules-and-areas.md).

## Summary

- A light fades as `1 / (1 + 4.5 d² / r²)`: about 0.47 at half the radius and 0.18 at the radius, never zero. (KotOR I, Provisional)
- A light fades in over 0.3 s and out over 0.15 s. (KotOR I, Provisional)
- Many outdoor areas hold their sun as a far lamp that lights moving things only. (Both games, Confirmed)
- The brightness setting runs 0 to 100, starts at 57, and sets a display gamma between 2.0 and 0.23. It does not scale light intensity. (Both games, Provisional)
- Lights, base texture and lightmap are multiplied at 1×, with no doubling. Lighting maths is done on display-encoded values. (KotOR I, Provisional; KotOR II, Confirmed for base texture and lightmap)
- Some areas give a sun colour that is added to the lightmap. (KotOR II, Provisional)
- Every loaded room model queues its three loop animations in succession. (Both games, Provisional)

## KotOR I

### Choosing the lights

Each light has a position, radius, colour, intensity multiplier, an ambient-only flag, a dynamic-affect value (0, 1 or 2) and a priority. Candidate lights are sorted by, in order:

1. non-black before black;
2. priority, higher first;
3. the dynamic-affect value, 1 before 2 before 0;
4. normalised (squared) distance, nearer first;
5. a fixed identity tiebreak.

A light is a candidate only within its radius (normalised distance at most 1). The fixed-function path starts with a limit of three lights; whether anything raises that limit is Unknown. The lights that cast the main shadow and the lights that light moving creatures are chosen separately.

### Shadows of characters

A light carries a flag that says whether it casts shadows (Confirmed). The game's video quality table allows more than one shadow-casting light at once only at the best quality (Confirmed). On screen, with soft shadows off, each character on one street of Taris has one hard-edged shadow, and all the shadows fall the same way (Provisional). In the council chamber of the enclave on Dantooine the shadows are short, faint and close under the feet, and those of two characters fall to different sides (Provisional).

The rest of this section is Provisional (`behaviour description`, medium confidence), for both games:

- **One light at a time.** Only one light casts shadows at any moment, although the quality table has a setting for more. Among the flagged lights in reach, the lower priority number wins; then the light's `affectdynamic` value, in the order 1, 2, 0; then the nearer light. From where the distance is measured is Unknown.
- **Each character its own direction.** Under a lamp the shadows spread away from it, one direction for each character. Under a far light such as a sun they fall alike.
- **Changing lamps.** The old shadow fades out in 0.15 s, and only then the new one fades in over 0.3 s. A shadow never swings from one lamp to the next. Without a flagged light in reach there is none.
- **Darkness.** At most about half, straight below the lamp, and less the farther away, down to nothing at the edge of the light's reach, or at 50 m for a light that reaches farther. The brightness of the lamp does not matter. The reach is the light's shadow radius, else its ordinary radius, and at least 5 m.
- **What casts and what catches.** Objects beyond 35 m from the camera cast none. Shadows fall on everything solid: floors, walls, stairs, doors, objects and other characters.
- **Soft Shadows** blurs the shadows on the finished picture; without it their edges are hard.

### Fog

Fog is mixed into the finished picture as the colours are stored, not in linear light (Provisional, `behaviour description`, high confidence, both games).

### Attenuation and fading

Attenuation is constant 1, linear 0 and a quadratic term of 4.5 divided by the effective radius squared. The fixed-function path uses the radius, or 0.1 if that is larger; the programmable vertex path uses the radius as it is. The factor is about 0.4706 at half the radius and about 0.1818 at the radius.

A retained light's fade factor moves linearly in 0 to 1: up by `dt / 0.3` while the light is active, down by `2 dt / 0.3` while it is fading out. The light colour on a moving creature is scaled by the light's intensity multiplier. The programmable vertex path uses a multiplier of 1 on static geometry.

### Ambient and ambient-only lights

The area's dynamic ambient colour is the scene ambient, independent of any sun or moon term.

- On a moving creature, the base vertex term is the surface's self-illumination plus the scene ambient times the surface's ambient colour.
- Static room geometry keeps only self-illumination in that term. It does not sample the creature ambient from lightmaps.
- An ordinary light adds its diffuse colour times the larger of the surface-to-light cosine and 0, times attenuation.
- An ambient-only light adds its ambient colour times attenuation, with no diffuse part.
- In the fixed-function path an ordinary light's specular term reuses its diffuse colour; an ambient-only light has none. The programmable path has no per-light specular.

### Outdoor ground without lightmaps

Most outdoor ground carries a lightmap. The three Dune Sea areas on Tatooine have none on their open sand: lamps in the sky model light it. Two stand for the suns, one pale and one orange, hundreds of metres off with radii of 3,000 to 18,000 m, so distance hardly weakens them; a dim third lamp with a radius of 1,000 m lights from another side. They are marked as lighting the rooms as well as moving things (dynamic-affect value 1). The sand on screen is a strong, even orange (Provisional).

### The sun on characters outdoors

Many other outdoor areas hold their sun as a far lamp in the sky model with the dynamic-affect value 2: it lights moving things only, and the ground under it is lightmapped. Its radius is mostly 400 to 18,000 m, and by the attenuation above, a third or more of its light reaches the area in most of them. Some areas add an ambient-only far lamp. On screen a character on the Unknown World's south beach, seen from the sun's side, is a warm brown, and one in the Valley of the Dark Lords, seen from the side turned from the sun, is dim (Provisional).

### Brightness

The setting starts at 57. The display gamma exponent is `2.0 - brightness × 0.01 × (2.0 - 0.23)`, which gives 2.0 at 0, about 0.991 at 57 and 0.23 at 100. All three colour channels get the same curve. For each of 256 input steps `i` the 16-bit ramp value is `i` plus 256 times the whole part of `255 × (i / 255)^gamma`. This changes the display's gamma ramp; it does not change how bright the lights are. Whether a display driver accepts a ramp in windowed mode, and the exact pixel values on a live frame, are Unknown.

### Combining textures

Lit vertex colour, base texture and lightmap are multiplied at unit scale, with no 2× overbright anywhere. Lighting and shading run directly on display-encoded channels; the gamma ramp comes afterwards. Ordinary room lightmaps ship as raw 32-bit colour-and-alpha images that carry the lightmap flag, with compression and mip levels switched off.

Lit control panels in the early rooms get their glow from non-zero self-illumination on the surface, with no lightmap and no additive texture flag.

### Full-screen effects

With post-process effects on, there are two separate passes:

- A bloom: the scene is shrunk to 128 by 128, blurred and laid over the frame at a blend weight of 0.98.
- A desaturation: each pixel's luminance, `0.3086 R + 0.6094 G + 0.0820 B`, is blended toward grey by the current desaturation weight.

### Room loops

When a room is created with a resolved model, the loader queues the animations `animloop1`, `animloop2` and `animloop3` in succession, each at normal speed from its start, and no area or module setting can turn this off. Each frame's attachment of lights and animations to rooms skips rooms farther than 35 length units from the camera and checks each object's bounds against each light's radius.

## KotOR II

- Brightness: same as KotOR I (Provisional): a default of 57, gamma bounds 0.23 and 2.0, and a slider that spans the range.
- Room loops: same as KotOR I (Provisional): the three loops are queued in succession at rate 1 and offset 0.
- Many outdoor areas hold their sun as a far lamp for moving things only, with radii of mostly 500 to 10,000 m. The look on screen is not checked.
- Lights carry the shadow flag, and the video quality table allows more than one shadow-casting light at once only at the best quality (Confirmed). The look of shadows on screen is not checked. How the light is chosen and what a shadow does when it changes: as under KotOR I, and a lamp must also hang more than 1.75 m above a reference height of the scene to cast any (Provisional, `behaviour description`).
- **Base texture and lightmap** are multiplied as they are stored, on display-encoded values. Pictures of the original fit this product with no further curve, in dark rooms too; a product of linear light is about half as bright in the shadows.
- **The area sun.** An area file has a sun ambient colour and a sun diffuse colour. Fourteen areas set one of them, most of them outdoors. In pictures of the original the lightmapped surfaces there are brighter than their lightmap: the ambient colour is on every surface and the diffuse colour on those that face one side (Provisional). A sum of lightmap, sun ambient, and sun diffuse by the cosine to the sun, held to 1 before the texture multiplies it, fits these pictures. The file gives no direction for the sun; which one the game uses, and whether this sun lights characters, is Unknown.
- The texture description files accept the mipmap and gamma keys, and the light description files accept the ambient-only, dynamic-affect and priority keys.
- Unknown for KotOR II: the attenuation wiring, the fade step rates, the tiebreak order of candidate lights, the ambient-only and specular terms, and the post-process luminance weights.

## Edge cases

- A light with a radius under 0.1 is attenuated as if its radius were 0.1 in the fixed-function path.
- A black light never outranks a non-black one, whatever its priority.
- Brightness 57 gives a gamma close to 1, so the ramp is almost the identity there.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Attenuation formula and fade rates | Provisional | Unknown | behaviour description |
| Light choice order and limit of three | Provisional | not checked | behaviour description |
| A light's flag says whether it casts shadows | Confirmed | Confirmed | content structure |
| The quality table allows more than one shadow-casting light only at the best quality | Confirmed | Confirmed | content structure |
| One hard shadow, all the same way, on a street; short, faint and to different sides in an interior | Provisional | not checked | original play |
| One shadow light at a time, one direction a character, the fades, the darkness, what catches a shadow | Provisional | Provisional | behaviour description |
| Fog mixed into display-encoded colours | Provisional | Provisional | behaviour description |
| Ambient, ambient-only and specular terms | Provisional | Unknown (ambient-only, specular); not checked (ordinary ambient) | behaviour description |
| Dune Sea sand has no lightmap and is lit by far lamps | Confirmed | not checked | content structure |
| Dune Sea sand looks a strong, even orange | Provisional | not checked | original play |
| Many outdoor areas hold a far lamp for moving things only | Confirmed | Confirmed | content structure |
| Two areas: a character is warm on the side of the sun, dim on the side away from it | Provisional | not checked | original play |
| Brightness maps to a display gamma ramp | Provisional | Provisional | behaviour description |
| 1× combining, no overbright; lightmap format | Provisional | not checked | behaviour description |
| Base texture times lightmap on display-encoded values | Provisional | Confirmed | behaviour description (KotOR I); original saves (KotOR II: brightness of the screenshots of many areas against the product) |
| Area files carry sun ambient and sun diffuse colours that some areas set | Confirmed (no playable area sets them) | Confirmed | content structure |
| The area sun adds to the lightmap, held to 1 | not checked | Provisional | original saves (brightness of floors, walls and ceilings in the screenshots) |
| Bloom and desaturation passes | Provisional | Unknown | behaviour description |
| Room loops queued in succession, 35-unit cull | Provisional | Provisional (loops; cull not checked) | behaviour description |

## In Cotoroid

Cotoroid renders lighting with Godot's own modern pipeline and keeps the fade rates, the attenuation shape and the brightness curve as fitted values. Characters outdoors, and ground without lightmaps, are lit by the area's far lamps. That ground, unlike the original, also takes the area's ambient, so that no side is black. One light casts the shadows of all characters: the area's sun, or indoors a light overhead, tilted slightly by the nearby lamps: [ADR-0039](../../adr/0039-area-lighting-view.md), [specs/presentation.md](../../../specs/presentation.md).

## Open questions

- (KotOR II) From which direction does an area file's sun shine, and does it light characters?
- (KotOR I) Would an area file's sun colour have an effect if an area set one?
- (KotOR I) Which display drivers accept the gamma ramp in a window, and what are the exact start-room pixel values?
- (KotOR I) Does anything raise the limit of three lights?
- (KotOR I, KotOR II) From where is the distance to a shadow light measured, how long may a shadow get, and does a cut in a scene skip the fade?
- (KotOR II) Which attenuation, fade rates, light tiebreaks, ambient-only and specular terms and post-process weights does it use?
