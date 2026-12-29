// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, dead_code)]

//! The workbench: upgrade slots, installing and removing, the properties that
//! wait for an upgrade, the upgrade screen and its refusals (ADR-0030 amendment 5, `specs/items.md` section 16) on the synthetic module
//! with a synthetic `baseitems.2da`, cost tables and `upgrade.2da`. Tests that
//! pin a provisional choice say so. No game content.

use crate::combat_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::items::{ItemLocation, slots};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, ItemId, PlayContext, Query, QueryResult, RejectReason,
    UpgradeRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{cmd, player};
use scripts_common::{E, d};

use crate::upgrades_common;
use upgrades_common::*;

// ---- slots and the query -------------------------------------------------------------

#[test]
fn slots_come_from_the_gated_properties_one_per_type() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let scope = give_upgrade(&mut w, player(), SCOPE);
    let cell = give_upgrade(&mut w, player(), CELL);
    let v = item_view(&w, host);
    let types: Vec<u8> = v.slots.iter().map(|s| s.upgrade_type).collect();
    assert_eq!(types, vec![0, 4], "crystals and scopes, ascending");
    assert_eq!(
        v.slots.iter().map(|s| s.slot).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(v.gates.len(), 3);
    assert!(v.gates.iter().all(|g| !g.active));
    assert_eq!(v.equipped_by, None);
    let fits0: Vec<ItemId> = v.slots[0].fits.iter().map(|f| f.item.item).collect();
    let fits1: Vec<ItemId> = v.slots[1].fits.iter().map(|f| f.item.item).collect();
    assert_eq!(fits0, vec![a]);
    assert_eq!(fits1, vec![scope]);
    assert!(v.slots[0].fits[0].activates && v.slots[1].fits[0].activates);
    assert!(
        !fits0.contains(&cell) && !fits1.contains(&cell),
        "type 5 fits no slot"
    );
    // An item with no gated property has no slots; an unknown item has no view.
    let bare = give_host(&mut w, player(), vec![]);
    assert!(item_view(&w, bare).slots.is_empty());
    assert_eq!(
        w.query(&[Query::UpgradeItem { item: ItemId(9999) }])[0],
        QueryResult::UpgradeItem(None)
    );
}

#[test]
fn the_screen_lists_the_party_items_that_have_slots() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let _bare = give_host(&mut w, player(), vec![]);
    assert_eq!(screen_view(&w), None, "closed");
    open_screen(&mut w);
    let s = screen_view(&w).unwrap();
    assert_eq!(s.hosts.len(), 1);
    assert_eq!(s.hosts[0].item.item, host);
    assert_eq!((s.hosts[0].slot_count, s.hosts[0].filled), (2, 0));
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    accepted(&mut w, install(host, 0, a));
    assert_eq!(screen_view(&w).unwrap().hosts[0].filled, 1);
}

// ---- install and remove ----------------------------------------------------------------

#[test]
fn install_takes_the_upgrade_out_of_the_pack_and_remove_gives_it_back() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let up = give_upgrade(&mut w, player(), CRYSTAL_B);
    open_screen(&mut w);
    let events = accepted(&mut w, install(host, 0, up));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::UpgradeInstalled {
            host: h, slot: 0, upgrade_type: 0, row: 1, ..
        } if *h == host
    )));
    assert!(!pack(&w).contains(&up), "the pack gave the unit up");
    let v = item_view(&w, host);
    let inst = v.slots[0].installed.as_ref().expect("installed");
    assert_eq!(inst.row, CRYSTAL_B);
    assert_eq!(inst.base_item, UPGRADE);
    assert!(v.slots[0].fits.is_empty(), "a filled slot offers nothing");
    assert!(v.gates.iter().any(|g| g.row == CRYSTAL_B && g.active));
    assert!(v.gates.iter().any(|g| g.row == CRYSTAL_A && !g.active));

    let events = accepted(&mut w, remove(host, 0));
    let back = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::UpgradeRemoved { item, row: 1, .. } => Some(*item),
            _ => None,
        })
        .expect("removed event");
    assert!(pack(&w).contains(&back));
    assert_eq!(
        w.item(back).unwrap().template.as_deref(),
        Some("syn_crystal_b")
    );
    assert!(item_view(&w, host).slots[0].installed.is_none());
}

#[test]
fn an_installed_upgrade_keeps_the_icon_it_had_in_the_pack() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let up = give_upgrade(&mut w, player(), CRYSTAL_B);
    let icon = w.item_icon_resref(up);
    assert!(icon.is_some(), "the fixture's base item has an item class");
    open_screen(&mut w);
    assert_eq!(w.installed_upgrade_icon_resref(host, CRYSTAL_B), None);
    accepted(&mut w, install(host, 0, up));
    assert_eq!(w.installed_upgrade_icon_resref(host, CRYSTAL_B), icon);
    assert_eq!(w.installed_upgrade_icon_resref(host, CRYSTAL_A), None);
}
#[test]
fn installing_from_a_stack_takes_one_unit() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let up = give_upgrade(&mut w, player(), CRYSTAL_A);
    w.update_item(up, |i| i.stack_size = 3);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, up));
    assert_eq!(w.item(up).unwrap().stack_size, 2);
    assert_eq!(
        item_view(&w, host).slots[0].installed.as_ref().unwrap().row,
        CRYSTAL_A
    );
}

/// The other items of the pack that are like `host`.
fn others_like(w: &World, host: ItemId) -> Vec<ItemId> {
    let base = w.item(host).unwrap().base_item;
    pack(w)
        .into_iter()
        .filter(|i| *i != host && w.item(*i).unwrap().base_item == base)
        .collect()
}

#[test]
fn a_part_goes_into_one_weapon_of_a_stack() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    w.update_item(host, |i| i.stack_size = 3);
    let up = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    // A refused part leaves the stack as it is.
    let wrong = give_upgrade(&mut w, player(), SCOPE);
    refusal(&mut w, install(host, 0, wrong));
    assert_eq!(w.item(host).unwrap().stack_size, 3);
    accepted(&mut w, install(host, 0, up));
    let it = w.item(host).unwrap();
    assert_eq!((it.stack_size, it.upgrades.len()), (1, 1));
    let rest = others_like(&w, host);
    assert_eq!(rest.len(), 1);
    let it = w.item(rest[0]).unwrap();
    assert_eq!((it.stack_size, it.upgrades.len()), (2, 0));
}

/// A save may hold a stack that got one part for all of it.
#[test]
fn a_part_comes_out_of_one_weapon_of_a_stack() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let up = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, up));
    w.update_item(host, |i| i.stack_size = 2);
    accepted(&mut w, remove(host, 0));
    let it = w.item(host).unwrap();
    assert_eq!((it.stack_size, it.upgrades.len()), (1, 0));
    let rest = others_like(&w, host);
    let it = w.item(rest[0]).unwrap();
    assert_eq!((it.stack_size, it.upgrades.len()), (1, 1));
}

#[test]
fn a_worn_host_can_be_upgraded() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    equip_host(&mut w, host);
    let up = give_upgrade(&mut w, player(), SCOPE);
    open_screen(&mut w);
    assert_eq!(item_view(&w, host).equipped_by, Some(player()));
    assert_eq!(
        screen_view(&w).unwrap().hosts[0].equipped_by,
        Some(player())
    );
    accepted(&mut w, install(host, 1, up));
}

// ---- the gated properties -----------------------------------------------------------------

#[test]
fn a_gated_property_turns_on_with_its_upgrade_and_off_without_it() {
    let mut w = world();
    let atk = derived(&w).values.attack_effects;
    let dmg = derived(&w).values.damage_effects;
    let host = give_host(&mut w, player(), pistol_props());
    equip_host(&mut w, host);
    assert_eq!(derived(&w).values.attack_effects, atk, "nothing installed");
    assert!(w.effects_of(player()).is_empty());
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let scope = give_upgrade(&mut w, player(), SCOPE);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, a));
    assert_eq!(derived(&w).values.attack_effects, atk + 2);
    assert_eq!(
        derived(&w).values.damage_effects,
        dmg,
        "crystal B is not in"
    );
    accepted(&mut w, install(host, 1, scope));
    assert_eq!(derived(&w).values.attack_effects, atk + 3);
    assert_eq!(kinds(&w, player()).len(), 2);
    accepted(&mut w, remove(host, 0));
    assert_eq!(
        derived(&w).values.attack_effects,
        atk + 1,
        "only the scope is left"
    );
    accepted(&mut w, remove(host, 1));
    assert_eq!(derived(&w).values.attack_effects, atk);
    assert!(w.effects_of(player()).is_empty());
}

#[test]
fn an_upgrade_installed_in_the_pack_acts_when_the_item_is_equipped_later() {
    let mut w = world();
    let atk = derived(&w).values.attack_effects;
    let host = give_host(&mut w, player(), pistol_props());
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, a));
    assert_eq!(derived(&w).values.attack_effects, atk, "not worn yet");
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    equip_host(&mut w, host);
    assert_eq!(derived(&w).values.attack_effects, atk + 2);
    assert!(
        w.item_stats()
            .unmodelled
            .get("property:upgrade_active")
            .is_some_and(|n| *n >= 1)
    );
}

// ---- refusals ---------------------------------------------------------------------------------

#[test]
fn every_command_is_refused_while_the_screen_is_closed() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let up = give_upgrade(&mut w, player(), CRYSTAL_A);
    for body in [
        install(host, 0, up),
        remove(host, 0),
        CoreCommand::CloseUpgradeScreen { actor: player() },
    ] {
        assert_eq!(refusal(&mut w, body), RejectReason::NoUpgradeScreen);
    }
    assert!(pack(&w).contains(&up), "nothing moved");
}

#[test]
fn the_refusals_in_check_order() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    let bare = give_host(&mut w, player(), vec![]);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let b = give_upgrade(&mut w, player(), CRYSTAL_B);
    let scope = give_upgrade(&mut w, player(), SCOPE);
    let cell = give_upgrade(&mut w, player(), CELL);
    let not_an_upgrade = give_host(&mut w, player(), vec![]);
    open_screen(&mut w);
    use UpgradeRefusal as R;
    let cannot = RejectReason::CannotUpgrade;
    assert_eq!(
        refusal(&mut w, install(ItemId(9999), 0, a)),
        cannot(R::NoSuchItem)
    );
    assert_eq!(refusal(&mut w, install(bare, 0, a)), cannot(R::NoSlots));
    assert_eq!(refusal(&mut w, install(host, 5, a)), cannot(R::NoSuchSlot));
    assert_eq!(
        refusal(&mut w, install(host, 0, ItemId(9999))),
        cannot(R::NoSuchItem)
    );
    assert_eq!(
        refusal(&mut w, install(host, 0, not_an_upgrade)),
        cannot(R::NotAnUpgrade)
    );
    assert_eq!(
        refusal(&mut w, install(host, 0, scope)),
        cannot(R::WrongType)
    );
    assert_eq!(
        refusal(&mut w, install(host, 0, cell)),
        cannot(R::WrongType)
    );
    assert_eq!(
        refusal(&mut w, install(host, 0, host)),
        cannot(R::NotPossessed)
    );
    assert_eq!(refusal(&mut w, remove(host, 0)), cannot(R::SlotEmpty));
    assert_eq!(refusal(&mut w, remove(bare, 0)), cannot(R::NoSlots));
    accepted(&mut w, install(host, 0, a));
    assert_eq!(refusal(&mut w, install(host, 0, b)), cannot(R::SlotFilled));
    assert!(pack(&w).contains(&b), "a refusal changes nothing");
    // A worn upgrade item is not in a pack.
    let worn = give_upgrade(&mut w, player(), CRYSTAL_B);
    w.update_item(worn, |i| i.base_item = PISTOL);
    // Only a party member can act.
    let outsider = EntityId::new(4242, 0);
    assert!(matches!(
        refusal(
            &mut w,
            CoreCommand::InstallUpgrade {
                actor: outsider,
                host,
                slot: 1,
                upgrade: scope
            }
        ),
        RejectReason::UnknownEntity
    ));
}

#[test]
fn other_commands_are_refused_while_the_screen_is_open() {
    let mut w = world();
    let host = give_host(&mut w, player(), pistol_props());
    open_screen(&mut w);
    assert_eq!(w.control().context(), PlayContext::UpgradeScreen);
    let r = refusal(
        &mut w,
        CoreCommand::Equip {
            actor: player(),
            item: host,
            slot: slots::RIGHT_WEAPON,
        },
    );
    assert_eq!(r, RejectReason::WrongContext);
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    assert_eq!(w.control().context(), PlayContext::World);
    assert!(!w.upgrade_screen_open());
}

// ---- the routine and the context ------------------------------------------------------------

#[test]
fn show_upgrade_screen_opens_the_play_context_and_a_second_call_is_refused() {
    let mut m = content();
    m.script(
        "syn_wb",
        vec![
            d("ShowUpgradeScreen", vec![E::Invalid]),
            d("ShowUpgradeScreen", vec![E::Invalid]),
        ],
    );
    m.on_module_load("syn_wb");
    let mut w = combat_common::load(&m, 1);
    // The module-load script asks in the first step; the screen opens in the
    // next tick's workbench phase.
    let (mut events, _) = w.step(&[]);
    events.extend(w.step(&[]).0);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::UpgradeScreenOpened { selected: None, .. })),
        "{events:?}"
    );
    assert_eq!(w.control().context(), PlayContext::UpgradeScreen);
    assert!(w.upgrade_screen_open());
    let (events, _) = w.step(&[cmd(5, CoreCommand::CloseUpgradeScreen { actor: player() })]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::UpgradeScreenClosed { .. }))
    );
    assert_eq!(w.control().context(), PlayContext::World);
}

// ---- save and restore ---------------------------------------------------------------------------

#[test]
fn installed_upgrades_and_the_open_screen_survive_a_save() {
    let m = content();
    let mut w = combat_common::load(&m, 1);
    let atk = derived(&w).values.attack_effects;
    let host = give_host(&mut w, player(), pistol_props());
    equip_host(&mut w, host);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, a));
    assert_eq!(derived(&w).values.attack_effects, atk + 2);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert!(restored.upgrade_screen_open());
    assert_eq!(restored.control().context(), PlayContext::UpgradeScreen);
    assert_eq!(item_view(&restored, host), item_view(&w, host));
    assert_eq!(derived(&restored).values.attack_effects, atk + 2);
    // The restored world goes on: the upgrade comes out, the bonus goes.
    accepted(&mut restored, remove(host, 0));
    assert_eq!(derived(&restored).values.attack_effects, atk);
    // A world that never met a workbench saves without the new fields.
    let plain_bytes = save_world(&combat_common::load(&m, 1), &info)
        .unwrap()
        .to_bytes()
        .unwrap();
    assert!(!String::from_utf8_lossy(&plain_bytes).contains("upgrade_screen"));
}

#[test]
fn a_gated_limit_counts_only_while_its_upgrade_is_installed() {
    use cotoroid_protocol::EquipRefusal;
    let mut w = world();
    let mut props = pistol_props();
    // Needs a feat the player lacks, but only with crystal A in.
    props.push(gated(P_LIMIT_FEAT, 99, 0, 0, CRYSTAL_A));
    let host = give_host(&mut w, player(), props);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, a));
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    let equip = CoreCommand::Equip {
        actor: player(),
        item: host,
        slot: slots::RIGHT_WEAPON,
    };
    assert_eq!(
        refusal(&mut w, equip.clone()),
        RejectReason::CannotEquip(EquipRefusal::FeatLimit)
    );
    open_screen(&mut w);
    accepted(&mut w, remove(host, 0));
    accepted(&mut w, CoreCommand::CloseUpgradeScreen { actor: player() });
    accepted(&mut w, equip);
}

// ---- the names of the gated properties (68f, ADR-0030 amendment 6) -----------------------

/// The synthetic name tables: `itempropdef.2da` (rows by property id; the
/// attack property has a name and a cost table, the damage property also a
/// subtype table), the subtype table, and `name` columns on two cost tables.
/// Every strref is made up; the talk table says `t<n>` for entry `n`.
fn named_content() -> scripts_common::TestModule {
    let mut m = content();
    let mut rows: Vec<Vec<&str>> = vec![vec!["****", "****", "****"]; 39];
    rows[11] = vec!["100", "iprp_dmgtype", "4"];
    rows[38] = vec!["101", "****", "2"];
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file(
        "itempropdef.2da",
        table(&["name", "subtyperesref", "costtableresref"], &refs),
    );
    m.file(
        "iprp_dmgtype.2da",
        table(
            &["label", "name"],
            &[&["A", "110"], &["B", "111"], &["C", "112"]],
        ),
    );
    m.file(
        "iprp_meleecost.2da",
        table(
            &["label", "value", "name"],
            &[
                &["Random", "0", "120"],
                &["1", "1", "121"],
                &["2", "2", "122"],
            ],
        ),
    );
    m.file(
        "iprp_damagecost.2da",
        table(
            &["label", "numdice", "die", "name"],
            &[
                &["Random", "****", "****", "130"],
                &["1", "****", "****", "131"],
                &["2", "****", "****", "132"],
                &["3", "****", "****", "133"],
            ],
        ),
    );
    m
}

fn talk() -> std::sync::Arc<cotoroid_core::dialogue::TalkTable> {
    let mut tlk = cotoroid_formats::tlk::Tlk::new(0);
    for n in 0..140 {
        tlk.push(cotoroid_formats::tlk::TlkRecord::with_text(&format!("t{n}")).unwrap());
    }
    std::sync::Arc::new(cotoroid_core::dialogue::TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

#[test]
fn a_gate_has_the_resolved_name_of_its_property_subtype_and_value() {
    let mut w = combat_common::load(&named_content(), 1);
    let host = give_host(&mut w, player(), pistol_props());
    // No talk table attached: no text, the ids are all there is.
    let bare = item_view(&w, host);
    assert!(bare.gates.iter().all(|g| g.text.is_none()));
    w.attach_talk_table(talk());
    let texts: Vec<Option<String>> = item_view(&w, host)
        .gates
        .iter()
        .map(|g| g.text.clone())
        .collect();
    assert_eq!(
        texts,
        vec![
            // Attack: no subtype table, value 2 of the melee cost table.
            Some("t101: t122".to_owned()),
            // Damage: subtype 2 of the damage-type table, value 3.
            Some("t100: t112, t133".to_owned()),
            Some("t101: t121".to_owned()),
        ]
    );
    // A property the table has no name for, and values past the tables, give
    // only what is known (or nothing).
    let other = give_host(
        &mut w,
        player(),
        vec![
            gated(P_ABILITY, 1, T_BONUS, 1, CRYSTAL_A),
            gated(P_DAMAGE, 9, T_DAMAGE, 9, CRYSTAL_B),
            gated(P_ATTACK, -1, -1, -1, SCOPE),
        ],
    );
    let texts: Vec<Option<String>> = item_view(&w, other)
        .gates
        .iter()
        .map(|g| g.text.clone())
        .collect();
    assert_eq!(
        texts,
        vec![None, Some("t100".to_owned()), Some("t101".to_owned())]
    );
    // The ids are unchanged, and the text is not state: the same world with
    // the talk table gone answers without it.
    let g = &item_view(&w, host).gates[0];
    assert_eq!(
        (g.property, g.subtype, g.cost_table, g.cost_value),
        (38, 0, 2, 2)
    );
}

#[test]
fn the_names_survive_a_save_and_a_restore() {
    let m = named_content();
    let mut w = combat_common::load(&m, 1);
    let host = give_host(&mut w, player(), pistol_props());
    let bytes = save_world(
        &w,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    restored.attach_talk_table(talk());
    assert_eq!(
        item_view(&restored, host).gates[0].text.as_deref(),
        Some("t101: t122")
    );
}

#[test]
fn the_item_panels_know_upgrades_and_plot_items() {
    let mut w = world();
    let part = give_upgrade(&mut w, player(), CRYSTAL_A);
    let host = give_host(&mut w, player(), pistol_props());
    let mut quest = plain(PISTOL, None, Vec::new(), player());
    quest.plot = true;
    let quest = w.add_item(quest).unwrap();
    assert!(w.item_is_upgrade(part));
    assert!(
        !w.item_is_upgrade(host),
        "a host with slots is not an upgrade"
    );
    assert!(!w.item_is_plot(part) && !w.item_is_plot(host));
    assert!(w.item_is_plot(quest));
    assert!(!w.item_is_upgrade(ItemId(9999)) && !w.item_is_plot(ItemId(9999)));
}

// ---- the `Upgrades` mask of an original save ---------------------

/// A hand-built item struct of a save: a pistol whose three attack and
/// damage properties wait for crystal A, crystal B and the scope, and an
/// unsigned `Upgrades` mask with `mask`.
fn saved_pistol(mask: Option<u32>) -> cotoroid_formats::gff::Struct {
    use cotoroid_formats::gff::{Struct, Value};
    let mut s = Struct::new(0);
    s.push("BaseItem", Value::Int(PISTOL));
    s.push("Tag", Value::ExoString("SAVED_PISTOL".into()));
    if let Some(m) = mask {
        s.push("Upgrades", Value::Dword(m));
    }
    let entry = |name: u16, table: u8, value: u8, upgrade: u8| {
        let mut p = Struct::new(0);
        p.push("PropertyName", Value::Word(name));
        p.push("Subtype", Value::Word(0));
        p.push("CostTable", Value::Byte(table));
        p.push("CostValue", Value::Byte(value));
        p.push("UpgradeType", Value::Byte(upgrade));
        p
    };
    s.push(
        "PropertiesList",
        Value::List(vec![
            entry(38, 2, 2, 0),
            entry(11, 4, 3, 1),
            entry(38, 2, 1, 2),
        ]),
    );
    s
}

fn load_saved_pistol(w: &mut World, mask: Option<u32>) -> ItemId {
    use cotoroid_save::SavedItemList;
    let saved = SavedItemList::from_structs(&[saved_pistol(mask)]);
    cotoroid_core::items::saved::apply_player_items(w, None, &saved, &SavedItemList::default());
    *pack(w).last().expect("the pistol is in the pack")
}

#[test]
fn an_original_save_item_restores_its_upgrades_mask() {
    let mut w = world();
    let atk = derived(&w).values.attack_effects;
    let dmg = derived(&w).values.damage_effects;
    // Bits 0 and 2: crystal A and the scope.
    let host = load_saved_pistol(&mut w, Some(0b101));
    let rows: Vec<(u16, Option<String>)> = w
        .item(host)
        .unwrap()
        .upgrades
        .iter()
        .map(|u| (u.row, u.item.template.clone()))
        .collect();
    assert_eq!(
        rows,
        vec![
            (CRYSTAL_A, Some("syn_crystal_a".to_owned())),
            (SCOPE, Some("syn_scope".to_owned())),
        ],
        "each set bit is the installed upgrade of that row"
    );
    equip_host(&mut w, host);
    assert_eq!(
        derived(&w).values.attack_effects,
        atk + 3,
        "the two gated attack bonuses (2 and 1) are active"
    );
    assert_eq!(
        derived(&w).values.damage_effects,
        dmg,
        "crystal B is not in the mask"
    );
}

#[test]
fn an_original_save_item_without_a_mask_or_with_a_bad_one_has_no_upgrades() {
    let mut w = world();
    let atk = derived(&w).values.attack_effects;
    let none = load_saved_pistol(&mut w, None);
    assert!(w.item(none).unwrap().upgrades.is_empty());
    let zero = load_saved_pistol(&mut w, Some(0));
    assert!(w.item(zero).unwrap().upgrades.is_empty());
    equip_host(&mut w, zero);
    assert_eq!(derived(&w).values.attack_effects, atk, "all gated, none on");
    // A mask of a wrong wire type (a signed int) is read as an integer;
    // a negative one is not an unsigned mask and gives none.
    use cotoroid_formats::gff::Value;
    let mut s = saved_pistol(None);
    s.push("Upgrades", Value::Int(-1));
    let item = cotoroid_core::items::Item::from_uti(
        &cotoroid_formats::uti::Uti::from_struct(&s).unwrap(),
        ItemLocation::Inventory(player()),
    );
    assert!(item.upgrades.is_empty());
}

#[test]
fn a_restored_upgrade_comes_out_as_its_template() {
    let mut w = world();
    let host = load_saved_pistol(&mut w, Some(0b1));
    let before = pack(&w);
    open_screen(&mut w);
    accepted(&mut w, remove(host, 0));
    assert!(w.item(host).unwrap().upgrades.is_empty());
    let out = pack(&w).into_iter().find(|i| !before.contains(i)).unwrap();
    assert_eq!(
        w.item(out).unwrap().template.as_deref(),
        Some("syn_crystal_a")
    );
}

// ---- lightsabers: two crystal slots (ADR-0030 amendment 12) ---------------------------

/// A short lightsaber (base 10, by the script constant's fallback row) whose
/// properties wait for crystals A and B: one crystal type, two slots.
fn give_saber(w: &mut World) -> ItemId {
    let mut saber = plain(
        10,
        None,
        vec![
            gated(P_ATTACK, 0, T_MELEE, 2, CRYSTAL_A),
            gated(P_DAMAGE, 2, T_DAMAGE, 3, CRYSTAL_B),
        ],
        player(),
    );
    saber.tag = "saber".to_owned();
    w.add_item(saber).unwrap()
}

#[test]
fn a_lightsaber_has_two_crystal_slots_and_takes_two_different_crystals() {
    let mut w = world();
    let saber = give_saber(&mut w);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let b = give_upgrade(&mut w, player(), CRYSTAL_B);
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots.iter().map(|s| s.upgrade_type).collect::<Vec<_>>(),
        vec![0, 0],
        "two crystal slots"
    );
    // A pistol with the same crystal type keeps one slot.
    let pistol = give_host(&mut w, player(), pistol_props());
    assert_eq!(item_view(&w, pistol).slots.len(), 2, "crystal and scope");

    open_screen(&mut w);
    assert_eq!(
        screen_view(&w)
            .unwrap()
            .hosts
            .iter()
            .find(|h| h.item.item == saber)
            .map(|h| (h.slot_count, h.filled)),
        Some((2, 0))
    );
    accepted(&mut w, install(saber, 1, b));
    // Slots of one type fill in row order: B is shown in the first slot.
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots[0].installed.as_ref().map(|i| i.row),
        Some(CRYSTAL_B)
    );
    assert!(v.slots[1].installed.is_none());
    assert_eq!(
        v.slots[1]
            .fits
            .iter()
            .map(|f| f.item.item)
            .collect::<Vec<_>>(),
        vec![a],
        "an empty crystal slot offers the other crystal"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 0, a)),
        RejectReason::CannotUpgrade(UpgradeRefusal::SlotFilled)
    );
    accepted(&mut w, install(saber, 1, a));
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots
            .iter()
            .map(|s| s.installed.as_ref().map(|i| i.row))
            .collect::<Vec<_>>(),
        vec![Some(CRYSTAL_A), Some(CRYSTAL_B)]
    );
    assert!(v.gates.iter().all(|g| g.active), "both crystals act");

    // Removing the second slot gives back crystal B and leaves A.
    let events = accepted(&mut w, remove(saber, 1));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::UpgradeRemoved {
            slot: 1,
            row: 1,
            ..
        }
    )));
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots[0].installed.as_ref().map(|i| i.row),
        Some(CRYSTAL_A)
    );
    assert!(v.slots[1].installed.is_none());
    assert_eq!(
        refusal(&mut w, remove(saber, 1)),
        RejectReason::CannotUpgrade(UpgradeRefusal::SlotEmpty)
    );
}

#[test]
fn a_lightsaber_holds_one_crystal_row_once() {
    let mut w = world();
    let saber = give_saber(&mut w);
    let a1 = give_upgrade(&mut w, player(), CRYSTAL_A);
    let a2 = give_upgrade(&mut w, player(), CRYSTAL_A);
    open_screen(&mut w);
    accepted(&mut w, install(saber, 0, a1));
    assert!(
        item_view(&w, saber).slots[1].fits.is_empty(),
        "the same crystal is not offered twice"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 1, a2)),
        RejectReason::CannotUpgrade(UpgradeRefusal::AlreadyInstalled)
    );
    assert!(pack(&w).contains(&a2), "a refusal changes nothing");
}

#[test]
fn two_crystals_in_a_lightsaber_survive_a_save() {
    let m = content();
    let mut w = combat_common::load(&m, 1);
    let saber = give_saber(&mut w);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let b = give_upgrade(&mut w, player(), CRYSTAL_B);
    open_screen(&mut w);
    accepted(&mut w, install(saber, 0, a));
    accepted(&mut w, install(saber, 1, b));
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(item_view(&restored, saber), item_view(&w, saber));
    assert_eq!(item_view(&restored, saber).slots.len(), 2);
}

// ---- the lightsaber colour slot (ADR-0030 amendment 14) ------------

const SABER_BASE: i32 = 10;

/// The synthetic content plus `upcrystals.2da`: blue and red crystals that
/// make a short saber, a green one that makes a long saber only, and the
/// templates they name (the sabers carry the model variation).
fn colour_content() -> scripts_common::TestModule {
    use cotoroid_formats::gff::Value;
    use items_common::uti;
    let mut m = content();
    m.file(
        "upcrystals.2da",
        table(
            &[
                "label",
                "template",
                "shortmdlvar",
                "longmdlvar",
                "doublemdlvar",
            ],
            &[
                &["BLUE", "syn_cry_blue", "syn_sbr_blue", "****", "****"],
                &["RED", "syn_cry_red", "syn_sbr_red", "****", "****"],
                &["GREEN", "syn_cry_green", "****", "syn_lsbr_green", "****"],
            ],
        ),
    );
    for name in ["syn_cry_blue", "syn_cry_red", "syn_cry_green"] {
        m.file(
            &format!("{name}.uti"),
            uti(name, vec![("BaseItem", Value::Int(UPGRADE))]),
        );
    }
    for (name, variation) in [
        ("syn_sbr_blue", 1u8),
        ("syn_sbr_red", 2),
        ("syn_lsbr_green", 3),
    ] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![
                    ("BaseItem", Value::Int(SABER_BASE)),
                    ("ModelVariation", Value::Byte(variation)),
                ],
            ),
        );
    }
    m
}

fn give_colour_saber(w: &mut World, template: &str) -> ItemId {
    let mut saber = plain(
        SABER_BASE,
        Some(template),
        vec![
            gated(P_ATTACK, 0, T_MELEE, 2, CRYSTAL_A),
            gated(P_DAMAGE, 2, T_DAMAGE, 3, CRYSTAL_B),
        ],
        player(),
    );
    saber.tag = "saber".to_owned();
    w.add_item(saber).unwrap()
}

fn give_colour_crystal(w: &mut World, template: &str) -> ItemId {
    w.add_item(plain(UPGRADE, Some(template), Vec::new(), player()))
        .unwrap()
}

fn kinds_of(w: &World, host: ItemId) -> Vec<cotoroid_protocol::UpgradeSlotKind> {
    item_view(w, host).slots.iter().map(|s| s.kind).collect()
}

#[test]
fn a_lightsaber_shows_power_colour_power_and_its_current_colour() {
    use cotoroid_protocol::UpgradeSlotKind::{Colour, Upgrade};
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let red = give_colour_crystal(&mut w, "syn_cry_red");
    let blue = give_colour_crystal(&mut w, "syn_cry_blue");
    let green = give_colour_crystal(&mut w, "syn_cry_green");
    let v = item_view(&w, saber);
    assert_eq!(kinds_of(&w, saber), vec![Upgrade, Colour, Upgrade]);
    assert_eq!(
        v.slots.iter().map(|s| s.slot).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    // The colour slot holds the crystal of the saber's template (row 0) and
    // offers the other crystals that make a saber of this hilt.
    assert_eq!(v.slots[1].installed.as_ref().map(|i| i.row), Some(0));
    let fits: Vec<ItemId> = v.slots[1].fits.iter().map(|f| f.item.item).collect();
    assert_eq!(
        fits,
        vec![red],
        "not the current colour, not a long-saber crystal"
    );
    assert!(!fits.contains(&blue) && !fits.contains(&green));
    open_screen(&mut w);
    let host = screen_view(&w)
        .unwrap()
        .hosts
        .into_iter()
        .find(|h| h.item.item == saber)
        .unwrap();
    assert_eq!(
        (host.slot_count, host.filled),
        (3, 1),
        "the colour is filled"
    );
    // A saber whose template the table does not list shows an empty colour slot.
    let odd = give_colour_saber(&mut w, "syn_unlisted");
    assert!(item_view(&w, odd).slots[1].installed.is_none());
}

#[test]
fn the_colour_slot_shows_its_crystals_icon() {
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let blue = give_colour_crystal(&mut w, "syn_cry_blue");
    let icon = w.item_icon_resref(blue);
    assert!(icon.is_some(), "the fixture's base item has an item class");
    assert_eq!(w.colour_crystal_icon_resref(saber), icon);
    let odd = give_colour_saber(&mut w, "syn_unlisted");
    assert_eq!(w.colour_crystal_icon_resref(odd), None);
    assert_eq!(w.colour_crystal_icon_resref(blue), None, "not a saber");
}

#[test]
fn a_colour_swap_changes_the_variant_and_keeps_the_item_and_its_crystals() {
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let red = give_colour_crystal(&mut w, "syn_cry_red");
    open_screen(&mut w);
    accepted(&mut w, install(saber, 0, a));
    let events = accepted(&mut w, install(saber, 1, red));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::UpgradeInstalled {
            slot: 1,
            upgrade_type: 0,
            row: 1,
            ..
        }
    )));
    let it = w.item(saber).unwrap();
    assert_eq!(it.template.as_deref(), Some("syn_sbr_red"));
    assert_eq!(it.model_variation, 2, "the red saber's variant");
    assert_eq!(it.upgrades.len(), 1, "the power crystal stays");
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots[0].installed.as_ref().map(|i| i.row),
        Some(CRYSTAL_A)
    );
    assert_eq!(v.slots[1].installed.as_ref().map(|i| i.row), Some(1));
    assert!(v.gates.iter().any(|g| g.active), "the upgrade still acts");
    assert!(!pack(&w).contains(&red), "the red crystal was used up");
    let back = pack(&w)
        .into_iter()
        .find(|i| w.item(*i).unwrap().template.as_deref() == Some("syn_cry_blue"))
        .expect("the blue crystal came back");
    // The blue crystal swaps back in; the red one returns.
    accepted(&mut w, install(saber, 1, back));
    assert_eq!(
        w.item(saber).unwrap().template.as_deref(),
        Some("syn_sbr_blue")
    );
    assert_eq!(w.item(saber).unwrap().model_variation, 1);
    assert!(
        pack(&w)
            .into_iter()
            .any(|i| w.item(i).unwrap().template.as_deref() == Some("syn_cry_red"))
    );
}

#[test]
fn a_colour_goes_into_one_lightsaber_of_a_stack() {
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    w.update_item(saber, |i| i.stack_size = 2);
    let red = give_colour_crystal(&mut w, "syn_cry_red");
    open_screen(&mut w);
    accepted(&mut w, install(saber, 1, red));
    let it = w.item(saber).unwrap();
    assert_eq!(it.template.as_deref(), Some("syn_sbr_red"));
    assert_eq!(it.stack_size, 1);
    let rest = others_like(&w, saber);
    assert_eq!(rest.len(), 1);
    let it = w.item(rest[0]).unwrap();
    assert_eq!(it.template.as_deref(), Some("syn_sbr_blue"));
    assert_eq!(it.stack_size, 1);
}

#[test]
fn the_colour_slot_refuses_what_it_should() {
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let blue = give_colour_crystal(&mut w, "syn_cry_blue");
    let green = give_colour_crystal(&mut w, "syn_cry_green");
    let scope = give_upgrade(&mut w, player(), SCOPE);
    open_screen(&mut w);
    assert_eq!(
        refusal(&mut w, remove(saber, 1)),
        RejectReason::CannotUpgrade(UpgradeRefusal::CannotEmpty),
        "the colour can be swapped, not emptied"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 1, blue)),
        RejectReason::CannotUpgrade(UpgradeRefusal::AlreadyInstalled),
        "the colour it already has"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 1, green)),
        RejectReason::CannotUpgrade(UpgradeRefusal::WrongType),
        "this crystal makes no saber of this hilt"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 1, a)),
        RejectReason::CannotUpgrade(UpgradeRefusal::WrongType),
        "a power crystal is not a colour"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 0, blue)),
        RejectReason::CannotUpgrade(UpgradeRefusal::WrongType),
        "a colour crystal is not a power crystal"
    );
    assert_eq!(
        refusal(&mut w, install(saber, 1, scope)),
        RejectReason::CannotUpgrade(UpgradeRefusal::WrongType)
    );
    assert_eq!(
        w.item(saber).unwrap().template.as_deref(),
        Some("syn_sbr_blue")
    );
}

#[test]
fn the_same_power_crystal_is_still_refused_in_both_power_slots() {
    let mut w = combat_common::load(&colour_content(), 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let a1 = give_upgrade(&mut w, player(), CRYSTAL_A);
    let a2 = give_upgrade(&mut w, player(), CRYSTAL_A);
    let b = give_upgrade(&mut w, player(), CRYSTAL_B);
    open_screen(&mut w);
    accepted(&mut w, install(saber, 0, a1));
    assert_eq!(
        refusal(&mut w, install(saber, 2, a2)),
        RejectReason::CannotUpgrade(UpgradeRefusal::AlreadyInstalled)
    );
    accepted(&mut w, install(saber, 2, b));
    let v = item_view(&w, saber);
    assert_eq!(
        v.slots
            .iter()
            .map(|s| s.installed.as_ref().map(|i| i.row))
            .collect::<Vec<_>>(),
        vec![Some(CRYSTAL_A), Some(0), Some(CRYSTAL_B)]
    );
    // A power slot may be emptied; the colour one may not.
    accepted(&mut w, remove(saber, 2));
    assert!(item_view(&w, saber).slots[2].installed.is_none());
}

#[test]
fn a_swapped_colour_and_its_crystals_survive_a_save() {
    let m = colour_content();
    let mut w = combat_common::load(&m, 1);
    let saber = give_colour_saber(&mut w, "syn_sbr_blue");
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let red = give_colour_crystal(&mut w, "syn_cry_red");
    open_screen(&mut w);
    accepted(&mut w, install(saber, 0, a));
    accepted(&mut w, install(saber, 1, red));
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(item_view(&restored, saber), item_view(&w, saber));
    let it = restored.item(saber).unwrap();
    assert_eq!(it.template.as_deref(), Some("syn_sbr_red"));
    assert_eq!(it.model_variation, 2);
    assert_eq!(it.upgrades.len(), 1);
    assert_eq!(item_view(&restored, saber).slots.len(), 3);
}
