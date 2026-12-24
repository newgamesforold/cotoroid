// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! What KotOR II's engine keeps about the player's alignment for the scripts
//! (ADR-0027 amendment 45): the alignment and the two totals as global
//! numbers, and the script that follows the notice of a shift. No game
//! content: the script only counts its runs.

use cotoroid_core::World;
use cotoroid_ncs::ActionRegistry;
use cotoroid_resources::GameId;

use crate::combat_common::{self, idle, num};
use crate::k2_balance::enter;
use crate::k2_common;
use crate::scripts_common::{E, St, TestModule, call, d, s};

const VALUE: &str = "g_pc_align_val";
const LIGHT: &str = "g_pc_light_total";
const DARK: &str = "g_pc_dark_total";

/// The K2 declarations with `AdjustAlignment`'s fourth argument.
fn nss() -> Vec<u8> {
    String::from_utf8(k2_common::nss())
        .unwrap()
        .lines()
        .map(|line| {
            if line.starts_with("void AdjustAlignment(") {
                "void AdjustAlignment(object oSubject, int nAlignment, int nShift, int bDontModifyNPCs = FALSE);\n".to_owned()
            } else {
                format!("{line}\n")
            }
        })
        .collect::<String>()
        .into_bytes()
}

fn shift(kind: i32, by: i32, quiet: i32) -> St {
    d(
        "AdjustAlignment",
        vec![
            call("GetFirstPC", vec![]),
            E::I(kind),
            E::I(by),
            E::I(quiet),
        ],
    )
}

/// The module whose load script runs `body`, with the three numbers and the
/// notice's script, which counts its runs.
fn module(body: Vec<St>) -> TestModule {
    let mut m = combat_common::module();
    let mut cat = cotoroid_formats::twoda::TwoDa::new(vec!["name".into(), "type".into()]);
    for name in [VALUE, LIGHT, DARK, "runs"] {
        cat.push_row(vec![Some(name.into()), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    let nss = nss();
    let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
    m.file("nwscript.nss", nss);
    m.script_for(
        &reg,
        "k_align_movie",
        vec![d("IncrementGlobalNumber", vec![s("runs"), E::I(1)])],
    );
    m.script_for(&reg, "k2_load", body);
    m.on_module_load("k2_load");
    m
}

fn numbers(w: &World) -> [Option<i8>; 4] {
    [VALUE, LIGHT, DARK, "runs"].map(|n| num(w, n))
}

#[test]
fn a_new_game_starts_with_the_players_alignment() {
    let m = module(Vec::new());
    let mut w = enter(&m, GameId::K2, 1);
    assert_eq!(numbers(&w), [50, 0, 0, 0].map(Some));
    idle(&mut w, 5);
    assert_eq!(numbers(&w), [50, 0, 0, 0].map(Some), "no shift, no script");
}

#[test]
fn shifts_of_the_player_are_kept_for_the_scripts_and_the_notice_script_runs() {
    // 45 to the light stops at 95, 20 more at 100: the total takes it all.
    let m = module(vec![shift(2, 45, 0), shift(2, 20, 0), shift(3, 7, 0)]);
    let mut w = enter(&m, GameId::K2, 1);
    idle(&mut w, 5);
    assert_eq!(
        numbers(&w),
        [93, 65, 7, 1].map(Some),
        "one notice for what one script did"
    );
    idle(&mut w, 60);
    assert_eq!(num(&w, "runs"), Some(1));
}

#[test]
fn a_quiet_shift_is_not_kept() {
    let m = module(vec![shift(3, 30, 1)]);
    let mut w = enter(&m, GameId::K2, 1);
    idle(&mut w, 5);
    let player = w.player().unwrap();
    assert_eq!(w.sheet(player).unwrap().good_evil, 20);
    assert_eq!(numbers(&w), [50, 0, 0, 0].map(Some));
}

#[test]
fn kotor_i_keeps_nothing_of_the_kind() {
    let m = module(vec![shift(2, 30, 0)]);
    let mut w = enter(&m, GameId::K1, 1);
    idle(&mut w, 5);
    assert_eq!(numbers(&w), [0, 0, 0, 0].map(Some));
}
