// SPDX-License-Identifier: GPL-3.0-or-later

//! The overlays laid over a loaded world after the module load and before
//! tick 1 (ADR-0021 decision 2): globals, journal, locals, party facts and
//! the creation hooks of creatures that already ran theirs. Everything the
//! save carries that has no place in the world yet is counted.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::scripthooks::sw_var_table;
use cotoroid_ncs::vm::ScriptString;
use cotoroid_protocol::{EntityId, EntityKind, ScriptHook, ScriptObject};
use cotoroid_save::labels as l;
use cotoroid_save::{Part, SaveImage, SavedItemList};

use super::report::{OverlayStatus, PartyRecord, SaveLoadReport};
use crate::script::{Job, Locals};
use crate::world::World;

fn lower(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// The locals of an `SWVarTable` (the reader that content loading uses;
/// ADR-0012).
pub(crate) fn locals_of(s: &Struct) -> Option<Locals> {
    sw_var_table(s).map(|t| Locals::from_table(&t))
}

fn status_of<T>(part: &Part<T>) -> Option<OverlayStatus> {
    match part {
        Part::Absent => Some(OverlayStatus::Absent),
        Part::Failed(e) => Some(OverlayStatus::Failed(e.code().to_owned())),
        Part::Loaded(_) => None,
    }
}

/// `GLOBALVARS.res` into the script globals: every saved name the
/// catalogue declares for that type takes the saved value; other names are
/// counted. Locations have no store in the core and are counted.
pub(crate) fn globals(world: &mut World, image: &SaveImage, r: &mut SaveLoadReport) {
    if let Some(status) = status_of(&image.globals) {
        r.globals.status = status;
        return;
    }
    let Part::Loaded(g) = &image.globals else {
        return;
    };
    let counts = g.counts();
    r.skip("globals.locations", counts.locations);
    let Some(state) = world.script.as_deref_mut() else {
        r.globals.status = OverlayStatus::ScriptsOff;
        r.skip(
            "globals.scripts_off",
            counts.booleans + counts.numbers + counts.strings,
        );
        return;
    };
    r.globals.status = OverlayStatus::Applied;
    let mut seen: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();
    for (i, name) in g.boolean_names().iter().enumerate() {
        let key = lower(name);
        if key.is_empty() {
            r.globals.unnamed += 1;
            continue;
        }
        let value = g.boolean_at(i).unwrap_or(false);
        match state.globals.booleans.get_mut(&key) {
            Some(slot) => {
                *slot = value;
                r.globals.booleans += 1;
            }
            None => *r.globals.undeclared.entry("boolean").or_insert(0) += 1,
        }
        seen.entry("boolean").or_default().insert(key);
    }
    for name in g.number_names() {
        let key = lower(name);
        if key.is_empty() {
            r.globals.unnamed += 1;
            continue;
        }
        // One unsigned byte in the file; the script value is the same byte
        // read as signed ("-128 to +127", ADR-0012).
        let value = i8::from_le_bytes([g.number(name).unwrap_or(0)]);
        match state.globals.numbers.get_mut(&key) {
            Some(slot) => {
                *slot = value;
                r.globals.numbers += 1;
            }
            None => *r.globals.undeclared.entry("number").or_insert(0) += 1,
        }
        seen.entry("number").or_default().insert(key);
    }
    for name in g.string_names() {
        let key = lower(name);
        if key.is_empty() {
            r.globals.unnamed += 1;
            continue;
        }
        let value = ScriptString::from(g.string(name).unwrap_or_default());
        match state.globals.strings.get_mut(&key) {
            Some(slot) => {
                *slot = value;
                r.globals.strings += 1;
            }
            None => *r.globals.undeclared.entry("string").or_insert(0) += 1,
        }
        seen.entry("string").or_default().insert(key);
    }
    let kept = |names: Vec<&String>, ty: &'static str| {
        names
            .into_iter()
            .filter(|n| !seen.get(ty).is_some_and(|s| s.contains(*n)))
            .count()
    };
    r.globals.defaults_kept = kept(state.globals.booleans.keys().collect(), "boolean")
        + kept(state.globals.numbers.keys().collect(), "number")
        + kept(state.globals.strings.keys().collect(), "string");
    let undeclared: usize = r.globals.undeclared.values().sum();
    r.skip("globals.undeclared", undeclared + r.globals.unnamed);
}

/// `PARTYTABLE.res`: journal states into the quest state, gold and
/// experience into the party record; everything else counted.
pub(crate) fn party(
    world: &mut World,
    image: &SaveImage,
    player: Option<&Struct>,
    r: &mut SaveLoadReport,
) {
    if let Some(status) = status_of(&image.party) {
        r.party.status = status.clone();
        r.journal.status = status;
        return;
    }
    let Part::Loaded(p) = &image.party else {
        return;
    };
    r.party.status = OverlayStatus::Applied;
    r.party.members = p.members.len();
    r.party.available_npcs = p.available_npcs.iter().filter(|n| n.available).count();
    world.party_record = Some(PartyRecord {
        gold: p.gold,
        xp_pool: p.xp_pool,
        player_experience: player
            .and_then(|s| s.get_integer("Experience"))
            .and_then(|v| u32::try_from(v).ok()),
        members: p.members.len(),
        available_npcs: r.party.available_npcs,
    });
    if let Some(g) = p.galaxy_map {
        let unowned = world.galaxy_apply_saved(g.points, g.planet_mask, g.selected);
        r.party.galaxy_points = Some(g.points);
        r.party.galaxy_available = g.planet_mask.count_ones();
        r.party.galaxy_selected = Some(g.selected);
        // Mask bits at or above the point count belong to no planet row; the
        // value is kept as read and the bits are reported.
        r.skip("party.galaxy_mask_unowned_bits", unowned as usize);
    }
    r.skip("party.pazaak_cards", p.pazaak_cards.len());
    r.skip("party.pazaak_side_list", p.pazaak_side_list.len());
    r.skip("party.tutorial_bytes", p.tutorial_shown.len());
    r.skip("party.feedback_messages", p.feedback_messages);
    r.skip("party.dialogue_messages", p.dialogue_messages);
    r.skip("party.cost_multipliers", p.cost_multipliers);

    let Some(state) = world.script.as_deref_mut() else {
        r.journal.status = OverlayStatus::ScriptsOff;
        r.skip("journal.scripts_off", p.journal.len());
        return;
    };
    r.journal.status = OverlayStatus::Applied;
    for e in &p.journal {
        let id = lower(&e.plot_id);
        if id.is_empty() {
            r.journal.empty_ids += 1;
            continue;
        }
        if state.journal.insert(id, e.state).is_some() {
            r.journal.repeated += 1;
        }
        r.journal.applied += 1;
    }
    r.skip("journal.empty_ids", r.journal.empty_ids);
}

/// The `SWVarTable`s of the saved module IFO (module locals), the saved GIT
/// root (area locals) and the player struct.
pub(crate) fn locals(
    world: &mut World,
    ifo: Option<&Gff>,
    git: Option<&Gff>,
    player: Option<&Struct>,
    r: &mut SaveLoadReport,
) {
    let player_id = world.player();
    let Some(state) = world.script.as_deref_mut() else {
        let n = [ifo.map(|g| &g.root), git.map(|g| &g.root), player]
            .into_iter()
            .flatten()
            .filter(|s| sw_var_table(s).is_some())
            .count();
        r.skip("locals.scripts_off", n);
        return;
    };
    if let Some(l) = ifo.and_then(|g| locals_of(&g.root)) {
        state.module.locals = l;
        r.locals.module = true;
    }
    if let Some(l) = git.and_then(|g| locals_of(&g.root)) {
        state.area.locals = l;
        r.locals.area = true;
    }
    if let (Some(l), Some(id)) = (player.and_then(locals_of), player_id)
        && let Some(o) = state.objects.get_mut(&id)
    {
        o.locals = l;
        r.locals.player = true;
    }
}

/// Removes the queued `OnSpawn` of every saved creature whose
/// `CreatnScrptFird` is set: it ran its creation script before the save.
pub(crate) fn spawn_hooks(world: &mut World, saved_git: &Gff, r: &mut SaveLoadReport) {
    let creatures = saved_git.root.get_list("Creature List").unwrap_or(&[]);
    let fired: BTreeSet<EntityId> = world
        .module_view()
        .map(|v| {
            v.entities
                .iter()
                .filter(|d| d.kind == EntityKind::Creature)
                .filter_map(|d| {
                    let i = usize::try_from(d.git_index?).ok()?;
                    let s = creatures.get(i)?;
                    (s.get_integer("CreatnScrptFird").unwrap_or(0) != 0).then_some(d.id)
                })
                .collect()
        })
        .unwrap_or_default();
    let Some(state) = world.script.as_deref_mut() else {
        return;
    };
    let is_spawn = |job: &Job| -> Option<EntityId> {
        match job {
            Job::Hook {
                owner: ScriptObject::Entity(id),
                hook: ScriptHook::Spawn,
                ..
            } => Some(*id),
            _ => None,
        }
    };
    let before = state.queue.values().filter_map(is_spawn).count();
    state
        .queue
        .retain(|_, job| is_spawn(job).is_none_or(|id| !fired.contains(&id)));
    let after = state.queue.values().filter_map(is_spawn).count();
    r.spawn_hooks_skipped = before - after;
    r.spawn_hooks_kept = after;
}

fn list_len(s: &Struct, label: &str) -> usize {
    s.get_list(label).map_or(0, <[Struct]>::len)
}

/// Hook fields of a creature that name a script.
fn named_hooks(s: &Struct) -> usize {
    s.fields
        .iter()
        .filter(|f| f.label.starts_with("Script"))
        .filter(|f| matches!(&f.value, Value::ResRef(r) if !r.as_str().trim().is_empty()))
        .count()
}

/// The area's restrict mode (`RestrictMode` of the saved GIT's
/// `AreaProperties`; ADR-0014 amendment 3).
pub(crate) fn restrict_mode(world: &mut World, git: &Gff) {
    if let Some(Value::Struct(area)) = git.root.get("AreaProperties")
        && let Some(v) = area.get_integer("RestrictMode")
    {
        world.set_restrict_mode(i32::from(v != 0));
    }
}

/// Counts what the saved module state carries that no system reads yet.
pub(crate) fn count_module_state(
    ifo: Option<&Gff>,
    git: &Gff,
    player: Option<&Struct>,
    r: &mut SaveLoadReport,
) {
    if let Some(ifo) = ifo {
        let root = &ifo.root;
        // The delayed commands among them are read (`queues.rs`).
        let other = root.get_list("EventQueue").map_or(0, |l| {
            l.iter()
                .filter(|e| e.get_integer("EventId") != Some(super::queues::TIMED_EVENT))
                .count()
        });
        r.skip("ifo.event_queue", other);
        r.skip("ifo.tokens", list_len(root, "Mod_Tokens"));
        r.skip("ifo.var_table", list_len(root, "VarTable"));
        r.skip("ifo.creature_list", list_len(root, "Creature List"));
        r.skip(
            "ifo.players_beyond_first",
            list_len(root, "Mod_PlayerList").saturating_sub(1),
        );
    }
    let root = &git.root;
    r.skip("git.area_effect_list", list_len(root, "AreaEffectList"));
    r.skip("git.var_table", list_len(root, "VarTable"));
    for field in &root.fields {
        let Value::List(items) = &field.value else {
            continue;
        };
        // The item load reads the item lists of creatures and placeables
        // (ADR-0025); the lists of other kinds (stores) are counted.
        let items_read = matches!(field.label.as_str(), "Creature List" | "Placeable List");
        for s in items {
            if !items_read {
                r.skip(
                    &format!(
                        "git.item_list:{}",
                        field.label.to_ascii_lowercase().replace(' ', "_")
                    ),
                    list_len(s, "ItemList"),
                );
                r.skip(
                    &format!(
                        "git.equip_item_list:{}",
                        field.label.to_ascii_lowercase().replace(' ', "_")
                    ),
                    list_len(s, "Equip_ItemList"),
                );
            }
            for (label, category) in [
                ("VarTable", "git.object_var_table"),
                ("PerceptionList", "git.perception_list"),
            ] {
                r.skip(category, list_len(s, label));
            }
        }
    }
    if let Some(p) = player {
        for (label, category) in [
            ("ActionList", "player.action_list"),
            ("VarTable", "player.var_table"),
        ] {
            r.skip(category, list_len(p, label));
        }
        r.skip("player.hooks", named_hooks(p));
    }
}

/// The player's saved items (ADR-0025 amendment 1): `INVENTORY.res` becomes the
/// pack, the player struct's lists add to it and equip it.
pub(crate) fn player_items(
    world: &mut World,
    image: &SaveImage,
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    let pack = SavedItemList::from_label(player, "ItemList");
    let worn = SavedItemList::from_label(player, "Equip_ItemList");
    r.items =
        crate::items::saved::apply_player_items(world, image.inventory.as_ref(), &pack, &worn);
}

/// Counts the rest of the folder: `SAVEGAME.sav` entries other than the
/// module state, and `savenfo.res` facts.
pub(crate) fn count_folder(image: &SaveImage, r: &mut SaveLoadReport) {
    let c = &image.container;
    r.skip(
        "savegame.repute_factions",
        image.repute_factions.unwrap_or(0),
    );
    // The companions built as party members and those who wait at the table
    // are applied; a creature of one who is neither is not.
    r.skip(
        "savegame.companions",
        c.avail_npc_slots
            .len()
            .saturating_sub(r.party.spawned + r.party.waiting),
    );
    // Members the start could not build.
    r.skip("party.members", r.party.unbuilt);
    r.skip("savegame.pc_utc", usize::from(c.has_pc));
    let this_module = usize::from(image.module_state.is_some());
    r.skip(
        "savegame.other_modules",
        c.modules.saturating_sub(this_module),
    );
    r.skip("savegame.other_entries", c.other);
    if let Some(m) = &image.module_state {
        r.skip("module_state.other_entries", m.other_entries);
        r.skip("module_state.are", usize::from(m.are.is_some()));
        r.skip("module_state.are_unreadable", usize::from(m.are_unreadable));
    }
    r.skip("nfo.time_played", 1);
    r.skip("nfo.portraits", image.info.portraits.len());
}

/// The player of an original save stores what the
/// levels give at the base modifiers, with nothing a feat or equipment adds
/// (the derived view adds those): the saved `MaxHitPoints` holds the
/// Toughness chain and worn gear, and the saved `HitPoints` of a player is
/// the sum of the level rolls, not a base. Without rule tables the sheet is
/// left as read.
pub(crate) fn player_vitality(world: &mut World, player: &Struct) {
    let (Some(id), Some(rules)) = (world.player(), world.rules.clone()) else {
        return;
    };
    let Some(sheet) = world.sheet_mut(id) else {
        return;
    };
    // KotOR II: a companion leading the party is in the player's
    // place; its `HitPoints` and `ForcePoints` are its bases, as in a
    // template, where the main character's leave its first level out.
    if crate::derived::follows_wisdom(&rules) {
        let get = |l: &str| player.get_integer(l).and_then(|v| i32::try_from(v).ok());
        sheet.forceless_first_level = get(l::PLAYER_CREATED).is_none_or(|v| v != 0);
        if !sheet.forceless_first_level {
            sheet.template_hit_points = get("HitPoints");
            sheet.template_force_points = get("ForcePoints");
            let current = sheet.hit_points;
            sheet.settle_template_vitality(Some(&rules));
            sheet.hit_points = current;
            sheet.template_wound = None;
            return;
        }
    }
    let hp =
        crate::derived::level_hit_points(&rules, sheet, sheet.abilities.constitution_modifier());
    if sheet.max_hit_points > 0 && hp > 0 {
        sheet.max_hit_points = i32::try_from(hp).unwrap_or(i32::MAX);
    }
    let m = cotoroid_rules::ability_modifier;
    let fp = crate::derived::level_force_points(
        &rules,
        sheet,
        m(sheet.abilities.wisdom),
        m(sheet.abilities.charisma),
    );
    if fp > 0 {
        sheet.max_force_points = i32::try_from(fp).unwrap_or(i32::MAX);
    }
}

/// The current hit points a saved creature struct means: `CurrentHitPoints`
/// does not count the bonus `MaxHitPoints - HitPoints`, so the value is
/// `MaxHitPoints + CurrentHitPoints - HitPoints` (KotOR.js
/// `ModuleCreature.getHP`, subrace none). `None` when a field is absent.
pub(crate) fn saved_current_hp(s: &Struct) -> Option<i32> {
    let get = |l: &str| s.get_integer(l).and_then(|v| i32::try_from(v).ok());
    let (base, cur, max) = (
        get("HitPoints")?,
        get("CurrentHitPoints")?,
        get("MaxHitPoints")?,
    );
    Some(max.saturating_add(cur).saturating_sub(base))
}

/// Applies [`saved_current_hp`] to the player and every saved creature, and
/// counts where it disagrees with `PregameCurrent`.
pub(crate) fn hit_points(
    world: &mut World,
    saved_git: Option<&Gff>,
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    let mut targets: Vec<(EntityId, &Struct)> = Vec::new();
    if let Some(id) = world.player() {
        targets.push((id, player));
    }
    let creatures = saved_git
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
                .and_then(|i| creatures.get(i))
            {
                targets.push((d.id, s));
            }
        }
    }
    for (id, s) in targets {
        let Some(hp) = saved_current_hp(s) else {
            continue;
        };
        let pregame = s
            .get_integer("PregameCurrent")
            .and_then(|v| i32::try_from(v).ok());
        r.hit_points.pregame_disagrees += usize::from(pregame.is_some_and(|p| p != hp));
        if let Some(sheet) = world.sheet_mut(id)
            && sheet.hit_points != hp
        {
            sheet.hit_points = hp;
            r.hit_points.adjusted += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hp(base: i16, cur: i16, max: i16) -> Struct {
        let mut s = Struct::new(0);
        s.push("HitPoints", Value::Short(base));
        s.push("CurrentHitPoints", Value::Short(cur));
        s.push("MaxHitPoints", Value::Short(max));
        s
    }

    #[test]
    fn saved_current_hit_points_add_the_bonus_back() {
        // Full health with a bonus of 10: the stored current value is the
        // base.
        assert_eq!(saved_current_hp(&hp(0, 0, 10)), Some(10));
        // Hurt by 7 with that bonus: stored as -7.
        assert_eq!(saved_current_hp(&hp(0, -7, 10)), Some(3));
        // No bonus: the stored value is the value.
        assert_eq!(saved_current_hp(&hp(8, 8, 8)), Some(8));
        let mut partial = hp(8, 8, 8);
        partial.fields.retain(|f| f.label != "HitPoints");
        assert_eq!(saved_current_hp(&partial), None);
    }

    #[test]
    fn swvartable_locals_read_booleans_and_signed_numbers() {
        let mut t = Struct::new(0);
        let mut w = Struct::new(0);
        w.push("Variable", Value::Dword(0b1010));
        t.push("BitArray", Value::List(vec![w]));
        let mut b = Struct::new(0);
        b.push("Variable", Value::Byte(0xFF));
        t.push("ByteArray", Value::List(vec![b]));
        let mut s = Struct::new(0);
        s.push("SWVarTable", Value::Struct(Box::new(t)));
        let l = locals_of(&s).expect("table");
        assert_eq!(l.numbers.get(&0), Some(&-1));
        assert!(l.booleans != 0);
        assert!(locals_of(&Struct::new(0)).is_none());
    }

    #[test]
    fn swvartable_locals_read_kotor_ii_s_longer_table() {
        // Five words and 32 bytes (ADR-0012 amendment 29).
        let entry = |v| {
            let mut s = Struct::new(0);
            s.push("Variable", v);
            s
        };
        let mut t = Struct::new(0);
        let words = [0, 0, 0, 1 << 9, 1 << 31];
        t.push(
            "BitArray",
            Value::List(words.map(|w| entry(Value::Dword(w))).to_vec()),
        );
        let bytes = (0..32).map(|i| entry(Value::Byte(u8::from(i == 31) * 7)));
        t.push("ByteArray", Value::List(bytes.collect()));
        let mut s = Struct::new(0);
        s.push("SWVarTable", Value::Struct(Box::new(t)));
        let l = locals_of(&s).expect("table");
        let set: Vec<i32> = (0..160).filter(|i| l.boolean(*i)).collect();
        assert_eq!(set, [105, 159]);
        assert_eq!(l.numbers.into_iter().collect::<Vec<_>>(), [(31, 7)]);
    }
}
