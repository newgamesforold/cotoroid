// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The player's items across a module transition (ADR-0023 decision 3,
//! ADR-0025 amendment 1) on two synthetic modules: what the player took and
//! wears in the first module is in its pack and slots in the second (with
//! new item handles), going back restores the first module with its
//! container as it was left and the player's items not duplicated, and the
//! item counters continue.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;
use crate::transition_common;

use std::collections::BTreeSet;

use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_core::items::{ItemId, ItemLocation};
use cotoroid_formats::gff::{ResRef, Struct, Value};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, QueueMode};

use interact_common::{cmd, interact, player, plc, queued_action, until_outcome};
use items_common::{ARMOUR, BLASTER, MEDPAC, SWORD, items_module};
use scripts_common::TestModule;
use transition_common::*;

fn open_and_take(w: &mut World) {
    let (first, _) = w.step(&[cmd(1, interact(plc(), QueueMode::Replace))]);
    let action = queued_action(&first, 1).expect("accepted");
    until_outcome(w, action, 3_000);
    let blaster = w
        .inventory_view(plc())
        .iter()
        .find(|i| i.base_item == BLASTER)
        .unwrap()
        .item;
    let (events, _) = w.step(&[
        cmd(
            2,
            CoreCommand::TakeAll {
                actor: player(),
                container: plc(),
            },
        ),
        cmd(
            3,
            CoreCommand::Equip {
                actor: player(),
                item: blaster,
                slot: slots::RIGHT_WEAPON,
            },
        ),
    ]);
    for id in [2, 3] {
        assert!(
            events.iter().any(|e| matches!(
                e,
                CoreEvent::CommandResult { id: i, outcome: CommandOutcome::Accepted { .. }, .. }
                    if i.0 == id
            )),
            "{id}: {events:?}"
        );
    }
}

/// The pack as `(base item, stack)` and the equipment as `(slot, base item)`.
type Held = (Vec<(i32, u32)>, Vec<(u8, i32)>);

fn held(w: &World) -> Held {
    (
        w.inventory_view(player())
            .iter()
            .map(|i| (i.base_item, i.stack))
            .collect(),
        w.equipment_view(player())
            .iter()
            .map(|e| (e.slot, e.item.base_item))
            .collect(),
    )
}

#[test]
fn the_players_items_travel_and_come_back_once() {
    let a = items_module();
    let b = module_b();
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    let before = held(&w);
    assert_eq!(
        before,
        (vec![(MEDPAC, 10)], vec![(slots::RIGHT_WEAPON, BLASTER)])
    );
    let counters = w.item_stats().equips;
    // Leave for B.
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(held(&w), before, "the same pack and slots in module B");
    assert_eq!(w.item_stats().equips, counters, "the counters continue");
    // New handles, all in B's world; the weapon is the wielded one there.
    assert!(cotoroid_core::items::equipped_weapon(&w, player()).is_some());
    // Equip something else in B: the next module sees it.
    let medpac = w.inventory_view(player())[0].item;
    let (events, _) = w.step(&[cmd(
        9,
        CoreCommand::Equip {
            actor: player(),
            item: medpac,
            slot: slots::BODY,
        },
    )]);
    // A medpac has no equip slot in B's table (B has no baseitems.2da): the
    // core refuses, and nothing changes.
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::CommandResult {
            outcome: CommandOutcome::Rejected(_),
            ..
        }
    )));
    // Back to A: the container is as it was left (empty), the player's
    // items are the ones it carried, not the ones A remembered.
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(held(&w), before);
    assert!(
        w.inventory_view(plc()).is_empty(),
        "the container stays emptied"
    );
    // The creature kept its own items in A.
    assert_eq!(
        w.inventory_view(interact_common::creature()).len(),
        2,
        "sword and medpac"
    );
    assert_eq!(
        w.equipment_view(interact_common::creature())[0]
            .item
            .base_item,
        ARMOUR
    );
}

#[test]
fn a_transition_with_items_is_deterministic() {
    let hash = || {
        let a = items_module();
        let b = module_b();
        let mut w = world(&a, &b);
        open_and_take(&mut w);
        let mut events = Vec::new();
        w.force_transition(MOD_B, "");
        events.extend(run(&mut w, 30));
        w.force_transition(MOD_A, "");
        events.extend(run(&mut w, 30));
        cotoroid_core::determinism_hash(&events, &w.snapshot()).unwrap()
    };
    assert_eq!(hash(), hash());
}

// ---- stable handles (ADR-0025 amendment 3) ---------------------------------

/// Module B with items too, so both worlds number their own.
fn items_module_b() -> TestModule {
    let mut m = items_module();
    m.set(
        "module.ifo",
        "Mod_Tag",
        Value::ExoString("SYN_MOD_B".into()),
    );
    add_waypoint(&mut m, WP_B_IN, [8.0, 1.0, 0.5]);
    m
}

fn all_ids(w: &World) -> BTreeSet<ItemId> {
    w.items().iter().map(|(id, _)| id).collect()
}

/// What the player holds, pack in order then equipment by slot.
fn player_ids(w: &World) -> Vec<ItemId> {
    let store = w.items();
    let mut out = store.inventory(player()).to_vec();
    out.extend(store.equipment(player()).into_iter().map(|(_, id)| id));
    out
}

/// A copy of an item of the world, placed in `owner`'s pack.
fn another_item(w: &mut World, owner: cotoroid_protocol::EntityId) -> ItemId {
    let (_, template) = w.items().iter().next().expect("an item");
    let mut item = template.clone();
    item.location = ItemLocation::Inventory(owner);
    w.add_item(item).expect("holder")
}

#[test]
fn a_carried_item_keeps_its_handle_across_a_module_change() {
    let (a, b) = (items_module(), items_module_b());
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    let carried = player_ids(&w);
    assert_eq!(
        carried.len(),
        2,
        "the stacked medpacs and the wielded blaster"
    );
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(player_ids(&w), carried, "the same handles in module B");
    // The handles name the same items there.
    for id in &carried {
        assert!(w.items().get(*id).is_some());
    }
    assert_eq!(w.item_stats().id_collisions, 0);
}

#[test]
fn no_handle_is_reused_after_a_change_and_a_return() {
    let (a, b) = (items_module(), items_module_b());
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    let carried = player_ids(&w);
    let in_a = all_ids(&w);
    let creature_in_a = w.items().inventory(interact_common::creature()).to_vec();
    let mut marks = vec![w.item_high_water()];
    assert!(marks[0] > in_a.iter().map(|i| i.0).max().unwrap());

    // Into B: its own items are numbered above everything A ever gave.
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    marks.push(w.item_high_water());
    let in_b = all_ids(&w);
    let own_b: BTreeSet<ItemId> = in_b
        .iter()
        .copied()
        .filter(|id| !carried.contains(id))
        .collect();
    assert!(!own_b.is_empty(), "module B has items of its own");
    assert!(
        own_b.iter().all(|id| id.0 >= marks[0]),
        "B's own items are above A's high-water mark: {own_b:?} {marks:?}"
    );
    assert!(own_b.is_disjoint(&in_a));
    let made_in_b = another_item(&mut w, player());
    assert!(!in_a.contains(&made_in_b) && !in_b.contains(&made_in_b));
    assert!(made_in_b.0 >= marks[1], "a new item is above the mark");

    // Back to A: its own items keep their handles, the player's items are
    // the ones carried (and the one made in B), and what is made now is
    // above everything seen.
    w.force_transition(MOD_A, "SYN_WP");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    marks.push(w.item_high_water());
    assert_eq!(
        w.items().inventory(interact_common::creature()),
        creature_in_a.as_slice(),
        "A's creature kept its items under the same handles"
    );
    let mut expected = carried.clone();
    expected.insert(1, made_in_b);
    let mut now = player_ids(&w);
    now.sort();
    expected.sort();
    assert_eq!(now, expected);
    let made_in_a = another_item(&mut w, player());
    let seen: BTreeSet<ItemId> = in_a
        .iter()
        .chain(&in_b)
        .copied()
        .chain([made_in_b])
        .collect();
    assert!(!seen.contains(&made_in_a), "{made_in_a:?} was reused");
    assert!(made_in_a.0 >= *marks.last().unwrap());
    assert!(
        marks.windows(2).all(|p| p[0] <= p[1]),
        "the high-water mark only grows: {marks:?}"
    );
    assert_eq!(w.item_stats().id_collisions, 0);
}

#[test]
fn a_second_trip_to_b_and_back_still_reuses_nothing() {
    let (a, b) = (items_module(), items_module_b());
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    let mut seen: BTreeSet<ItemId> = all_ids(&w);
    let mut mark = w.item_high_water();
    for (to, wp) in [
        (MOD_B, ""),
        (MOD_A, "SYN_WP"),
        (MOD_B, ""),
        (MOD_A, "SYN_WP"),
    ] {
        w.force_transition(to, wp);
        run(&mut w, 1);
        assert!(w.item_high_water() >= mark);
        mark = w.item_high_water();
        let fresh = another_item(&mut w, player());
        assert!(seen.insert(fresh), "{fresh:?} was reused after {to}");
        seen.extend(all_ids(&w));
    }
    assert_eq!(w.item_stats().id_collisions, 0);
}

#[test]
fn a_run_with_a_change_is_deterministic_with_stable_handles() {
    let hash = || {
        let (a, b) = (items_module(), items_module_b());
        let mut w = world(&a, &b);
        open_and_take(&mut w);
        let mut events = Vec::new();
        for (to, wp) in [(MOD_B, ""), (MOD_A, "SYN_WP"), (MOD_B, "")] {
            w.force_transition(to, wp);
            events.extend(run(&mut w, 20));
        }
        cotoroid_core::determinism_hash(&events, &w.snapshot()).unwrap()
    };
    assert_eq!(hash(), hash());
}

#[test]
fn the_stock_of_a_store_in_a_module_entered_follows_the_renumbering() {
    let a = items_module();
    let mut b = items_module_b();
    let entry = |res: &str| {
        let mut e = Struct::new(0);
        e.push("InventoryRes", Value::ResRef(ResRef::new(res)));
        e.push("Infinite", Value::Byte(0));
        e
    };
    b.set("syn_m.utm", "BuySellFlag", Value::Byte(3));
    b.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![entry("syn_blaster"), entry("syn_great")]),
    );
    let mut w = world(&a, &b);
    let mark = w.item_high_water();
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    let stores = w.store_entities();
    assert_eq!(stores.len(), 1, "module B has its store");
    let stock = w.stock_view(stores[0]);
    assert_eq!(stock.len(), 2, "both entries still name their items");
    for s in &stock {
        assert!(s.item.item.0 >= mark, "{:?} below {mark}", s.item.item);
        assert_eq!(
            w.items().owner_of(s.item.item),
            Some(stores[0]),
            "the store holds the item its stock names"
        );
    }
}

// ---- names survive a module that never read the template -------------------------------

/// A player item made from a template in module A keeps its name, its
/// description and its value in module B, whose load never read that
/// template (inventory rows showed the item code).
#[test]
fn a_carried_item_keeps_its_name_in_a_module_without_its_template() {
    use cotoroid_formats::gff::{LocString, LocSubstring};
    let mut a = items_module();
    a.set(
        "syn_blaster.uti",
        "LocalizedName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "embedded blaster".to_owned(),
            }],
        }),
    );
    let b = module_b();
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    let find = |w: &World| {
        let id = player_ids(w)
            .into_iter()
            .find(|id| w.items().get(*id).is_some_and(|i| i.base_item == BLASTER))
            .expect("the blaster");
        w.item_text(id).name
    };
    assert_eq!(find(&w).as_deref(), Some("embedded blaster"));
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(find(&w).as_deref(), Some("embedded blaster"));
}

/// Module A with the blaster given an embedded name.
fn named_module_a() -> TestModule {
    use cotoroid_formats::gff::{LocString, LocSubstring};
    let mut a = items_module();
    a.set(
        "syn_blaster.uti",
        "LocalizedName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "embedded blaster".to_owned(),
            }],
        }),
    );
    a.set(
        "syn_sword.uti",
        "LocalizedName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "embedded sword".to_owned(),
            }],
        }),
    );
    a
}

fn blaster_name(w: &World) -> Option<String> {
    let id = player_ids(w)
        .into_iter()
        .find(|id| w.items().get(*id).is_some_and(|i| i.base_item == BLASTER))
        .expect("the blaster");
    w.item_text(id).name
}

/// A save made in module B holds the carried item by template name; the
/// restore reads that template again (it came from A), so the item is
/// still named.
#[test]
fn a_save_in_the_module_entered_restores_the_carried_items_name() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let a = named_module_a();
    // Rules come from the files of the module loaded, so B shares A's tables
    // (an install has one set).
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let bytes = save_world(
        &w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves")
    .to_bytes()
    .expect("bytes");
    let save = NativeSave::parse(&bytes).expect("parses");
    // The install's stack: module B's files, and the templates that came from A.
    let mut stack = a.clone();
    for (name, bytes) in b.files() {
        stack.file(&name, bytes);
    }
    let mut manager = stack.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, cotoroid_core::script::ScriptMode::Strict)),
        },
    )
    .expect("restores")
    .world;
    restored.step(&[]);
    assert_eq!(restored.module_name(), Some(MOD_B));
    assert_eq!(blaster_name(&restored).as_deref(), Some("embedded blaster"));
}

/// A party member's gear keeps its name in a module that never read its
/// template.
#[test]
fn a_party_members_item_keeps_its_name_in_a_module_without_its_template() {
    let (a, b) = (named_module_a(), module_b());
    let mut w = world(&a, &b);
    let npc = interact_common::creature();
    w.party_add_member(2, npc).expect("joins");
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let mut named = 0;
    for (id, item) in w.items().iter() {
        if item.base_item == SWORD && item.template.is_some() {
            assert_eq!(w.item_text(id).name.as_deref(), Some("embedded sword"));
            named += 1;
        }
    }
    assert!(named > 0, "a templated sword travelled with the member");
}

/// The test install's archives: `modules/<name>.mod` opens to that module's
/// files; there is no `chitin.key` content and no RIM.
#[derive(Debug)]
struct ModuleOpener(std::collections::BTreeMap<String, Vec<(String, Vec<u8>)>>);

impl cotoroid_resources::ArchiveOpener for ModuleOpener {
    fn open_erf(
        &self,
        id: cotoroid_resources::ProviderId,
        kind: cotoroid_resources::ProviderKind,
        path: &std::path::Path,
    ) -> Result<cotoroid_resources::SharedProvider, cotoroid_resources::ResourceError> {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut p = cotoroid_resources::MemoryProvider::new(id, kind);
        for (name, bytes) in self.0.get(&stem).into_iter().flatten() {
            p.push(cotoroid_resources::ResourceKey::parse(name)?, bytes.clone());
        }
        Ok(std::sync::Arc::new(p))
    }

    fn open_rim(
        &self,
        id: cotoroid_resources::ProviderId,
        kind: cotoroid_resources::ProviderKind,
        path: &std::path::Path,
    ) -> Result<cotoroid_resources::SharedProvider, cotoroid_resources::ResourceError> {
        self.open_erf(id, kind, path)
    }

    fn open_chitin(
        &self,
        _key_path: &std::path::Path,
        _game_root: &std::path::Path,
    ) -> Result<Vec<cotoroid_resources::SharedProvider>, cotoroid_resources::ResourceError> {
        Ok(Vec::new())
    }
}

/// An install laid out as a real one: each module's files in its own
/// archive, the rules tables (one set for the install) in `override`. A
/// template only module A holds is not readable while B is the module.
pub(crate) fn install(
    a: &TestModule,
    b: &TestModule,
) -> (tempfile::TempDir, cotoroid_resources::ResourceManager) {
    install_all(&[(MOD_A, a), (MOD_B, b)])
}

/// [`install`] with any modules.
pub(crate) fn install_all(
    all: &[(&str, &TestModule)],
) -> (tempfile::TempDir, cotoroid_resources::ResourceManager) {
    use cotoroid_resources::{
        ContentProfile, LayerStackBuilder, ProfileId, ResourceManager, StackOptions,
    };
    let dir = tempfile::tempdir().expect("temp dir");
    let put = |rel: &str, bytes: &[u8]| {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("dirs");
        std::fs::write(p, bytes).expect("writes");
    };
    put("chitin.key", b"");
    let mut modules = std::collections::BTreeMap::new();
    for (name, m) in all {
        put(&format!("modules/{name}.mod"), b"");
        let (tables, own): (Vec<_>, Vec<_>) = m
            .files()
            .into_iter()
            .partition(|(f, _)| f.ends_with(".2da"));
        for (f, bytes) in tables {
            put(&format!("override/{f}"), &bytes);
        }
        modules.insert((*name).to_owned(), own);
    }
    let profile = ContentProfile {
        id: ProfileId::K1Vanilla,
        install_root: dir.path().to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let (builder, _) = LayerStackBuilder::from_profile(
        &profile,
        StackOptions::default(),
        Some(std::sync::Arc::new(ModuleOpener(modules))),
    )
    .expect("profile");
    let manager: ResourceManager = builder.build().expect("stack");
    (dir, manager)
}

/// The same save restored from an install whose module archives are
/// separate: the carried item's template is not in B's archive, so the
/// restore reads it from A's, the module the save keeps it came from
/// (the digest decides). Before, every save holding an item carried out of
/// another module was refused (`content:item template`).
#[test]
fn a_template_carried_from_another_module_is_read_from_that_module_on_restore() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let a = named_module_a();
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let bytes = save_world(
        &w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves")
    .to_bytes()
    .expect("bytes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let (_dir, mut manager) = install(&a, &b);
    manager
        .set_module_by_name(Some(&cotoroid_resources::ResRef::new(MOD_B).expect("name")))
        .expect("module B");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, cotoroid_core::script::ScriptMode::Strict)),
        },
    )
    .expect("restores");
    assert!(
        restored.content.item_templates_from_other_modules >= 1,
        "the blaster's template is read with module A current"
    );
    assert!(
        !manager.remember_modules(false),
        "the restore forgets the module capsules it kept while it ran"
    );
    let mut restored = restored.world;
    restored.step(&[]);
    assert_eq!(restored.module_name(), Some(MOD_B));
    assert_eq!(blaster_name(&restored).as_deref(), Some("embedded blaster"));
}

/// Module A is not kept (`modulesave.2da`): the save has no
/// world of it and cannot say where the programs and the item the player
/// carried out of it came from. The restore finds them in the install's
/// other modules (ADR-0031 amendment 39). Before, every save made after a
/// module the game does not keep was refused.
#[test]
fn a_save_made_after_a_module_that_is_not_kept_restores() {
    use cotoroid_core::world_save::{RestoreContext, restore_world, save_world};

    let mut a = named_module_a();
    crate::transitions::module_saves(&mut a, &[(MOD_A, "0", "****", "****")]);
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert!(w.kept_modules().is_empty(), "A is gone for good");
    let bytes = save_world(&w, &kept_info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    let (_dir, mut manager) = kept_manager(&a, &b);
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, cotoroid_core::script::ScriptMode::Strict)),
        },
    )
    .expect("restores");
    assert!(restored.content.item_templates_from_other_modules >= 1);
    let mut restored = restored.world;
    assert_eq!(
        restored.step(&[]),
        w.step(&[]),
        "the same world from here on"
    );
    assert_eq!(restored.module_name(), Some(MOD_B));
    assert_eq!(blaster_name(&restored).as_deref(), Some("embedded blaster"));
}

/// A talk table of one string: another one makes the save differ from the
/// content, so that it has to be brought forward.
fn table(words: &str) -> std::sync::Arc<cotoroid_core::dialogue::TalkTable> {
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    let mut t = Tlk::new(0);
    t.push(TlkRecord::with_text(words).expect("record"));
    let bytes = t.to_bytes().expect("tlk");
    std::sync::Arc::new(cotoroid_core::dialogue::TalkTable::parse(bytes).expect("table"))
}

/// A save in B of a game that carries A's blaster, A left for good.
fn unkept_save() -> (TestModule, TestModule, cotoroid_save::native::NativeSave) {
    let mut a = named_module_a();
    crate::transitions::module_saves(&mut a, &[(MOD_A, "0", "****", "****")]);
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert!(w.kept_modules().is_empty(), "A is gone for good");
    w.attach_talk_table(table("old words"));
    let bytes = cotoroid_core::world_save::save_world(&w, &kept_info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    (a, b, save)
}

fn bring_forward(
    a: &TestModule,
    b: &TestModule,
    save: &cotoroid_save::native::NativeSave,
) -> cotoroid_core::world_save::Restored {
    use cotoroid_core::world_save::{RestoreContext, RestoreMode, restore_world_with};
    let (_dir, mut manager) = kept_manager(a, b);
    let ctx = RestoreContext {
        talk: Some(table("new words")),
        ..kept_ctx(&mut manager, a, b)
    };
    restore_world_with(save, ctx, RestoreMode::BringForward).expect("brought forward")
}

/// `m` with a blaster template whose name is `name`.
fn with_blaster_named(m: &TestModule, name: &str) -> TestModule {
    use cotoroid_formats::gff::{LocString, LocSubstring};
    let mut named = named_module_a();
    named.set(
        "syn_blaster.uti",
        "LocalizedName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: name.to_owned(),
            }],
        }),
    );
    let mut m = m.clone();
    let bytes = named.current("syn_blaster.uti").expect("the template");
    m.file("syn_blaster.uti", bytes);
    m
}

/// Datapads without a description after
/// a save was brought forward. An item carried out of a module the game does
/// not keep has its template in none of the save's modules, and bringing the
/// save forward dropped it. It is read from the install's other modules now
/// (ADR-0031 amendment 45), and the next save restores exactly with it.
#[test]
fn a_save_brought_forward_keeps_the_text_of_an_item_from_an_unkept_module() {
    use cotoroid_core::world_save::{RestoreContext, restore_world, save_world};
    let (a, b, save) = unkept_save();
    let restored = bring_forward(&a, &b, &save);
    let report = restored.brought_forward.expect("a report");
    assert!(report.nameless.is_empty(), "{:?}", report.nameless);
    assert!(
        report.changed.iter().all(|c| c.kind != "item template"),
        "{:?}",
        report.changed
    );
    assert_eq!(
        blaster_name(&restored.world).as_deref(),
        Some("embedded blaster")
    );
    let next = save_world(&restored.world, &kept_info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let next = cotoroid_save::native::NativeSave::parse(&next).expect("parses");
    let (_dir, mut manager) = kept_manager(&a, &b);
    let ctx = RestoreContext {
        talk: Some(table("new words")),
        ..kept_ctx(&mut manager, &a, &b)
    };
    let again = restore_world(&next, ctx).expect("the next save restores exactly");
    assert_eq!(
        blaster_name(&again.world).as_deref(),
        Some("embedded blaster")
    );
}

/// The template changed in its module: the item takes the version the
/// profile has now, as one of the save's own modules would.
#[test]
fn a_save_brought_forward_takes_the_new_version_from_an_unkept_module() {
    let (a, b, save) = unkept_save();
    let restored = bring_forward(&with_blaster_named(&a, "renamed blaster"), &b, &save);
    assert_eq!(
        blaster_name(&restored.world).as_deref(),
        Some("renamed blaster")
    );
    assert!(
        restored
            .brought_forward
            .expect("report")
            .nameless
            .is_empty()
    );
}

/// No module has the template any more: the report names it.
#[test]
fn a_carried_item_whose_template_is_gone_is_named_in_the_report() {
    let (_, b, save) = unkept_save();
    let report = bring_forward(&b, &b, &save)
        .brought_forward
        .expect("a report");
    assert!(
        report.nameless.iter().any(|n| n == "syn_blaster"),
        "{:?}",
        report.nameless
    );
    assert!(
        report.summary().contains("no name or description found"),
        "{}",
        report.summary()
    );
}

/// A template the other modules hold only under another digest is still
/// refused: the fallback finds the saved template or nothing.
#[test]
fn a_carried_template_changed_in_its_module_is_refused_on_restore() {
    use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
    use cotoroid_save::native::NativeSave;

    let a = named_module_a();
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    let bytes = save_world(
        &w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves")
    .to_bytes()
    .expect("bytes");
    let save = NativeSave::parse(&bytes).expect("parses");
    // The install's A now holds the blaster's template with another tag.
    let mut changed = a.clone();
    changed.set("syn_blaster.uti", "Tag", Value::ExoString("CHANGED".into()));
    let (_dir, mut manager) = install(&changed, &b);
    manager
        .set_module_by_name(Some(&cotoroid_resources::ResRef::new(MOD_B).expect("name")))
        .expect("module B");
    let err = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, cotoroid_core::script::ScriptMode::Strict)),
        },
    )
    .expect_err("refused");
    let text = err.to_string();
    assert!(
        text.contains("item template") && text.contains("syn_blaster"),
        "{text}"
    );
}

// ---- kept modules built after the load (ADR-0031 amendment 34) ------------------------

/// A save made in module B with module A kept, on an install whose modules
/// are separate archives, and the two modules.
fn kept_save() -> (TestModule, TestModule, cotoroid_save::native::NativeSave) {
    use cotoroid_core::world_save::save_world;
    let a = named_module_a();
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let mut w = world(&a, &b);
    open_and_take(&mut w);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.kept_modules(), [MOD_A]);
    let bytes = save_world(&w, &kept_info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    (a, b, save)
}

pub(crate) fn kept_info() -> cotoroid_core::world_save::SaveInfo {
    cotoroid_core::world_save::SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn kept_manager(
    a: &TestModule,
    b: &TestModule,
) -> (tempfile::TempDir, cotoroid_resources::ResourceManager) {
    let (dir, mut manager) = install(a, b);
    manager
        .set_module_by_name(Some(&cotoroid_resources::ResRef::new(MOD_B).expect("name")))
        .expect("module B");
    (dir, manager)
}

fn kept_ctx<'m>(
    manager: &'m mut cotoroid_resources::ResourceManager,
    a: &TestModule,
    b: &TestModule,
) -> cotoroid_core::world_save::RestoreContext<'m> {
    cotoroid_core::world_save::RestoreContext {
        manager,
        profile: "synthetic",
        talk: None,
        module_source: Some(source(a, b, cotoroid_core::script::ScriptMode::Strict)),
    }
}

/// The current world restores at once; the kept one is refused to a save
/// and to a module change until its content is built and put in, and then
/// the world saves the same bytes as a world restored in full.
#[test]
fn a_deferred_restore_saves_the_same_bytes_once_its_kept_modules_are_in() {
    use cotoroid_core::world_save::{
        NoPhases, SaveError, attach_deferred, restore_world, restore_world_deferring, save_world,
        snapshot_hash,
    };
    let (a, b, save) = kept_save();
    let (_d1, mut m1) = kept_manager(&a, &b);
    let full = restore_world(&save, kept_ctx(&mut m1, &a, &b)).expect("restores in full");
    let (_d2, mut m2) = kept_manager(&a, &b);
    let mut lazy = restore_world_deferring(&save, kept_ctx(&mut m2, &a, &b), &mut NoPhases)
        .expect("restores the current world");
    let deferred = lazy.deferred.take().expect("module A left for later");
    assert!(deferred.has(MOD_A));
    assert!(lazy.world.has_deferred_content());
    assert_eq!(
        snapshot_hash(&lazy.world).expect("hash"),
        snapshot_hash(&full.world).expect("hash")
    );
    assert!(matches!(
        save_world(&lazy.world, &kept_info()),
        Err(SaveError::KeptContentPending)
    ));

    // Entering A before its content is in: refused, nothing changes.
    let mut early = lazy.world.clone();
    early.force_transition(MOD_A, "");
    run(&mut early, 1);
    assert_eq!(early.module_name(), Some(MOD_B), "refused");

    let (_d3, mut m3) = kept_manager(&a, &b);
    let built =
        attach_deferred(&deferred, kept_ctx(&mut m3, &a, &b), &mut NoPhases).expect("builds A");
    assert_eq!(
        lazy.world
            .install_deferred_kept(deferred.originals(), built),
        1
    );
    assert!(!lazy.world.has_deferred_content());
    let one = save_world(&full.world, &kept_info()).expect("saves");
    let two = save_world(&lazy.world, &kept_info()).expect("saves");
    assert_eq!(one.payload, two.payload, "the same bytes as a full restore");
}

/// What the adapter's loader does at a module change, in the test's own
/// thread: builds the kept modules when asked.
#[derive(Debug)]
struct BuildWhenAsked {
    deferred: cotoroid_core::world_save::DeferredKept,
    a: TestModule,
    b: TestModule,
}

impl cotoroid_core::DeferredContent for BuildWhenAsked {
    fn pending(&self, module: &str) -> bool {
        self.deferred.has(module)
    }

    fn attached(
        &self,
        module: &str,
        _kept: &std::sync::Arc<World>,
    ) -> Result<std::sync::Arc<World>, String> {
        let (_dir, mut manager) = kept_manager(&self.a, &self.b);
        let built = cotoroid_core::world_save::attach_deferred(
            &self.deferred,
            kept_ctx(&mut manager, &self.a, &self.b),
            &mut cotoroid_core::world_save::NoPhases,
        )
        .map_err(|e| e.to_string())?;
        built.get(module).cloned().ok_or_else(|| "not built".into())
    }
}

/// A module change into a kept module whose content is not in yet takes it
/// first: the run goes on exactly as from a full restore.
#[test]
fn a_module_change_into_a_kept_module_builds_it_first_and_runs_the_same() {
    use cotoroid_core::world_save::{
        NoPhases, restore_world, restore_world_deferring, snapshot_hash,
    };
    let (a, b, save) = kept_save();
    let (_d1, mut m1) = kept_manager(&a, &b);
    let mut full = restore_world(&save, kept_ctx(&mut m1, &a, &b))
        .expect("restores in full")
        .world;
    let (_d2, mut m2) = kept_manager(&a, &b);
    let mut lazy = restore_world_deferring(&save, kept_ctx(&mut m2, &a, &b), &mut NoPhases)
        .expect("restores the current world");
    let deferred = lazy.deferred.take().expect("module A left for later");
    let mut w = lazy.world;
    w.set_deferred_content(Some(std::sync::Arc::new(BuildWhenAsked {
        deferred,
        a: a.clone(),
        b: b.clone(),
    })));
    for world in [&mut full, &mut w] {
        world.force_transition(MOD_A, "");
        run(world, 30);
        assert_eq!(world.module_name(), Some(MOD_A));
    }
    assert_eq!(
        snapshot_hash(&w).expect("hash"),
        snapshot_hash(&full).expect("hash")
    );
    assert_eq!(blaster_name(&w), blaster_name(&full));
}

/// A build after the load that is asked to stop (the game closing) stops
/// before its next module with `RestoreError::Stopped`.
#[test]
fn a_build_of_kept_modules_stops_when_asked() {
    use cotoroid_core::world_save::{
        NoPhases, RestoreError, RestorePhases, attach_deferred, restore_world_deferring,
    };
    struct Stop;
    impl RestorePhases for Stop {
        fn stop(&self) -> bool {
            true
        }
    }
    let (a, b, save) = kept_save();
    let (_d, mut m) = kept_manager(&a, &b);
    let mut lazy = restore_world_deferring(&save, kept_ctx(&mut m, &a, &b), &mut NoPhases)
        .expect("restores the current world");
    let deferred = lazy.deferred.take().expect("module A left for later");
    let (_d2, mut m2) = kept_manager(&a, &b);
    let err = attach_deferred(&deferred, kept_ctx(&mut m2, &a, &b), &mut Stop).expect_err("stops");
    assert!(matches!(err, RestoreError::Stopped), "{err}");
    assert_eq!(err.code(), "stopped");
}
