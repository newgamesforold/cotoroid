// SPDX-License-Identifier: GPL-3.0-or-later

//! The environment world-free handlers run against: the random source, the
//! log sink and the store of engine structures, plus [`SimpleEnv`], a
//! self-contained implementation of all three for tests and for the stub
//! host.

use std::collections::BTreeMap;

use crate::vm::{EngineHandle, EngineType, HostValue, ScriptString};

use super::ActionEnv;

/// A deterministic source of random numbers, injected by the host.
///
/// The simulation owns the real one (seeded, saved and replayed with the
/// world); this crate only consumes it. Implementations must be pure
/// functions of their state: no clock, no OS entropy.
pub trait ScriptRng {
    /// The next 32 random bits.
    fn next_u32(&mut self) -> u32;

    /// A uniform value in `0..bound`, or `0` when `bound` is `0`.
    ///
    /// Unbiased (rejection sampling): the number of `next_u32` calls depends
    /// on the values drawn, which is deterministic for a given generator.
    fn below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        // Reject the `2^32 mod bound` smallest values so that the remaining
        // range is a whole multiple of `bound`.
        let reject_below = bound.wrapping_neg() % bound;
        loop {
            let r = self.next_u32();
            if r >= reject_below {
                return r % bound;
            }
        }
    }
}

/// SplitMix64: a tiny, well-mixed generator for tests, the stub host and
/// hosts that have no generator of their own. The output depends only on the
/// seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    /// A generator that starts from `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

impl Default for SeededRng {
    fn default() -> Self {
        Self::new(0)
    }
}

impl ScriptRng for SeededRng {
    fn next_u32(&mut self) -> u32 {
        // The high half of a SplitMix64 output.
        u32::try_from(self.next_u64() >> 32).unwrap_or(u32::MAX)
    }
}

/// Which log a [`LogEntry`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogKind {
    /// Debug output (`PrintString`, `PrintInteger`, `PrintFloat`,
    /// `PrintObject`, `PrintVector`).
    Print,
    /// A timestamped log entry (`WriteTimestampedLogEntry`); the host adds
    /// the timestamp from its own clock (the simulation has no wall clock).
    Timestamped,
}

/// One message sent to the host's log sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// Which log.
    pub kind: LogKind,
    /// The text, as raw script bytes.
    pub text: ScriptString,
}

/// What a constructor routine made: the engine type, the name of the routine
/// that made it and the arguments it was called with.
///
/// The record is the *value* of an `effect`, `event`, `location` or `talent`
/// made by a world-free constructor (`EffectDamage(...)`, `Location(...)`,
/// `TalentSpell(...)`, ...). Applying an effect or signalling an event is the
/// simulation's business and reads the record; this crate only builds and
/// inspects it. Nested structures (`EffectLinkEffects`, `MagicalEffect`)
/// appear in `args` as [`HostValue::Engine`] handles.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StructRecord {
    /// The engine type.
    pub ty: EngineType,
    /// Name of the constructor routine (a registry name, never an id).
    pub constructor: String,
    /// The arguments, in declaration order (defaults filled in).
    pub args: Vec<HostValue>,
}

/// Owner of the engine structures made by constructor routines. Handles are
/// opaque to the VM; [`EngineHandle::EMPTY`] is never handed out.
pub trait StructStore {
    /// Store `record` and return its handle, or `None` when the store is
    /// full (the calling script aborts).
    fn create(&mut self, record: StructRecord) -> Option<EngineHandle>;

    /// The record behind `handle`, if it is a live structure of type `ty`.
    fn get(&self, ty: EngineType, handle: EngineHandle) -> Option<&StructRecord>;
}

/// Default capacity of a [`VecStructStore`].
pub const DEFAULT_STRUCT_CAPACITY: usize = 1 << 17;

/// A [`StructStore`] that numbers records in the order they are made: the
/// `n`th record made (from 0) has the handle `n + 1`, whatever was released
/// before it. A handle is never given twice, so releasing a record nothing
/// refers to ([`Self::retain`]) changes no other handle.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VecStructStore {
    /// The live records, by handle.
    records: BTreeMap<u64, StructRecord>,
    /// The handle of the next record made.
    next: u64,
    /// The most live records at once.
    capacity: usize,
}

impl VecStructStore {
    /// An empty store holding at most `capacity` records.
    #[must_use]
    pub const fn with_capacity(capacity: usize) -> Self {
        Self {
            records: BTreeMap::new(),
            next: 1,
            capacity,
        }
    }

    /// Number of live records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether no record is live.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The number of records made so far, released ones included.
    #[must_use]
    pub const fn made(&self) -> u64 {
        self.next.saturating_sub(1)
    }

    /// The live record behind `handle`, of any type.
    #[must_use]
    pub fn record(&self, handle: EngineHandle) -> Option<&StructRecord> {
        self.records.get(&handle.0)
    }

    /// The live records with their handles, in handle order.
    pub fn iter(&self) -> impl Iterator<Item = (EngineHandle, &StructRecord)> {
        self.records.iter().map(|(h, r)| (EngineHandle(*h), r))
    }

    /// Keeps the records whose handle `keep` accepts and releases the rest;
    /// returns how many were released. Handles are not reused.
    pub fn retain(&mut self, mut keep: impl FnMut(EngineHandle) -> bool) -> usize {
        let before = self.records.len();
        self.records.retain(|h, _| keep(EngineHandle(*h)));
        before - self.records.len()
    }
}

impl Default for VecStructStore {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_STRUCT_CAPACITY)
    }
}

impl StructStore for VecStructStore {
    fn create(&mut self, record: StructRecord) -> Option<EngineHandle> {
        if self.records.len() >= self.capacity {
            return None;
        }
        let handle = self.next;
        self.next = self.next.checked_add(1)?;
        self.records.insert(handle, record);
        Some(EngineHandle(handle))
    }

    fn get(&self, ty: EngineType, handle: EngineHandle) -> Option<&StructRecord> {
        self.records.get(&handle.0).filter(|r| r.ty == ty)
    }
}

/// Most log entries a [`SimpleEnv`] keeps; later ones are counted in
/// [`SimpleEnv::dropped_logs`].
pub const DEFAULT_LOG_CAPACITY: usize = 4096;

/// A complete [`ActionEnv`]: a [`SeededRng`], an in-memory log and a
/// [`VecStructStore`]. The stub host uses it; the tests use it as the host
/// state of a [`BoundHost`](crate::vm::BoundHost).
#[derive(Debug, Clone, Default)]
pub struct SimpleEnv {
    /// The random source.
    pub rng: SeededRng,
    /// Log entries received, oldest first (at most [`DEFAULT_LOG_CAPACITY`]).
    pub logs: Vec<LogEntry>,
    /// Entries discarded because the log was full.
    pub dropped_logs: u64,
    /// The engine-structure store.
    pub structs: VecStructStore,
}

impl SimpleEnv {
    /// An environment whose random source starts from `seed`.
    #[must_use]
    pub fn with_seed(seed: u64) -> Self {
        Self {
            rng: SeededRng::new(seed),
            ..Self::default()
        }
    }
}

impl ActionEnv for SimpleEnv {
    fn rng(&mut self) -> &mut dyn ScriptRng {
        &mut self.rng
    }

    fn write_log(&mut self, entry: LogEntry) {
        if self.logs.len() < DEFAULT_LOG_CAPACITY {
            self.logs.push(entry);
        } else {
            self.dropped_logs = self.dropped_logs.saturating_add(1);
        }
    }

    fn structs(&mut self) -> &mut dyn StructStore {
        &mut self.structs
    }
}
