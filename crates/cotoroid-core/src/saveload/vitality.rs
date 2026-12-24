// SPDX-License-Identifier: GPL-3.0-or-later
//! The maximum hit points and Force points an original save states beside the
//! ones this world derives (`specs/saves.md` section 12.5).
//!
//! The original writes both maximums as it computed them (abilities, levels,
//! feats, worn items, bonus Force points), so each saved creature is an
//! answer our derivation can be measured against. Nothing is applied from
//! here: the comparison is a report, numbers only.

use crate::world::World;
use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_protocol::{EntityId, EntityKind};

/// Whose figures a [`VitalityCheck`] compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VitalityRole {
    /// The creature the save's player list names.
    Player,
    /// A party member.
    Member,
    /// Any other saved creature of the module.
    Other,
}

impl VitalityRole {
    /// A stable name for reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Member => "member",
            Self::Other => "other",
        }
    }
}

/// One creature's saved and derived maximums.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VitalityCheck {
    /// Whose.
    pub role: VitalityRole,
    /// The character level.
    pub level: i32,
    /// `MaxHitPoints` of the save.
    pub saved_hit_points: i32,
    /// Our derived maximum hit points.
    pub hit_points: i32,
    /// `MaxForcePoints` of the save.
    pub saved_force: i32,
    /// Our derived maximum Force points.
    pub force: i32,
}

/// Compares the player and every saved creature in the world. A creature
/// whose struct lacks either maximum is left out.
pub(crate) fn measure(
    world: &World,
    saved_git: Option<&Gff>,
    player: &Struct,
) -> Vec<VitalityCheck> {
    let mut targets: Vec<(EntityId, &Struct)> = Vec::new();
    if let Some(id) = world.player() {
        targets.push((id, player));
    }
    let list = saved_git
        .and_then(|g| g.root.get_list("Creature List"))
        .unwrap_or(&[]);
    if let Some(view) = world.module_view() {
        for d in view
            .entities
            .iter()
            .filter(|d| d.kind == EntityKind::Creature)
        {
            if let Some(s) = d
                .git_index
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| list.get(i))
            {
                targets.push((d.id, s));
            }
        }
    }
    let get = |s: &Struct, l: &str| s.get_integer(l).and_then(|v| i32::try_from(v).ok());
    targets
        .into_iter()
        .filter_map(|(id, s)| {
            let (hit_points, force) = world.max_vitality(id)?;
            Some(VitalityCheck {
                role: if world.player() == Some(id) {
                    VitalityRole::Player
                } else if world.control.in_party(id) {
                    VitalityRole::Member
                } else {
                    VitalityRole::Other
                },
                level: world.sheet(id)?.hit_dice(),
                saved_hit_points: get(s, "MaxHitPoints")?,
                hit_points,
                saved_force: get(s, "MaxForcePoints")?,
                force,
            })
        })
        .collect()
}
