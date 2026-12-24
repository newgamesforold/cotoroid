// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A companion is never faded (ADR-0025 amendment 6), in the party or left
//! out of it, while an ordinary creature killed the same way is.
//! Synthetic module; no game content.

use crate::party_common;
use crate::scripts_common;

use cotoroid_formats::gff::Value;
use cotoroid_protocol::CoreEvent;

use party_common::{B, C, by_tag, load, module, obj, run};
use scripts_common::{E, act, call, d};

#[test]
fn a_companion_killed_out_of_the_party_stays_and_an_ordinary_creature_fades() {
    let mut m = module();
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, Value::Short(10));
    }
    let kill = |who: &str| {
        d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDeath", vec![]), obj(who)],
        )
    };
    m.script(
        "pa_kill",
        vec![d(
            "DelayCommand",
            vec![E::F(1.0), act(vec![kill(B.0), kill(C.0)])],
        )],
    )
    .on_module_load("pa_kill");
    let mut w = load(&m);
    let (b, c) = (by_tag(&w, B.0), by_tag(&w, C.0));
    // B is a companion that joined and was set aside; C is nobody's.
    w.party_add_member(2, b).expect("joins");
    w.party_remove_member(2).expect("leaves");
    assert!(!w.control().in_party(b));
    let events = run(&mut w, cotoroid_core::corpse::CORPSE_REMOVAL_TICKS + 520);
    let died = |id| {
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::Died { entity, .. } if *entity == id))
    };
    assert!(died(b) && died(c));
    assert!(w.contains(b) && w.is_dead(b), "the companion's body stays");
    assert!(!w.contains(c), "the ordinary creature faded");
    assert_eq!(w.corpse_stats().queued, 1);
}
