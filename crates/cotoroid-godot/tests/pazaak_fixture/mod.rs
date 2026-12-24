// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

//! The synthetic module of the Pazaak screen tests (protocol
//! v30, ADR-0043): the party module plus an opponents' deck table, fourteen card
//! templates (tags ending 1 to 12: plus 1 to 6, then minus 1 to 6; 13, 14: flip 1, 2), a module
//! load script that puts one of each in the player's pack, gives credits and
//! asks for a match, and the end script. Shared by `pazaak_adapters.rs` (the
//! adapters, no Godot) and `godot_smoke.rs` (the screen in a headless Godot).
//! Hand-built; no game content. The including test crate must declare
//! `scripts_common` and `party_common` (`cotoroid-core/tests/`) at its root.

use cotoroid_formats::gff::{FileType, Gff, ResRef, Value};
use cotoroid_formats::twoda::TwoDa;

use crate::party_common::{self, record};
use crate::scripts_common::{E, TestModule, call, d, s};

/// The opponent's deck row the call names.
pub const DECK: i32 = 1;
/// The largest stake the call allows.
pub const MAX_WAGER: i32 = 50;
/// The credits the load script gives the player.
pub const GOLD: i32 = 200;
/// Cards held: one of each template (tags 1 to 12: plus 1 to 6, minus 1 to 6; 13 and 14: flip 1 and 2).
pub const CARDS_HELD: usize = 14;
/// The end script, which records `GetLastPazaakResult` in slot 1.
pub const END_SCRIPT: &str = "pz_end";

/// `pazaakdecks.2da`: row 0 a mixed deck, row 1 (the call's) all plus ones.
fn decks() -> Vec<u8> {
    let mut cols: Vec<String> = (0..10).map(|i| format!("card{i}")).collect();
    cols.push("deckname".into());
    let mut t = TwoDa::new(cols);
    let row0 = ["+1", "+2", "-2", "*3", "+4", "-4", "*5", "+5", "-3", "+3"];
    let mut r: Vec<Option<String>> = row0.iter().map(|c| Some((*c).to_owned())).collect();
    r.push(Some("Row0".into()));
    t.push_row(r);
    let mut r: Vec<Option<String>> = (0..10).map(|_| Some("+1".to_owned())).collect();
    r.push(Some("Row1".into()));
    t.push_row(r);
    t.to_binary().expect("2da")
}

/// The synthetic module whose load script puts the cards in the pack and asks
/// for a match.
pub fn module() -> TestModule {
    let mut m = party_common::module();
    m.file("pazaakdecks.2da", decks());
    let mut base = TwoDa::new(vec!["label".into(), "stacking".into()]);
    base.push_row(vec![Some("Pazaak_Card".into()), Some("99".into())]);
    m.file("baseitems.2da", base.to_binary().expect("2da"));
    let pc = || call("GetFirstPC", vec![]);
    let mut body = vec![d("GiveGoldToCreature", vec![pc(), E::I(GOLD)])];
    for n in 1..=CARDS_HELD {
        let name = format!("pz_c{n}");
        let mut g = Gff::new(FileType(*b"UTI "));
        g.root
            .push("TemplateResRef", Value::ResRef(ResRef::new(&name)));
        g.root.push("BaseItem", Value::Int(0));
        g.root
            .push("Tag", Value::ExoString(format!("G_I_PAZCARD_{n:03}")));
        m.file(&format!("{name}.uti"), g.to_bytes().expect("uti"));
        body.push(d("CreateItemOnObject", vec![s(&name), pc(), E::I(1)]));
    }
    body.push(d(
        "PlayPazaak",
        vec![
            E::I(DECK),
            s(END_SCRIPT),
            E::I(MAX_WAGER),
            E::I(0),
            E::SelfObj,
        ],
    ));
    m.script(
        END_SCRIPT,
        vec![record(1, call("GetLastPazaakResult", vec![]))],
    );
    m.script("pz_load", body).on_module_load("pz_load");
    m
}
