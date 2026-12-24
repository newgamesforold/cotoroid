// SPDX-License-Identifier: GPL-3.0-or-later

//! Text dump of core events for `module run --events-out` and the
//! `divergence` comparison.
//!
//! One line per event: `<tick>\t<VariantName>\t<compact JSON>`. The events
//! carry ids, resrefs and numbers only; any string longer than 64 characters
//! is replaced by its length (`"<len N>"`) so that no text can leak into a
//! dump. The output is deterministic.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::Context;
use cotoroid_protocol::CoreEvent;
use serde_json::Value;

/// Longest string kept verbatim in a dump.
const MAX_STRING: usize = 64;

fn shorten(value: &mut Value) {
    match value {
        Value::String(s) => {
            let n = s.chars().count();
            if n > MAX_STRING {
                *s = format!("<len {n}>");
            }
        }
        Value::Array(items) => items.iter_mut().for_each(shorten),
        Value::Object(map) => map.values_mut().for_each(shorten),
        _ => {}
    }
}

/// The variant name and tick of a serialised event.
fn variant_and_tick(value: &Value) -> (String, Option<u64>) {
    match value {
        Value::String(name) => (name.clone(), None),
        Value::Object(map) if map.len() == 1 => {
            let (name, inner) = map.iter().next().expect("one entry");
            let tick = inner.get("tick").and_then(|t| t.as_u64());
            (name.clone(), tick)
        }
        _ => ("Unknown".to_string(), None),
    }
}

/// Writes `events` to `path`, one line each (see the module docs). Events
/// without a tick take the previous line's tick (0 for the first).
pub fn write_events(path: &Path, events: &[CoreEvent]) -> anyhow::Result<()> {
    let file = File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut out = BufWriter::new(file);
    let mut last_tick = 0u64;
    for event in events {
        let mut value = serde_json::to_value(event).context("cannot serialise an event")?;
        shorten(&mut value);
        let (name, tick) = variant_and_tick(&value);
        if let Some(t) = tick {
            last_tick = t;
        }
        let json = serde_json::to_string(&value).context("cannot serialise an event")?;
        writeln!(out, "{last_tick}\t{name}\t{json}")
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    out.flush()
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{EntityId, Tick};

    #[test]
    fn events_out_lines_are_tick_variant_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.events");
        let events = vec![CoreEvent::TargetReached {
            tick: Tick(7),
            entity: EntityId::new(1, 2),
        }];
        write_events(&path, &events).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let parts: Vec<&str> = text.trim_end().splitn(3, '\t').collect();
        assert_eq!(parts[0], "7");
        assert_eq!(parts[1], "TargetReached");
        assert!(parts[2].contains("\"generation\":2"));
        let again = dir.path().join("b.events");
        write_events(&again, &events).unwrap();
        assert_eq!(text, std::fs::read_to_string(&again).unwrap());
    }

    #[test]
    fn events_out_long_strings_become_lengths() {
        let mut v = serde_json::json!({"X": {"tick": 1, "s": "a".repeat(100), "t": "ok"}});
        shorten(&mut v);
        assert_eq!(v["X"]["s"], "<len 100>");
        assert_eq!(v["X"]["t"], "ok");
    }
}
