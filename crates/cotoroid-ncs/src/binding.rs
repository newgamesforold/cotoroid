// SPDX-License-Identifier: GPL-3.0-or-later

//! Binding of engine-action handlers to registry routines (phase 2 hook).
//!
//! A [`Binder`] collects handlers by routine name together with the
//! [`Signature`] each handler implements. [`Binder::bind`] matches them
//! against an [`ActionRegistry`] and produces a [`Binding`] that maps routine
//! ids to handlers, plus a [`BindReport`] listing every discrepancy. The
//! binder never assumes a particular `nwscript.nss`: the registry is the
//! authority for ids, names and signatures. A routine whose prototype differs
//! between games may have several variants (one per prototype), of which the
//! binder takes the one that equals the registry's. A routine that only one
//! game's `nwscript.nss` declares is registered with
//! [`Binder::mark_optional`]: a registry without it leaves the handler
//! unbound and lists it in [`BindReport::absent`] instead of refusing it as
//! [`BindReport::extra`]. Every other handler must still name a routine of
//! the registry, so a misspelt name is refused in every game.

use std::collections::{BTreeMap, BTreeSet};

use crate::nss::Signature;
use crate::registry::ActionRegistry;

/// Errors from registering a handler.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BindError {
    /// A handler with this name is already registered.
    #[error("a handler for `{0}` is already registered")]
    DuplicateHandler(String),
}

/// A handler whose signature differs from the registry's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureMismatch {
    /// Routine id in the registry.
    pub id: u16,
    /// Routine name.
    pub name: String,
    /// Signature declared by the registry.
    pub expected: Signature,
    /// Signature the handler was registered with.
    pub got: Signature,
}

/// Discrepancies between registered handlers and a registry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindReport {
    /// Registry routines with no handler, in id order.
    pub missing: Vec<(u16, String)>,
    /// Handlers whose name is not in the registry, in name order.
    pub extra: Vec<String>,
    /// Handlers with a signature that differs from the registry's. They are
    /// not bound.
    pub mismatched: Vec<SignatureMismatch>,
    /// Handlers marked optional ([`Binder::mark_optional`]) whose name is
    /// not in the registry, in name order: a routine of the other game.
    /// They are not bound, and they are not an error.
    pub absent: Vec<String>,
}

impl BindReport {
    /// Every routine has exactly one matching handler and no handler is left
    /// over.
    #[must_use]
    pub fn is_exact(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && self.mismatched.is_empty()
    }

    /// There are extra or mismatched handlers. Missing handlers are allowed
    /// while the handler set is still being built up.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.extra.is_empty() || !self.mismatched.is_empty()
    }
}

/// Collects handlers by name before binding them to a registry.
#[derive(Debug, Clone)]
pub struct Binder<H> {
    /// Per name: the primary handler first, then its variants (one per
    /// other prototype the routine has had; see [`Binder::register_variant`]).
    handlers: BTreeMap<String, Vec<(Signature, H)>>,
    /// Names that may be missing from a registry (see
    /// [`Binder::mark_optional`]).
    optional: BTreeSet<String>,
}

impl<H> Default for Binder<H> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H> Binder<H> {
    /// An empty binder.
    #[must_use]
    pub fn new() -> Self {
        Self {
            handlers: BTreeMap::new(),
            optional: BTreeSet::new(),
        }
    }

    /// Marks routine `name` as one that not every game declares: when the
    /// registry has no routine of that name, [`Self::bind`] lists the
    /// handler in [`BindReport::absent`] rather than in
    /// [`BindReport::extra`]. A registry that does declare it binds (or
    /// refuses as mismatched) the handler exactly as an ordinary one.
    /// Marking a name that has no handler changes nothing.
    pub fn mark_optional(&mut self, name: &str) {
        self.optional.insert(name.to_owned());
    }

    /// Register `handler` as the implementation of routine `name` with the
    /// given signature.
    ///
    /// # Errors
    ///
    /// Returns [`BindError::DuplicateHandler`] if `name` is already
    /// registered.
    pub fn register(
        &mut self,
        name: &str,
        signature: Signature,
        handler: H,
    ) -> Result<(), BindError> {
        if self.handlers.contains_key(name) {
            return Err(BindError::DuplicateHandler(name.to_owned()));
        }
        self.handlers
            .insert(name.to_owned(), vec![(signature, handler)]);
        Ok(())
    }

    /// Register `handler` as an alternative implementation of routine `name`
    /// for another prototype of it: a routine whose parameter list differs
    /// between games (KotOR II appends defaulted parameters to some KotOR I
    /// routines) keeps one name and gets one variant per prototype. [`Self::bind`]
    /// takes the variant whose signature equals the registry's; the others
    /// are dropped without a report entry. The registry stays the authority:
    /// a variant for a prototype the registry does not declare is never
    /// bound.
    ///
    /// # Errors
    ///
    /// Returns [`BindError::DuplicateHandler`] if `name` already has a
    /// handler with exactly this signature.
    pub fn register_variant(
        &mut self,
        name: &str,
        signature: Signature,
        handler: H,
    ) -> Result<(), BindError> {
        let variants = self.handlers.entry(name.to_owned()).or_default();
        if variants.iter().any(|(s, _)| *s == signature) {
            return Err(BindError::DuplicateHandler(name.to_owned()));
        }
        variants.push((signature, handler));
        Ok(())
    }

    /// Number of registered handlers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.handlers.len()
    }

    /// Whether no handler is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }

    /// The registered routine names, in name order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.handlers.keys().map(String::as_str)
    }

    /// The registered routine names with the signature each handler was
    /// registered with, in name order (the primary signature of a routine
    /// that has variants).
    pub fn signatures(&self) -> impl Iterator<Item = (&str, &Signature)> {
        self.handlers
            .iter()
            .filter_map(|(n, v)| v.first().map(|(s, _)| (n.as_str(), s)))
    }

    /// Match the handlers against `registry`.
    #[must_use]
    pub fn bind(mut self, registry: &ActionRegistry) -> Binding<H> {
        let mut report = BindReport::default();
        let mut by_id: Vec<Option<H>> = Vec::with_capacity(registry.routines().len());
        for routine in registry.routines() {
            match self.handlers.remove(&routine.name) {
                Some(variants) => {
                    let expected = routine.signature();
                    let primary = variants
                        .first()
                        .map_or_else(|| expected.clone(), |(s, _)| s.clone());
                    if let Some((_, handler)) = variants.into_iter().find(|(s, _)| *s == expected) {
                        by_id.push(Some(handler));
                    } else {
                        report.mismatched.push(SignatureMismatch {
                            id: routine.id,
                            name: routine.name.clone(),
                            expected,
                            got: primary,
                        });
                        by_id.push(None);
                    }
                }
                None => {
                    report.missing.push((routine.id, routine.name.clone()));
                    by_id.push(None);
                }
            }
        }
        let optional = &self.optional;
        let (absent, extra): (Vec<String>, Vec<String>) = self
            .handlers
            .into_keys()
            .partition(|name| optional.contains(name));
        report.extra = extra;
        report.absent = absent;
        Binding { by_id, report }
    }
}

/// Handlers bound to routine ids.
#[derive(Debug, Clone)]
pub struct Binding<H> {
    by_id: Vec<Option<H>>,
    report: BindReport,
}

impl<H> Binding<H> {
    /// The handler bound to routine `id`, if any.
    #[must_use]
    pub fn handler(&self, id: u16) -> Option<&H> {
        self.by_id.get(usize::from(id)).and_then(Option::as_ref)
    }

    /// The discrepancies found while binding.
    #[must_use]
    pub fn report(&self) -> &BindReport {
        &self.report
    }

    /// The ids of the routines that have a bound handler, ascending.
    pub fn bound_ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.by_id
            .iter()
            .enumerate()
            .filter(|(_, h)| h.is_some())
            .filter_map(|(i, _)| u16::try_from(i).ok())
    }

    /// Number of routines that have a bound handler.
    #[must_use]
    pub fn bound_count(&self) -> usize {
        self.by_id.iter().filter(|h| h.is_some()).count()
    }
}
