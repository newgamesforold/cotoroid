// SPDX-License-Identifier: GPL-3.0-or-later

//! What an ordinary death leaves on a body (ADR-0026 amendment 51).
//!
//! Death ends every lasting effect except the cutscene states, the effects
//! worn items give (amendment 38) and the kinds `removefxondeath.2da` names.
//! Despite its name the table lists what **stays**: the disguise and the
//! beams. Its beam row also covers the visual effects whose look is one of
//! the game's fixed beam looks (`GameTraits::beam_looks`). A spared effect
//! keeps its own duration: it runs out on the body as it would have on the
//! living creature.

use cotoroid_formats::twoda::TwoDa;

use super::kind::EffectKind;
use crate::world::World;

/// The `effecttype` number of a beam in `removefxondeath.2da`.
const TYPE_BEAM: i32 = 21;
/// The `effecttype` number of a disguise in `removefxondeath.2da`.
const TYPE_DISGUISE: i32 = 62;

/// `removefxondeath.2da` (content, read at module load, never saved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathSpares {
    /// A disguise stays on the body.
    pub disguise: bool,
    /// Beams stay, and the visual effects with a beam look.
    pub beams: bool,
}

impl Default for DeathSpares {
    /// What both games' tables say, for content without the table.
    fn default() -> Self {
        Self {
            disguise: true,
            beams: true,
        }
    }
}

impl DeathSpares {
    /// The table's rows by their `effecttype`. A type other than the two
    /// above spares nothing.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let names = |wanted: i32| {
            (0..table.row_count()).any(|row| {
                table
                    .cell_by_name(row, "effecttype")
                    .and_then(|v| v.trim().parse::<i32>().ok())
                    == Some(wanted)
            })
        };
        Self {
            disguise: names(TYPE_DISGUISE),
            beams: names(TYPE_BEAM),
        }
    }
}

impl World {
    /// Whether an ordinary death ends an effect of this kind. What worn items
    /// give is spared by the caller, which knows the effect and not only its
    /// kind.
    #[must_use]
    pub fn ends_at_death(&self, kind: &EffectKind) -> bool {
        let spares = self.death_spares.unwrap_or_default();
        match kind {
            EffectKind::Disguise { .. } => !spares.disguise,
            EffectKind::Beam { .. } => !spares.beams,
            EffectKind::Visual { vfx } => {
                !(spares.beams && self.game.traits().beam_looks.contains(vfx))
            }
            _ => !kind.is_cutscene_state(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(types: &[&str]) -> TwoDa {
        let mut t = TwoDa::new(vec!["label".into(), "effecttype".into()]);
        for ty in types {
            t.push_row(vec![Some("syn".into()), Some((*ty).to_owned())]);
        }
        t
    }

    #[test]
    fn the_table_names_what_stays_by_its_type_numbers() {
        assert_eq!(
            DeathSpares::from_twoda(&table(&["62", "21"])),
            DeathSpares::default()
        );
        assert_eq!(
            DeathSpares::from_twoda(&table(&["21", "7", "x"])),
            DeathSpares {
                disguise: false,
                beams: true
            }
        );
        assert_eq!(
            DeathSpares::from_twoda(&table(&[])),
            DeathSpares {
                disguise: false,
                beams: false
            }
        );
    }
}
