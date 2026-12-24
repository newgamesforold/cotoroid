// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of the party selection screen (ADR-0027 amendment 1): over
//! random tables, forced NPCs, current members and picks, a refused
//! `ChooseParty` changes nothing and leaves the screen open, an accepted one
//! leaves a party of at most three whose NPC members are exactly the pick,
//! with every forced NPC among them, and nothing panics.

use crate::party_common;
use crate::scripts_common;

use cotoroid_core::{MAX_PARTY, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId};
use proptest::prelude::*;

use party_common::*;
use scripts_common::{E, d, s};

const TMPL: &str = "pa_t";

fn world(slots: &[i32], selectable: &[bool], force1: i32, force2: i32, members: &[i32]) -> World {
    let mut m = module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString("PA_T".to_owned()),
    );
    let mut body: Vec<_> = slots
        .iter()
        .map(|n| d("AddAvailableNPCByTemplate", vec![E::I(*n), s(TMPL)]))
        .collect();
    body.push(d(
        "ShowPartySelectionGUI",
        vec![s(""), E::I(force1), E::I(force2)],
    ));
    let mut w = load_and_run(&mut m, body);
    for (n, sel) in slots.iter().zip(selectable) {
        w.party_set_selectable(*n, *sel);
    }
    // Some slots already have a member (the three synthetic companions).
    for (npc, tag) in members.iter().zip([B.0, C.0, D.0]) {
        let e = by_tag(&w, tag);
        let _ = w.party_add_member(*npc, e);
    }
    w
}

fn shape(w: &World) -> (Vec<EntityId>, usize) {
    (
        w.control().party().to_vec(),
        w.module_view().map_or(0, |v| v.entities.len()),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn choosing_keeps_the_party_within_its_limits(
        slots in prop::collection::btree_set(0_i32..6, 1..5),
        selectable in prop::collection::vec(any::<bool>(), 5),
        force1 in -1_i32..6,
        force2 in -1_i32..6,
        member_slots in prop::collection::vec(0_i32..6, 0..3),
        pick in prop::collection::vec(-1_i32..7, 0..4),
    ) {
        let slots: Vec<i32> = slots.into_iter().collect();
        let mut w = world(&slots, &selectable, force1, force2, &member_slots);
        prop_assume!(w.party_screen_open());
        let forced = w.auto_party_choice().expect("open");
        let before = shape(&w);
        let events = w.step(&[cmd(1, CoreCommand::ChooseParty { members: pick.clone() })]).0;
        let accepted = events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult { outcome: CommandOutcome::Accepted { .. }, .. }
        ));
        if accepted {
            prop_assert!(!w.party_screen_open());
            prop_assert!(w.control().party().len() <= MAX_PARTY);
            for f in &forced {
                prop_assert!(pick.contains(f));
            }
            for n in &pick {
                // A pick whose creature could be made or stood is a member.
                let member = w.party().slot(*n).and_then(|s| s.entity)
                    .is_some_and(|e| w.control().in_party(e));
                prop_assert!(member, "npc {n} is a member");
            }
            // Nobody else of the table is in the party.
            for (n, slot) in w.party().slots() {
                if !pick.contains(&n) {
                    prop_assert!(!slot.entity.is_some_and(|e| w.control().in_party(e)));
                }
            }
        } else {
            prop_assert!(w.party_screen_open());
            prop_assert_eq!(shape(&w), before);
        }
    }
}
