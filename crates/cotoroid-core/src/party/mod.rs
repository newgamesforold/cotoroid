// SPDX-License-Identifier: GPL-3.0-or-later

//! The party (ADR-0027, `specs/party.md`): up to three active members, the
//! available NPCs of the party table, the leader, solo mode, the follow
//! default and the members' journey through transitions and saves.
//!
//! The roster of active members and the leader are the control state
//! ([`crate::control::ControlState`], ADR-0014); this module adds the party
//! **table** (an NPC id per available companion, with the creature that
//! stands for it in the loaded module) and everything that acts on both.
//!
//! | File | What |
//! |---|---|
//! | `ops.rs` | add, remove, leader, solo, the destroyed member, the view |
//! | `bash.rs` | idle companions join the leader's bash (ADR-0030 amendment 15) |
//! | `follow.rs` | the party phase: succession and the follow default |
//! | `carry.rs` | members through a module transition (ADR-0023) |
//! | `saved.rs` | the party table of an original save (ADR-0021) |
//! | `selection.rs` | the party selection screen (ADR-0027 amendment 1) |
//! | `spawn.rs` | creatures made from a template: the spawn kits (amendment 1) |
//! | `puppets.rs` | the puppet table of KotOR II (provisional) |
//!
//! Nothing here names a module, tag, resref or companion of the game: an NPC
//! id is a slot number, and which slot is which companion is content.

mod alignment_story;
mod bash;
mod carry;
mod escort;
mod follow;
mod influence;
mod level_global;
mod ops;
mod puppets;
mod saved;
mod selection;
pub(crate) mod spawn;

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::EntityId;
use serde::{Deserialize, Serialize};

pub(crate) use carry::Arriving;
pub use escort::ESCORT_GRACE_TICKS;
pub use follow::{
    FOLLOW_FAR_MM, FOLLOW_NEAR_MM, FOLLOW_REPLAN_TICKS, FOLLOW_SNAP_MM, FOLLOW_START_MM,
    FOLLOW_STOP_MM, FORMATION_BACK_MM, FORMATION_SIDE_MM, follow_scaled_speed, formation_point,
    offset_point,
};
pub use influence::{
    INFLUENCE_RANGE, INFLUENCE_SLOTS, INFLUENCE_UNSET, drifted_alignment, prestige_tier,
};
pub use ops::PartyRefusal;
pub(crate) use puppets::SavedPuppet;
pub use puppets::{DEFAULT_PUPPET_RANGE_MM, MAX_PUP_ID, Puppet};
pub(crate) use saved::{
    PreparedParty, PreparedPuppet, Standing, apply_saved, bench_saved, creature_list, prepare_saved,
};
pub(crate) use selection::is_screen_command;
pub use selection::{MAX_PICKS, PartyScreen, choice_refusal_name};
pub use spawn::{SpawnRefusal, spawn_refusal_name};

/// The most active members, the player included (ADR-0027 decision 1).
pub const MAX_PARTY: usize = 3;

/// The NPC id of the player character (`NPC_PLAYER` of the engine
/// interface).
pub const NPC_PLAYER: i32 = -1;

/// The highest NPC id the table accepts. The original's `PARTYTABLE.res` has
/// nine slots; the limit is looser so a profile with more companions works
/// (ADR-0027 decision 1).
pub const MAX_NPC_ID: i32 = 31;

/// One available NPC of the party table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcSlot {
    /// The creature template (lowercase) the slot was made from
    /// (`AddAvailableNPCByTemplate`, or the template of the creature that
    /// joined), when known.
    pub template: Option<String>,
    /// The NPC may be picked for the party (`SetNPCSelectability`).
    pub selectable: bool,
    /// The creature that stands for the NPC in the loaded module.
    pub entity: Option<EntityId>,
    /// `SaveNPCState` was called for the NPC. Left out
    /// of a save while `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub state_saved: bool,
}

/// The player character a script switched to (ADR-0027 amendment 15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switched {
    /// The NPC id switched to.
    pub npc: i32,
    /// Its creature: the player character until the switch back.
    pub entity: EntityId,
    /// The party before the switch, in order.
    pub members: Vec<EntityId>,
    /// The leader before the switch.
    pub leader: Option<EntityId>,
    /// (ADR-0027 amendment 36, KotOR II) The handle the main character set
    /// aside had in this module: a script still holds it (`GetEnteringObject`)
    /// and asks for its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<EntityId>,
}

/// Party counters (tooling; not part of the determinism hash).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartyStats {
    /// Members that joined (`AddPartyMember`).
    pub joined: u64,
    /// Members that left, by reason (`removed`, `destroyed`).
    pub left: BTreeMap<String, u64>,
    /// `AddPartyMember` calls refused, by reason.
    pub refused: BTreeMap<String, u64>,
    /// Leader changes, by cause (`command`, `script`, `succession`).
    pub leader_changes: BTreeMap<String, u64>,
    /// `SetLeader` commands and `SetPartyLeader` calls refused, by reason.
    pub leader_refused: BTreeMap<String, u64>,
    /// Solo mode switches.
    pub solo_changes: u64,
    /// Available NPCs added and removed.
    pub npcs_added: u64,
    /// Available NPCs removed.
    pub npcs_removed: u64,
    /// Follow paths planned (a member set out or replanned).
    pub follow_plans: u64,
    /// Follow plans that went to the leader's own position because the
    /// formation point could not be reached.
    pub follow_fallbacks: u64,
    /// Follow plans that found no path at all.
    pub follow_unreachable: u64,
    /// Follow paths ended because the member came close enough.
    pub follow_stops: u64,
    /// Followers put back on the walkable mesh after standing off it.
    pub follow_snaps: u64,
    /// Ticks in which a follow was held back, by reason (`queue`,
    /// `conversation`, `solo`, `dead`, `not_commandable`, `other_movement`).
    pub follow_held: BTreeMap<String, u64>,
    /// Companions that joined the leader's bash (ADR-0030 amendment 15).
    pub bash_joins: u64,
    /// Joined bashes ended because the leader stopped bashing that object.
    pub bash_join_ends: u64,
    /// Members that travelled through a transition.
    pub carried: u64,
    /// Members that arrived in a module through a transition.
    pub arrived: u64,
    /// Programs a transition copied into the new module's engine so the
    /// members' scripts still run.
    pub programs_carried: u64,
    /// Member hooks whose script is not loaded in the new module (dropped
    /// from the member).
    pub hooks_dropped: u64,
    /// `SpawnAvailableNPC` calls answered with `OBJECT_INVALID` (no such
    /// slot, no template, no spawn kit).
    pub spawn_unavailable: u64,
    /// Creatures made from a spawn kit (the screen and `SpawnAvailableNPC`).
    pub spawned: u64,
    /// Spawns refused, by reason (`no_kit`, `no_scripts`, `no_template`).
    pub spawn_refused: BTreeMap<String, u64>,
    /// Spawn kits built at module load.
    pub kits_built: u64,
    /// Templates a script names whose kit could not be built (the creature
    /// template is missing or unreadable).
    pub kits_failed: u64,
    /// Party selection screens asked for (`ShowPartySelectionGUI`).
    pub screens_requested: u64,
    /// Calls refused because a screen was already open.
    pub screens_busy: u64,
    /// Screens opened.
    pub screens_opened: u64,
    /// Screens confirmed by `ChooseParty`.
    pub screens_confirmed: u64,
    /// Screens closed by `CancelPartySelection`.
    pub screens_cancelled: u64,
    /// Forced NPCs dropped because the party table lacks the slot.
    pub forced_dropped: u64,
    /// Members the screen took out of the party and destroyed.
    pub screen_removed: u64,
    /// Members the screen kept as they were.
    pub screen_kept: u64,
    /// NPCs the screen joined to the party.
    pub screen_joined: u64,
    /// `ChooseParty` and `CancelPartySelection` commands, by outcome
    /// (`accepted`, `rejected:<reason>`).
    pub screen_commands: BTreeMap<String, u64>,
    /// Exit scripts run.
    pub exit_scripts_run: u64,
    /// Exit scripts that were not loaded, by name.
    pub exit_scripts_missing: BTreeMap<String, u64>,
    /// Routine calls that were refused or answered by a default, by
    /// routine name.
    pub routine_defaults: BTreeMap<String, u64>,
    /// Members and available NPCs a save start applied.
    pub saved_members: u64,
    /// Saved members that could not be built (no companion creature).
    pub saved_unbuilt: u64,
    /// Members the party screen left out and held.
    pub benched: u64,
    /// Of those, the ones who came back.
    pub benched_returned: u64,
    /// (ADR-0027 amendment 22) Switches back after the switched character
    /// went on to another module.
    pub switched_back_across: u64,
    /// (ADR-0027 amendment 23) Switches that set the main character aside
    /// at once (KotOR II).
    pub switched_aside: u64,
    /// (amendment 23) Worn items of a main character switched back to that
    /// could no longer be equipped in their slot and went to the pack.
    pub gear_unfitted: u64,
    /// "Influence gained" notices due: the
    /// core has no protocol event for a status-summary line, so they are
    /// counted here only.
    pub influence_gained: u64,
    /// "Influence lost" notices due.
    pub influence_lost: u64,
    /// (v46, ADR-0066) Influence notices a script held back
    /// (`SuppressStatusSummaryEntry`).
    pub influence_suppressed: u64,
    /// Times a `SetInfluence` stored 0 (achievement 37 in the
    /// original; achievements are not modelled).
    pub influence_zeroed: u64,
    /// Alignment drift calculations that wrote a companion
    /// alignment.
    pub influence_drifts: u64,
    /// Puppets made available (`AddAvailablePUPBy*`).
    pub puppets_added: u64,
    /// Puppets bound to an owner (`AssignPUP`).
    pub puppets_assigned: u64,
    /// Puppets set aside when their module was left.
    pub puppets_parked: u64,
    /// Follow paths planned for puppets.
    pub puppet_follow_plans: u64,
    /// Puppet follows that found no path.
    pub puppet_follow_unreachable: u64,
}

/// The party table of a world (ADR-0027 decision 1). The saved part is the
/// slots and the two AI numbers; the counters and the members in flight
/// are not saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartyState {
    pub(crate) slots: BTreeMap<i32, NpcSlot>,
    /// `PT_AISTATE` of a save (kept for the party AI routines).
    pub(crate) ai_style: i32,
    /// `PT_FOLLOWSTATE` of a save (kept, not interpreted).
    pub(crate) follow_state: i32,
    #[serde(skip)]
    pub(crate) stats: PartyStats,
    /// Members carried out of the module being left, waiting for the
    /// module entered to place them (a transition fills and empties it
    /// inside one tick).
    #[serde(skip)]
    pub(crate) arriving: Option<Arriving>,
    /// The party selection screen a script asked for, waiting or open
    /// (ADR-0027 amendment 1).
    #[serde(default)]
    pub(crate) screen: Option<selection::PartyScreen>,
    /// The exit script of a screen that closed, to run in the party phase.
    #[serde(default)]
    pub(crate) exit_pending: Option<String>,
    /// `SwitchPlayerCharacter` asked during a scene: the NPC id to take
    /// control of when the play context is the world again. Left
    /// out of a save while none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pending_switch: Option<i32>,
    /// (ADR-0027 amendment 43) The NPC ids added to the party while a switch
    /// waits: they join the party there is once the switch is done. Left out
    /// of a save while empty.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) joined_for_switch: BTreeSet<i32>,
    /// `SwitchPlayerCharacter` gave control to an NPC that was no member (the
    /// Leviathan escape): who plays now and the party to give back on
    /// `SwitchPlayerCharacter(-1)` (ADR-0027 amendment 15). Left out of a
    /// save while none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) switched: Option<Switched>,
    /// (ADR-0027 amendment 22) The player character left behind when a
    /// switched character went on to another module (KotOR II's T3-M4 on
    /// Peragus): what they were, to be put back on
    /// `SwitchPlayerCharacter(-1)`. Where the game sets the main character
    /// aside at the switch itself (KotOR II, amendment 23), it is kept from
    /// then. Left out of a save while none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) left_player: Option<Box<carry::MemberCarry>>,
    /// Members the party screen left out, by NPC id: they come back as they
    /// left (ADR-0027 amendment 10). Left out of a save while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) benched: BTreeMap<i32, carry::MemberCarry>,
    /// Companion influence by NPC id
    /// (`0..INFLUENCE_SLOTS`), 0..=100; an id with no entry holds
    /// [`INFLUENCE_UNSET`] (-1). Kept apart from the slots so it survives
    /// `RemoveAvailableNPC` and can be set before an NPC is available. Left
    /// out of a save while empty (every slot -1).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) influence: BTreeMap<i32, i32>,
    /// (provisional) The puppet table, by PUP id: kept
    /// apart from the NPC slots, so a puppet is no member and no companion.
    /// Left out of a save while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) puppets: BTreeMap<i32, Puppet>,
    /// The `swoopupgrade.2da` row equipped in each swoop slot
    /// (`PT_SWOOP1..3`). Left out of a save while all stock.
    #[serde(
        default,
        skip_serializing_if = "crate::minigame::SwoopEquipped::is_default"
    )]
    pub(crate) swoop_equipped: crate::minigame::SwoopEquipped,
    /// (v46, ADR-0066) Status-summary notices a script
    /// holds back (`SuppressStatusSummaryEntry`); each influence notice due
    /// uses one up. Left out of a save while 0. Part of the party table, so
    /// an area change keeps it.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub(crate) status_summary_suppressed: i32,
    /// (Amendment 45) The player's alignment was shifted and the script that
    /// follows the notice has not run yet. Left out of a save while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) alignment_notice: bool,
    /// `DisableMap(TRUE)` (`PT_DISABLEMAP`): the map does
    /// not open until a script allows it again. Left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) map_disabled: bool,
    /// The spawn kits built at module load, by template (content, read again
    /// at load; not saved).
    #[serde(skip)]
    pub(crate) kits: BTreeMap<String, std::sync::Arc<spawn::Kit>>,
    /// The template each NPC id is added by at a call site of
    /// `AddAvailableNPCByTemplate` with constant arguments in a loaded
    /// script (content, read again at load; not saved). A save start names
    /// the slots of its table after these (ADR-0027 amendment 5): the save
    /// does not say which template a slot was made from.
    #[serde(skip)]
    pub(crate) slot_hints: BTreeMap<i32, String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

impl PartyState {
    /// The slot of an NPC id.
    #[must_use]
    pub fn slot(&self, npc: i32) -> Option<&NpcSlot> {
        self.slots.get(&npc)
    }

    /// Every slot by NPC id.
    pub fn slots(&self) -> impl Iterator<Item = (i32, &NpcSlot)> {
        self.slots.iter().map(|(npc, slot)| (*npc, slot))
    }

    /// The NPC id whose creature is `entity`.
    #[must_use]
    pub fn npc_of(&self, entity: EntityId) -> Option<i32> {
        self.slots
            .iter()
            .find(|(_, s)| s.entity == Some(entity))
            .map(|(npc, _)| *npc)
    }

    /// The NPC id that `entity` is: the one whose creature it is, or the one a
    /// script switched to, whose slot no longer points at it where it became
    /// the player creature (ADR-0027 amendment 23). For what is shown of it.
    #[must_use]
    pub fn table_npc(&self, entity: EntityId) -> Option<i32> {
        self.npc_of(entity).or_else(|| {
            let switched = self.switched.as_ref()?;
            (switched.entity == entity).then_some(switched.npc)
        })
    }

    /// The party selection screen a script asked for, open or waiting.
    #[must_use]
    pub fn screen(&self) -> Option<&selection::PartyScreen> {
        self.screen.as_ref()
    }

    /// `GetPartyAIStyle`.
    #[must_use]
    pub fn ai_style(&self) -> i32 {
        self.ai_style
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> &PartyStats {
        &self.stats
    }
}

/// A stable snake-case name of a refusal (counters, CLI).
#[must_use]
pub const fn refusal_name(r: PartyRefusal) -> &'static str {
    match r {
        PartyRefusal::BadNpcId => "bad_npc_id",
        PartyRefusal::NotACreature => "not_a_creature",
        PartyRefusal::AlreadyMember => "already_member",
        PartyRefusal::NpcTaken => "npc_taken",
        PartyRefusal::Full => "full",
        PartyRefusal::Dead => "dead",
        PartyRefusal::NotAMember => "not_a_member",
    }
}

pub(crate) fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}
