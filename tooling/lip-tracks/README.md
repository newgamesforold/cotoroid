<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Lip tracks from a voice and its words

A prototype for [ADR-0071](../../docs/adr/0071-generated-lip-tracks.md). It finds when each sound of a voiced line is said and turns that into (time, shape) keys, the content of a LIP file. Nothing here is part of the game.

| File | What it does |
|---|---|
| `lexicon.py` | A subtitle to words, a word to sounds |
| `names.txt` | How names and words that CMUdict lacks are said, written for Cotoroid |
| `acoustic.py` | What each sound is like, and where the sounds of a line are |
| `track.py` | Sounds and their times to lip keys |
| `gamevoice.py` | Reads voices, subtitles and LIPs of an install; writes nothing |
| `train.py` | Learns the sounds from the voices of installed games |
| `measure.py` | Measures a game's own LIPs: what shapes mean, how early keys are, what silences show |
| `make_tracks.py` | Makes tracks for some voices |
| `test_lip_tracks.py` | Tests on synthetic data; needs no game |

## Running it

It needs [`uv`](https://docs.astral.sh/uv/), an installed game and CMUdict, which is not in the repository: the file `cmudict.dict` of <https://github.com/cmusphinx/cmudict>, tried at commit `74790861f652b15e4ac49015a90074ad62a27690`. Decoding a voice uses the MP3 codec of Windows.

```
uv run tooling/lip-tracks/test_lip_tracks.py
uv run tooling/lip-tracks/train.py --game <KotOR I> --game <KotOR II> --cmudict <cmudict.dict> --work <folder>
uv run tooling/lip-tracks/measure.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz
uv run tooling/lip-tracks/make_tracks.py --game <install> --cmudict <cmudict.dict> --model <folder>/model.npz --voices <start of the names> --work <folder>
```

The trained model, the lines it was trained on and the tracks are made from game content. They go to `--work`, which must be outside the repository, and are never committed (AGENTS.md rule 1). ADR-0071 leaves open whether the model may be.
