// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --level-up` and `--force-xp` (ADR-0026 amendment 1,
//! `specs/creature.md` section 8): taking pending levels in a run, and the
//! level-up report.
//!
//! * `--level-up auto` sets the run's automatic policy: every pending level
//!   of the player is taken at the end of its tick with the documented
//!   automatic picks.
//! * `--level-up TICK:FILE` sends a `LevelUp` command of the player at that
//!   tick; FILE is JSON of `LevelUpChoices` (`{"class": 3, "skills": [[0,
//!   2]], "feats": [7], "powers": [], "fill_automatic": true}`; every field
//!   is optional). Repeatable.
//! * `--force-xp TICK:AMOUNT` (test-only) gives the player experience at the
//!   start of that tick, as a `GiveXPToCreature` would, for runs whose
//!   content gives none.
//!
//! Output is counts, ids and numbers; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use clap::Args;
use cotoroid_core::{LevelUpPolicy, ScheduledCommand, World};
use cotoroid_protocol::{CommandId, CoreCommand, CoreEvent, EntityId, LevelUpChoices, ModuleView};

use crate::module_deferred::Pending;

/// The flags of `module run` that take levels.
#[derive(Debug, Args, Default, Clone)]
pub struct LevelUpFlags {
    /// Take pending levels: `auto` (the automatic policy: every pending
    /// level of the player at the end of its tick) or `TICK:FILE[@ACTOR]`
    /// (a `LevelUp` command of the player at that tick, or of the party
    /// member ACTOR (`#N` / `N` or a tag, found at that tick when it joins
    /// during the run), the choices read from a JSON file), repeatable.
    /// `auto` covers the party members too (the recommended picks, ADR-0027
    /// amendment 4); the explicit words alone take no level for anyone else.
    /// Numbered after the `--equip` commands, before the `--reply` words.
    #[arg(long = "level-up", value_name = "auto|TICK:FILE[@ACTOR]")]
    pub level_up: Vec<String>,
    /// **Test-only.** Give the player AMOUNT experience at the start of tick
    /// TICK, as a script's `GiveXPToCreature` would; repeatable. For runs
    /// whose content gives none.
    #[arg(long = "force-xp", value_name = "TICK:AMOUNT")]
    pub force_xp: Vec<String>,
}

/// What the flags ask for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LevelUpPlan {
    /// The automatic policy is on.
    pub automatic: bool,
    /// `LevelUp` commands, in argument order.
    pub commands: Vec<ScheduledCommand>,
    /// `(tick, amount)` of forced experience.
    pub forced_xp: Vec<(u64, i32)>,
}

impl LevelUpFlags {
    /// Whether any flag is set.
    #[must_use]
    pub fn is_set(&self) -> bool {
        !self.level_up.is_empty() || !self.force_xp.is_empty()
    }

    /// Parses the flags for `player`; a `@ACTOR` suffix names a party member
    /// (resolved at the tick of its word when it does not exist at the load).
    ///
    /// # Errors
    ///
    /// Malformed words, unreadable or malformed choices files.
    pub fn plan(
        &self,
        player: EntityId,
        view: &ModuleView,
        pending: &mut Pending,
    ) -> anyhow::Result<LevelUpPlan> {
        let mut plan = LevelUpPlan::default();
        for word in &self.level_up {
            if word.trim().eq_ignore_ascii_case("auto") {
                plan.automatic = true;
                continue;
            }
            let (word, who) = crate::module_inventory::split_actor(word);
            let actor = crate::module_inventory::word_actor(who, player, view, pending)?;
            let (tick, path) = word
                .split_once(':')
                .with_context(|| format!("expected `auto` or TICK:FILE, got `{word}`"))?;
            let tick: u64 = tick
                .trim()
                .parse()
                .with_context(|| format!("`{tick}` is not a tick number"))?;
            let text = std::fs::read_to_string(path.trim())
                .with_context(|| format!("cannot read the choices file `{path}`"))?;
            let choices: LevelUpChoices = serde_json::from_str(&text)
                .with_context(|| format!("`{path}` is not a LevelUpChoices JSON"))?;
            plan.commands.push(ScheduledCommand {
                tick,
                id: CommandId(0),
                command: CoreCommand::LevelUp { actor, choices },
            });
        }
        for word in &self.force_xp {
            let Some((tick, amount)) = word.split_once(':') else {
                bail!("expected TICK:AMOUNT, got `{word}`");
            };
            let tick: u64 = tick
                .trim()
                .parse()
                .with_context(|| format!("`{tick}` is not a tick number"))?;
            let amount: i32 = amount
                .trim()
                .parse()
                .with_context(|| format!("`{amount}` is not an experience amount"))?;
            plan.forced_xp.push((tick, amount));
        }
        Ok(plan)
    }
}

impl LevelUpPlan {
    /// Installs the policy and the forced experience in `world`.
    pub fn install(&self, world: &mut World, player: EntityId) {
        if self.automatic {
            world.set_level_up_policy(LevelUpPolicy::Automatic);
        }
        for (tick, amount) in &self.forced_xp {
            world.force_experience(*tick, player, *amount);
        }
    }
}

fn list<T: std::fmt::Display>(items: &[T]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// The level-up state of the player before a run: level, experience and
/// the pending level.
#[must_use]
pub fn render_before(world: &World, plan: &LevelUpPlan) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "level-up: policy {}; level-up commands {}; forced experience [{}]",
        if plan.automatic {
            "automatic"
        } else {
            "manual"
        },
        plan.commands.len(),
        plan.forced_xp
            .iter()
            .map(|(t, a)| format!("tick {t}: {a}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    out.push_str(&render_player(world, "before"));
    out
}

/// One line about the player: classes, hit dice, experience, pending,
/// points and picks.
#[must_use]
pub fn render_player(world: &World, when: &str) -> String {
    let Some(p) = world.player() else {
        return String::new();
    };
    let Some(s) = world.sheet(p) else {
        return String::new();
    };
    let classes: Vec<String> = s
        .classes
        .iter()
        .map(|c| format!("{}:{}", c.class, c.level))
        .collect();
    let pending = world
        .pending_level(p)
        .map_or_else(|| "none".to_owned(), |l| format!("level {l}"));
    let g = &s.progression;
    format!(
        "level-up {when}: player classes [{}] hit dice {} experience {} pending {} hp {}/{} fp {}/{} feats {} skill ranks [{}] unspent skill points {} feat picks {:?} power picks {} powers [{}]\n",
        classes.join(" "),
        s.hit_dice(),
        g.experience,
        pending,
        s.hit_points,
        world.max_vitality(p).map_or(s.max_hit_points, |v| v.0),
        s.force_points,
        world.max_vitality(p).map_or(s.max_force_points, |v| v.1),
        g.feats.len(),
        list(&g.skills),
        g.skill_points,
        g.feat_picks,
        g.power_picks,
        list(&world.known_level_up_powers(p)),
    )
}

/// One line per party member other than the player: its classes, experience,
/// hit points and picks (ADR-0027 amendment 4).
#[must_use]
pub fn render_members(world: &World) -> String {
    let mut out = String::new();
    let player = world.player();
    for m in world.control().party().iter().copied() {
        if Some(m) == player {
            continue;
        }
        let Some(s) = world.sheet(m) else {
            continue;
        };
        let classes: Vec<String> = s
            .classes
            .iter()
            .map(|c| format!("{}:{}", c.class, c.level))
            .collect();
        let pending = world
            .pending_level(m)
            .map_or_else(|| "none".to_owned(), |l| format!("level {l}"));
        let g = &s.progression;
        let _ = writeln!(
            out,
            "level-up after: member #{} classes [{}] hit dice {} experience {} pending {} hp {}/{} fp {}/{} feats {} skill ranks {} unspent skill points {} powers {}",
            m.index,
            classes.join(" "),
            s.hit_dice(),
            g.experience,
            pending,
            s.hit_points,
            world.max_vitality(m).map_or(s.max_hit_points, |v| v.0),
            s.force_points,
            world.max_vitality(m).map_or(s.max_force_points, |v| v.1),
            g.feats.len(),
            g.skills.iter().sum::<i32>(),
            g.skill_points,
            world.known_level_up_powers(m).len(),
        );
    }
    out
}

/// The level-up report of a run: one line per level taken, the counters and
/// the player afterwards.
#[must_use]
pub fn render_run(world: &World, events: &[CoreEvent]) -> String {
    let mut out = String::new();
    let mut experience: BTreeMap<u32, i64> = BTreeMap::new();
    for e in events {
        match e {
            CoreEvent::LevelGained {
                tick,
                creature,
                class,
                class_level,
                level,
                hit_points,
                max_hit_points,
                force_points,
                attack_bonus,
                saves,
                skill_points,
                skills,
                feat_picks,
                feats,
                power_picks,
                powers,
                automatic,
                abilities,
            } => {
                let ability_note = if abilities.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; ability points [{}]",
                        abilities
                            .iter()
                            .map(|(a, n)| format!("{a}x{n}"))
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                };
                let _ = writeln!(
                    out,
                    "level gained: tick {} #{} class {class} class level {class_level} level {level}; hp +{hit_points} (max {max_hit_points}) fp +{force_points} attack {attack_bonus:+} saves {:+},{:+},{:+}; skill points {skill_points}, ranks [{}]; feat picks {}+{} feats [{}]; power picks {power_picks} powers [{}]{ability_note}; {}",
                    tick.0,
                    creature.index,
                    saves[0],
                    saves[1],
                    saves[2],
                    skills
                        .iter()
                        .map(|(s, n)| format!("{s}x{n}"))
                        .collect::<Vec<_>>()
                        .join(","),
                    feat_picks[0],
                    feat_picks[1],
                    list(feats),
                    list(powers),
                    if *automatic { "automatic" } else { "command" },
                );
            }
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } => {
                *experience.entry(creature.index).or_insert(0) += i64::from(*change);
            }
            _ => {}
        }
    }
    let s = world.level_up_stats();
    let join = |m: &BTreeMap<String, u64>| {
        if m.is_empty() {
            "none".to_owned()
        } else {
            m.iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let _ = writeln!(
        out,
        "level-up: taken by command {}, by policy {}; by class [{}]; commands [{}]; policy refused [{}]",
        s.taken_by_command,
        s.taken_by_policy,
        s.by_class
            .iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", "),
        join(&s.commands),
        join(&s.policy_refused),
    );
    let _ = writeln!(
        out,
        "level-up: hit points +{} (floored levels {}), Force points +{}, skill ranks {}, feats {}, powers {}; ShowLevelUpGUI calls {} ({} with a pending level); forced experience {}; experience changes [{}]",
        s.hit_points,
        s.hit_point_floor,
        s.force_points,
        s.skill_ranks,
        s.feats,
        s.powers,
        s.gui_calls,
        s.gui_pending,
        s.forced_experience,
        experience
            .iter()
            .map(|(k, v)| format!("#{k} {v:+}"))
            .collect::<Vec<_>>()
            .join(", "),
    );
    let _ = writeln!(
        out,
        "level-up: members' levels taken {} (members found pending {}); experience shared with members {}, brought up on joining {}",
        s.taken_for_members, s.member_levels_checked, s.xp_shared, s.xp_synced,
    );
    out.push_str(&render_player(world, "after"));
    out.push_str(&render_members(world));
    if let Some(p) = world.player() {
        out.push_str(&crate::module_effects::render_derived(world, p));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    fn loaded() -> cotoroid_core::LoadedModule {
        let m = synthetic::manager().expect("synthetic");
        load_module(&m, SYNTHETIC_MODULE, 0).expect("module")
    }

    fn flags(level_up: &[&str], force_xp: &[&str]) -> LevelUpFlags {
        LevelUpFlags {
            level_up: level_up.iter().map(|s| (*s).to_owned()).collect(),
            force_xp: force_xp.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn the_words_parse_and_a_bad_word_is_an_error() {
        let player = EntityId::new(0, 0);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("choices.json");
        std::fs::write(&file, r#"{"class": 3, "skills": [[0, 2]], "feats": [7]}"#).unwrap();
        let word = format!("40:{}", file.display());
        let l = loaded();
        let view = l.world.module_view().unwrap();
        let mut pending = Pending::default();
        let plan = flags(&["auto", &word], &["2: 1000", "9:-5"])
            .plan(player, view, &mut pending)
            .unwrap();
        assert!(plan.automatic);
        assert_eq!(plan.forced_xp, vec![(2, 1000), (9, -5)]);
        assert_eq!(plan.commands.len(), 1);
        assert_eq!(plan.commands[0].tick, 40);
        match &plan.commands[0].command {
            CoreCommand::LevelUp { actor, choices } => {
                assert_eq!(*actor, player);
                assert_eq!(choices.class, Some(3));
                assert_eq!(choices.skills, vec![(0, 2)]);
                assert_eq!(choices.feats, vec![7]);
                assert!(choices.powers.is_empty() && !choices.fill_automatic);
            }
            other => panic!("{other:?}"),
        }
        for bad in [
            flags(&["x"], &[]),
            flags(&["a:b"], &[]),
            flags(&["3:/no/such/file.json"], &[]),
            flags(&[], &["5"]),
            flags(&[], &["x:5"]),
            flags(&[], &["5:y"]),
        ] {
            assert!(bad.plan(player, view, &mut pending).is_err());
        }
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "not json").unwrap();
        assert!(
            flags(&[&format!("1:{}", broken.display())], &[])
                .plan(player, view, &mut pending)
                .is_err()
        );
        assert!(!flags(&[], &[]).is_set() && flags(&["auto"], &[]).is_set());
    }
    #[test]
    fn a_member_suffix_names_the_levelling_actor() {
        let l = loaded();
        let view = l.world.module_view().unwrap();
        let player = view.player;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("choices.json");
        std::fs::write(&file, r#"{"fill_automatic": true}"#).unwrap();
        let mut pending = Pending::default();
        let words = [
            format!("5:{}", file.display()),
            format!("6:{}@carth", file.display()),
            format!("7:{}@#0", file.display()),
        ];
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let plan = flags(&refs, &[]).plan(player, view, &mut pending).unwrap();
        let actors: Vec<EntityId> = plan
            .commands
            .iter()
            .map(|c| match &c.command {
                CoreCommand::LevelUp { actor, .. } => *actor,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(actors[0], player);
        assert!(crate::module_deferred::is_placeholder(actors[1]));
        assert_eq!(pending.word(actors[1]), Some("carth"));
        assert_eq!(actors[2], EntityId::new(0, 0));
    }
}
