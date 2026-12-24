// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --presentation-trace` and the presentation counters
//! (ADR-0029, `specs/presentation.md`): fades, area flags, camera orders,
//! music, sound, movies and scripted attacks, as ticks, ids and numbers.

use std::fmt::Write as _;

use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, PresentationChange};

fn describe(change: &PresentationChange) -> String {
    match change {
        PresentationChange::Fade {
            direction,
            wait_ticks,
            length_ticks,
            colour,
        } => format!(
            "fade {direction:?} wait {wait_ticks} length {length_ticks} colour {}/{}/{}",
            colour[0], colour[1], colour[2]
        ),
        other => format!("{other:?}"),
    }
}

/// One line per presentation event and scripted attack, in order.
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::Presentation { tick, change } => {
                let _ = writeln!(out, "presentation: tick {} {}", tick.0, describe(change));
            }
            CoreEvent::CutsceneAttack {
                tick,
                attacker,
                target,
                animation,
                result,
                damage,
                hit_tick,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "presentation: tick {} cutscene attack #{} -> #{} animation {animation} result {result} damage {damage} hit at {}",
                    tick.0, attacker.index, target.index, hit_tick.0
                );
            }
            _ => {}
        }
    }
    out
}

/// The counters of a world and the state at the end of the run, three
/// lines; empty when nothing presentational happened.
#[must_use]
pub fn render_run(world: &World) -> String {
    let stats = world.presentation_stats();
    if stats.counts.is_empty() {
        return String::new();
    }
    let counts = stats
        .counts
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    let view = world.presentation_view();
    let fade = view.fade;
    let first = |f: Option<(u64, u64, u64)>| {
        f.map_or("none".to_owned(), |(t, w, l)| {
            format!("tick {t} wait {w} length {l}")
        })
    };
    format!(
        "presentation: {counts}\n\
         presentation: first fade out {}; first fade in {}; longest fade {} ticks\n\
         presentation: at the end fade {:?} {:?} alpha {} colour {:?}; unescapable {}; camera facing {:?} (orders {}) mode {:?}; video effect {:?}; sound objects switched {}; movies queued {}; scripted hits pending {}\n",
        first(stats.first_fade_out),
        first(stats.first_fade_in),
        stats.longest_fade_ticks,
        fade.phase,
        fade.direction,
        fade.alpha_permille,
        fade.colour,
        view.unescapable,
        view.camera.facing.map(|f| f.0),
        view.camera.facing_serial,
        view.camera.mode,
        view.video_effect,
        view.sounds.len(),
        world.presentation().movie_queue.len(),
        world.presentation().hits.len(),
    )
}
