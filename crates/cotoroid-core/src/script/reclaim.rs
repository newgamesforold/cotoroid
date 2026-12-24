// SPDX-License-Identifier: GPL-3.0-or-later

//! Reclaiming engine structures nothing refers to any more (ADR-0012
//! amendment 24).
//!
//! Effects, events and talents made by constructor routines live in the
//! run's structure store ([`super::env::CoreStructStore`]). Most are
//! garbage within the tick that made them (the AI builds a talent for every
//! power and feat it weighs on every combat round), but before this
//! amendment nothing was ever released.
//!
//! A record is **live** when a handle to it is held anywhere in a world
//! outside the store: a captured continuation (`DelayCommand`,
//! `AssignCommand`, `ActionDoCommand`), an applied effect's script handle,
//! or anything added later. The roots are found by serialising the world
//! through [`HandleScan`], which sees every `EngineHandle` by its type
//! name, so a new place that holds one is a root without being listed here.
//! Records named in a live record's arguments (a linked effect, an action
//! value) are live too. Everything else is released; handles are never
//! given twice, so no live handle changes.
//!
//! The scan skips the store itself and the kept worlds: a kept world is
//! frozen until the party comes back, so its roots are found once, when it
//! is kept, and held as pins ([`super::env::CoreStructStore`]).
//!
//! **Determinism.** A sweep runs at the end of a tick, whenever the store
//! has grown by [`SWEEP_GROWTH`] live records since the last one. What it
//! releases is unreachable, so no script can see it; the sweep's timing
//! depends only on the store, which is saved, so a restored run sweeps at
//! the same ticks as the run that saved.

use std::collections::BTreeSet;
use std::fmt;

use serde::Serialize;
use serde::ser;

use cotoroid_ncs::vm::{HostValue, Value};

use super::env::STRUCT_HANDLE_BASE;

/// Live records added between sweeps.
pub(crate) const SWEEP_GROWTH: usize = 4096;

/// The serde type name of a handle (`cotoroid_ncs::vm::EngineHandle`).
const HANDLE_TYPE: &str = "EngineHandle";

/// The struct fields the scan does not enter: the store (its records'
/// arguments are followed from the roots, not roots themselves) and the
/// kept worlds (pinned when kept).
const SKIPPED: [(&str, &str); 2] = [("World", "env"), ("TransitionState", "kept")];

/// The store handles (at or above [`STRUCT_HANDLE_BASE`]) held anywhere in
/// `value`, outside the store and the kept worlds.
///
/// # Errors
///
/// A value whose serialisation fails (not expected: the world saves).
pub(crate) fn handles_in<T: Serialize + ?Sized>(value: &T) -> Result<BTreeSet<u64>, ScanError> {
    let mut scan = HandleScan::default();
    value.serialize(&mut scan)?;
    Ok(scan.found)
}

impl crate::world::World {
    /// The end-of-tick sweep (module docs): when the store has grown by
    /// [`SWEEP_GROWTH`] live records, pins the kept worlds not pinned yet,
    /// finds this world's roots and releases the rest. A scan that fails
    /// (not expected) releases nothing.
    pub(crate) fn reclaim_structures(&mut self) {
        if !self.env.structs.needs_sweep() {
            return;
        }
        let kept = &self.transit.kept;
        self.env.structs.retain_pins(|m| kept.contains_key(m));
        let mut pins = Vec::new();
        for (module, world) in kept {
            if !self.env.structs.is_pinned(module) {
                match handles_in(&**world) {
                    Ok(h) => pins.push((module.clone(), h)),
                    Err(_) => return,
                }
            }
        }
        for (module, h) in pins {
            self.env.structs.pin(&module, h);
        }
        let Ok(roots) = handles_in(&*self) else {
            return;
        };
        self.env.structs.sweep(roots);
    }
}

/// The store handles named in a record's arguments.
pub(crate) fn handles_in_args(args: &[HostValue], out: &mut Vec<u64>) {
    for a in args {
        match a {
            HostValue::Engine(_, h) if h.0 >= STRUCT_HANDLE_BASE => out.push(h.0),
            HostValue::Action(c) => {
                for v in c.globals.iter().chain(c.locals.iter()) {
                    if let Value::Engine(_, h) = v
                        && h.0 >= STRUCT_HANDLE_BASE
                    {
                        out.push(h.0);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A scan error (only a failing `Serialize` impl).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScanError(String);

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScanError {}

impl ser::Error for ScanError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// A serializer that writes nothing and collects every `EngineHandle`
/// (by its serde name) of the store's range.
#[derive(Debug, Default)]
pub(crate) struct HandleScan {
    found: BTreeSet<u64>,
    /// Inside an `EngineHandle` newtype: the next `u64` is a handle.
    in_handle: bool,
}

type R = Result<(), ScanError>;

impl HandleScan {
    fn number(&mut self, v: u64) -> R {
        if std::mem::take(&mut self.in_handle) && v >= STRUCT_HANDLE_BASE {
            self.found.insert(v);
        }
        Ok(())
    }

    fn plain(&mut self) -> R {
        self.in_handle = false;
        Ok(())
    }
}

macro_rules! plain {
    ($($f:ident: $t:ty),*) => {
        $(fn $f(self, _: $t) -> R { self.plain() })*
    };
}

impl<'a> ser::Serializer for &'a mut HandleScan {
    type Ok = ();
    type Error = ScanError;
    type SerializeSeq = &'a mut HandleScan;
    type SerializeTuple = &'a mut HandleScan;
    type SerializeTupleStruct = &'a mut HandleScan;
    type SerializeTupleVariant = &'a mut HandleScan;
    type SerializeMap = &'a mut HandleScan;
    type SerializeStruct = Fields<'a>;
    type SerializeStructVariant = &'a mut HandleScan;

    plain!(
        serialize_bool: bool, serialize_i8: i8, serialize_i16: i16, serialize_i32: i32,
        serialize_i64: i64, serialize_i128: i128, serialize_u8: u8, serialize_u16: u16,
        serialize_u32: u32, serialize_u128: u128, serialize_f32: f32, serialize_f64: f64,
        serialize_char: char, serialize_str: &str, serialize_bytes: &[u8]
    );

    fn serialize_u64(self, v: u64) -> R {
        self.number(v)
    }
    fn serialize_none(self) -> R {
        self.plain()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> R {
        v.serialize(self)
    }
    fn serialize_unit(self) -> R {
        self.plain()
    }
    fn serialize_unit_struct(self, _: &'static str) -> R {
        self.plain()
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> R {
        self.plain()
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, name: &'static str, v: &T) -> R {
        self.in_handle = name == HANDLE_TYPE;
        v.serialize(&mut *self)?;
        self.in_handle = false;
        Ok(())
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> R {
        self.in_handle = false;
        v.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn serialize_struct(
        self,
        name: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, ScanError> {
        self.in_handle = false;
        Ok(Fields { scan: self, name })
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, ScanError> {
        self.in_handle = false;
        Ok(self)
    }
    fn collect_str<T: fmt::Display + ?Sized>(self, _: &T) -> R {
        self.plain()
    }
    fn is_human_readable(&self) -> bool {
        false
    }
}

/// A struct being scanned, with the name its fields are skipped by.
#[derive(Debug)]
pub(crate) struct Fields<'a> {
    scan: &'a mut HandleScan,
    name: &'static str,
}

impl ser::SerializeStruct for Fields<'_> {
    type Ok = ();
    type Error = ScanError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, v: &T) -> R {
        if SKIPPED.contains(&(self.name, key)) {
            return Ok(());
        }
        v.serialize(&mut *self.scan)
    }
    fn end(self) -> R {
        Ok(())
    }
}

macro_rules! compound {
    ($($tr:ident :: $f:ident),*) => {$(
        impl ser::$tr for &mut HandleScan {
            type Ok = ();
            type Error = ScanError;
            fn $f<T: Serialize + ?Sized>(&mut self, v: &T) -> R {
                v.serialize(&mut **self)
            }
            fn end(self) -> R {
                Ok(())
            }
        }
    )*};
}

compound!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field
);

impl ser::SerializeMap for &mut HandleScan {
    type Ok = ();
    type Error = ScanError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, k: &T) -> R {
        k.serialize(&mut **self)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}

impl ser::SerializeStructVariant for &mut HandleScan {
    type Ok = ();
    type Error = ScanError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, _: &'static str, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_ncs::vm::{EngineHandle, EngineType};
    use std::collections::BTreeMap;

    #[derive(Serialize)]
    struct World {
        env: Vec<EngineHandle>,
        held: Vec<Value>,
        by_key: BTreeMap<EngineHandle, u64>,
        number: u64,
        transit: TransitionState,
    }

    #[derive(Serialize)]
    struct TransitionState {
        kept: Vec<EngineHandle>,
        other: Option<EngineHandle>,
    }

    const B: u64 = STRUCT_HANDLE_BASE;

    #[test]
    fn finds_handles_by_type_and_skips_the_store_and_kept_worlds() {
        let w = World {
            env: vec![EngineHandle(B + 1)],
            held: vec![
                Value::Engine(EngineType::Effect, EngineHandle(B + 2)),
                Value::Int(5),
                Value::Engine(EngineType::Location, EngineHandle(3)),
            ],
            by_key: [(EngineHandle(B + 4), B + 99)].into(),
            number: B + 7,
            transit: TransitionState {
                kept: vec![EngineHandle(B + 5)],
                other: Some(EngineHandle(B + 6)),
            },
        };
        let found = handles_in(&w).expect("scans");
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec![B + 2, B + 4, B + 6],
            "a plain number of the range is not a handle; interner handles are not the store's"
        );
    }

    fn talent(w: &mut crate::world::World) -> u64 {
        let record = cotoroid_ncs::actions::StructRecord {
            ty: EngineType::Talent,
            constructor: "TalentFeat".into(),
            args: vec![HostValue::Int(1)],
        };
        w.env.structs.create_with_spell(record, -1).expect("room").0
    }

    fn link(w: &mut crate::world::World, inner: u64) -> u64 {
        let record = cotoroid_ncs::actions::StructRecord {
            ty: EngineType::Effect,
            constructor: "EffectLinkEffects".into(),
            args: vec![HostValue::Engine(EngineType::Effect, EngineHandle(inner))],
        };
        w.env.structs.create_with_spell(record, 7).expect("room").0
    }

    fn live(w: &crate::world::World, h: u64) -> bool {
        w.env.structs.record_of(EngineHandle(h)).is_some()
    }

    #[test]
    fn a_sweep_keeps_what_is_held_and_what_that_names_and_never_reuses_a_handle() {
        let mut w = crate::world::World::new(1);
        let garbage: Vec<u64> = (0..10).map(|_| talent(&mut w)).collect();
        let inner = talent(&mut w);
        let outer = link(&mut w, inner);
        let entity = cotoroid_protocol::EntityId::new(1, 0);
        // An applied effect's script handle is held by the effect world.
        w.effects.handles.insert((entity, 1), EngineHandle(outer));
        let roots = handles_in(&w).expect("scans");
        assert_eq!(roots.iter().copied().collect::<Vec<_>>(), vec![outer]);
        let released = w.env.structs.sweep(roots);
        assert_eq!(released, 10);
        assert!(garbage.iter().all(|h| !live(&w, *h)));
        assert!(
            live(&w, outer) && live(&w, inner),
            "the link names its inner effect"
        );
        assert_eq!(w.env.structs.spell_of(EngineHandle(outer)), 7);
        assert_eq!(w.env.structs.released(), 10);
        let next = talent(&mut w);
        assert!(next > outer, "handles are never reused");
        assert_eq!(w.env.structs.made(), 13);
    }

    #[test]
    fn the_end_of_tick_sweep_waits_for_growth_and_keeps_kept_worlds_handles() {
        let mut w = crate::world::World::new(1);
        let mut kept = crate::world::World::new(2);
        let pinned = talent(&mut w);
        let entity = cotoroid_protocol::EntityId::new(1, 0);
        kept.effects
            .handles
            .insert((entity, 1), EngineHandle(pinned));
        w.transit.kept.insert("m".into(), std::sync::Arc::new(kept));
        for _ in 0..SWEEP_GROWTH - 2 {
            talent(&mut w);
        }
        w.reclaim_structures();
        assert_eq!(w.env.structs.released(), 0, "not grown enough yet");
        talent(&mut w);
        w.reclaim_structures();
        assert_eq!(w.env.structs.released() as usize, SWEEP_GROWTH - 1);
        assert!(live(&w, pinned), "a kept world's handle is pinned");
        assert_eq!(w.env.structs.len(), 1);
        // Leaving the kept world out releases it at the next sweep.
        w.transit.kept.clear();
        for _ in 0..SWEEP_GROWTH {
            talent(&mut w);
        }
        w.reclaim_structures();
        assert!(!live(&w, pinned));
        assert_eq!(w.env.structs.len(), 0);
    }

    #[test]
    fn args_name_nested_records() {
        let mut out = Vec::new();
        handles_in_args(
            &[
                HostValue::Int(1),
                HostValue::Engine(EngineType::Effect, EngineHandle(B + 3)),
                HostValue::Engine(EngineType::Location, EngineHandle(2)),
            ],
            &mut out,
        );
        assert_eq!(out, vec![B + 3]);
    }
}
