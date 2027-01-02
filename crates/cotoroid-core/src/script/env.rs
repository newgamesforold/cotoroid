// SPDX-License-Identifier: GPL-3.0-or-later

//! The environment the world-free engine actions run against when the core
//! is the VM's host (`specs/engine-actions.md` section 2, ADR-0012
//! amendment 1): the script random source, the engine-structure store and
//! the log sink.
//!
//! * **Random.** ChaCha8 under the world's key, on a stream named by the
//!   module, the running script's object, the script and, in combat, the
//!   object's opponent (ADR-0051). Every `Random` and `dN` call draws from it
//!   through [`cotoroid_ncs::actions::ScriptRng`], so the results are a pure
//!   function of the seed and of the order of that stream's calls. It is part of
//!   the world's state (cloned with it); its effects reach the hash through
//!   the events the scripts cause.
//! * **Structures.** `effect`, `event` (other than `EventUserDefined`),
//!   `talent` values made by the constructor routines live in a
//!   [`CoreStructStore`]. Its handles start at [`STRUCT_HANDLE_BASE`], far
//!   above the dense handles of the core's own `location` and `event`
//!   tables, so a handle names one table only and a core routine that
//!   receives the wrong kind of handle finds nothing instead of a
//!   different value.
//! * **Log.** `PrintString` and the other logging routines append to the
//!   script log of the world, bounded ([`LOG_CAPACITY`]).

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_ncs::actions::{
    ActionEnv, LogEntry, ScriptRng, StructRecord, StructStore, VecStructStore,
};
use cotoroid_ncs::vm::{EngineHandle, EngineType};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore, SeedableRng};

use crate::combat::dice::switch_stream;
use crate::world::World;

/// First handle the structure store hands out (`2^32 + 1` is the first).
pub const STRUCT_HANDLE_BASE: u64 = 1 << 32;

/// The stream of the world's generator that scripts draw from.
const SCRIPT_STREAM: u64 = 1;

/// The stream of the world's generator that `ActionRandomWalk` draws from
/// (ADR-0012 amendment 11): apart from the movement draws (0), the scripts'
/// `Random` (1), the combat dice (2) and the attack variants (3), so a
/// creature strolling never moves a roll or a script's number.
pub const WALK_STREAM: u64 = 4;

/// Most messages to the player kept until a frontend takes them.
pub(crate) const PLAYER_MESSAGES: usize = 64;

/// Most entries of the script log kept in memory; later ones are counted.
pub const LOG_CAPACITY: usize = 4096;

/// Most structures a world keeps (the stub host's default).
const STRUCT_CAPACITY: usize = cotoroid_ncs::actions::DEFAULT_STRUCT_CAPACITY;

/// The script random source of a world.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CoreRng {
    #[serde(with = "crate::world_save::rng_serde")]
    inner: ChaCha8Rng,
    /// Where each stream that is not open was left (ADR-0051).
    positions: BTreeMap<u64, u128>,
    /// (ADR-0056 phase 2) Set only in a throw-away copy of a world that
    /// the party tactician runs a power's impact script in: every draw
    /// answers the middle of its range instead of a random value,
    /// alternating the lower and the upper middle, so a die's rolls average
    /// its mean. Never set in a world that plays; not saved.
    #[serde(skip)]
    midpoint: Option<bool>,
}

impl CoreRng {
    /// The script stream of the generator seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let mut inner = ChaCha8Rng::seed_from_u64(seed);
        inner.set_stream(SCRIPT_STREAM);
        Self {
            inner,
            positions: BTreeMap::new(),
            midpoint: None,
        }
    }

    /// (ADR-0056 phase 2) Makes every later draw the middle of its range
    /// (see the field). For the tactician's copies of a world only.
    pub(crate) fn set_midpoint(&mut self) {
        self.midpoint = Some(false);
    }

    /// Moves to the key of `seed`, keeping every scope's place.
    pub fn reseed(&mut self, seed: u64) {
        self.inner = crate::combat::dice::rekey(&self.inner, seed);
    }

    /// Moves to stream `scope`, where it was left. Nothing is drawn.
    pub fn select(&mut self, scope: u64) {
        if self.inner.get_stream() != scope {
            self.inner = switch_stream(&self.inner, &mut self.positions, scope);
        }
    }

    /// A number that follows every draw of every stream, without advancing
    /// any (tests and tools): the next value of the open stream, mixed with
    /// where the others were left.
    #[must_use]
    pub fn probe(&self) -> u32 {
        let open = self.inner.get_word_pos();
        let mut sum = self.inner.clone();
        sum.set_stream(SCRIPT_STREAM);
        sum.set_word_pos(
            self.positions
                .values()
                .fold(open, |s, v| s.saturating_add(*v)),
        );
        sum.next_u32()
    }

    /// Stream `stream` of the generator with this generator's key (the key
    /// is the world's seed expanded, so every stream of one world shares
    /// it), at word position 0.
    #[must_use]
    fn sibling_stream(&self, stream: u64) -> Self {
        let mut inner = ChaCha8Rng::from_seed(self.inner.get_seed());
        inner.set_stream(stream);
        Self {
            inner,
            positions: BTreeMap::new(),
            midpoint: self.midpoint,
        }
    }
}

impl ScriptRng for CoreRng {
    fn next_u32(&mut self) -> u32 {
        self.inner.next_u32()
    }

    fn below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        if let Some(upper) = self.midpoint.as_mut() {
            // The lower middle, then the upper middle: a die of N sides
            // rolls (N + 1) / 2 on average over two draws.
            let value = if *upper { bound / 2 } else { (bound - 1) / 2 };
            *upper = !*upper;
            return value;
        }
        // The trait's own rejection sampling, unchanged.
        let reject_below = bound.wrapping_neg() % bound;
        loop {
            let r = self.next_u32();
            if r >= reject_below {
                return r % bound;
            }
        }
    }
}

/// The world's store of engine structures made by constructor routines.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CoreStructStore {
    inner: VecStructStore,
    /// The spell id an effect was made under, by handle: the
    /// power the making creature was processing when the script built it.
    /// Only ids other than -1; not written while empty, so a world in which
    /// no effect was made under a power encodes as it did before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    spell_ids: BTreeMap<u64, i32>,
    /// The spell id the next structure a script builds is stamped with, set
    /// by [`World`]'s `ActionEnv::structs` just before the constructor
    /// stores it, and taken by that store.
    #[serde(skip)]
    pending_spell: Option<i32>,
    /// (ADR-0012 amendment 24) The next sweep runs at the end of the first
    /// tick that ends with at least this many live records.
    #[serde(default = "first_sweep")]
    sweep_at: usize,
    /// (ADR-0012 amendment 24) Records released by sweeps so far.
    #[serde(default)]
    released: u64,
    /// (ADR-0012 amendment 24) The handles each kept world holds, found
    /// the first time a sweep needs them and dropped when the world is kept
    /// again or entered. Derived from the kept worlds, so not saved.
    #[serde(skip)]
    pins: BTreeMap<String, BTreeSet<u64>>,
}

const fn first_sweep() -> usize {
    super::reclaim::SWEEP_GROWTH
}

impl Default for CoreStructStore {
    fn default() -> Self {
        Self {
            inner: VecStructStore::with_capacity(STRUCT_CAPACITY),
            spell_ids: BTreeMap::new(),
            pending_spell: None,
            sweep_at: first_sweep(),
            released: 0,
            pins: BTreeMap::new(),
        }
    }
}

impl CoreStructStore {
    /// Number of live structures.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Number of structures made so far, released ones included.
    #[must_use]
    pub const fn made(&self) -> u64 {
        self.inner.made()
    }

    /// The live record behind `handle`, of any type.
    #[must_use]
    pub fn record_of(&self, handle: EngineHandle) -> Option<&StructRecord> {
        let inner = handle.0.checked_sub(STRUCT_HANDLE_BASE)?;
        self.inner.record(EngineHandle(inner))
    }

    /// Records released by sweeps so far.
    #[must_use]
    pub const fn released(&self) -> u64 {
        self.released
    }

    /// Whether the store has grown enough for a sweep.
    #[must_use]
    pub(crate) fn needs_sweep(&self) -> bool {
        self.inner.len() >= self.sweep_at
    }

    /// Whether kept world `module`'s handles are pinned.
    pub(crate) fn is_pinned(&self, module: &str) -> bool {
        self.pins.contains_key(module)
    }

    /// Pins the handles kept world `module` holds.
    pub(crate) fn pin(&mut self, module: &str, handles: BTreeSet<u64>) {
        self.pins.insert(module.to_owned(), handles);
    }

    /// Keeps only the pins of the modules `kept` accepts.
    pub(crate) fn retain_pins(&mut self, kept: impl Fn(&str) -> bool) {
        self.pins.retain(|m, _| kept(m));
    }

    /// Drops kept world `module`'s pins (it was kept again or entered).
    pub(crate) fn unpin(&mut self, module: &str) {
        self.pins.remove(module);
    }

    /// Releases every record not reachable from `roots` or the pins, through
    /// the handles in live records' arguments; returns how many were
    /// released. The next sweep waits for [`super::reclaim::SWEEP_GROWTH`]
    /// more live records.
    pub(crate) fn sweep(&mut self, roots: BTreeSet<u64>) -> usize {
        let mut live: BTreeSet<u64> = BTreeSet::new();
        let mut todo: Vec<u64> = roots
            .into_iter()
            .chain(self.pins.values().flatten().copied())
            .collect();
        let mut nested = Vec::new();
        while let Some(h) = todo.pop() {
            if !live.insert(h) {
                continue;
            }
            let Some(inner) = h.checked_sub(STRUCT_HANDLE_BASE) else {
                continue;
            };
            if let Some(record) = self.inner.record(EngineHandle(inner)) {
                nested.clear();
                super::reclaim::handles_in_args(&record.args, &mut nested);
                todo.extend(nested.iter().copied().filter(|n| !live.contains(n)));
            }
        }
        let released = self
            .inner
            .retain(|h| live.contains(&(STRUCT_HANDLE_BASE + h.0)));
        self.spell_ids.retain(|h, _| live.contains(h));
        self.released += released as u64;
        self.sweep_at = self.inner.len() + super::reclaim::SWEEP_GROWTH;
        released
    }

    /// No structure made yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

impl CoreStructStore {
    /// Stores `record`, an effect stamped with `spell` (the id
    /// is fixed when the effect is made). The core's own structures come
    /// this way; a script's come through [`StructStore::create`].
    pub fn create_with_spell(&mut self, record: StructRecord, spell: i32) -> Option<EngineHandle> {
        let effect = record.ty == EngineType::Effect;
        let inner = self.inner.create(record)?;
        let handle = EngineHandle(STRUCT_HANDLE_BASE + inner.0);
        if effect && spell != -1 {
            self.spell_ids.insert(handle.0, spell);
        }
        Some(handle)
    }

    /// The spell id effect `handle` was made under, else -1.
    #[must_use]
    pub fn spell_of(&self, handle: EngineHandle) -> i32 {
        self.spell_ids.get(&handle.0).copied().unwrap_or(-1)
    }
}

impl StructStore for CoreStructStore {
    fn create(&mut self, record: StructRecord) -> Option<EngineHandle> {
        let spell = self.pending_spell.take().unwrap_or(-1);
        self.create_with_spell(record, spell)
    }

    fn get(&self, ty: EngineType, handle: EngineHandle) -> Option<&StructRecord> {
        let inner = handle.0.checked_sub(STRUCT_HANDLE_BASE)?;
        if inner == 0 {
            return None;
        }
        self.inner.get(ty, EngineHandle(inner))
    }
}

/// Everything the world-free handlers need from a world.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScriptEnv {
    /// The script random source.
    pub rng: CoreRng,
    /// Engine structures.
    pub structs: CoreStructStore,
    /// The `ActionRandomWalk` stream, made from the script
    /// stream's key the first time a walk draws. Saved as its position;
    /// absent (and left out of the payload) until then, so a world in which
    /// nothing walks at random encodes as it did before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    walk: Option<CoreRng>,
}

impl ScriptEnv {
    /// The environment of a world seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            rng: CoreRng::new(seed),
            structs: CoreStructStore::default(),
            walk: None,
        }
    }

    /// Moves the script and walk streams to the key of `seed`.
    pub fn reseed(&mut self, seed: u64) {
        self.rng.reseed(seed);
        if let Some(walk) = self.walk.as_mut() {
            walk.reseed(seed);
        }
    }

    /// The random-walk generator (made on first use), on the stream of
    /// `scope` (one per walker, ADR-0051).
    pub fn walk_rng(&mut self, scope: u64) -> &mut CoreRng {
        let rng = &self.rng;
        let walk = self
            .walk
            .get_or_insert_with(|| rng.sibling_stream(WALK_STREAM));
        walk.select(scope);
        walk
    }

    /// Draws made from the random-walk stream so far, as its word position
    /// (0 before the first draw; tests and tools).
    #[must_use]
    pub fn walk_word_position(&self) -> u128 {
        self.walk.as_ref().map_or(0, |w| {
            w.positions
                .values()
                .fold(w.inner.get_word_pos(), |s, v| s.saturating_add(*v))
        })
    }
}

impl ActionEnv for World {
    fn rng(&mut self) -> &mut dyn ScriptRng {
        // (ADR-0051) The running script's own stream.
        let scope = self.script_stream_scope();
        self.env.rng.select(scope);
        &mut self.env.rng
    }

    fn write_log(&mut self, entry: LogEntry) {
        let tick = self.tick().0;
        let text = String::from_utf8_lossy(entry.text.as_bytes()).into_owned();
        self.push_script_log(tick, text);
    }

    fn structs(&mut self) -> &mut dyn cotoroid_ncs::actions::StructStore {
        // A constructor stores what it builds right after this:
        // an effect keeps the power being processed now, wherever it is
        // applied later (a `DelayCommand` continuation runs with none).
        self.env.structs.pending_spell = Some(self.effect_spell_stamp());
        &mut self.env.structs
    }
}

impl World {
    /// The word position of the `ActionRandomWalk` stream (0 until a walk
    /// has drawn; tests and tools).
    #[must_use]
    pub fn random_walk_stream_position(&self) -> u128 {
        self.env.walk_word_position()
    }
}

impl World {
    /// The next value the script random stream would produce, without
    /// advancing it (tests and tools).
    #[must_use]
    pub fn script_rng_probe(&self) -> u32 {
        self.env.rng.probe()
    }

    /// Number of engine structures (effects, talents, events other than
    /// user-defined ones) the scripts have made so far.
    #[must_use]
    pub fn script_struct_count(&self) -> usize {
        self.env.structs.len()
    }

    /// Keeps a script's message to the player for the frontend; the oldest
    /// goes when there are more than [`PLAYER_MESSAGES`]. Blank text is left
    /// out.
    pub(crate) fn tell_player(&mut self, text: String) {
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if s.to_player.len() == PLAYER_MESSAGES {
            s.to_player.pop_front();
        }
        s.to_player.push_back(text);
    }

    /// Takes the messages scripts sent the player since the last call
    /// (`SendMessageToPC`), oldest first. Presentation only: nothing in the
    /// world reads them, and they are not saved.
    pub fn take_player_messages(&mut self) -> Vec<String> {
        self.script
            .as_deref_mut()
            .map(|s| s.to_player.drain(..).collect())
            .unwrap_or_default()
    }

    /// Appends to the script log (bounded; later entries are counted in the
    /// script stats). Does nothing when scripts are off.
    pub(crate) fn push_script_log(&mut self, tick: u64, text: String) {
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        if s.log.len() < LOG_CAPACITY {
            s.log.push((tick, text));
        } else {
            s.stats.log_dropped = s.stats.log_dropped.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_ncs::vm::HostValue;

    fn record(n: i32) -> StructRecord {
        StructRecord {
            ty: EngineType::Talent,
            constructor: "TalentSpell".into(),
            args: vec![HostValue::Int(n)],
        }
    }

    #[test]
    fn an_effect_keeps_its_spell_id_through_a_save_and_none_writes_nothing() {
        let mut store = ScriptEnv::new(1).structs;
        let talent = store.create_with_spell(record(1), 7).expect("room");
        let plain = store.create(record(2)).expect("room");
        let empty = serde_json::to_string(&store).expect("json");
        assert!(!empty.contains("spell_ids"), "{empty}");
        let effect = StructRecord {
            ty: EngineType::Effect,
            constructor: "EffectAttackDecrease".into(),
            args: vec![HostValue::Int(1), HostValue::Int(0)],
        };
        let stamped = store.create_with_spell(effect, 8).expect("room");
        let back: CoreStructStore =
            serde_json::from_str(&serde_json::to_string(&store).expect("json")).expect("back");
        assert_eq!(back.spell_of(stamped), 8);
        assert_eq!(back.spell_of(talent), -1, "only effects are stamped");
        assert_eq!(back.spell_of(plain), -1);
    }

    #[test]
    fn structure_handles_start_above_the_core_tables_and_zero_is_empty() {
        let mut store = ScriptEnv::new(1).structs;
        let a = store.create(record(1)).expect("room");
        let b = store.create(record(2)).expect("room");
        assert_eq!(a.0, STRUCT_HANDLE_BASE + 1);
        assert_eq!(b.0, STRUCT_HANDLE_BASE + 2);
        assert!(store.get(EngineType::Talent, a).is_some());
        assert!(store.get(EngineType::Effect, a).is_none(), "wrong type");
        assert!(
            store.get(EngineType::Talent, EngineHandle(1)).is_none(),
            "a dense core handle is not a structure"
        );
        assert!(
            store
                .get(EngineType::Talent, EngineHandle(STRUCT_HANDLE_BASE))
                .is_none()
        );
        assert!(store.get(EngineType::Talent, EngineHandle::EMPTY).is_none());
    }

    #[test]
    fn the_script_stream_depends_on_the_seed_and_not_on_the_probe() {
        assert_eq!(CoreRng::new(7).probe(), CoreRng::new(7).probe());
        assert_ne!(CoreRng::new(7).probe(), CoreRng::new(8).probe());
        let mut a = CoreRng::new(7);
        let p = a.probe();
        a.next_u32();
        assert_ne!(a.probe(), p, "a draw shows");
        let p = a.probe();
        a.select(1 << 63);
        assert_eq!(a.probe(), p, "a move alone does not");
    }

    #[test]
    fn the_script_stream_is_not_the_movement_stream() {
        let mut movement = ChaCha8Rng::seed_from_u64(7);
        let mut script = CoreRng::new(7);
        let m: Vec<u32> = (0..4).map(|_| movement.next_u32()).collect();
        let s: Vec<u32> = (0..4).map(|_| script.next_u32()).collect();
        assert_ne!(m, s);
    }
}
