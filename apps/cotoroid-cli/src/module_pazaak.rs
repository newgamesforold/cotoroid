// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run --pazaak off|play`: plays the Pazaak matches a script asks for
//! (`PlayPazaak`) with the core's simple policy, so a canonical run gets past
//! them (ADR-0043 decision 7). The stand-in of ADR-0041 ends a minigame
//! without playing it; this plays the real game, over the ordinary commands.

use std::fmt::Write as _;

use anyhow::bail;
use cotoroid_core::World;
use cotoroid_protocol::CoreCommand;

/// The driver: the party screen's automatic choice when `party`, and the
/// Pazaak policy when `pazaak`. Both are functions of the world, so nothing
/// of them is saved.
pub fn driver(
    party: bool,
    pazaak: bool,
) -> impl FnMut(u64, &World, &cotoroid_protocol::WorldSnapshot) -> Vec<CoreCommand> {
    move |_, world, _| {
        let mut out = Vec::new();
        if party && let Some(members) = world.auto_party_choice() {
            out.push(CoreCommand::ChooseParty { members });
        }
        if pazaak
            && let Some(view) = world.pazaak_view()
            && let Some(c) = cotoroid_core::pazaak::policy::simple_policy(&view)
        {
            out.push(c);
        }
        out
    }
}

/// Parses the option word.
///
/// # Errors
///
/// A word other than `off` and `play`.
pub fn parse(word: &str) -> anyhow::Result<bool> {
    match word.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(false),
        "play" => Ok(true),
        other => bail!("--pazaak wants off or play, not `{other}`"),
    }
}

/// The `pazaak:` report line after a run (nothing when Pazaak never ran).
#[must_use]
pub fn render(world: &World) -> String {
    let s = world.pazaak().stats();
    let mut out = String::new();
    if s.requested == 0 && s.busy == 0 && s.result_reads == 0 {
        return out;
    }
    let map = |m: &std::collections::BTreeMap<String, u64>| {
        m.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let _ = writeln!(
        out,
        "pazaak: requested {} busy {} opened {}; matches [{}]; sets [{}]; commands [{}]; credits won {} lost {}; end scripts run {} missing {}; unknown decks {}; result reads {}; last result {}",
        s.requested,
        s.busy,
        s.opened,
        map(&s.ended),
        map(&s.sets),
        map(&s.commands),
        s.credits_won,
        s.credits_lost,
        s.scripts_run,
        s.scripts_missing,
        s.unknown_decks,
        s.result_reads,
        world.pazaak().last_result()
    );
    out
}
