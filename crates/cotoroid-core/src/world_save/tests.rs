// SPDX-License-Identifier: GPL-3.0-or-later

use super::{RestoreContext, SaveError, SaveInfo, restore_world, save_world};
use crate::world::{SYNTHETIC_ENTITY, World};
use cotoroid_protocol::{CoreEvent, Tick};

#[test]
fn pending_events_refuse_a_save_in_current_or_kept_worlds() {
    let mut child = World::synthetic(2);
    child.out.push(CoreEvent::TargetReached {
        tick: Tick(0),
        entity: SYNTHETIC_ENTITY,
    });
    assert_eq!(
        save_world(&child, &SaveInfo::default()).expect_err("pending event"),
        SaveError::MidStep("events pending"),
    );
    let mut root = World::synthetic(1);
    root.transit
        .kept
        .insert("syn_kept".into(), std::sync::Arc::new(child));
    assert_eq!(
        save_world(&root, &SaveInfo::default()).expect_err("kept event"),
        SaveError::MidStep("events pending"),
    );
}

#[test]
fn nested_kept_worlds_restore_their_own_ticks_and_rng_streams() {
    let mut leaf = World::synthetic(3);
    for _ in 0..77 {
        leaf.step(&[]);
    }
    let mut child = World::synthetic(2);
    child
        .transit
        .kept
        .insert("syn_leaf".into(), std::sync::Arc::new(leaf));
    let mut root = World::synthetic(1);
    root.transit
        .kept
        .insert("syn_child".into(), std::sync::Arc::new(child));
    let save = save_world(&root, &SaveInfo::default()).expect("save nested worlds");
    let mut manager = cotoroid_resources::ResourceManager::from_layers(Default::default())
        .expect("synthetic manager");
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "",
            talk: None,
            module_source: None,
        },
    )
    .expect("restore nested worlds")
    .world;
    for _ in 0..1000 {
        assert_eq!(root.step(&[]), restored.step(&[]));
        fn leaf(w: &mut World) -> &mut World {
            let child =
                std::sync::Arc::make_mut(w.transit.kept.get_mut("syn_child").expect("child"));
            std::sync::Arc::make_mut(child.transit.kept.get_mut("syn_leaf").expect("leaf"))
        }
        let a = leaf(&mut root).step(&[]);
        let b = leaf(&mut restored).step(&[]);
        assert_eq!(a, b);
    }
}

/// A plain item for the entity `SYNTHETIC_ENTITY`.
fn pack_item(base_item: i32) -> crate::items::Item {
    crate::items::Item {
        template: None,
        tag: String::new(),
        base_item,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: crate::items::ItemLocation::Inventory(SYNTHETIC_ENTITY),
    }
}

/// ADR-0025 amendment 3: handles that do not start at 0 and are not
/// contiguous (a carried item, a world numbered above the run's mark) are
/// saved and restored as they are, in the current world and in a kept one,
/// and the restored world encodes to the very bytes it was read from.
#[test]
fn item_handles_survive_a_save_and_restore_in_the_current_and_kept_worlds() {
    use crate::items::ItemId;
    let mut child = World::synthetic(2);
    {
        let mut store = child.saved_items();
        store.insert_with_id(ItemId(7), pack_item(1));
        store.insert_with_id(ItemId(9), pack_item(2));
        child.restore_items(store);
    }
    let mut root = World::synthetic(1);
    {
        let mut store = root.saved_items();
        store.insert_with_id(ItemId(500), pack_item(3));
        store.insert_with_id(ItemId(12), pack_item(4));
        root.restore_items(store);
    }
    root.transit
        .kept
        .insert("syn_kept".into(), std::sync::Arc::new(child));
    assert_eq!(root.item_high_water(), 501);

    let info = SaveInfo::default();
    let save = save_world(&root, &info).expect("saves");
    let bytes = save_world(&root, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let mut manager =
        cotoroid_resources::ResourceManager::from_layers(Default::default()).expect("manager");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(restored.items(), root.items());
    assert_eq!(restored.item_high_water(), 501);
    assert_eq!(
        restored
            .items()
            .iter()
            .map(|(id, _)| id.0)
            .collect::<Vec<_>>(),
        [12, 500]
    );
    let kept = restored.kept_module("syn_kept").expect("kept");
    let original = root.kept_module("syn_kept").expect("kept");
    assert_eq!(kept.items(), original.items());
    assert_eq!(
        kept.items().iter().map(|(id, _)| id.0).collect::<Vec<_>>(),
        [7, 9]
    );
    let again = save_world(&restored, &info)
        .expect("saves again")
        .to_bytes()
        .expect("writes");
    assert_eq!(
        super::without_debug(&again),
        super::without_debug(&bytes),
        "the restored world encodes to the same bytes"
    );
}

/// A world that never carried an item between modules saves no field the
/// schema before amendment 3 did not have.
#[test]
fn a_world_with_no_id_collision_saves_no_collision_counter() {
    let w = World::synthetic(1);
    let json = serde_json::to_string(&w.item_stats()).expect("json");
    assert!(!json.contains("id_collisions"), "{json}");
}

/// ADR-0031 amendment 10: an item's texture variation is saved by serde and
/// restored as it was; the restored world encodes to the very bytes it was
/// read from.
#[test]
fn an_items_texture_variation_survives_a_save_and_restore() {
    use crate::items::ItemId;
    let mut root = World::synthetic(1);
    {
        let mut store = root.saved_items();
        let mut armour = pack_item(2);
        armour.texture_variation = 7;
        store.insert_with_id(ItemId(3), armour);
        store.insert_with_id(ItemId(4), pack_item(2));
        root.restore_items(store);
    }
    let info = SaveInfo::default();
    let bytes = save_world(&root, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = save_world(&root, &info).expect("saves");
    let mut manager =
        cotoroid_resources::ResourceManager::from_layers(Default::default()).expect("manager");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    let variations: Vec<u8> = restored
        .items()
        .iter()
        .map(|(_, item)| item.texture_variation)
        .collect();
    assert_eq!(variations, [7, 0]);
    let again = save_world(&restored, &info)
        .expect("saves again")
        .to_bytes()
        .expect("writes");
    assert_eq!(super::without_debug(&again), super::without_debug(&bytes));
}

/// ADR-0054 decision 10: the header gains the mod-set fingerprint only when
/// there is one, so every other save writes the bytes it always did, and a
/// save from another mod set or onto `k1-modded` restores with a warning.
#[test]
fn the_mod_set_is_recorded_additively_and_only_warns_on_restore() {
    use super::{profiles_compatible, save_difference};
    let world = World::synthetic(4);
    let plain = SaveInfo {
        profile: "k1-vanilla".into(),
        ..SaveInfo::default()
    };
    let mut a = save_world(&world, &plain).expect("save");
    let mut b = save_world(&world, &plain).expect("save");
    let dir = tempfile::tempdir().expect("tempdir");
    a.write(&dir.path().join("a.cotsav")).expect("write");
    b.write(&dir.path().join("b.cotsav")).expect("write");
    let bytes = std::fs::read(dir.path().join("a.cotsav")).expect("read");
    assert_eq!(
        bytes,
        std::fs::read(dir.path().join("b.cotsav")).expect("read")
    );
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("mod_set"), "absent field not written");
    assert_eq!(a.header.mod_set, None);

    let fp = "ab".repeat(32);
    let modded = SaveInfo {
        profile: "k1-modded".into(),
        mod_set: Some(fp.clone()),
        ..SaveInfo::default()
    };
    let mut m = save_world(&world, &modded).expect("save");
    m.write(&dir.path().join("m.cotsav")).expect("write");
    let back = cotoroid_save::native::NativeSave::read(&dir.path().join("m.cotsav")).expect("read");
    assert_eq!(back.header.mod_set.as_deref(), Some(fp.as_str()));
    assert_eq!(back.header.snapshot_hash, a.header.snapshot_hash);
    assert_eq!(back.payload, a.payload, "the payload does not change");

    // Same profile and set: nothing to say.
    assert_eq!(save_difference(&back.header, "k1-modded", Some(&fp)), None);
    assert_eq!(save_difference(&a.header, "k1-vanilla", None), None);
    // Another set: a warning naming both.
    let other = "cd".repeat(32);
    let w = save_difference(&back.header, "k1-modded", Some(&other)).expect("warning");
    assert!(
        w.contains("abababababababab") && w.contains("cdcdcdcdcdcdcdcd"),
        "{w}"
    );
    // A vanilla save on modded, and back.
    let w = save_difference(&a.header, "k1-modded", Some(&fp)).expect("warning");
    assert!(
        w.contains("`k1-vanilla`") && w.contains("no mod set"),
        "{w}"
    );
    assert!(profiles_compatible("k1-vanilla", "k1-modded"));
    assert!(profiles_compatible("k1-modded", "k1-patched"));
    assert!(profiles_compatible("k1-patched", "k1-patched"));
    // KotOR II (ADR-0064): its own modded profile, never across games.
    assert!(profiles_compatible("k2-vanilla", "k2-modded"));
    assert!(profiles_compatible("k2-modded", "k2-vanilla"));
    assert!(!profiles_compatible("k2-vanilla", "k1-modded"));
    assert!(!profiles_compatible("k1-modded", "k2-modded"));
    assert!(!profiles_compatible("k1-patched", "k2-vanilla"));
    // `k2-patched` relates to the others as `k1-patched` does: exact, or via modded.
    assert!(profiles_compatible("k2-patched", "k2-patched"));
    assert!(profiles_compatible("k2-patched", "k2-modded"));
    assert!(profiles_compatible("k2-modded", "k2-patched"));
    assert!(!profiles_compatible("k2-patched", "k2-vanilla"));
    assert!(!profiles_compatible("k2-vanilla", "k2-patched"));
    assert!(!profiles_compatible("k2-patched", "k1-patched"));
    assert!(!profiles_compatible("k1-patched", "k2-patched"));
    assert!(!profiles_compatible("synthetic", "k1-modded"));
    assert!(
        !profiles_compatible("k1-patched", "k1-vanilla"),
        "fixed profiles still refuse"
    );

    // A save from another mod set restores (the warning is the caller's).
    let mut manager = cotoroid_resources::ResourceManager::from_layers(Default::default())
        .expect("synthetic manager");
    let restored = restore_world(
        &back,
        RestoreContext {
            manager: &mut manager,
            profile: "k1-modded",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores");
    assert_eq!(restored.header.mod_set.as_deref(), Some(fp.as_str()));
    // ... and onto vanilla, as a profile difference only.
    let mut manager = cotoroid_resources::ResourceManager::from_layers(Default::default())
        .expect("synthetic manager");
    restore_world(
        &back,
        RestoreContext {
            manager: &mut manager,
            profile: "k1-vanilla",
            talk: None,
            module_source: None,
        },
    )
    .expect("a modded save is not refused for its profile alone");
    // A k1-patched save on k1-vanilla is still refused.
    let k = save_world(
        &world,
        &SaveInfo {
            profile: "k1-patched".into(),
            ..SaveInfo::default()
        },
    )
    .expect("save");
    let mut manager = cotoroid_resources::ResourceManager::from_layers(Default::default())
        .expect("synthetic manager");
    assert!(matches!(
        restore_world(
            &k,
            RestoreContext {
                manager: &mut manager,
                profile: "k1-vanilla",
                talk: None,
                module_source: None,
            },
        ),
        Err(super::RestoreError::Profile { .. })
    ));
}
