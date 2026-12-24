// SPDX-License-Identifier: GPL-3.0-or-later

//! Save migrations (ADR-0055, ADR-0068): a Cotoroid save of an earlier save
//! schema version is brought to this build's, one registered step per schema
//! version, instead of being refused.
//!
//! A step works on the payload as a [`CsbValue`] tree (the CSB encoding is
//! self-describing: struct fields and enum variants are named), so it never
//! needs the old Rust types. After the last step the tree is encoded again
//! and decoded into this build's world; an optional per-world hook then
//! fixes what only typed code can (a derived value, a field filled from
//! another). The restore goes on as for any save, except that a migrated
//! world does not reproduce the old snapshot hash or payload bytes (it is
//! a new run, as a save brought forward is; ADR-0031 amendment 26).
//!
//! **The rule** (ADR-0055 decision 3, ADR-0068): every bump of
//! [`SAVE_SCHEMA_VERSION`] registers its step in [`STEPS`] and commits the
//! new version's synthetic saves and schema names under
//! `crates/cotoroid-core/tests/fixtures/saves/`. A protocol bump that changes
//! nothing a save holds needs neither. The tests
//! `the_registry_covers_every_schema_version_from_the_floor` and the fixture
//! tests in `tests/save_schema.rs` fail until both are there.

use cotoroid_save::native::CsbValue;
use cotoroid_save::native::csb;

use super::RestoreError;
use crate::world::World;

/// The save schema version this build writes (ADR-0068): the shape of
/// everything a save's payload holds, the protocol types stored in the world
/// included. Version 1 is the public baseline; [`STEPS`] says what each later
/// one changed.
pub const SAVE_SCHEMA_VERSION: u32 = 3;

/// The oldest save schema version this build migrates (ADR-0055 amendment
/// 8); an older one is refused.
pub const MIGRATION_FLOOR: u32 = 1;

/// A step's payload rewrite.
pub type PayloadFix = fn(&mut CsbValue) -> Result<(), String>;

/// A step's fix of each decoded world.
pub type WorldFix = fn(&mut World) -> Result<(), String>;

/// One schema bump: how a save of schema version `from` becomes one of
/// `from + 1`.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    /// The schema version the step reads; it writes `from + 1`.
    pub from: u32,
    /// What changed, in words (reported with the restore and in the
    /// ADR's step table).
    pub what: &'static str,
    /// Rewrites the payload tree (`{ content, world, driver }`). An `Err`
    /// names what was not as expected; the restore is then refused.
    pub payload: PayloadFix,
    /// Fixes each decoded world (the current one, then every kept one),
    /// after the last step's tree is decoded into this build's types.
    pub world: Option<WorldFix>,
    /// True when the step changes how a content-manifest digest is
    /// computed, so the saved digests cannot be compared with the
    /// profile's: the content is then taken as bringing forward takes it
    /// (ADR-0031 amendment 26), and its unsafe cases still refuse.
    pub content_digests: bool,
}

/// A step's payload rewrite for a bump that changes nothing in a save.
///
/// # Errors
///
/// Never.
pub fn unchanged(_: &mut CsbValue) -> Result<(), String> {
    Ok(())
}

/// The steps of this build, in order: one for each schema version from
/// [`MIGRATION_FLOOR`] to `SAVE_SCHEMA_VERSION - 1`.
pub const STEPS: &[Step] = &[
    Step {
        from: 1,
        what: "an object a script hid and a follow action are saved, each left out while there is none",
        payload: unchanged,
        world: None,
        content_digests: false,
    },
    Step {
        from: 2,
        what: "an entity keeps the looping clip a script left it in, left out while there is none",
        payload: unchanged,
        world: None,
        content_digests: false,
    },
];

/// A set of migration steps: this build's ([`Migrations::BUILD`]) or a
/// test's.
#[derive(Debug, Clone, Copy)]
pub struct Migrations<'a> {
    /// The oldest schema version migrated.
    pub floor: u32,
    /// The schema version migrated to.
    pub current: u32,
    /// The steps, in order.
    pub steps: &'a [Step],
}

impl Migrations<'static> {
    /// This build's steps.
    pub const BUILD: Self = Self {
        floor: MIGRATION_FLOOR,
        current: SAVE_SCHEMA_VERSION,
        steps: STEPS,
    };
}

/// What a restore migrated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migrated {
    /// The save's schema version.
    pub from: u32,
    /// This build's.
    pub to: u32,
    /// Each step's `what`, in order.
    pub steps: Vec<&'static str>,
    /// True when a step changed how content digests are computed, so the
    /// content was taken as bringing forward takes it.
    pub content_digests: bool,
}

impl Migrated {
    /// The note a frontend shows and a log records.
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "migrated from save schema {} to {} ({} step{})",
            self.from,
            self.to,
            self.steps.len(),
            if self.steps.len() == 1 { "" } else { "s" }
        )
    }
}

impl Migrations<'_> {
    /// True when a save of schema version `protocol` restores under this set:
    /// the current one, or one it migrates from.
    #[must_use]
    pub fn accepts(&self, protocol: u32) -> bool {
        protocol == self.current || self.plan(protocol).is_ok()
    }

    /// The steps from `found` to the current schema version.
    ///
    /// # Errors
    ///
    /// [`RestoreError::Schema`] for a schema version below the floor or above
    /// the current one; [`RestoreError::Migration`] when a step is missing
    /// (a registry fault the tests catch).
    pub fn plan(&self, found: u32) -> Result<Vec<&Step>, RestoreError> {
        if found < self.floor || found > self.current {
            return Err(RestoreError::Schema {
                found,
                supported: self.current,
            });
        }
        let mut out = Vec::new();
        for from in found..self.current {
            let step = self.steps.iter().find(|s| s.from == from).ok_or_else(|| {
                RestoreError::Migration {
                    from,
                    why: "no step is registered for this schema version".into(),
                }
            })?;
            out.push(step);
        }
        Ok(out)
    }

    /// Migrates a payload of schema version `found`: the rewritten bytes and the
    /// steps taken. The payload of the current version is returned as it
    /// is, with no step.
    ///
    /// # Errors
    ///
    /// As [`plan`](Self::plan); [`RestoreError::Decode`] when the payload
    /// is not a CSB blob; [`RestoreError::Migration`] when a step refuses.
    pub fn payload(
        &self,
        found: u32,
        payload: &[u8],
    ) -> Result<(Vec<u8>, Vec<&Step>), RestoreError> {
        let steps = self.plan(found)?;
        if steps.is_empty() {
            return Ok((payload.to_vec(), steps));
        }
        let mut tree = csb::to_value(payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
        for step in &steps {
            (step.payload)(&mut tree).map_err(|why| RestoreError::Migration {
                from: step.from,
                why,
            })?;
        }
        let bytes = csb::from_value(&tree).map_err(|e| RestoreError::Migration {
            from: self.current.saturating_sub(1),
            why: format!("the migrated payload does not encode: {e}"),
        })?;
        Ok((bytes, steps))
    }
}

/// Runs the steps' world hooks on `world` and every kept world.
pub(crate) fn fix_worlds(world: &mut World, steps: &[&Step]) -> Result<(), RestoreError> {
    for step in steps {
        let Some(hook) = step.world else { continue };
        let mut stack: Vec<&mut World> = vec![world];
        while let Some(w) = stack.pop() {
            hook(w).map_err(|why| RestoreError::Migration {
                from: step.from,
                why,
            })?;
            stack.extend(w.transit.kept.values_mut().map(std::sync::Arc::make_mut));
        }
    }
    Ok(())
}

/// Helpers for writing a step's payload rewrite.
pub mod tree {
    use super::CsbValue;

    /// The world tree of a payload (`world`).
    #[must_use]
    pub fn world_mut(payload: &mut CsbValue) -> Option<&mut CsbValue> {
        payload.field_mut("world")
    }

    /// Calls `f` on the current world's tree and on every kept world's
    /// (`transit.kept`, recursively): a change to world state must reach
    /// the modules the party left too.
    ///
    /// # Errors
    ///
    /// The first error `f` returns, or a payload with no world.
    pub fn each_world(
        payload: &mut CsbValue,
        f: &mut dyn FnMut(&mut CsbValue) -> Result<(), String>,
    ) -> Result<(), String> {
        let world = world_mut(payload).ok_or("the payload has no world")?;
        visit(world, f)
    }

    fn visit(
        world: &mut CsbValue,
        f: &mut dyn FnMut(&mut CsbValue) -> Result<(), String>,
    ) -> Result<(), String> {
        f(world)?;
        if let Some(CsbValue::Map(kept)) = world.path_mut(&["transit", "kept"]) {
            for (_, w) in kept {
                visit(w, f)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rename(v: &mut CsbValue) -> Result<(), String> {
        tree::each_world(v, &mut |w| {
            if w.rename_field("old", "new") {
                Ok(())
            } else {
                Err("no field `old`".into())
            }
        })
    }

    const TWO: &[Step] = &[
        Step {
            from: 10,
            what: "rename",
            payload: rename,
            world: None,
            content_digests: false,
        },
        Step {
            from: 11,
            what: "nothing",
            payload: unchanged,
            world: None,
            content_digests: false,
        },
    ];

    const SET: Migrations<'static> = Migrations {
        floor: 10,
        current: 12,
        steps: TWO,
    };

    #[test]
    fn the_registry_covers_every_schema_version_from_the_floor() {
        let b = Migrations::BUILD;
        assert!(b.floor <= b.current, "the floor is not above this build");
        for (i, from) in (b.floor..b.current).enumerate() {
            let step = b.steps.get(i).unwrap_or_else(|| {
                panic!(
                    "save schema {from} has no migration step: a schema bump must register one in \
                     world_save::migrate::STEPS (ADR-0055 decision 3, ADR-0068)"
                )
            });
            assert_eq!(step.from, from, "steps are in schema order, one each");
            assert!(!step.what.is_empty());
        }
        assert_eq!(
            b.steps.len(),
            (b.current - b.floor) as usize,
            "a step for a schema version this build does not reach"
        );
    }

    #[test]
    fn a_plan_runs_from_the_save_to_the_build() {
        assert_eq!(SET.plan(10).expect("plan").len(), 2);
        assert_eq!(SET.plan(11).expect("plan").len(), 1);
        assert!(SET.plan(12).expect("plan").is_empty());
        assert!(SET.accepts(10) && SET.accepts(12));
        for refused in [9, 13] {
            assert!(!SET.accepts(refused));
            assert_eq!(
                SET.plan(refused).map(|_| ()),
                Err(RestoreError::Schema {
                    found: refused,
                    supported: 12
                })
            );
        }
    }

    #[test]
    fn a_gap_in_the_steps_is_a_migration_error() {
        let gap = Migrations {
            floor: 10,
            current: 13,
            steps: TWO,
        };
        let e = gap.plan(10).map(|_| ()).expect_err("gap");
        assert_eq!(e.code(), "migration:12");
    }

    #[test]
    fn steps_rewrite_every_world_and_a_refusing_step_names_itself() {
        let kept = CsbValue::Struct(vec![("old".into(), CsbValue::U(2))]);
        let world = CsbValue::Struct(vec![
            ("old".into(), CsbValue::U(1)),
            (
                "transit".into(),
                CsbValue::Struct(vec![(
                    "kept".into(),
                    CsbValue::Map(vec![(CsbValue::Str("m".into()), kept)]),
                )]),
            ),
        ]);
        let payload = CsbValue::Struct(vec![("world".into(), world)]);
        let bytes = csb::from_value(&payload).expect("encodes");
        let (out, steps) = SET.payload(10, &bytes).expect("migrates");
        assert_eq!(steps.len(), 2);
        let tree = csb::to_value(&out).expect("decodes");
        assert_eq!(tree.path(&["world", "new"]), Some(&CsbValue::U(1)));
        let CsbValue::Map(kept) = tree.path(&["world", "transit", "kept"]).expect("kept") else {
            panic!("kept is a map");
        };
        assert_eq!(kept[0].1.field("new"), Some(&CsbValue::U(2)));
        // Run again on the migrated payload: the field is gone, the step refuses.
        let e = SET.payload(10, &out).map(|_| ()).expect_err("refuses");
        assert_eq!(e.code(), "migration:10");
        assert!(e.to_string().contains("no field `old`"), "{e}");
    }
}
