// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The `--install-upgrade` word: the pack upgrade it names goes into the first empty
//! slot that fits it, worn items first, chosen when the live word is sent. On the synthetic
//! workbench module of the core's upgrade tests. No game content.

use crate::combat_common;
use crate::upgrades_common;

use cotoroid_cli::live_words::resolve_command;
use cotoroid_cli::module_deferred::Pending;
use cotoroid_cli::module_stores::parse_install_upgrade;
use cotoroid_core::World;
use cotoroid_protocol::{CoreCommand, ItemId};

use combat_common::player;
use upgrades_common::{
    CRYSTAL_A, CRYSTAL_B, SCOPE, equip_host, give_host, give_upgrade, open_screen, pistol_props,
    world,
};

fn word(world: &World, text: &str) -> Result<CoreCommand, String> {
    let mut pending = Pending::default();
    let c = parse_install_upgrade(text, player(), &mut pending).unwrap();
    resolve_command(world, &pending, &c.command)
}

fn target(c: &CoreCommand) -> (ItemId, u8, ItemId) {
    match c {
        CoreCommand::InstallUpgrade {
            host,
            slot,
            upgrade,
            ..
        } => (*host, *slot, *upgrade),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_install_word_finds_the_empty_slot_that_fits_and_the_worn_item_first() {
    let mut w = world();
    let spare = give_host(&mut w, player(), pistol_props());
    let worn = give_host(&mut w, player(), pistol_props());
    equip_host(&mut w, worn);
    let a = give_upgrade(&mut w, player(), CRYSTAL_A);
    let scope = give_upgrade(&mut w, player(), SCOPE);

    assert!(
        word(&w, "77:item=syn_scope").is_err(),
        "the bench must be open"
    );
    open_screen(&mut w);
    let c = word(&w, "77:item=syn_crystal_a").unwrap();
    assert_eq!(target(&c), (worn, 0, a));
    assert_eq!(
        target(&word(&w, "77:item=syn_scope").unwrap()),
        (worn, 1, scope)
    );

    let (events, _) = w.step(&[combat_common::cmd(90, c)]);
    assert!(combat_common::outcome(&events, 90).is_some());
    let b = give_upgrade(&mut w, player(), CRYSTAL_B);
    assert_eq!(
        target(&word(&w, "77:item=syn_crystal_b").unwrap()),
        (spare, 0, b),
        "the worn crystal slot is filled: the spare's"
    );
    assert!(word(&w, "77:item=syn_cell").is_err(), "no such upgrade");
}
