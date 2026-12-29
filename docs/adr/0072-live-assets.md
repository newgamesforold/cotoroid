<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0072: Models and textures from the game's own files

- **Title:** A frontend can do without the asset cache: models and textures are made from the game's own files when they are needed. Only large textures without blocks are encoded once and kept. The Siloxide frontend works this way.
- **Status:** Accepted (2026-12-29).
- **Date:** 2026-12-29
- **Protocol:** Unchanged.
- **Save schema:** Unchanged.
- **Amends:** ADR-0004 (which frontend needs the asset cache; what the texture store is kept for), ADR-0070 decision 2 (the Siloxide frontend read the same asset cache).

## Context

The asset cache (ADR-0004) exists because Godot loads files. It has every model as `.glb` and every texture as `.dds`, about 10 GB with a large set of mods, and has to be built before the first game and after each change of mods.

Siloxide takes a model or a texture as bytes in memory. The conversion could then happen at the moment of loading, if it is quick enough. Three things were measured:

- **Textures with blocks.** Nearly all of the games' own textures are DXT1 or DXT5. They are only turned over, which takes a fraction of a millisecond.
- **Textures without blocks.** A graphics card takes them as they are, at four times the memory of BC7, or eight times that of DXT1. Encoding one of 2048 pixels while an area loads takes too long on a slow computer.
- **Models.** A character took half a second to convert, because it carries the clips of all its supermodels. Nearly all of that went into writing tens of thousands of small JSON objects one map at a time.

## Decision

### 1. Live assets

- `cotoroid_assets::live::LiveAssets` makes the assets of one profile. It is opened with the profile's resource stack without a module, as a cache is built.
- An asset is still known by a path, `<cache_root>/<profile>/live/<fingerprint>/models/<stem>.glb` and so on, with the names of ADR-0004. No such file exists: `LiveAssets::read` has its bytes. The code that draws is the same with a cache and without one.
- The fingerprint is that of ADR-0004, so changed content has other paths, and nothing old can be shown.
- A model's `.glb`, and the clips of a staged scene (ADR-0033), are byte for byte those of the cache.
- A name that the content lacks, or a head that a scene does not move, is `NotFound`.

### 2. Textures

- DXT1 and DXT5 are used with the blocks they have. That includes DXT1 with see-through texels, which the cache encodes as BC7 for Godot: Siloxide reads them as they are.
- A texture without blocks stays uncompressed if its longer side is below **1024** pixels (`live::RAW_BELOW`). With a large set of mods that costs at most about 19 MB of video memory for the rooms of an area, about 4 MB with the games' own. With 2048 as the limit it would be 187 MB.
- A larger one is encoded to BC7, once, and kept in the texture store of ADR-0004 section 21 on. That is 3 textures of KotOR I with K1CP, and a few hundred with a large set of mods.

### 3. Preparing

- `LiveAssets::prepare` goes through all textures, encodes the large ones that the store lacks, and writes `encoded.json` into the profile's `live/<fingerprint>` folder: which entry of the store each of them is. While playing, neither the source nor its hash is needed.
- An entry of either preset is taken, whichever processor made it, so what a build for Godot has encoded is not encoded again.
- Fewer than 16 textures are encoded on the processor at once. For more, the graphics card is compared with it first (ADR-0004 section 39).
- It runs when mods are applied and in the first-run setup. A texture that was not prepared is encoded on the processor when it is first needed, and added to the list. So a game can always be played, and a changed install needs no rebuild.
- Afterwards, the lists of other content of the same profile are removed, and the stores are pruned. `store::prune` counts a list as an index: it keeps what the lists name, and removes nothing if one cannot be read. Caches of the Godot frontend are left alone.

### 4. Which frontend

- `cotoroid_frontend::game_files` has the choice, for a whole program. The Godot frontend makes none and has its cache as before.
- The Siloxide frontend chooses live assets. `--asset-cache` makes it read a cache, to compare the two.
- Its setup has no page about disk space and no long step: it prepares the game by itself and goes on.
- Icons and sounds are converted when they are first asked for and kept as files, as before.

### 5. The converter

- Accessors, views, samplers and channels of a `.glb` are typed records, not maps, and equal accessors are found by a hash. The bytes are the same, so `CONVERTER_VERSION` stays. A build for Godot is quicker by the same amount.

## Consequences

- The Siloxide frontend needs no build before the first game, and little more disk than its sounds and the large textures of mods.
- Loading costs more work of the processor than reading a cache. The figures are below.
- While both frontends exist, a change to the converter is seen in Godot after a rebuild and in Siloxide at once.
- When the Godot frontend is removed, what is left of ADR-0004 is the format of models and textures, the texture store and the fingerprint.

## Measured

One area of KotOR I (`unk_m41aa`), on a computer with 16 threads and little else to do, files already in memory, the middle one of three runs. The pictures are the same.

| | cache | live | work of all threads |
|---|---|---|---|
| with K1CP, discrete card | 0.83 s | 0.86 s | 1.7 -> 1.9 s |
| with K1CP, integrated card | 0.83 s | 0.85 s | 1.6 -> 1.6 s |
| with a large set of mods, discrete card | 1.07 s | 1.23 s | 3.0 -> 5.4 s |
| with a large set of mods, integrated card | 1.00 s | 1.19 s | 2.4 -> 4.7 s |

Five more areas, two of them of KotOR II, once each on the discrete card, had the same pictures too and took 0.08 to 0.51 s longer than with the cache. The most was in `danm13`, with many different characters: 0.96 s -> 1.48 s, and 3.1 -> 6.3 s of work.

Preparing took 0.6 s with K1CP, whose three textures were in the store, and 21 s with the mods, all 327 encoded anew. A slow computer has not been measured: with fewer threads the second half of the table will be further apart.

## Alternatives considered

- **Encode nothing, and use every texture as it is.** One area with a large set of mods would need gigabytes of video memory.
- **Encode while loading.** An area took 3.4 s in place of 0.8 s on a fast graphics card, and 6.5 s in place of 1.0 s on an integrated one.
- **Give the engine models directly, without a `.glb` in between.** It would save writing and reading it again, but there would be two converters to keep alike as long as Godot is packaged.
