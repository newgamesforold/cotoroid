// SPDX-License-Identifier: GPL-3.0-or-later

//! NCS engine-action registry and handler binding.
//!
//! NCS bytecode calls engine routines by numeric id. The meaning of those ids
//! is defined by the game's own `nwscript.nss`: the order of its prototypes.
//! This crate builds the registry from the profile's `nwscript.nss` bytes at
//! run time ([`ActionRegistry::from_nss_bytes`]); no part of that file is
//! compiled into or stored in the repository. The registry is identified by
//! the SHA-256 [`Fingerprint`] of its source so that a profile can record
//! which table a saved state or a conformance run used.
//!
//! The [`binding`] module matches engine handlers (supplied later by the
//! simulation) against a registry by name and signature, and reports missing,
//! extra and mismatched handlers.
//!
//! The [`vm`] module is the NCS virtual machine: it executes decoded scripts,
//! dispatches `ACTION` to a host through the registry, and captures
//! `STORE_STATE` continuations as plain data.
//!
//! Everything here is deterministic: `Vec` and `BTreeMap` only, no global
//! state, no clocks, no randomness.

pub mod actions;
pub mod binding;
pub mod nss;
pub mod registry;
pub mod vm;

pub use binding::{BindError, BindReport, Binder, Binding, SignatureMismatch};
pub use nss::{
    ConstValue, Constant, DefaultValue, NssError, NssFile, NssType, Param, ParseNssTypeError,
    Routine, Signature, parse,
};
pub use registry::{ActionRegistry, Fingerprint, FingerprintMismatch, RegistrySummary};
