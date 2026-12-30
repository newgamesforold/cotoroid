<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Lip tracks from a voice and its words

The prototype of [ADR-0071](../../docs/adr/0071-generated-lip-tracks.md), and the tools that trained its model and measured it. The game has its own version in Rust, `cotoroid_frontend::speech`; `acoustic.py`, `lexicon.py`, `movement.py` and `make_movement.py` are where it came from. [FINDINGS.md](FINDINGS.md) has what was measured, what is next, and how to go on from another PC.

| File | What it does |
|---|---|
| `lexicon.py` | A subtitle to words, a word to sounds |
| `acoustic.py` | What each sound is like, and where the sounds of a line are |
| `track.py` | Sounds and their times to lip keys |
| `gamevoice.py` | Reads voices, subtitles and LIPs of an install; writes nothing |
| `train.py` | Learns the sounds from the voices of installed games |
| `ship_model.py` | Writes a trained model as Cotoroid reads it |
| `texts.py` | Voices and subtitles for `lipdemo check` |
| `from_lip.py` | Our movement by the games' own LIP files, and how much of the gain is the files and how much the movement |
| `measure.py` | Measures a game's own LIPs: what shapes mean, how early keys are, what silences show |
| `make_tracks.py` | Makes tracks for some voices; `--calm` for the version in between |
| `timing.py` | Measures how long before the voice the mouth moves, from lip closures heard in the sound |
| `mouth.py` | Measures the 16 mouth poses of a head, and makes 16 of our own |
| `movement.py` | Sounds and their times to curves for the jaw, the lips and the tongue, each by itself |
| `make_movement.py` | Those curves on the bones of a head, for some voices |
| `demo/` | One speaker three times with one voice: today's lip sync, the setting Enhanced, and separate parts; and a blind test of two at a time, on the Siloxide engine |
| `test_lip_tracks.py` | Tests on synthetic data; needs no game |

## Running it

It needs [`uv`](https://docs.astral.sh/uv/), an installed game and CMUdict, which is not in the repository: the file `cmudict.dict` of <https://github.com/cmusphinx/cmudict>, tried at commit `74790861f652b15e4ac49015a90074ad62a27690`. Decoding a voice uses the MP3 codec of Windows. The names that CMUdict lacks are in `crates/cotoroid-frontend/data/names.txt`.

```
uv run tooling/lip-tracks/test_lip_tracks.py
uv run tooling/lip-tracks/train.py --game <KotOR I> --game <KotOR II> --cmudict <cmudict.dict> --work <folder>
uv run tooling/lip-tracks/measure.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz
uv run tooling/lip-tracks/make_tracks.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz --voices <start of the names> [--calm] --work <folder>
uv run tooling/lip-tracks/make_movement.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz --head <head.glb> --voices <start of the names> --work <folder>
uv run tooling/lip-tracks/timing.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz --head <head.glb>
uv run tooling/lip-tracks/mouth.py --head k1=<p_carthh.glb> --head k2=<p_attonh.glb> --work <folder>
```

A head is a converted model of the asset cache: `<cache>/<profile>/assets/<LATEST>/models/<head>.glb`.

## The file that ships

```
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- bake crates/cotoroid-frontend/data [config ...] [--sounds <folder>]
```

It writes `mouths.bin` into the folder, the mouths of all voices of both games (ADR-0071 amendment 2), in two to three minutes. Both games have to be installed, with and without their patches. A game with mods counts too if its config has applied some (`cotoroid-cli mods apply`): give more than one config for mods, or options of a mod, that exclude each other. `--sounds` takes a folder of unpacked mods: a sound in it that has the name of a known line is added. The file is compiled into the program.

Make it again when the curves change: the model, the dictionary, or the code of `cotoroid_frontend::speech`. Raise `METHOD` in `speech/mouths.rs` then, so that an old file is not used. Each version stays in the history of the repository with its whole size, so do not commit one that changes nothing.

## The demo

It needs a `tracks.tsv` and a `movement.tsv` for each game: Carth's voices for `k1` and Atton's for `k2`.

```
uv run tooling/lip-tracks/make_tracks.py --game <KotOR I> ... --calm --voices nm02aacart --work <folder>/k1
uv run tooling/lip-tracks/make_tracks.py --game <KotOR II> ... --calm --voices 101101atton --work <folder>/k2
uv run tooling/lip-tracks/make_movement.py --game <KotOR I> ... --head <p_carthh.glb> --voices nm02aacart --work <folder>/k1
uv run tooling/lip-tracks/make_movement.py --game <KotOR II> ... --head <p_attonh.glb> --voices 101101atton --work <folder>/k2
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- k1 <folder> [config]
```

From the left: as Cotoroid plays it now, the setting Enhanced, and separate parts (`movement.py`). For the last one, 1 to 4 leave out one of its four ideas, Up and Down make every movement larger or smaller, and Left and Right move it earlier or later, from 50 ms before the voice. T gives the middle face our track. `LIPDEMO_PICTURES=<folder>` takes pictures of the first line without a window; they show game content.

### The game's own version

```
uv run tooling/lip-tracks/texts.py --game <KotOR I> --voices nm02aacart --work <folder>/k1
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- check k1 <folder> [config]
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- faces k1 <folder> <config> p_carthh,p_bastilah,n_duros
```

`check` measures every head and some hundred voices, and compares the bones with those of `make_movement.py`. It also compares `mouths.bin` with what is made on the spot. `faces` shows the named heads saying Carth's or Atton's lines; N is the next one.

### The games' files with our movement

```
uv run tooling/lip-tracks/from_lip.py --game <install> ... --head <head.glb> --voices nm02aacart --work <folder>/k1
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- lips k1 <folder> [config]
```

`from_lip.py` prints the comparison of ADR-0071 amendment 2, and `lips` shows it: from the left the game's track with the heads' poses, the same track with separate parts, and ours.

### The blind tests

```
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- blind-lead <folder> [config]
cargo run --release --manifest-path tooling/lip-tracks/demo/Cargo.toml -- blind <folder> [config]
```

`blind-lead` looks for how early the mouth should move, from 300 ms before the voice to 100 ms after it; the games' tracks shut it 130 ms before (`timing.py`). It starts with two leads 240 ms apart and brings them closer, down to 60 ms, as the answers agree (`demo/src/lead.rs`). It ends after 16 to 40 answers. If the lead found is 30 ms or more from the games', ten more questions compare the two. All have the game's track and the keyed poses. `blind` compares poses and tracks. Do the lead first: a wrong lead spoils every way of the other test alike. Use speakers or headphones with a wire, since a wireless delay may go unseen.

Both need the `tracks.tsv` of both games. Carth and Atton take turns, twelve lines each. Two faces say a line together, again and again until the viewer picks the left one (1), the right one (2) or neither (3); an answer counts once the line was heard to its end. The 48 questions of `blind` ask each pair of four ways four times of each man, in an order and on sides that chance decides. The answers are added to `blind-lead.tsv` or `blind.tsv` in the work folder (speaker, line, left, right, picked) as they are given, so stopping early loses none, and the totals are shown at the end.

The first starts after a change of the engine or the converter may show no faces for some seconds.

The trained model, the lines it was trained on, the tracks and the poses are made from game content. They go to `--work`, which must be outside the repository, and are never committed (AGENTS.md rule 1). The model is the exception: `ship_model.py` puts it into `cotoroid-frontend` (ADR-0071).
