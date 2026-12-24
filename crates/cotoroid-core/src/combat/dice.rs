// SPDX-License-Identifier: GPL-3.0-or-later

//! The world's dice streams (ADR-0051, on ADR-0022 decision 4).
//!
//! A die is the same die it always was: ChaCha8 under the world's seed,
//! through the rules crate's [`SeededDice`] (uniform by rejection sampling).
//! What ADR-0051 changes is **which stream of the generator** it comes from.
//! There is no one combat stream any more: a draw belongs to a *scope* named
//! by what it is about ([`stream_key`]: the attacker and the target of an
//! attack, the creature and its opponent of a saving throw), and the position
//! inside a scope is that scope's own count. Nothing in a key is a tick or a
//! handle, so a die drawn elsewhere, or the same fight some ticks later, gives
//! the same faces.
//!
//! Tests may queue forced faces ([`CombatDice::force`]); they are used before
//! any stream, one per die, clamped to the die. Content never reaches that
//! hook.

use std::collections::{BTreeMap, VecDeque};

use cotoroid_rules::{Dice, SeededDice};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

/// The stream of the world's generator the combat dice start on: the one a
/// draw uses when no scope was opened, which content never does (the draw
/// sites all open one; tests of the resolution do not).
pub const COMBAT_STREAM: u64 = 2;

/// What a scope is for (ADR-0051 decision 2). The values are part of every
/// key: never renumber one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum StreamDomain {
    /// The rounds of one attacker against one target.
    AttackRounds = 1,
    /// One event of a scope: an attack of a round, a saving throw, an attempt.
    Event = 2,
    /// The clips and shots of one attacker against one target.
    Variant = 3,
    /// Saving throws of one creature against one opponent.
    Save = 4,
    /// Force resistance of one target against one source.
    ForceResist = 5,
    /// The chance of an on-hit property, per attacker and target.
    OnHit = 6,
    /// Security attempts of one actor on one object.
    Security = 7,
    /// Computer Use attempts of one actor on one object.
    Computer = 8,
    /// Trap rolls of one trap, one party member and one purpose.
    Trap = 9,
    /// Initiative of one fighter against one opponent.
    Initiative = 10,
    /// `Random`, `dN` and talent draws of one script on one object.
    Script = 11,
    /// `ActionRandomWalk` of one walker.
    Walk = 12,
    /// An object's identity: a GIT placement.
    PlacedIdentity = 16,
    /// An object's identity: made at run time.
    CreatedIdentity = 17,
    /// An object's identity: a party table slot.
    SlotIdentity = 18,
    /// An object's identity: a kit's template, not yet in a slot.
    KitIdentity = 19,
    /// An object's identity: the player.
    PlayerIdentity = 20,
    /// An object with no stable identity (a handle: synthetic worlds, body
    /// bags).
    HandleIdentity = 21,
    /// The script object that is no entity: the module.
    ModuleObject = 22,
    /// The script object that is no entity: the area.
    AreaObject = 23,
    /// What an encounter chooses when a group appears (ADR-0053).
    Encounter = 24,
}

/// The one finaliser of the keys: `SplitMix64`'s (a bijection of `u64`).
const fn finalise(mut h: u64) -> u64 {
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

/// A stable number for a text: 64-bit FNV-1a of its lowercase bytes, the same
/// on every platform and run. Resrefs and tags go through this.
#[must_use]
pub fn text_id(text: &str) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b.to_ascii_lowercase());
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The stream number of `domain` and `parts`. The order of the parts counts,
/// and so does their number. The top bit is always set, so a key is never one
/// of the world's fixed streams (0 to 12).
#[must_use]
pub fn stream_key(domain: StreamDomain, parts: &[u64]) -> u64 {
    const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h = finalise((domain as u64).wrapping_add(GOLDEN));
    for p in parts {
        h = finalise(h.wrapping_add(GOLDEN) ^ finalise(p.wrapping_add(GOLDEN)));
    }
    finalise(h.wrapping_add(parts.len() as u64)) | (1 << 63)
}

/// The stream of event `ordinal` of `scope`.
#[must_use]
pub fn event_stream(scope: u64, ordinal: u64) -> u64 {
    stream_key(StreamDomain::Event, &[scope, ordinal])
}

/// `rng` moved to stream `to`, where that stream was left. The position of the
/// stream it was on goes into `positions`, so a stream's place survives any
/// number of moves.
pub(crate) fn switch_stream(
    rng: &ChaCha8Rng,
    positions: &mut BTreeMap<u64, u128>,
    to: u64,
) -> ChaCha8Rng {
    let here = rng.get_word_pos();
    if here > 0 {
        positions.insert(rng.get_stream(), here);
    }
    let mut next = ChaCha8Rng::from_seed(rng.get_seed());
    next.set_stream(to);
    next.set_word_pos(positions.remove(&to).unwrap_or(0));
    next
}

/// `rng` under the key of `seed` (as `seed_from_u64` expands it), on the same
/// stream at the same word position: the draws made so far stay made, the
/// ones to come are another seed's (`World::reseed_dice`).
#[must_use]
pub fn rekey(rng: &ChaCha8Rng, seed: u64) -> ChaCha8Rng {
    let mut next = ChaCha8Rng::seed_from_u64(seed);
    next.set_stream(rng.get_stream());
    next.set_word_pos(rng.get_word_pos());
    next
}

/// The combat dice of a world: every die of an attack, a saving throw, a
/// Force resistance, an on-hit chance, a Security or Computer Use attempt.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CombatDice {
    #[serde(with = "crate::world_save::dice_serde")]
    dice: SeededDice,
    forced: VecDeque<u32>,
    draws: u64,
    /// How many times each scope was opened (ADR-0051 decision 4).
    ordinals: BTreeMap<u64, u64>,
}

impl CombatDice {
    /// The dice of a world seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            dice: SeededDice::from_seed_stream(seed, COMBAT_STREAM),
            forced: VecDeque::new(),
            draws: 0,
            ordinals: BTreeMap::new(),
        }
    }

    /// Moves the dice to the key of `seed`, keeping every scope's place.
    pub fn reseed(&mut self, seed: u64) {
        self.dice = SeededDice::from_generator(rekey(self.dice.generator(), seed));
    }

    /// The next count of `scope`, moving it on.
    pub fn next_ordinal(&mut self, scope: u64) -> u64 {
        let slot = self.ordinals.entry(scope).or_insert(0);
        let ordinal = *slot;
        *slot = slot.saturating_add(1);
        ordinal
    }

    /// The count of `scope`, not moving it.
    #[must_use]
    pub fn ordinal(&self, scope: u64) -> u64 {
        self.ordinals.get(&scope).copied().unwrap_or(0)
    }

    /// Points the dice at the start of stream `stream`: what is drawn next
    /// comes from there.
    pub fn open_stream(&mut self, stream: u64) {
        let mut rng = ChaCha8Rng::from_seed(self.seed());
        rng.set_stream(stream);
        self.dice = SeededDice::from_generator(rng);
    }

    /// Opens the next event of `scope`: a stream of its own, so however many
    /// dice this event draws, the next event of the scope is untouched.
    pub fn open_next(&mut self, scope: u64) {
        let ordinal = self.next_ordinal(scope);
        self.open_stream(event_stream(scope, ordinal));
    }

    /// One die of `sides` faces (`1..=sides`; a die with no face gives 1).
    pub fn roll(&mut self, sides: u32) -> u32 {
        self.draws = self.draws.saturating_add(1);
        let sides = sides.max(1);
        if let Some(v) = self.forced.pop_front() {
            return v.clamp(1, sides);
        }
        self.dice.roll_die(sides).unwrap_or(1)
    }

    /// Queues faces to be used before the stream (tests only).
    pub fn force(&mut self, faces: impl IntoIterator<Item = u32>) {
        self.forced.extend(faces);
    }

    /// Dice drawn so far (forced ones included).
    #[must_use]
    pub const fn draws(&self) -> u64 {
        self.draws
    }

    /// A number that moves with every event and every draw (tests): the open
    /// stream's word position and the sum of the scopes' counts.
    #[must_use]
    pub fn word_position(&self) -> u128 {
        self.ordinals
            .values()
            .fold(self.dice.word_position(), |s, v| {
                s.saturating_add(u128::from(*v))
            })
    }

    /// Scopes the dice have counts for (tools: how much a save carries).
    #[must_use]
    pub fn scopes(&self) -> usize {
        self.ordinals.len()
    }

    /// The generator's seed (the world's seed expanded): the pure draws of
    /// initiative, traps, Pazaak and the minigames are keyed by it.
    #[must_use]
    pub fn seed(&self) -> [u8; 32] {
        self.dice.generator().get_seed()
    }
}

/// The stream of the world's generator the attack-variant draws start on
/// (ADR-0022 amendment 4); a round's draws come from the scope of its
/// attacker and target (ADR-0051). A variant decides when a hit lands, so
/// this stream can move everything after it through timing.
pub const VARIANT_STREAM: u64 = 3;

/// The attack-variant streams of a world: a presentation choice that the
/// simulation owns, because the clip decides when the hit lands (ADR-0022
/// amendment 4). Saved as the open stream's position and the others'.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VariantStream {
    #[serde(with = "crate::world_save::dice_serde")]
    dice: SeededDice,
    draws: u64,
    /// Where each stream that is not open was left.
    positions: BTreeMap<u64, u128>,
}

impl VariantStream {
    /// The stream of a world seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            dice: SeededDice::from_seed_stream(seed, VARIANT_STREAM),
            draws: 0,
            positions: BTreeMap::new(),
        }
    }

    /// Moves the stream to the key of `seed`, keeping every scope's place.
    pub fn reseed(&mut self, seed: u64) {
        self.dice = SeededDice::from_generator(rekey(self.dice.generator(), seed));
    }

    /// Moves to the stream of `scope`, where it was left. Nothing is drawn.
    pub fn select(&mut self, scope: u64) {
        if self.dice.generator().get_stream() != scope {
            let rng = switch_stream(self.dice.generator(), &mut self.positions, scope);
            self.dice = SeededDice::from_generator(rng);
        }
    }

    /// An index in `0..n` (0 for `n` of 0 or 1, which draws nothing).
    pub fn pick(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        self.draws = self.draws.saturating_add(1);
        let sides = u32::try_from(n).unwrap_or(u32::MAX);
        let face = self.dice.roll_die(sides).unwrap_or(1);
        usize::try_from(face.saturating_sub(1)).unwrap_or(0)
    }

    /// Draws made so far.
    #[must_use]
    pub const fn draws(&self) -> u64 {
        self.draws
    }

    /// The sum of every stream's word position.
    #[must_use]
    pub fn word_position(&self) -> u128 {
        self.positions
            .values()
            .fold(self.dice.word_position(), |s, v| s.saturating_add(*v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_rolls_and_forced_faces_come_first() {
        let rolls = |d: &mut CombatDice| -> Vec<u32> { (0..16).map(|_| d.roll(20)).collect() };
        let a = rolls(&mut CombatDice::new(5));
        assert_eq!(a, rolls(&mut CombatDice::new(5)));
        assert_ne!(a, rolls(&mut CombatDice::new(6)));
        assert!(a.iter().all(|v| (1..=20).contains(v)));
        let mut f = CombatDice::new(5);
        f.force([20, 0, 99]);
        assert_eq!((f.roll(20), f.roll(20), f.roll(4)), (20, 1, 4));
        // After the forced faces the stream starts where it would have.
        assert_eq!(f.roll(20), a[0]);
        assert_eq!(f.draws(), 4);
        assert_eq!(CombatDice::new(1).roll(0), 1);
    }

    #[test]
    fn the_variant_stream_is_its_own_stream_and_resumes_from_its_position() {
        let picks = |s: &mut VariantStream, n: usize| -> Vec<usize> {
            (0..32).map(|_| s.pick(n)).collect()
        };
        let a = picks(&mut VariantStream::new(5), 4);
        assert_eq!(a, picks(&mut VariantStream::new(5), 4));
        assert_ne!(a, picks(&mut VariantStream::new(6), 4));
        assert!(a.iter().all(|v| *v < 4));
        assert!(a.iter().any(|v| *v != a[0]), "the picks vary");
        // It is not the combat stream: the same seed gives other faces.
        let mut dice = CombatDice::new(5);
        let combat: Vec<usize> = (0..32).map(|_| dice.roll(4) as usize - 1).collect();
        assert_ne!(a, combat);
        // One or no choice draws nothing.
        let mut s = VariantStream::new(5);
        assert_eq!(
            (s.pick(0), s.pick(1), s.draws(), s.word_position()),
            (0, 0, 0, 0)
        );
        // Resuming from the saved position continues the sequence.
        let mut live = VariantStream::new(9);
        let _ = picks(&mut live, 5);
        let position = crate::world_save::rng_serde::RngPosition::of(live.dice.generator());
        let mut resumed = VariantStream {
            dice: SeededDice::from_generator(position.generator()),
            draws: live.draws(),
            positions: live.positions.clone(),
        };
        assert_eq!(picks(&mut live, 5), picks(&mut resumed, 5));
    }

    /// These numbers are in every save and every roll of a run: a change here
    /// is a change of ADR-0051, not a refactoring.
    #[test]
    fn the_keys_are_pinned() {
        assert_eq!(text_id(""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(text_id("AbC"), text_id("abc"));
        assert_eq!(
            stream_key(StreamDomain::AttackRounds, &[1, 2]),
            KEY_ATTACK_ROUNDS_1_2
        );
        assert_eq!(stream_key(StreamDomain::PlayerIdentity, &[]), KEY_PLAYER);
    }

    const KEY_ATTACK_ROUNDS_1_2: u64 = 11_519_917_423_260_873_409;
    const KEY_PLAYER: u64 = 11_641_467_022_223_119_869;

    #[test]
    fn a_key_depends_on_its_domain_its_parts_their_order_and_their_number() {
        let k = stream_key;
        assert_ne!(
            k(StreamDomain::Save, &[1, 2]),
            k(StreamDomain::OnHit, &[1, 2])
        );
        assert_ne!(
            k(StreamDomain::Save, &[1, 2]),
            k(StreamDomain::Save, &[2, 1])
        );
        assert_ne!(k(StreamDomain::Save, &[1]), k(StreamDomain::Save, &[1, 0]));
        assert_ne!(k(StreamDomain::Save, &[0]), k(StreamDomain::Save, &[0, 0]));
        // Never one of the fixed streams.
        for i in 0..1000 {
            assert!(k(StreamDomain::Event, &[i]) > 1 << 62);
        }
    }

    #[test]
    fn an_event_draws_from_its_own_stream_whatever_the_one_before_drew() {
        let scope = stream_key(StreamDomain::Save, &[7, 8]);
        let second = |extra: usize| {
            let mut d = CombatDice::new(5);
            d.open_next(scope);
            for _ in 0..extra {
                d.roll(20);
            }
            d.open_next(scope);
            d.roll(20)
        };
        let want = second(0);
        for extra in 1..16 {
            assert_eq!(second(extra), want, "{extra} more dice in the event before");
        }
    }

    #[test]
    fn a_scope_is_untouched_by_every_other_scope() {
        let (a, b) = (
            stream_key(StreamDomain::Save, &[1, 2]),
            stream_key(StreamDomain::Save, &[1, 3]),
        );
        let faces = |others: u32| -> Vec<u32> {
            let mut d = CombatDice::new(9);
            (0..12)
                .map(|_| {
                    for _ in 0..others {
                        d.open_next(b);
                        d.roll(100);
                    }
                    d.open_next(a);
                    d.roll(20)
                })
                .collect()
        };
        assert_eq!(faces(0), faces(1));
        assert_eq!(faces(0), faces(7));
    }

    #[test]
    fn the_variant_streams_keep_their_places_across_moves() {
        let (a, b) = (
            stream_key(StreamDomain::Variant, &[1, 2]),
            stream_key(StreamDomain::Variant, &[3, 4]),
        );
        let mut alone = VariantStream::new(4);
        alone.select(a);
        let want: Vec<usize> = (0..64).map(|_| alone.pick(5)).collect();
        let mut mixed = VariantStream::new(4);
        let got: Vec<usize> = (0..64)
            .map(|_| {
                mixed.select(b);
                mixed.pick(3);
                mixed.select(a);
                mixed.pick(5)
            })
            .collect();
        assert_eq!(want, got);
    }

    /// Derived streams must roll like one stream: a chi-square over 20,000 d20
    /// taken one per event from 200 scopes (19 degrees of freedom, 0.001 level
    /// 43.8). The seed is fixed, so this cannot flake.
    #[test]
    fn dice_from_derived_streams_are_uniform() {
        let mut d = CombatDice::new(1234);
        let mut seen = [0u32; 20];
        for s in 0..200 {
            let scope = stream_key(StreamDomain::AttackRounds, &[s, s * 3 + 1]);
            for _ in 0..100 {
                d.open_next(scope);
                seen[d.roll(20) as usize - 1] += 1;
            }
        }
        let expected = 1000.0_f64;
        let chi: f64 = seen
            .iter()
            .map(|n| {
                let off = f64::from(*n) - expected;
                off * off / expected
            })
            .sum();
        assert!(chi < 43.8, "chi-square {chi}: {seen:?}");
    }

    /// The first die of consecutive events, in pairs: no event's face tells
    /// the next one's. A chi-square over the 400 cells (399 degrees of
    /// freedom, 0.001 level about 493).
    #[test]
    fn consecutive_events_are_independent() {
        let mut d = CombatDice::new(77);
        let scope = stream_key(StreamDomain::Save, &[1, 1]);
        let mut cells = vec![0u32; 400];
        let mut last = None;
        for _ in 0..80_001 {
            d.open_next(scope);
            let face = d.roll(20) as usize - 1;
            if let Some(l) = last {
                cells[l * 20 + face] += 1;
            }
            last = Some(face);
        }
        let expected = 200.0_f64;
        let chi: f64 = cells
            .iter()
            .map(|n| {
                let off = f64::from(*n) - expected;
                off * off / expected
            })
            .sum();
        assert!(chi < 493.0, "chi-square {chi}");
    }
}
