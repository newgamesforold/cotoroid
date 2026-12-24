// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The adapters behind the level-up wizard, the character sheet and the journal
//! (protocol v21, ADR-0038), without a Godot process, on the
//! synthetic module with the synthetic rules tables of `cotoroid-rules`: a
//! character with a pending level, the options the adapter reads (the core's
//! own answer), a confirmed level-up applied (the clock held or not), a refused
//! pick reported with the core's refusal and applying nothing, a party member
//! levelled by the same calls, the automatic fill equal to the automatic
//! policy, the journal's texts, and the recorded commands replaying to the live
//! hash. The core decides every outcome; the numbers asserted here are the
//! tables' (see `cotoroid_rules::testing`). No game content.

// The core's synthetic script module and statement compiler (test-only,
// hand-built; no game content).
// The synthetic module shared with the headless Godot smoke (`godot_smoke.rs`).
use crate::screens_fixture;

use std::sync::Arc;

use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{LoadOptions, World, load_module_with_player};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_godot::stepper::{
    LevelUpOutcome, Stepper, StepperConfig, level_up_choices, reject_name, replay_command_log,
};
use cotoroid_protocol::{CoreEvent, EntityId, LevelUpChoices, LevelUpRefusal, RejectReason, Tick};
use screens_fixture::{MEMBER_TAG, module, spec};

const DT: f64 = 1.0 / 60.0;
const PLAYER: EntityId = EntityId::new(0, 0);

fn world(xp: i32) -> World {
    let mut world = load_module_with_player(
        &module(xp).manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec(),
    )
    .expect("loads")
    .world;
    // Take the player's level-1 picks (ADR-0044) off again: the
    // numbers below are the hand-computed level-up of a level-1 sheet with no
    // skill ranks and only its granted feats (feat 0 is the synthetic
    // classes' pick; `cotoroid-core/tests/creation_fill.rs` pins the picks).
    let mut s = world.sheet(PLAYER).expect("player").clone();
    s.progression.skills.clear();
    s.progression.skill_points = 0;
    s.progression.feat_picks = [0, 0];
    s.progression.feats.retain(|f| *f != 0);
    assert_eq!(world.restore_sheets([(PLAYER, s)]), 0);
    world
}

fn config() -> StepperConfig {
    StepperConfig {
        record: true,
        ..StepperConfig::new(0)
    }
}

/// A stepper two ticks in, so the module-load script has run: both the player
/// and the creature (a party member) have one pending level (1000 experience
/// reaches level 2).
fn stepper() -> Stepper {
    let mut s = Stepper::with_world(world(1000), config());
    advance(&mut s, 2);
    s
}

fn advance(s: &mut Stepper, ticks: u32) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        events.extend(s.advance(DT).events);
    }
    events
}

/// The id of the party member (the creature that joined).
fn member(s: &Stepper) -> EntityId {
    s.party_members()
        .into_iter()
        .find(|m| !m.player)
        .expect("a party member")
        .actor
}

/// Sends `choices` for `actor`, runs one tick and returns the outcome.
fn send(s: &mut Stepper, actor: EntityId, choices: LevelUpChoices) -> LevelUpOutcome {
    let id = s.level_up(actor, choices);
    advance(s, 1);
    s.level_up_outcome(id)
}

fn picks(class: i32) -> LevelUpChoices {
    LevelUpChoices {
        class: Some(class),
        ..LevelUpChoices::default()
    }
}

#[test]
fn the_party_lists_its_members_with_their_pending_levels() {
    let s = stepper();
    let party = s.party_members();
    assert_eq!(party.len(), 2);
    assert!(party[0].player && party[0].leader && party[0].alive);
    assert!(!party[1].player && !party[1].leader);
    assert_eq!(party[1].tag.as_deref(), Some(MEMBER_TAG));
    assert!(party[1].index.is_some(), "the scene has an index for it");
    assert_eq!(party[0].pending_level, Some(2));
    assert_eq!(party[1].pending_level, Some(2));
    // A world with no experience has nothing pending.
    let mut quiet = Stepper::with_world(world(0), config());
    advance(&mut quiet, 2);
    assert!(
        quiet
            .party_members()
            .iter()
            .all(|m| m.pending_level.is_none())
    );
}

#[test]
fn the_options_the_adapter_reads_are_the_cores_answer() {
    let s = stepper();
    let view = s.level_up_options(PLAYER).expect("a level is pending");
    // The numbers of the first Beta level in the synthetic tables
    // (`cotoroid-core/tests/player_screens.rs`).
    assert_eq!((view.level, view.new_level, view.ability_points), (1, 2, 0));
    let beta = &view.classes[0];
    assert_eq!(
        (beta.class.row, beta.held_levels, beta.class_level),
        (1, 1, 2)
    );
    assert_eq!(beta.skill_points, 4);
    assert_eq!(beta.power_picks, 1);
    assert!(!beta.skills.is_empty() && !beta.powers.is_empty());
    // The same answer from a world built the same way, queried directly.
    let mut direct = world(1000);
    for _ in 0..2 {
        direct.step(&[]);
    }
    let answer = direct.query(&[cotoroid_protocol::Query::LevelUpOptions { actor: PLAYER }]);
    assert_eq!(
        answer,
        vec![cotoroid_protocol::QueryResult::LevelUpOptions(Ok(view))]
    );
    // And the sheet, with the pending level the status reports.
    let sheet = s.character_sheet(PLAYER).expect("a sheet");
    assert_eq!((sheet.level, sheet.pending_level), (1, Some(2)));
    assert_eq!(sheet.classes.len(), 1);
    assert!(s.character_sheet(EntityId::new(999, 0)).is_none());
}

#[test]
fn a_creature_with_no_pending_level_is_refused_by_the_query() {
    let mut quiet = Stepper::with_world(world(0), config());
    advance(&mut quiet, 2);
    assert_eq!(
        quiet.level_up_options(PLAYER).unwrap_err(),
        LevelUpRefusal::NoPendingLevel
    );
    assert_eq!(
        quiet.level_up_options(EntityId::new(999, 0)).unwrap_err(),
        LevelUpRefusal::NotACreature
    );
}

#[test]
fn names_come_from_the_talk_table_the_world_has() {
    let mut w = world(1000);
    let mut tlk = Tlk::new(0);
    for i in 0..400 {
        tlk.push(TlkRecord::with_text(&format!("text {i}")).unwrap());
    }
    w.attach_talk_table(Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap()));
    let mut s = Stepper::with_world(w, config());
    advance(&mut s, 2);
    let view = s.level_up_options(PLAYER).unwrap();
    let class = &view.classes[0].class;
    let reference = class.name_ref.expect("the class names a talk-table entry");
    assert_eq!(
        class.name.as_deref(),
        Some(format!("text {reference}").as_str())
    );
    // Without a table the reference stays and the label shows instead.
    let bare = stepper().level_up_options(PLAYER).unwrap();
    assert!(bare.classes[0].class.name.is_none());
    assert_eq!(
        cotoroid_godot::stepper::row_display(&bare.classes[0].class),
        bare.classes[0].class.label
    );
}

#[test]
fn a_confirmed_level_up_is_applied_and_the_mark_goes() {
    let mut s = stepper();
    let view = s.level_up_options(PLAYER).unwrap();
    let beta = &view.classes[0];
    // Two ranks of a class skill (one point each), and the power pick.
    let skill = beta
        .skills
        .iter()
        .find(|k| k.class_skill && k.max_rank - k.ranks >= 2)
        .expect("a class skill with room");
    let power = beta.powers[0].row;
    let choices = level_up_choices(
        i64::from(beta.class.row),
        &[skill.skill.row, 2],
        &[],
        &[power],
        &[],
        false,
    )
    .unwrap();
    let before = s.character_sheet(PLAYER).unwrap();
    let id = s.level_up(PLAYER, choices);
    assert_eq!(s.level_up_outcome(id), LevelUpOutcome::Pending);
    let events = advance(&mut s, 1);
    assert_eq!(s.level_up_outcome(id), LevelUpOutcome::Taken);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::LevelGained { creature, automatic: false, .. } if *creature == PLAYER
        )),
        "the core reports the level"
    );
    let after = s.character_sheet(PLAYER).unwrap();
    assert_eq!((after.level, after.pending_level), (2, None));
    assert!(after.max_hit_points > before.max_hit_points);
    let ranks = |sheet: &cotoroid_protocol::CharacterSheetView| {
        sheet
            .skills
            .iter()
            .find(|k| k.skill.row == skill.skill.row)
            .unwrap()
            .ranks
    };
    assert_eq!(ranks(&after), ranks(&before) + 2);
    assert!(after.powers.iter().any(|p| p.spell.row == power));
    // The mark goes for the player, not for the member.
    let party = s.party_members();
    assert_eq!(party[0].pending_level, None);
    assert_eq!(party[1].pending_level, Some(2));
    // And the screen has nothing more to offer for the player.
    assert_eq!(
        s.level_up_options(PLAYER).unwrap_err(),
        LevelUpRefusal::NoPendingLevel
    );
}

#[test]
fn a_refused_pick_is_reported_with_the_cores_refusal_and_applies_nothing() {
    let mut s = stepper();
    let view = s.level_up_options(PLAYER).unwrap();
    let beta = &view.classes[0];
    let cross = beta.skills.iter().find(|k| !k.class_skill).unwrap();
    let class_skill = beta.skills.iter().find(|k| k.class_skill).unwrap();
    let before = s.character_sheet(PLAYER).unwrap();
    let cases: Vec<(LevelUpChoices, LevelUpRefusal)> = vec![
        // One rank past the cap.
        (
            LevelUpChoices {
                skills: vec![(cross.skill.row, u32::try_from(cross.max_rank).unwrap() + 1)],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::BadSkill,
        ),
        // More ranks than the points pay for (the caps allow them): a class
        // skill to its cap and one cross-class rank.
        (
            LevelUpChoices {
                skills: vec![
                    (
                        class_skill.skill.row,
                        u32::try_from(class_skill.max_rank).unwrap(),
                    ),
                    (cross.skill.row, 1),
                ],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::NotEnoughSkillPoints,
        ),
        (picks(77), LevelUpRefusal::BadClass),
        (
            LevelUpChoices {
                feats: vec![9999],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::BadFeat,
        ),
        (
            LevelUpChoices {
                powers: vec![9999],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::BadPower,
        ),
        // Level 2 grants no ability point.
        (
            LevelUpChoices {
                abilities: vec![(0, 1)],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::BadAbility,
        ),
        // An ability that does not exist.
        (
            LevelUpChoices {
                abilities: vec![(9, 1)],
                ..picks(beta.class.row)
            },
            LevelUpRefusal::BadAbility,
        ),
    ];
    for (choices, why) in cases {
        let outcome = send(&mut s, PLAYER, choices.clone());
        assert_eq!(outcome, LevelUpOutcome::Refused(why), "{choices:?}");
        assert_eq!(outcome.state(), "refused");
        assert!(outcome.sentence().contains(&outcome.reason()));
        assert_eq!(
            s.character_sheet(PLAYER).unwrap(),
            before,
            "{choices:?} changed the sheet"
        );
    }
    // The HUD's last result names the refusal too.
    let last = s.last_result().unwrap().2;
    assert_eq!(
        cotoroid_godot::stepper::outcome_text(s.last_result().unwrap().0, &last),
        format!(
            "#{} rejected: cannot_level_up:bad_ability",
            s.last_result().unwrap().0.0
        )
    );
    assert_eq!(
        reject_name(RejectReason::CannotLevelUp(LevelUpRefusal::BadSkill)),
        "cannot_level_up:bad_skill"
    );
    // The same level goes through after all of them.
    assert_eq!(
        send(&mut s, PLAYER, picks(beta.class.row)),
        LevelUpOutcome::Taken
    );
}

#[test]
fn a_party_member_levels_through_the_same_calls() {
    let mut s = stepper();
    let who = member(&s);
    let view = s
        .level_up_options(who)
        .expect("the member has a level pending");
    assert_eq!(view.new_level, 2);
    assert_eq!(s.character_sheet(who).unwrap().pending_level, Some(2));
    let outcome = send(
        &mut s,
        who,
        LevelUpChoices {
            fill_automatic: true,
            ..picks(view.classes[0].class.row)
        },
    );
    assert_eq!(outcome, LevelUpOutcome::Taken);
    assert_eq!(s.character_sheet(who).unwrap().level, 2);
    // The player's level waits.
    assert_eq!(s.character_sheet(PLAYER).unwrap().pending_level, Some(2));
    // Anyone who is not in the party is refused before the level checks.
    let door = EntityId::new(2, 0);
    let outcome = send(&mut s, door, LevelUpChoices::default());
    assert_eq!(outcome, LevelUpOutcome::Rejected(RejectReason::NotInParty));
    assert_eq!(outcome.reason(), "not_in_party");
}

#[test]
fn the_held_clock_applies_a_level_up_without_time_passing() {
    let mut s = stepper();
    s.set_hold_clock_for_screens(true);
    s.set_inventory_open(true);
    let tick = s.tick();
    let id = s.level_up(
        PLAYER,
        LevelUpChoices {
            fill_automatic: true,
            ..LevelUpChoices::default()
        },
    );
    advance(&mut s, 3);
    assert_eq!(s.tick(), tick, "a screen is open: no tick passes");
    assert_eq!(s.level_up_outcome(id), LevelUpOutcome::Taken);
    assert_eq!(s.character_sheet(PLAYER).unwrap().level, 2);
    s.set_inventory_open(false);
    advance(&mut s, 1);
    assert_eq!(s.tick(), Tick(tick.0 + 1));
}

#[test]
fn the_automatic_fill_equals_the_automatic_policy() {
    // The policy takes every pending level at the end of the tick the
    // experience arrives; the screen's auto-fill takes it after that tick with
    // the clock held. Same tick, same picks: the same sheets and the same state.
    let mut policy = Stepper::with_world(world(1000), config());
    policy.set_level_up_automatic(true);
    advance(&mut policy, 2);
    let mut by_screen = Stepper::with_world(world(1000), config());
    advance(&mut by_screen, 2);
    by_screen.set_hold_clock_for_screens(true);
    by_screen.set_inventory_open(true);
    let who = [PLAYER, member(&by_screen)];
    for actor in who {
        let id = by_screen.level_up(
            actor,
            LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        );
        advance(&mut by_screen, 1);
        assert_eq!(by_screen.level_up_outcome(id), LevelUpOutcome::Taken);
    }
    assert_eq!(policy.tick(), by_screen.tick());
    for actor in who {
        let a = policy.character_sheet(actor).unwrap();
        assert_eq!(a.level, 2);
        assert_eq!(a, by_screen.character_sheet(actor).unwrap());
    }
    assert_eq!(
        policy.saved_state_hash().unwrap(),
        by_screen.saved_state_hash().unwrap(),
        "the saved state is the same"
    );
}

#[test]
fn forced_experience_makes_a_level_pending_at_its_tick() {
    let mut s = Stepper::with_world(world(0), config());
    assert!(s.schedule_force_experience(3, 1000));
    advance(&mut s, 2);
    assert!(s.character_sheet(PLAYER).unwrap().pending_level.is_none());
    advance(&mut s, 2);
    assert_eq!(s.character_sheet(PLAYER).unwrap().pending_level, Some(2));
    assert!(s.level_up_options(PLAYER).is_ok());
}

#[test]
fn the_journal_text_is_the_cores_with_its_names_and_ends() {
    let s = stepper();
    let journal = s.journal_text();
    assert_eq!(journal.len(), 2);
    let a = journal.iter().find(|j| j.tag == "syn_quest_a").unwrap();
    assert_eq!(a.name.as_deref(), Some("Quest A"));
    assert_eq!(a.text.as_deref(), Some("embedded ten"));
    assert!(!a.ends_quest);
    let b = journal.iter().find(|j| j.tag == "syn_quest_b").unwrap();
    assert_eq!(b.text.as_deref(), Some("embedded one"));
    assert!(b.ends_quest);
    assert_eq!((a.priority, b.priority), (Some(2), Some(0)));
}

#[test]
fn the_recorded_commands_replay_to_the_live_hash() {
    let mut s = stepper();
    // Not held: a held command is applied between ticks, and the replay steps it
    // (the same state, but the result event carries the later tick).
    let view = s.level_up_options(PLAYER).unwrap();
    let id = s.level_up(
        PLAYER,
        LevelUpChoices {
            fill_automatic: true,
            ..picks(view.classes[0].class.row)
        },
    );
    advance(&mut s, 2);
    assert_eq!(s.level_up_outcome(id), LevelUpOutcome::Taken);
    // A refused one is in the log too.
    let id = s.level_up(PLAYER, picks(77));
    advance(&mut s, 1);
    assert!(matches!(s.level_up_outcome(id), LevelUpOutcome::Refused(_)));
    advance(&mut s, 3);
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(
        replay_command_log(world(1000), &log, s.tick().0).unwrap(),
        hash
    );
}

/// A stepper whose world has a talk table of "text N" entries.
fn talking_stepper() -> Stepper {
    let mut w = world(1000);
    let mut tlk = Tlk::new(0);
    for i in 0..400 {
        tlk.push(TlkRecord::with_text(&format!("  text {i}  ")).unwrap());
    }
    w.attach_talk_table(Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap()));
    let mut s = Stepper::with_world(w, config());
    advance(&mut s, 2);
    s
}

#[test]
fn level_up_help_reads_descriptions_from_the_tables_and_the_talk_table() {
    let s = talking_stepper();
    // The synthetic feat table: feat 0 describes itself with string 2, feat 1
    // with 4; skill 0 with 21 (the strings are trimmed).
    assert_eq!(s.feat_description(0).as_deref(), Some("text 2"));
    assert_eq!(s.feat_description(1).as_deref(), Some("text 4"));
    assert_eq!(s.skill_description(0).as_deref(), Some("text 21"));
    assert_eq!(s.skill_description(2).as_deref(), Some("text 25"));
    // Unknown rows and the placeholder row have none.
    assert_eq!(s.feat_description(99), None);
    assert_eq!(s.feat_description(-1), None);
    assert_eq!(s.skill_description(99), None);
    // The synthetic spells and classes tables have no description column.
    assert_eq!(s.power_description(0), None);
    assert_eq!(s.class_description(1), None);
    // Without a talk table nothing is described.
    let bare = stepper();
    assert_eq!(bare.feat_description(0), None);
    assert_eq!(bare.skill_description(0), None);
}

#[test]
fn level_up_help_reads_costs_key_abilities_and_feat_chains() {
    let s = talking_stepper();
    assert_eq!(
        (s.power_cost(0), s.power_cost(1), s.power_cost(2)),
        (Some(1), Some(3), Some(5))
    );
    assert_eq!(s.power_cost(9), None);
    // INT, DEX, STR in the Int, Dex, Str order of the core (3, 1, 0).
    assert_eq!(s.skill_key_ability(0), Some(3));
    assert_eq!(s.skill_key_ability(1), Some(1));
    assert_eq!(s.skill_key_ability(2), Some(0));
    assert_eq!(s.skill_key_ability(9), None);
    // Feat chains: names are the talk table's name strings (feat 0 is string 1,
    // feat 1 is 3).
    assert!(s.feat_requires(0).is_empty());
    assert_eq!(s.feat_requires(1), vec!["text 1".to_owned()]);
    assert_eq!(
        s.feat_requires(2),
        vec!["text 3".to_owned(), "text 1".to_owned()]
    );
    assert_eq!(s.feat_successor(0).as_deref(), Some("text 3"));
    assert_eq!(s.feat_successor(2), None);
    // Without a talk table the labels name them.
    assert_eq!(stepper().feat_requires(1), vec!["Basic".to_owned()]);
}
