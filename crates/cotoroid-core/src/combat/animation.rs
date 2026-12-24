// SPDX-License-Identifier: GPL-3.0-or-later

//! Combat animation catalog, defender reaction selection, arbitration, and
//! paired melee choreography (ADR-0036).

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{ReactionKind, ReactionSkippedReason};
use serde::Serialize;

use crate::script::animation::ModelAnimations;

/// Why an animation clip was selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionReason {
    /// Selected from authored content (`animations.2da` / `combatanimations.2da`).
    Authored,
    /// Selected from conservative generic fallback list.
    GenericFallback,
    /// Default fallback when no candidate was in model library.
    ModelFallback,
}

/// A parsed reaction mapping row from `combatanimations.2da`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct CombatAnimationEntry {
    /// Number of hits this attack animation generates.
    pub hits: u8,
    /// Target damage reaction clip names per defender wield (0..=9).
    pub damage: [Option<String>; 10],
    /// Target dodge reaction clip names per defender wield (0..=9).
    pub dodge: [Option<String>; 10],
    /// Target parry reaction clip names per defender wield (0..=9).
    pub parry: [Option<String>; 10],
}

/// Authoritative catalog of combat attack animations and defender reactions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CombatAnimationCatalog {
    /// Mapping from lowercase attacker clip name to reaction row.
    entries: BTreeMap<String, CombatAnimationEntry>,
    /// (ADR-0031 amendment 8) The `name` column of
    /// `animations.2da` by row index: lowercase clip name, `None` for an
    /// empty cell (`****`). `CutsceneAttack` takes a row of this table.
    row_names: Vec<Option<String>>,
    /// The rows whose `looping` cell is set. Read from the same table as the
    /// names, so it is left out of the content digest.
    looping_rows: std::collections::BTreeSet<usize>,
}

impl CombatAnimationCatalog {
    /// The clip name of `animations.2da` row `row` (`None`: no such row, or
    /// the row has no name).
    #[must_use]
    pub fn row_name(&self, row: i32) -> Option<&str> {
        let index = usize::try_from(row).ok()?;
        self.row_names.get(index)?.as_deref()
    }

    /// Whether the clip of `animations.2da` row `row` loops.
    #[must_use]
    pub fn row_loops(&self, row: i32) -> bool {
        usize::try_from(row).is_ok_and(|r| self.looping_rows.contains(&r))
    }

    /// Test and custom setup: the rows whose clip loops.
    pub fn set_looping_rows<I: IntoIterator<Item = usize>>(&mut self, rows: I) {
        self.looping_rows = rows.into_iter().collect();
    }

    /// Whether the table of row names was loaded (`animations.2da` was read).
    #[must_use]
    pub fn has_row_names(&self) -> bool {
        !self.row_names.is_empty()
    }

    /// The row names, by row index (the content digest reads them).
    #[must_use]
    pub fn row_names(&self) -> &[Option<String>] {
        &self.row_names
    }

    /// Test and custom setup: the names of the rows of `animations.2da`, by
    /// row index.
    pub fn set_row_names<I: IntoIterator<Item = Option<String>>>(&mut self, names: I) {
        self.row_names = names
            .into_iter()
            .map(|n| n.map(|n| n.trim().to_ascii_lowercase()))
            .collect();
    }

    /// Build catalog from `animations.2da` and `combatanimations.2da`.
    #[must_use]
    pub fn from_twodas(animations: &TwoDa, combat_animations: &TwoDa) -> Self {
        // Step 1: index animations.2da by row index and by label.
        let mut index_to_name: BTreeMap<usize, String> = BTreeMap::new();
        let mut label_to_name: BTreeMap<String, String> = BTreeMap::new();

        for (idx, row) in animations.rows.iter().enumerate() {
            if let Some(name) = animations.cell_by_name(idx, "name") {
                let trimmed = name.trim().to_ascii_lowercase();
                if !trimmed.is_empty() && trimmed != "****" {
                    index_to_name.insert(idx, trimmed.clone());
                    label_to_name.insert(row.label.trim().to_ascii_lowercase(), trimmed);
                }
            }
        }

        // Helper to resolve an animations.2da cell reference.
        let resolve_anim = |cell_str: &str| -> Option<String> {
            let s = cell_str.trim().to_ascii_lowercase();
            if s.is_empty() || s == "****" {
                return None;
            }
            if let Some(name) = label_to_name.get(&s) {
                return Some(name.clone());
            }
            if let Ok(num) = s.parse::<usize>()
                && let Some(name) = index_to_name.get(&num)
            {
                return Some(name.clone());
            }
            None
        };

        // Step 2: parse combatanimations.2da rows.
        let mut entries: BTreeMap<String, CombatAnimationEntry> = BTreeMap::new();

        for (combat_idx, row) in combat_animations.rows.iter().enumerate() {
            // Find attacker animation name for this row.
            let attacker_clip = label_to_name
                .get(&row.label.trim().to_ascii_lowercase())
                .cloned()
                .or_else(|| index_to_name.get(&combat_idx).cloned());

            let Some(attacker_name) = attacker_clip else {
                continue;
            };

            let hits = combat_animations
                .cell_by_name(combat_idx, "hits")
                .and_then(|h| h.trim().parse::<u8>().ok())
                .unwrap_or(0);

            let mut damage: [Option<String>; 10] = Default::default();
            let mut dodge: [Option<String>; 10] = Default::default();
            let mut parry: [Option<String>; 10] = Default::default();

            for w in 0..=9 {
                let dmg_col = format!("damage{w}");
                let ddg_col = format!("dodge{w}");
                let pry_col = format!("parry{w}");

                damage[w] = combat_animations
                    .cell_by_name(combat_idx, &dmg_col)
                    .and_then(&resolve_anim);
                dodge[w] = combat_animations
                    .cell_by_name(combat_idx, &ddg_col)
                    .and_then(&resolve_anim);
                parry[w] = combat_animations
                    .cell_by_name(combat_idx, &pry_col)
                    .and_then(&resolve_anim);
            }

            entries.insert(
                attacker_name,
                CombatAnimationEntry {
                    hits,
                    damage,
                    dodge,
                    parry,
                },
            );
        }

        let row_names = (0..animations.rows.len())
            .map(|idx| {
                animations
                    .cell_by_name(idx, "name")
                    .map(|n| n.trim().to_ascii_lowercase())
                    .filter(|n| !n.is_empty() && n != "****")
            })
            .collect();

        let looping_rows = (0..animations.rows.len())
            .filter(|idx| {
                animations
                    .cell_by_name(*idx, "looping")
                    .is_some_and(|v| v.trim() == "1")
            })
            .collect();

        Self {
            entries,
            row_names,
            looping_rows,
        }
    }

    /// Insert or override a reaction entry for an attack clip (test and custom setup).
    pub fn insert_entry(&mut self, clip: &str, entry: CombatAnimationEntry) {
        self.entries.insert(clip.to_ascii_lowercase(), entry);
    }

    /// Returns the parsed entries in the catalog.
    #[must_use]
    pub fn entries(&self) -> &BTreeMap<String, CombatAnimationEntry> {
        &self.entries
    }

    /// Select an outcome-appropriate reaction clip for a defender.
    pub fn select_reaction(
        &self,
        attack_clip: &str,
        defender_wield: u8,
        is_hit: bool,
        defender_anims: Option<&ModelAnimations>,
        is_simple_creature: bool,
    ) -> Result<(String, ReactionKind, SelectionReason), ReactionSkippedReason> {
        let wield_idx = usize::from(defender_wield.min(9));
        let entry = self.entries.get(attack_clip);

        if is_hit {
            // Hit / Critical / Automatic hit -> Damage reaction
            if let Some(e) = entry
                && let Some(ref clip) = e.damage[wield_idx]
                && defender_anims.is_none_or(|m| m.contains(clip))
            {
                return Ok((
                    clip.clone(),
                    ReactionKind::Damage,
                    SelectionReason::Authored,
                ));
            }

            // Fallback generic damage reaction
            let fallback = if is_simple_creature {
                "cdamages".to_string()
            } else {
                format!("g{defender_wield}d1")
            };
            if defender_anims.is_none_or(|m| m.contains(&fallback)) {
                return Ok((
                    fallback,
                    ReactionKind::Damage,
                    SelectionReason::GenericFallback,
                ));
            }
            Err(ReactionSkippedReason::MissingClip)
        } else {
            // Miss -> Parry (if eligible) or Dodge
            if let Some(e) = entry
                && e.hits == 1
                && matches!(defender_wield, 2..=4)
                && let Some(ref clip) = e.parry[wield_idx]
                && defender_anims.is_none_or(|m| m.contains(clip))
            {
                return Ok((clip.clone(), ReactionKind::Parry, SelectionReason::Authored));
            }

            if let Some(e) = entry
                && let Some(ref clip) = e.dodge[wield_idx]
                && defender_anims.is_none_or(|m| m.contains(clip))
            {
                return Ok((clip.clone(), ReactionKind::Dodge, SelectionReason::Authored));
            }

            // Fallback generic dodge reaction
            let fallback = if is_simple_creature {
                "cdodgeg".to_string()
            } else {
                format!("g{defender_wield}g1")
            };
            if defender_anims.is_none_or(|m| m.contains(&fallback)) {
                return Ok((
                    fallback,
                    ReactionKind::Dodge,
                    SelectionReason::GenericFallback,
                ));
            }
            Err(ReactionSkippedReason::MissingClip)
        }
    }

    /// The response a scripted blow that lands (`CutsceneAttack`, a hit,
    /// critical or automatic-hit result) gets from a defender of `defender_wield`:
    /// the table's **parry** column, which holds the ready loop or the
    /// parry pose of the pairing, never the damage column's flinch.
    /// `None` when the attack clip has no
    /// parry entry for that wield, or the defender's model lacks the clip;
    /// the caller then takes the ordinary damage reaction.
    #[must_use]
    pub fn select_scripted_hit_reaction(
        &self,
        attack_clip: &str,
        defender_wield: u8,
        defender_anims: Option<&ModelAnimations>,
    ) -> Option<(String, ReactionKind, SelectionReason)> {
        let wield_idx = usize::from(defender_wield.min(9));
        let clip = self.entries.get(attack_clip)?.parry[wield_idx].as_ref()?;
        defender_anims
            .is_none_or(|m| m.contains(clip))
            .then(|| (clip.clone(), ReactionKind::Parry, SelectionReason::Authored))
    }

    /// The pose of a defender of wield 2..=4 who deflects a bolt:
    /// the attack clip's parry column, else its dodge column, else the generic
    /// `g<wield>g1`. It is always a [`ReactionKind::Parry`] so a frontend draws
    /// the deflection. `None` when the defender's model has none of them.
    #[must_use]
    pub fn select_deflection(
        &self,
        attack_clip: &str,
        defender_wield: u8,
        defender_anims: Option<&ModelAnimations>,
    ) -> Option<(String, ReactionKind, SelectionReason)> {
        let w = usize::from(defender_wield.min(9));
        let has = |c: &str| defender_anims.is_none_or(|m| m.contains(c));
        let entry = self.entries.get(attack_clip);
        if let Some(e) = entry {
            for clip in [&e.parry[w], &e.dodge[w]].into_iter().flatten() {
                if has(clip) {
                    return Some((clip.clone(), ReactionKind::Parry, SelectionReason::Authored));
                }
            }
        }
        let fallback = format!("g{defender_wield}g1");
        has(&fallback).then_some((
            fallback,
            ReactionKind::Parry,
            SelectionReason::GenericFallback,
        ))
    }

    /// Check whether an attack clip has a mapped reaction for defender wield.
    #[must_use]
    pub fn has_reaction_mapping(&self, attack_clip: &str, defender_wield: u8) -> bool {
        let w = usize::from(defender_wield.min(9));
        self.entries
            .get(attack_clip)
            .is_some_and(|e| e.damage[w].is_some() || e.dodge[w].is_some() || e.parry[w].is_some())
    }
}

#[cfg(test)]
mod deflection_tests {
    use super::*;

    #[test]
    fn a_deflection_takes_the_parry_then_dodge_column_then_the_generic_pose() {
        let mut catalog = CombatAnimationCatalog::default();
        // Nothing authored: the generic pose of the defender's wield, as a Parry.
        assert_eq!(
            catalog.select_deflection("b5a1", 2, None),
            Some((
                "g2g1".to_owned(),
                ReactionKind::Parry,
                SelectionReason::GenericFallback
            ))
        );
        let entry = CombatAnimationEntry {
            hits: 1,
            damage: std::array::from_fn(|_| None),
            dodge: std::array::from_fn(|_| Some("dodge".to_owned())),
            parry: std::array::from_fn(|_| None),
        };
        catalog.insert_entry("b5a1", entry.clone());
        let (clip, kind, _) = catalog.select_deflection("b5a1", 3, None).expect("dodge");
        assert_eq!((clip.as_str(), kind), ("dodge", ReactionKind::Parry));
        let mut with_parry = entry;
        with_parry.parry = std::array::from_fn(|_| Some("parry".to_owned()));
        catalog.insert_entry("b5a1", with_parry);
        let (clip, kind, _) = catalog.select_deflection("b5a1", 3, None).expect("parry");
        assert_eq!((clip.as_str(), kind), ("parry", ReactionKind::Parry));
    }
}
