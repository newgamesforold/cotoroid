// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II's additions to an original save (`specs/saves.md` section 12.4).
//!
//! Everything here is behind [`GameTraits::original_save_k2_fields`]: a
//! KotOR I profile reads none of it, so a KotOR I save starts exactly as
//! before and a KotOR II field met in a KotOR I template changes nothing. A
//! KotOR II save opened with a KotOR I profile is refused ([`check_game`]).
//!
//! * **Party table** ([`party_table`]): influence per companion slot (a
//!   slot saved as `-1` stays unset; no notice and no alignment drift, the
//!   values are state, not events), the components and chemicals pools, the
//!   three swoop rows, and `PT_DISABLEREGEN`.
//! * **Puppets** ([`puppets`]): the slots `PT_AVAIL_PUPS` marks available
//!   and the active roster `PT_PUPPETS`, their creatures from `AVAILPUPn`
//!   (added to the saved GIT beside the members' creatures by
//!   `party::saved::prepare_saved`, snapshotted here, and removed again
//!   unless the puppet is active), and the owner of each slot from the
//!   `AssignedPup` of the main character and the companions' creatures.
//! * **Creatures** ([`creatures`]): `CurrentForm`, `BonusForcePoints` and the
//!   base alignment of the player and of every saved creature.
//!
//! ## Force points and the bonus
//!
//! `World::derived` adds `bonus_force_points` to the stored maximum, and the player import
//! recomputes the stored maximum
//! from the levels (`apply::player_vitality`), which holds no bonus. The
//! saved `MaxForcePoints` already holds the bonus. So the stored maximum of
//! a creature must be the **base** (without the bonus), or the bonus is
//! counted twice. The player's is recomputed and needs nothing. For another
//! creature, `ForcePoints` is the base as for KotOR I (so in every one of
//! 388 real saves, `specs/saves.md` 12.4); without it, `MaxForcePoints`
//! less the bonus is the base.
//!
//! Counted, not carried over (`SaveLoadReport::not_applied`):
//! `party.pc_name` (while a companion is in the main character's place),
//! `party.disable_map`, `party.forfeit_fields`,
//! `party.k2_warnings`, `party.influence_beyond_slots`,
//! `party.puppet_ids_invalid`, `creature.k2_other`, `nfo.k2_fields`.

use std::collections::BTreeMap;

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{EntityId, EntityKind};
use cotoroid_resources::GameId;
use cotoroid_save::SaveImage;
use cotoroid_save::labels as l;
use cotoroid_save::{Part, PartyTable};

use super::SaveLoadError;
use super::report::{PlayerNameSource, SaveLoadReport};
use crate::items::crafting::POOL_MAX;
use crate::party::{INFLUENCE_RANGE, INFLUENCE_SLOTS, MAX_PUP_ID, NPC_PLAYER, SavedPuppet};
use crate::world::World;

/// Whether `game`'s saves are read for KotOR II's additions.
pub(crate) fn enabled(game: GameId) -> bool {
    game.traits().original_save_k2_fields
}

/// Refuses a KotOR II save under a profile of a game that does not read them:
/// the party table carries KotOR II's labels, which no KotOR I save does. A
/// KotOR I-shaped table under KotOR II is not refused here (its module is not
/// in KotOR II's content, which is refused with its own code); the report notes
/// it.
///
/// # Errors
///
/// [`SaveLoadError::GameMismatch`].
pub(crate) fn check_game(
    image: &SaveImage,
    game: GameId,
    report: &mut SaveLoadReport,
) -> Result<(), SaveLoadError> {
    let Part::Loaded(table) = &image.party else {
        return Ok(());
    };
    match (table.is_kotor2(), enabled(game)) {
        (true, false) => Err(SaveLoadError::GameMismatch {
            save: GameId::K2.title(),
            profile: game.title(),
        }),
        (false, true) => {
            report.notes.push(format!(
                "the party table has no {} fields: it reads as a KotOR I save",
                GameId::K2.title()
            ));
            Ok(())
        }
        _ => Ok(()),
    }
}

fn party_of(image: &SaveImage) -> Option<&PartyTable> {
    match &image.party {
        Part::Loaded(t) if t.is_kotor2() => Some(t),
        _ => None,
    }
}

/// Counts the fields of `savenfo.res` that only KotOR II has (nothing reads
/// them; they hold the story hint bytes, the downloadable-content names and
/// the save's own metadata).
pub(crate) fn count_info(image: &SaveImage, r: &mut SaveLoadReport) {
    let i = &image.info;
    let n = usize::from(i.player_name.is_some())
        + usize::from(i.time_stamp.is_some())
        + usize::from(i.reboot_autosave.is_some())
        + usize::from(i.pc_autosave.is_some())
        + i.story_hints.len()
        + usize::from(i.live_content.is_some())
        + i.live_entries;
    r.skip("nfo.k2_fields", n);
}

/// The party table's additions.
pub(crate) fn party_table(world: &mut World, image: &SaveImage, r: &mut SaveLoadReport) {
    let Some(p) = party_of(image) else { return };
    if !enabled(world.game) {
        return;
    }
    r.k2.applied = true;

    // Influence: slot i of the list is companion slot i. -1 (and anything
    // below) is "never set" and is not stored.
    for (i, saved) in p.influence.iter().enumerate() {
        let Ok(npc) = i32::try_from(i) else { break };
        if npc >= INFLUENCE_SLOTS {
            r.skip("party.influence_beyond_slots", 1);
            continue;
        }
        if *saved < 0 {
            continue;
        }
        let value = (*saved).clamp(*INFLUENCE_RANGE.start(), *INFLUENCE_RANGE.end());
        r.k2.influence_clamped += usize::from(value != *saved);
        world.influence_restore(npc, value);
        r.k2.influence_set += 1;
    }

    // The pools, clamped as the routines clamp them.
    if world.game_crafts() {
        for (saved, slot) in [
            (p.components, &mut world.commerce.components),
            (p.chemicals, &mut world.commerce.chemicals),
        ] {
            if let Some(v) = saved {
                *slot = v.min(POOL_MAX);
                r.k2.pools_set += 1;
                r.k2.pools_clamped += usize::from(v > POOL_MAX);
            }
        }
    } else {
        r.skip(
            "party.pools",
            usize::from(p.components.is_some()) + usize::from(p.chemicals.is_some()),
        );
    }

    // Swoop rows. The original saves junk here: two whole playthroughs hold
    // the same three large numbers from their first save on. A number that is
    // no row of the table is left at stock and counted.
    for (slot, row) in p.swoop.iter().enumerate() {
        let Some(row) = row else { continue };
        let ok = i32::try_from(*row)
            .ok()
            .zip(i32::try_from(slot).ok())
            .is_some_and(|(row, slot)| {
                world.swoop_row_exists(row) && world.set_swoop_equipped(slot, row)
            });
        if ok {
            r.k2.swoop_set += 1;
        } else {
            r.k2.swoop_refused += 1;
            r.skip("party.swoop_rows", 1);
        }
    }

    // `PT_DISABLEREGEN` is the switch `DisableHealthRegen` sets.
    if p.disable_regen.is_some_and(|v| v != 0) {
        world.set_health_regen_disabled(true);
        r.k2.regen_disabled = true;
    }

    world.party.map_disabled = p.disable_map.is_some_and(|v| v != 0);
    if let Some(s) = world.script.as_deref_mut() {
        s.rules.last_violation = p.forfeit_violations.unwrap_or(0);
        s.rules.forfeit_flags = p.forfeit_conditions.unwrap_or(0);
    }

    // The name is the main character's. While a companion is in their place
    // nothing in the core holds it.
    let unused = r.player.name == PlayerNameSource::Companion;
    r.skip(
        "party.pc_name",
        usize::from(unused && p.player_name.is_some()),
    );
    r.skip(
        "party.k2_warnings",
        p.warnings
            .iter()
            .filter(|w| matches!(w.code, "k2-field" | "puppet-count"))
            .count(),
    );
}

/// Who each puppet slot belongs to: `AssignedPup` of the main character and
/// of every recruited companion creature (`AVAILNPCn`), read in that order;
/// the first to claim a slot keeps it.
fn owners(image: &SaveImage, player: &Struct, r: &mut SaveLoadReport) -> BTreeMap<i32, i32> {
    let mut out = BTreeMap::new();
    let mut claim = |npc: i32, s: &Struct, r: &mut SaveLoadReport| {
        let Some(v) = s.get_integer(l::ASSIGNED_PUP) else {
            return;
        };
        let Some(pup) = i32::try_from(v)
            .ok()
            .filter(|p| (0..=MAX_PUP_ID).contains(p))
        else {
            // -1 is "none"; anything else is no slot.
            r.skip("party.puppet_ids_invalid", usize::from(v != -1));
            return;
        };
        if let std::collections::btree_map::Entry::Vacant(e) = out.entry(pup) {
            e.insert(npc);
        } else {
            r.k2.puppet_owner_conflicts += 1;
        }
    };
    claim(NPC_PLAYER, player, r);
    for c in &image.companions {
        claim(i32::from(c.slot), &c.creature, r);
    }
    out
}

fn entity_at(world: &World, git_index: usize) -> Option<EntityId> {
    world.module_view().and_then(|v| {
        v.entities
            .iter()
            .find(|d| {
                d.kind == EntityKind::Creature
                    && d.git_index.and_then(|g| usize::try_from(g).ok()) == Some(git_index)
            })
            .map(|d| d.id)
    })
}

/// The puppet table: available slots, the active roster, owners and the
/// creatures' snapshots. After the members have joined.
pub(crate) fn puppets(
    world: &mut World,
    image: &SaveImage,
    prepared: &[crate::party::PreparedPuppet],
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    let Some(p) = party_of(image) else { return };
    if !enabled(world.game) {
        return;
    }
    let owners = owners(image, player, r);
    let listed: Vec<i32> = p.puppets.clone();
    r.skip(
        "party.puppet_ids_invalid",
        listed
            .iter()
            .filter(|id| !(0..=MAX_PUP_ID).contains(*id))
            .count()
            + p.available_puppets
                .len()
                .saturating_sub(usize::try_from(MAX_PUP_ID + 1).unwrap_or(0)),
    );
    for pup in 0..=MAX_PUP_ID {
        let slot = usize::try_from(pup).unwrap_or(0);
        let active_listed = listed.contains(&pup);
        let available = active_listed || p.available_puppets.get(slot).is_some_and(|a| a.available);
        let prep = prepared.iter().find(|q| q.pup == pup);
        let owner = owners.get(&pup).copied();
        if !available && prep.is_none() && owner.is_none() {
            continue;
        }
        let entity = prep.and_then(|q| entity_at(world, q.index));
        if prep.is_some() && entity.is_none() {
            r.k2.puppets_unbuilt += 1;
        }
        let carry = entity.and_then(|e| world.player_snapshot(e)).map(Box::new);
        let wants_active = active_listed && prep.is_some_and(|q| q.active);
        let active = entity.filter(|_| wants_active);
        if active_listed && active.is_none() {
            // On the roster but nothing to put there.
            r.k2.puppets_unbuilt += usize::from(prep.is_none());
        }
        let stored = world.puppet_restore_saved(
            pup,
            SavedPuppet {
                available,
                owner,
                carry: carry.clone(),
                active,
            },
        );
        let kept_active = stored && active.is_some();
        if !stored && active.is_some() {
            // A third active puppet: kept as an available slot only.
            r.k2.puppets_unbuilt += 1;
            world.puppet_restore_saved(
                pup,
                SavedPuppet {
                    available,
                    owner,
                    carry,
                    active: None,
                },
            );
        }
        r.k2.puppets_available += usize::from(available);
        r.k2.puppets_active += usize::from(kept_active);
        r.k2.puppets_owned += usize::from(owner.is_some());
        // A creature that is not the active puppet was only the source of the
        // snapshot.
        if let Some(e) = entity.filter(|e| Some(*e) != active.filter(|_| kept_active)) {
            world.destroy_entity(e);
        }
    }
}

/// `CurrentForm`, `BonusForcePoints`, the Force-point base and the base
/// alignment of the player and of every saved creature in the world. Before
/// the player's sheet is recomputed (`apply::player_vitality`).
pub(crate) fn creatures(
    world: &mut World,
    saved_git: Option<&cotoroid_formats::gff::Gff>,
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    if !enabled(world.game) {
        return;
    }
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
    for (id, s) in targets {
        apply_creature(world, id, s, r);
    }
}

fn int(s: &Struct, label: &str) -> Option<i64> {
    s.get_integer(label).and_then(|v| i64::try_from(v).ok())
}

fn apply_creature(world: &mut World, id: EntityId, s: &Struct, r: &mut SaveLoadReport) {
    let Some(sheet) = world.sheet_mut(id) else {
        return;
    };
    // The current form: 0 is none; a number that is no form is left out.
    match int(s, l::CURRENT_FORM) {
        None | Some(0) => {}
        Some(v) => match i32::try_from(v)
            .ok()
            .filter(|f| crate::powers::forms::is_form(*f))
        {
            Some(f) => {
                sheet.current_form = Some(f);
                r.k2.forms_set += 1;
            }
            None => {
                r.k2.forms_invalid += 1;
                r.skip("creature.form_invalid", 1);
            }
        },
    }

    // The bonus pool and what the stored maximum means (module docs).
    let bonus = int(s, l::BONUS_FORCE_POINTS).map_or(0, |v| {
        i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
    });
    sheet.bonus_force_points = bonus;
    r.k2.bonus_force_set += usize::from(bonus != 0);
    let saved_max = int(s, l::MAX_FORCE_POINTS).and_then(|v| i32::try_from(v).ok());
    let saved_base = int(s, "ForcePoints").and_then(|v| i32::try_from(v).ok());
    if let (None, Some(max)) = (saved_base, saved_max) {
        sheet.max_force_points = max.saturating_sub(bonus).max(0);
        sheet.force_points = int(s, "CurrentForce")
            .and_then(|v| i32::try_from(v).ok())
            .unwrap_or(sheet.max_force_points);
    }

    // The base alignment the influence drift moves the active one from.
    if let Some(v) = int(s, l::BASE_CNPC_ALIGNMENT) {
        let clamped = v.clamp(0, i64::from(crate::creature::MAX_GOOD_EVIL));
        sheet.base_good_evil = i32::try_from(clamped).ok();
        r.k2.base_alignment_set += 1;
        r.k2.base_alignment_clamped += usize::from(clamped != v);
    }

    // Fields of KotOR II's creature struct with no place in the sheet.
    let other = [
        l::ITEM_COMPONENT,
        l::CHEMICALS,
        l::PLAYER_CREATED,
        l::FURY_DAMAGE_BONUS,
        l::DUPLICATING_HEAD,
        l::USE_BACKUP_HEAD,
    ]
    .iter()
    .filter(|label| s.get(label).is_some())
    .count()
        + s.get_list("LvlStatList")
            .unwrap_or(&[])
            .iter()
            .flat_map(|e| e.fields.iter())
            .filter(|f| f.label.starts_with(l::KNOWN_REMOVE_LIST))
            .count();
    r.skip("creature.k2_other", other);
}

/// Whether `image` is a save of `game`'s kind, checked **before** its module
/// is looked up in the profile (a KotOR II module is not in a KotOR I
/// profile, which would hide the real reason). [`load_from_save`] makes the
/// same check, so a caller that does not need the early answer can leave it
/// to that.
///
/// [`load_from_save`]: super::load_from_save
///
/// # Errors
///
/// [`SaveLoadError::GameMismatch`] for a KotOR II save under a profile of a
/// game that does not read KotOR II's fields.
pub fn check_save_game(image: &SaveImage, game: GameId) -> Result<(), SaveLoadError> {
    check_game(image, game, &mut SaveLoadReport::default())
}
