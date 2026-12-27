// SPDX-License-Identifier: GPL-3.0-or-later

//! The party table of an original save (ADR-0027 decision 5, ADR-0021).
//!
//! `PARTYTABLE.res` lists the active members (`PT_MEMBERS`, each an NPC id =
//! a companion slot), the slots that are available (`PT_AVAIL_NPCS`), the
//! controlled character (`PT_CONTROLLED_NP`, -1 for the player), solo mode
//! and the AI numbers. A member's creature is **not** in the saved GIT: it
//! is the full creature struct of `AVAILNPCn.utc` in `SAVEGAME.sav`, which
//! carries its position and hit points like a GIT creature (observed on the
//! owner's Endar Spire save: counts and field names only).
//!
//! A save start therefore does two things around the ordinary module load:
//!
//! 1. [`prepare_saved`]: appends each member's struct to the overlay GIT's
//!    creature list (unless the GIT already holds a creature with the same
//!    tag), so the loader builds it like any saved creature, sheet and
//!    hooks included;
//! 2. [`apply_saved`]: after the load, joins those creatures to the party
//!    under their NPC ids, makes the other available slots available,
//!    applies the controlled character, solo mode and the AI numbers, and
//!    stands members whose struct had no position next to the player.
//!
//! When the save has no state for its module (an autosave written while the
//! party entered it), the same is done with the content's objects: the party
//! enters with the player ([`Standing::entering`]). Where the structs say the
//! members stood is a place in the module they left, so all of them stand
//! where a module change puts followers.
//!
//! A companion who is available and no member waits at the table: their
//! struct is built the same way, and [`bench_saved`] then takes them out of
//! the module again and onto the bench (ADR-0027 amendment 42), so a script or
//! the party screen can make them as they were. One whose tag the saved GIT
//! already holds stands in the module, and their slot points at them.
//!
//! A member whose companion struct is missing or whose creature the loader
//! dropped is counted, never faked. Items of members are not applied (the
//! saved-inventory loader does that).

use cotoroid_formats::gff::{FileType, Gff, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::git::{Git, GitKind};
use cotoroid_protocol::EntityKind;
use cotoroid_save::{Part, SaveImage};

use super::carry::Gather;
use crate::saveload::SaveLoadReport;
use crate::world::World;

/// One puppet creature [`prepare_puppets`] added to (or found in) the GIT.
#[derive(Debug, Clone)]
pub(crate) struct PreparedPuppet {
    /// The puppet slot (`AVAILPUPn`).
    pub(crate) pup: i32,
    /// Index in the GIT's creature list.
    pub(crate) index: usize,
    /// The creature is on the active roster (`PT_PUPPETS`).
    pub(crate) active: bool,
}

/// Where the player of a save start stands.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Standing {
    /// The position (metres), when one is known.
    pub(crate) at: Option<[f32; 3]>,
    /// The facing direction, likewise.
    pub(crate) direction: Option<[f32; 2]>,
    /// The save has no state for the module: the party is entering it, and
    /// the positions in the companions' structs are of another module.
    pub(crate) entering: bool,
}

impl Standing {
    /// Puts `s` where the player stands.
    fn place(self, s: &mut Struct) {
        let at = self.at.unwrap_or([0.0; 3]);
        set_float(s, "XPosition", at[0]);
        set_float(s, "YPosition", at[1]);
        set_float(s, "ZPosition", at[2]);
        let dir = self.direction.unwrap_or([0.0, 1.0]);
        set_float(s, "XOrientation", dir[0]);
        set_float(s, "YOrientation", dir[1]);
    }

    /// Whether `s` stands where it says.
    fn keeps(self, s: &Struct) -> bool {
        !self.entering && has_position(s)
    }
}

/// What [`prepare_saved`] decided: which creature of the overlay GIT stands
/// for which member.
#[derive(Debug, Clone, Default)]
pub(crate) struct PreparedParty {
    /// `(npc slot, index in the GIT's creature list, placed)`; `placed` is
    /// false when the member's struct had no position (it is stood next to
    /// the player after the load).
    members: Vec<(i32, usize, bool)>,
    /// `(npc slot, index in the GIT's creature list, standing)` of the
    /// companions who wait at the table; `standing` when the saved GIT already
    /// had them.
    waiting: Vec<(i32, usize, bool)>,
    /// The party enters the module ([`Standing::entering`]).
    entering: bool,
    /// KotOR II: the puppets' creatures added to the GIT (module docs of
    /// `saveload/k2.rs`).
    pub(crate) puppets: Vec<PreparedPuppet>,
}

/// The creature list of a GIT, made when it is missing.
pub(crate) fn creature_list(git: &mut Gff) -> Option<&mut Vec<Struct>> {
    let found = git
        .root
        .fields
        .iter()
        .position(|f| f.label == "Creature List" && matches!(f.value, Value::List(_)));
    let at = match found {
        Some(i) => i,
        None => {
            // A missing (or ill-typed) list is made.
            git.root.fields.retain(|f| f.label != "Creature List");
            git.root.push("Creature List", Value::List(Vec::new()));
            git.root.fields.len() - 1
        }
    };
    match git.root.fields.get_mut(at).map(|f| &mut f.value) {
        Some(Value::List(items)) => Some(items),
        _ => None,
    }
}

fn set_float(s: &mut Struct, label: &str, v: f32) {
    match s.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = Value::Float(v),
        None => s.push(label, Value::Float(v)),
    }
}

/// Whether the GIT view can read `s` as a creature.
fn readable(s: &Struct) -> bool {
    let mut probe = Gff::new(FileType(*b"GIT "));
    probe
        .root
        .push(GitKind::Creature.list_label(), Value::List(vec![s.clone()]));
    Git::from_gff(&probe).is_ok()
}

fn has_position(s: &Struct) -> bool {
    ["XPosition", "YPosition", "ZPosition"]
        .iter()
        .all(|l| matches!(s.get(l), Some(Value::Float(v)) if v.is_finite()))
}

/// Step 1 (module docs): adds the members' creatures to `git`.
pub(crate) fn prepare_saved(
    image: &SaveImage,
    git: &mut Gff,
    player: Standing,
    k2: bool,
    report: &mut SaveLoadReport,
) -> PreparedParty {
    let Part::Loaded(table) = &image.party else {
        return PreparedParty::default();
    };
    let mut prepared = PreparedParty {
        entering: player.entering,
        ..PreparedParty::default()
    };
    for member in &table.members {
        let Ok(npc) = usize::try_from(member.id) else {
            report.party.unbuilt += 1;
            continue;
        };
        let Some(companion) = image.companions.iter().find(|c| usize::from(c.slot) == npc) else {
            report.party.unbuilt += 1;
            continue;
        };
        let Some(list) = creature_list(git) else {
            report.party.unbuilt += 1;
            continue;
        };
        let tag = companion.creature.get_string("Tag").unwrap_or_default();
        // A creature with the same tag already in the saved GIT is the
        // member (no second copy).
        if !tag.is_empty()
            && let Some(i) = list.iter().position(|s| {
                s.get_string("Tag")
                    .is_some_and(|t| t.eq_ignore_ascii_case(tag))
            })
        {
            prepared.members.push((member.id, i, true));
            continue;
        }
        let mut s = companion.creature.clone();
        let placed = player.keeps(&s);
        if !placed {
            player.place(&mut s);
        }
        // A saved object has no template reference; the GIT view needs an
        // (empty) one, and the loader then reads the struct itself.
        if s.get("TemplateResRef").is_none() {
            s.push("TemplateResRef", Value::ResRef(GffResRef::new("")));
        }
        if !readable(&s) {
            report.party.unbuilt += 1;
            continue;
        }
        prepared.members.push((member.id, list.len(), placed));
        list.push(s);
    }
    prepare_waiting(image, table, git, player, report, &mut prepared);
    if k2 && table.is_kotor2() {
        prepared.puppets = prepare_puppets(image, table, git, player, report);
    }
    prepared
}

/// Adds the creatures of the companions who are available and no members
/// (module docs).
fn prepare_waiting(
    image: &SaveImage,
    table: &cotoroid_save::PartyTable,
    git: &mut Gff,
    player: Standing,
    report: &mut SaveLoadReport,
    prepared: &mut PreparedParty,
) {
    for c in &image.companions {
        let npc = i32::from(c.slot);
        let available = table
            .available_npcs
            .get(usize::from(c.slot))
            .is_some_and(|a| a.available);
        if !available || table.members.iter().any(|m| m.id == npc) {
            continue;
        }
        let Some(list) = creature_list(git) else {
            report.party.waiting_unbuilt += 1;
            continue;
        };
        let tag = c.creature.get_string("Tag").unwrap_or_default();
        if !tag.is_empty()
            && let Some(i) = list.iter().position(|s| {
                s.get_string("Tag")
                    .is_some_and(|t| t.eq_ignore_ascii_case(tag))
            })
        {
            prepared.waiting.push((npc, i, true));
            continue;
        }
        let mut s = c.creature.clone();
        // Where they stood belongs to the module they were left in.
        player.place(&mut s);
        if s.get("TemplateResRef").is_none() {
            s.push("TemplateResRef", Value::ResRef(GffResRef::new("")));
        }
        if !readable(&s) {
            report.party.waiting_unbuilt += 1;
            continue;
        }
        prepared.waiting.push((npc, list.len(), false));
        list.push(s);
    }
}

/// The companions who wait at the table: to the bench as they are, and out of
/// the module (module docs). After everything the save holds of a creature has
/// been applied.
pub(crate) fn bench_saved(world: &mut World, prepared: &PreparedParty, r: &mut SaveLoadReport) {
    for (npc, index, standing) in &prepared.waiting {
        let Some(entity) = built_at(world, *index) else {
            r.party.waiting_unbuilt += 1;
            continue;
        };
        if *standing {
            world.party_stand_for_slot(*npc, entity);
        } else {
            world.bench_saved_companion(*npc, entity);
            world.destroy_entity(entity);
        }
        r.party.waiting += 1;
    }
}

/// The creature the loader built from entry `index` of the GIT's list.
fn built_at(world: &World, index: usize) -> Option<cotoroid_protocol::EntityId> {
    world.module_view().and_then(|v| {
        v.entities
            .iter()
            .find(|d| {
                d.kind == EntityKind::Creature
                    && d.git_index.and_then(|g| usize::try_from(g).ok()) == Some(index)
            })
            .map(|d| d.id)
    })
}

/// KotOR II: adds the creatures of `AVAILPUPn` to `git` the way members' are
/// added. An active puppet whose tag is already in the GIT is that creature
/// (no second copy); every other puppet gets its own, which the save start
/// turns into a snapshot (and removes again unless the puppet is active).
fn prepare_puppets(
    image: &SaveImage,
    table: &cotoroid_save::PartyTable,
    git: &mut Gff,
    player: Standing,
    report: &mut SaveLoadReport,
) -> Vec<PreparedPuppet> {
    let mut out = Vec::new();
    for c in &image.puppet_creatures {
        let pup = i32::from(c.slot);
        if !(0..=crate::party::MAX_PUP_ID).contains(&pup) {
            report.k2.puppets_unbuilt += 1;
            continue;
        }
        let active = table.puppets.contains(&pup);
        let Some(list) = creature_list(git) else {
            report.k2.puppets_unbuilt += 1;
            continue;
        };
        let tag = c.creature.get_string("Tag").unwrap_or_default();
        if active
            && !tag.is_empty()
            && let Some(i) = list.iter().position(|s| {
                s.get_string("Tag")
                    .is_some_and(|t| t.eq_ignore_ascii_case(tag))
            })
        {
            out.push(PreparedPuppet {
                pup,
                index: i,
                active,
            });
            continue;
        }
        let mut s = c.creature.clone();
        if !player.keeps(&s) {
            player.place(&mut s);
        }
        if s.get("TemplateResRef").is_none() {
            s.push("TemplateResRef", Value::ResRef(GffResRef::new("")));
        }
        if !readable(&s) {
            report.k2.puppets_unbuilt += 1;
            continue;
        }
        out.push(PreparedPuppet {
            pup,
            index: list.len(),
            active,
        });
        list.push(s);
    }
    out
}

/// Step 2 (module docs): the party table over the loaded world.
pub(crate) fn apply_saved(
    world: &mut World,
    image: &SaveImage,
    prepared: &PreparedParty,
    r: &mut SaveLoadReport,
) {
    let Part::Loaded(table) = &image.party else {
        return;
    };
    // The available slots. The save does not say which template a slot was
    // made from (a saved companion creature has no `TemplateResRef`), so a
    // slot is named after the template a loaded script adds for that NPC id
    // at a constant call site (`slot_hints`, ADR-0027 amendment 5); the
    // party screen can then make the creature of an NPC that has not joined
    // (or has left) in this module.
    for (i, npc) in table.available_npcs.iter().enumerate() {
        let Ok(id) = i32::try_from(i) else { break };
        if id > super::MAX_NPC_ID {
            // KotOR II writes twelve slots; the table takes 32. More is hostile.
            r.skip("party.available_beyond_table", usize::from(npc.available));
            continue;
        }
        let hint = world.party.slot_hints.get(&id).cloned();
        if npc.available && world.party_add_available(id, hint, None) {
            world.party_set_selectable(id, npc.selectable);
            r.party.slots_applied += 1;
        }
    }
    // The members.
    let mut unplaced = Vec::new();
    for (npc, index, placed) in &prepared.members {
        let Some(entity) = built_at(world, *index) else {
            r.party.unbuilt += 1;
            world.party.stats.saved_unbuilt += 1;
            continue;
        };
        // A member of the table the save did not mark available still gets
        // its slot (the member list wins).
        if world.party_add_saved_member(*npc, entity).is_ok() {
            if let Some(template) = world.party.slot_hints.get(npc).cloned() {
                world.party_name_slot_template(*npc, &template);
            }
            r.party.spawned += 1;
            world.party.stats.saved_members += 1;
            if !placed {
                unplaced.push(entity);
            }
        } else {
            r.party.unbuilt += 1;
            world.party.stats.saved_unbuilt += 1;
        }
    }
    // Who is controlled: the table's NPC id, else a member flagged leader.
    let wanted = table
        .controlled_npc
        .or_else(|| table.members.iter().find(|m| m.is_leader).map(|m| m.id));
    if let Some(npc) = wanted {
        let entity = if npc < 0 {
            world.player()
        } else {
            world.party().slot(npc).and_then(|s| s.entity)
        };
        if let Some(e) = entity
            && world
                .party_set_leader(e, cotoroid_protocol::LeaderCause::Script)
                .is_ok()
        {
            r.party.leader_applied = true;
        }
    }
    world.party_set_solo(table.solo_mode);
    r.party.solo = table.solo_mode;
    world.party.ai_style = table.ai_state.unwrap_or(0);
    world.party.follow_state = table.follow_state.unwrap_or(0);
    // Members saved without a position, and a party that enters the module,
    // stand next to the player.
    if !unplaced.is_empty() {
        let how = if prepared.entering {
            Gather::SavedEntry
        } else {
            Gather::Saved
        };
        world.gather_members(&unplaced, how);
    }
}
