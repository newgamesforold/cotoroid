// SPDX-License-Identifier: GPL-3.0-or-later

//! The two hiding options of a conversation file (ADR-0018 amendment 4,
//! protocol v22): `UnequipItems` and
//! `UnequipHItem` reach the dialogue view as `hides_held_items` and
//! `hides_head_gear`, each independent of the other. Hand-built DLGs only.

use crate::dialogue_common;

use cotoroid_formats::dlg::Dlg;
use cotoroid_protocol::{DialogueKind, DialogueView};
use dialogue_common::*;

/// A two-line conversation with a reply to choose, with the two bytes as given.
fn view_of(unequip_items: Option<u8>, unequip_h_item: Option<u8>) -> DialogueView {
    let mut dlg: Dlg = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(strref(2), vec![])],
        vec![link(0)],
    );
    dlg.header.unequip_items = unequip_items;
    dlg.header.unequip_h_item = unequip_h_item;
    let mut world = load(&module_with(&dlg)).world;
    let (_, snap) = run(&mut world, 2);
    snap.dialogue.expect("a conversation is in progress")
}

#[test]
fn a_file_without_the_fields_hides_nothing() {
    let v = view_of(None, None);
    assert_eq!(v.kind, DialogueKind::Cinematic);
    assert!(!v.hides_held_items);
    assert!(!v.hides_head_gear);
}

#[test]
fn zero_bytes_hide_nothing() {
    let v = view_of(Some(0), Some(0));
    assert!(!v.hides_held_items);
    assert!(!v.hides_head_gear);
}

#[test]
fn unequip_items_alone_sets_only_the_held_item_option() {
    let v = view_of(Some(1), None);
    assert!(v.hides_held_items);
    assert!(!v.hides_head_gear);
    let v = view_of(Some(1), Some(0));
    assert!(v.hides_held_items);
    assert!(!v.hides_head_gear);
}

#[test]
fn unequip_h_item_alone_sets_only_the_head_gear_option() {
    let v = view_of(None, Some(1));
    assert!(!v.hides_held_items);
    assert!(v.hides_head_gear);
    let v = view_of(Some(0), Some(1));
    assert!(!v.hides_held_items);
    assert!(v.hides_head_gear);
}

#[test]
fn both_bytes_set_both_options_and_any_nonzero_byte_counts() {
    let v = view_of(Some(1), Some(1));
    assert!(v.hides_held_items && v.hides_head_gear);
    let v = view_of(Some(7), Some(255));
    assert!(v.hides_held_items && v.hides_head_gear);
}

#[test]
fn the_options_stay_on_the_view_while_a_reply_is_awaited() {
    let mut dlg = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(strref(2), vec![])],
        vec![link(0)],
    );
    dlg.header.unequip_items = Some(1);
    let mut world = load(&module_with(&dlg)).world;
    let (_, snap) = until_awaiting(&mut world, 600);
    let v = snap.dialogue.expect("awaiting a reply");
    assert!(v.hides_held_items);
    assert!(!v.hides_head_gear);
}
