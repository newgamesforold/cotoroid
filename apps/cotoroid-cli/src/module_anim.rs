// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --anim-trace`: one line per
//! `AnimationStarted` event, to see which clip the core asked a model to play
//! and for how long. Ticks, entity indices and clip names only.

use std::fmt::Write as _;

use cotoroid_protocol::CoreEvent;

/// One line per `AnimationStarted`, in order:
/// `anim: tick T #E clip NAME ticks N|- loop|once speed S`.
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    let mut count = 0_u64;
    for e in events {
        if let CoreEvent::AnimationStarted {
            tick,
            entity,
            animation,
            looping,
            speed_milli,
            ticks,
        } = e
        {
            count += 1;
            let length = ticks.map_or_else(|| "-".to_owned(), |t| t.to_string());
            let _ = writeln!(
                out,
                "anim: tick {} #{} clip {animation} ticks {length} {} speed {speed_milli}",
                tick.0,
                entity.index,
                if *looping { "loop" } else { "once" },
            );
        }
    }
    let _ = writeln!(out, "anim: {count} animations started");
    out
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{EntityId, Facing, Position, Tick, TransitionSource};

    use super::*;

    fn started(tick: u64, index: u32, clip: &str, looping: bool, ticks: Option<u64>) -> CoreEvent {
        CoreEvent::AnimationStarted {
            tick: Tick(tick),
            entity: EntityId::new(index, 0),
            animation: clip.to_owned(),
            looping,
            speed_milli: 1000,
            ticks,
        }
    }

    #[test]
    fn the_trace_lists_each_started_animation_and_ignores_other_events() {
        let events = vec![
            started(12, 3, "pause1", true, None),
            CoreEvent::ModuleChanged {
                tick: Tick(13),
                source: TransitionSource::Door,
                from: "a".to_owned(),
                module: "b".to_owned(),
                area: "c".to_owned(),
                reentered: false,
                waypoint: "d".to_owned(),
                arrival: Position::new(0, 0, 0),
                facing: Facing(0),
            },
            started(40, 7, "g5a1", false, Some(55)),
        ];
        let text = render_trace(&events);
        assert_eq!(
            text,
            "anim: tick 12 #3 clip pause1 ticks - loop speed 1000\n\
             anim: tick 40 #7 clip g5a1 ticks 55 once speed 1000\n\
             anim: 2 animations started\n"
        );
    }

    #[test]
    fn an_empty_run_prints_only_the_count() {
        assert_eq!(render_trace(&[]), "anim: 0 animations started\n");
    }
}
