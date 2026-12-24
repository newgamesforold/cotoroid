// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run --minigame=play` (ADR-0049 decision 8): the real swoop race and
//! turret game over the ordinary commands. Input words `--mg-input
//! TICK:STEER:FIRE` and aim words `--mg-aim TICK:X:Z` are scheduled commands
//! like any others; `--minigame-policy hold|seek|aim` is a driver, a function
//! of the snapshot's view. A run is its seed, the mode word and its commands,
//! so the commands a policy sent are printed as words that replay it.

use anyhow::{Context, bail};
use cotoroid_core::minigame::play::policy::{MinigamePolicy, MinigameWords, PolicyMemory, decide};
use cotoroid_core::{ScheduledCommand, World};
use cotoroid_protocol::{CommandId, CoreCommand, WorldSnapshot};

/// The options of a run.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The policy, if one drives the run.
    pub policy: Option<MinigamePolicy>,
    /// The input and aim words.
    pub words: MinigameWords,
}

/// Parses the three options.
///
/// # Errors
///
/// An unknown policy word or a malformed input or aim word.
pub fn parse(policy: Option<&str>, inputs: &[String], aims: &[String]) -> anyhow::Result<Options> {
    let policy = policy
        .map(|p| {
            MinigamePolicy::from_word(p).with_context(|| {
                format!("--minigame-policy wants hold, seek, aim or weave, not `{p}`")
            })
        })
        .transpose()?;
    let mut words = MinigameWords::default();
    for w in inputs {
        words
            .add_input(w)
            .map_err(|e| anyhow::anyhow!("--mg-input: {e}"))?;
    }
    for w in aims {
        words
            .add_aim(w)
            .map_err(|e| anyhow::anyhow!("--mg-aim: {e}"))?;
    }
    if policy.is_some() && !words.is_empty() {
        bail!("--minigame-policy cannot be combined with --mg-input or --mg-aim");
    }
    Ok(Options { policy, words })
}

/// The words as scheduled commands, ids to be numbered by the caller.
#[must_use]
pub fn scheduled(words: &MinigameWords, last_tick: u64) -> Vec<ScheduledCommand> {
    let mut out = Vec::new();
    for tick in 1..=last_tick {
        for command in words.commands_at(tick) {
            out.push(ScheduledCommand {
                tick,
                id: CommandId(0),
                command,
            });
        }
    }
    out
}

/// The run driver: the party screen and Pazaak as in `module_pazaak`, then the
/// minigame policy.
pub fn driver(
    party: bool,
    pazaak: bool,
    policy: Option<MinigamePolicy>,
) -> impl FnMut(u64, &World, &WorldSnapshot) -> Vec<CoreCommand> {
    let mut base = crate::module_pazaak::driver(party, pazaak);
    let mut memory = PolicyMemory::default();
    move |tick, world, snapshot| {
        let mut out = base(tick, world, snapshot);
        if let (Some(p), Some(view)) = (policy, snapshot.minigame.as_ref()) {
            if p == MinigamePolicy::Weave
                && !memory.has_obstacles()
                && let Some(cotoroid_protocol::QueryResult::MinigameScene(Some(scene))) = world
                    .query(&[cotoroid_protocol::Query::MinigameScene])
                    .into_iter()
                    .next()
            {
                memory.set_obstacles(&scene);
            }
            out.extend(decide(p, view, &mut memory));
        }
        out
    }
}

/// The words a policy run sent, as printed after the run.
#[must_use]
pub fn render_sent(driven: &[ScheduledCommand]) -> String {
    let words = MinigameWords::from_commands(driven.iter().map(|c| (c.tick, &c.command)));
    if words.is_empty() {
        String::new()
    } else {
        format!("minigame words: {}\n", words.render())
    }
}

/// The real session's counters after a run.
#[must_use]
pub fn render_play(world: &World, events: &[cotoroid_protocol::CoreEvent]) -> String {
    use cotoroid_protocol::CoreEvent as E;
    use std::fmt::Write as _;
    let s = world.minigame_stats();
    let opened = s.sessions.get("play_opened").copied().unwrap_or(0);
    let mut out = String::new();
    if opened == 0 {
        return out;
    }
    let _ = writeln!(
        out,
        "minigame play: sessions opened {opened}; steps {}; script runs {}, scripts missing {}",
        s.steps, s.script_runs, s.scripts_missing
    );
    let n = |f: &dyn Fn(&E) -> bool| events.iter().filter(|e| f(e)).count();
    let damage: i64 = events
        .iter()
        .map(|e| match e {
            E::MinigameDamaged { change, .. } => i64::from(*change),
            _ => 0,
        })
        .sum();
    let _ = writeln!(
        out,
        "minigame play: shots {}; bullets ended on a hit {} and by life {}; contacts {} (followers {}, obstacles {}); damaged events {} (sum {damage}); deaths {}; animations {} removed {}",
        n(&|e| matches!(e, E::MinigameShot { .. })),
        n(&|e| matches!(e, E::MinigameBulletEnded { hit: Some(_), .. })),
        n(&|e| matches!(e, E::MinigameBulletEnded { hit: None, .. })),
        n(&|e| matches!(e, E::MinigameContact { .. })),
        n(&|e| matches!(
            e,
            E::MinigameContact {
                follower: Some(_),
                ..
            }
        )),
        n(&|e| matches!(
            e,
            E::MinigameContact {
                obstacle: Some(_),
                ..
            }
        )),
        n(&|e| matches!(e, E::MinigameDamaged { .. })),
        n(&|e| matches!(e, E::MinigameFollowerDied { .. })),
        n(&|e| matches!(e, E::MinigameAnimation { .. })),
        n(&|e| matches!(e, E::MinigameAnimationRemoved { .. })),
    );
    if let Some(a) = world.minigame_assets() {
        let c = a.counts;
        let _ = writeln!(
            out,
            "minigame play: tracks read {} missing {} without animation {} without hook {}; hit boxes read {} missing {}",
            c.tracks_read,
            c.tracks_missing,
            c.animations_missing,
            c.hooks_missing,
            c.hitboxes_read,
            c.hitboxes_missing
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_parse_and_conflict() {
        let o = parse(None, &["3:500:1".into()], &["4:10:-10".into()]).unwrap();
        assert!(o.policy.is_none() && !o.words.is_empty());
        assert!(parse(Some("seek"), &[], &[]).unwrap().policy.is_some());
        assert!(parse(Some("fly"), &[], &[]).is_err());
        assert!(parse(Some("hold"), &["1:0:1".into()], &[]).is_err());
        assert!(parse(None, &["bad".into()], &[]).is_err());
        let sched = scheduled(&o.words, 10);
        assert_eq!(sched.len(), 2);
        assert_eq!(sched[0].tick, 3);
    }
}
