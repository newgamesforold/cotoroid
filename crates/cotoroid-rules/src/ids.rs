// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed row ids.
//!
//! Every id is the **zero-based row index** into the table it names. Nothing in
//! this crate knows what row 0 of `classes` or `feat` "is": the meaning of an
//! id comes from the owner's tables at run time (AGENTS.md rule 7). Script
//! constants such as `CLASS_TYPE_*` are the registry's business, not ours.

use std::fmt;

macro_rules! row_id {
    ($(#[$doc:meta])* $name:ident, $table:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize)]
        pub struct $name(pub u32);

        impl $name {
            /// The row index as a `usize`.
            #[must_use]
            pub fn index(self) -> usize {
                self.0 as usize
            }

            /// Builds an id from a row index; `None` when it does not fit.
            #[must_use]
            pub fn from_index(index: usize) -> Option<Self> {
                u32::try_from(index).ok().map(Self)
            }

            /// The id for a cell value (a possibly negative integer). `None`
            /// for negative values, which the tables use for "none".
            #[must_use]
            pub fn from_cell(value: i32) -> Option<Self> {
                u32::try_from(value).ok().map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($table, "[{}]"), self.0)
            }
        }
    };
}

row_id!(
    /// A row of `classes`.
    ClassId,
    "classes"
);
row_id!(
    /// A row of `feat`.
    FeatId,
    "feat"
);
row_id!(
    /// A row of `skills`.
    SkillId,
    "skills"
);
row_id!(
    /// A row of `baseitems`.
    BaseItemId,
    "baseitems"
);
row_id!(
    /// A row of `racialtypes`.
    RacialTypeId,
    "racialtypes"
);
row_id!(
    /// A row of `appearance`.
    AppearanceId,
    "appearance"
);
row_id!(
    /// A row of `spells` (Force powers).
    SpellId,
    "spells"
);
row_id!(
    /// A row of `creaturesize`.
    CreatureSizeId,
    "creaturesize"
);

/// One class and the number of levels taken in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub struct ClassLevel {
    /// The class.
    pub class: ClassId,
    /// Levels in that class (0 contributes nothing).
    pub levels: u32,
}

impl ClassLevel {
    /// Builds a class-level pair.
    #[must_use]
    pub const fn new(class: ClassId, levels: u32) -> Self {
        Self { class, levels }
    }
}
