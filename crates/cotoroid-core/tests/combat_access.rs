// SPDX-License-Identifier: GPL-3.0-or-later

//! Ordinary interaction during a fight (`specs/interaction.md`
//! section 12). On the synthetic combat module: the player is fighting a hostile
//! that outlasts every test, and then uses what a player could use out of a
//! fight: a terminal (a placeable whose `OnUsed` starts a conversation), a
//! placeable with its own conversation, a plain useable placeable, a door, a
//! container, a body, and a friendly creature that talks. Each is done as it
//! is out of combat and the fight runs on. Nothing here comes from game
//! content.

use crate::combat_common;
use crate::dialogue_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::World;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{
    AttackEndReason, CancelCause, CommandOutcome, CoreCommand, CoreEvent, DefaultAction, EntityId,
    InteractEffect, LeaderCause, PlayContext, QueueMode, Unavailable,
};

use combat_common::{attack, cmd, creature, idle, outcome, player, queued};
use dialogue_common::{DLG, bytes, two_step};
use scripts_common::{TestModule, call, d, s};
use use_common::{load, module};

/// The module of these tests: the use module (door at 1,-1 and placeable at
/// 1,1, both in reach of the player) with a hostile that survives anything,
/// a conversation file, and a terminal script on the placeable: its
/// `OnUsed` runs `ActionStartConversation(GetLastUsedBy(), DLG)` as a
/// terminal's does.
fn base() -> TestModule {
    let mut m = module();
    for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", label, Value::Short(2_000));
    }
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script(
        "syn_term",
        vec![d(
            "ActionStartConversation",
            vec![call("GetLastUsedBy", vec![]), s(DLG)],
        )],
    );
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    m.hook("syn_p.utp", "OnUsed", "syn_term");
    // The hostile answers an attack by attacking its attacker, as content does.
    m.script(
        "syn_att",
        vec![d(
            "ActionAttack",
            vec![
                call("GetLastAttacker", vec![scripts_common::E::SelfObj]),
                scripts_common::E::I(0),
            ],
        )],
    );
    m.hook("syn_c.utc", "ScriptAttacked", "syn_att");
    m
}

fn entity(world: &World, label: &str) -> EntityId {
    world
        .scripts()
        .and_then(|s| s.tags.get(&label.to_ascii_lowercase()))
        .and_then(|l| l.first().copied())
        .unwrap_or_else(|| panic!("no entity tagged {label}"))
}

/// Attacks by `attacker` resolved in `events`.
fn swings_by(events: &[CoreEvent], attacker: EntityId) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::AttackResolved { attacker: a, .. } if *a == attacker))
        .count()
}

/// The player attacks the hostile and the two fight for a while.
fn start_fight(w: &mut World) {
    let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    assert!(queued(&events, 1).is_some(), "{:?}", outcome(&events, 1));
    let events = idle(w, 150);
    assert!(
        w.in_combat(player()) && w.in_combat(creature()),
        "both are in combat"
    );
    assert!(swings_by(&events, creature()) > 0, "the hostile swings");
}

fn fight(m: &TestModule) -> World {
    let mut w = load(m);
    start_fight(&mut w);
    w
}

fn interact_cmd(
    id: u64,
    actor: EntityId,
    target: EntityId,
    queue: QueueMode,
) -> cotoroid_core::Command {
    cmd(
        id,
        CoreCommand::Interact {
            actor,
            target,
            queue,
        },
    )
}

/// `Interact` by the player (Replace) and every event until the
/// interaction ends, at most 600 ticks.
fn interact_to_end(w: &mut World, target: EntityId) -> Vec<CoreEvent> {
    interact_as(w, player(), target)
}

fn interact_as(w: &mut World, actor: EntityId, target: EntityId) -> Vec<CoreEvent> {
    let (mut events, _) = w.step(&[interact_cmd(50, actor, target, QueueMode::Replace)]);
    let action = queued(&events, 50)
        .unwrap_or_else(|| panic!("the interaction is refused: {:?}", outcome(&events, 50)));
    events.extend(interact_common::until_outcome(w, action, 600));
    events
}

fn completed(events: &[CoreEvent]) -> Option<(DefaultAction, InteractEffect, u64)> {
    events.iter().find_map(|e| match e {
        CoreEvent::InteractionCompleted {
            act,
            effect,
            approach_ticks,
            ..
        } => Some((*act, *effect, *approach_ticks)),
        _ => None,
    })
}

fn context(w: &mut World, ticks: u64) -> (PlayContext, Vec<CoreEvent>) {
    let mut out = Vec::new();
    let mut ctx = PlayContext::World;
    for _ in 0..ticks {
        let (events, snap) = w.step(&[]);
        out.extend(events);
        ctx = snap.control.context;
    }
    (ctx, out)
}

/// A conversation is in progress, the hostile lands nothing while it runs
/// (ADR-0018 amendment 46), and the player can end it and fight on.
fn assert_conversation_in_the_fight(w: &mut World) {
    let (ctx, events) = context(w, 4);
    assert!(
        matches!(ctx, PlayContext::Conversation { .. }),
        "conversation, got {ctx:?}"
    );
    let hp_before = use_common::hp(w, player());
    let (ctx, events2) = context(w, 400);
    assert!(
        matches!(ctx, PlayContext::Conversation { .. }),
        "still in conversation after 400 ticks: {ctx:?}"
    );
    assert_eq!(
        swings_by(&events, creature()) + swings_by(&events2, creature()),
        0,
        "the hostile stands down during the conversation"
    );
    assert!(
        use_common::hp(w, player()) <= hp_before,
        "the player takes no healing from the talk"
    );
    let (events, _) = w.step(&[cmd(60, CoreCommand::AbortConversation { actor: player() })]);
    assert!(
        matches!(outcome(&events, 60), Some(CommandOutcome::Accepted { .. })),
        "{:?}",
        outcome(&events, 60)
    );
    let (ctx, _) = context(w, 3);
    assert_eq!(ctx, PlayContext::World, "the player has control again");
    start_fight(w);
}

// ---- terminals and conversations -------------------------------------------------------

/// A terminal (`OnUsed` starts a conversation): used in combat as out of it.
#[test]
fn a_terminal_is_used_in_combat_and_the_hostile_stands_down_during_its_conversation() {
    let mut w = fight(&base());
    let events = interact_to_end(&mut w, interact_common::plc());
    let (act, effect, _) = completed(&events).expect("the use completes");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    assert_conversation_in_the_fight(&mut w);
}

/// A placeable with its own conversation and no `OnUsed`: `Talk`.
#[test]
fn a_placeable_with_its_own_conversation_talks_in_combat() {
    let mut m = base();
    m.set("syn_p.utp", "OnUsed", Value::ResRef(ResRef::new("")));
    m.set("syn_p.utp", "Conversation", Value::ResRef(ResRef::new(DLG)));
    let mut w = fight(&m);
    let events = interact_to_end(&mut w, interact_common::plc());
    let (act, effect, _) = completed(&events).expect("the talk completes");
    assert_eq!(
        (act, effect),
        (DefaultAction::Talk, InteractEffect::ConversationRequested)
    );
    assert_conversation_in_the_fight(&mut w);
}

/// A friendly creature with a conversation: `Talk`, and the fight goes on.
#[test]
fn a_friendly_creature_is_talked_to_in_combat() {
    let mut m = base();
    // Faction 3 is neutral to the hostile: it stands by, out of the fight
    // (ADR-0020 amendment 4).
    perception_common::add_creature(&mut m, "syn_f", "SYN_F", (1.0, -0.5, 0.0), 3, None);
    perception_common::set_creature(
        &mut m,
        "syn_f",
        "Conversation",
        Value::ResRef(ResRef::new(DLG)),
    );
    let mut w = fight(&m);
    let friend = entity(&w, "SYN_F");
    let events = interact_to_end(&mut w, friend);
    let (act, effect, _) = completed(&events).expect("the talk completes");
    assert_eq!(
        (act, effect),
        (DefaultAction::Talk, InteractEffect::ConversationRequested)
    );
    assert_conversation_in_the_fight(&mut w);
}

/// A creature in the fight is not talked to (ADR-0020 amendment 4):
/// `Interact` is refused `Fighting` both for a friendly that
/// swings at the hostile and for one that only sees its enemy fighting (its
/// own AI has not joined yet), while a creature neutral to the hostile
/// standing by still talks. (A click on Mekel, beside
/// the party as Jorak Uln turns on it, opened Mekel's victory conversation
/// with Jorak alive.)
#[test]
fn a_friendly_in_the_fight_is_not_talked_to_but_one_standing_by_is() {
    let mut m = base();
    // Perception ranges, so that the creatures see one another.
    m.file("ranges.2da", perception_common::ranges());
    for (name, tag, at, faction) in [
        ("syn_f", "SYN_F", (1.0, -0.5, 0.0), 2),
        ("syn_w", "SYN_W", (-1.0, -0.5, 0.0), 2),
        ("syn_g", "SYN_G", (-1.0, 0.5, 0.0), 3),
    ] {
        perception_common::add_creature(&mut m, name, tag, at, faction, None);
        perception_common::set_creature(
            &mut m,
            name,
            "Conversation",
            Value::ResRef(ResRef::new(DLG)),
        );
    }
    // SYN_F joins the fight against the hostile; SYN_W watches it; SYN_G,
    // neutral to the hostile, stands by.
    m.script(
        "syn_f_join",
        vec![d(
            "ActionAttack",
            vec![scripts_common::tag("SYN_CREATURE"), scripts_common::E::I(0)],
        )],
    );
    m.hook("syn_f.utc", "ScriptSpawn", "syn_f_join");
    let mut w = fight(&m);
    let fighter = entity(&w, "SYN_F");
    let watcher = entity(&w, "SYN_W");
    let bystander = entity(&w, "SYN_G");
    assert!(w.in_combat(fighter), "SYN_F fights");
    assert!(!w.in_combat(watcher), "SYN_W has no round of its own");
    assert!(w.object_seen(watcher, creature()), "SYN_W sees the hostile");
    for who in [fighter, watcher] {
        assert!(w.in_the_fight(who));
        assert_eq!(
            w.default_action(player(), who),
            Err(cotoroid_protocol::RejectReason::CannotInteract(
                Unavailable::Fighting
            ))
        );
    }
    let (events, _) = w.step(&[
        interact_cmd(70, player(), fighter, QueueMode::Replace),
        interact_cmd(71, player(), watcher, QueueMode::Replace),
    ]);
    for id in [70, 71] {
        assert_eq!(
            outcome(&events, id),
            Some(CommandOutcome::Rejected(
                cotoroid_protocol::RejectReason::CannotInteract(Unavailable::Fighting)
            ))
        );
    }
    assert!(!w.in_the_fight(bystander), "SYN_G stands by");
    let events = interact_to_end(&mut w, bystander);
    let (act, effect, _) = completed(&events).expect("the talk completes");
    assert_eq!(
        (act, effect),
        (DefaultAction::Talk, InteractEffect::ConversationRequested)
    );
}

/// A living hostile is attacked, never talked to: `Interact` refuses it also
/// in combat (`specs/interaction.md` section 3).
#[test]
fn a_hostile_is_still_refused_by_interact_in_combat() {
    let mut w = fight(&base());
    let (events, _) = w.step(&[interact_cmd(70, player(), creature(), QueueMode::Replace)]);
    assert_eq!(
        outcome(&events, 70),
        Some(CommandOutcome::Rejected(
            cotoroid_protocol::RejectReason::CannotInteract(Unavailable::Hostile)
        ))
    );
}

// ---- placeables, doors, containers, bodies ------------------------------------------------

#[test]
fn a_plain_useable_placeable_runs_its_script_in_combat() {
    let mut m = base();
    m.script("syn_used_flag", interact_common::record_pc("GetLastUsedBy"));
    m.hook("syn_p.utp", "OnUsed", "syn_used_flag");
    let mut w = fight(&m);
    let events = interact_to_end(&mut w, interact_common::plc());
    let (act, effect, _) = completed(&events).expect("the use completes");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    idle(&mut w, 3);
    assert_eq!(interact_common::flag(&w, "syn_flag"), Some(true));
    assert!(w.in_combat(creature()), "the fight goes on");
}

#[test]
fn a_door_is_opened_in_combat() {
    let mut w = fight(&base());
    let events = interact_to_end(&mut w, interact_common::door());
    let (act, effect, _) = completed(&events).expect("the door opens");
    assert_eq!(
        (act, effect),
        (DefaultAction::Open, InteractEffect::DoorOpened)
    );
    idle(&mut w, 3);
    assert_eq!(
        interact_common::num(&w, "syn_num"),
        Some(3),
        "its OnOpen ran"
    );
    assert!(w.in_combat(creature()));
}

#[test]
fn a_locked_door_fails_to_open_in_combat_as_it_does_out_of_it() {
    let mut m = base();
    use_common::locked_door(&mut m);
    let mut w = fight(&m);
    let events = interact_to_end(&mut w, interact_common::door());
    let (_, effect, _) = completed(&events).expect("the act is done");
    assert_eq!(effect, InteractEffect::Locked);
}

#[test]
fn a_container_is_opened_and_emptied_in_combat() {
    let mut m = base();
    m.set("syn_p.utp", "OnUsed", Value::ResRef(ResRef::new("")));
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    let mut w = fight(&m);
    let plc = interact_common::plc();
    give_to(&mut w, plc);
    let events = interact_to_end(&mut w, plc);
    let (act, effect, _) = completed(&events).expect("the container opens");
    assert_eq!(
        (act, effect),
        (
            DefaultAction::OpenContainer,
            InteractEffect::ContainerOpened
        )
    );
    let (events, _) = w.step(&[cmd(
        80,
        CoreCommand::TakeAll {
            actor: player(),
            container: plc,
        },
    )]);
    assert!(
        matches!(outcome(&events, 80), Some(CommandOutcome::Accepted { .. })),
        "{:?}",
        outcome(&events, 80)
    );
    assert!(w.in_combat(creature()));
}

/// A body that still holds something offers its pack, in combat.
#[test]
fn a_body_is_looted_in_combat() {
    let mut m = base();
    perception_common::add_creature(&mut m, "syn_b", "SYN_B", (1.0, -0.5, 0.0), 1, None);
    perception_common::set_creature(&mut m, "syn_b", "CurrentHitPoints", Value::Short(0));
    let mut w = load(&m);
    let body = entity(&w, "SYN_B");
    give_to(&mut w, body);
    start_fight(&mut w);
    assert!(w.has_remains(body));
    let events = interact_to_end(&mut w, body);
    let (act, effect, _) = completed(&events).expect("the body opens");
    assert_eq!(
        (act, effect),
        (
            DefaultAction::OpenContainer,
            InteractEffect::ContainerOpened
        )
    );
    assert!(w.in_combat(creature()));
}

fn give_to(w: &mut World, holder: EntityId) {
    w.add_item(Item {
        template: None,
        tag: "SYN_LOOT".into(),
        base_item: 0,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(holder),
    })
    .expect("the holder holds items");
}

// ---- the order, the attack and the walk ----------------------------------------------------

/// A click on an object replaces the attack in progress; the attack ends
/// `Cancelled(Replaced)` and the player's queue holds the interaction. The
/// fight does not resume by itself afterwards (what the player does next is
/// the player's choice).
#[test]
fn an_interaction_replaces_the_current_attack_in_combat() {
    let mut w = fight(&base());
    let (events, _) = w.step(&[interact_cmd(
        90,
        player(),
        interact_common::door(),
        QueueMode::Replace,
    )]);
    assert!(queued(&events, 90).is_some());
    let mut all = events;
    all.extend(idle(&mut w, 120));
    assert!(
        all.iter().any(|e| matches!(
            e,
            CoreEvent::AttackEnded {
                reason: AttackEndReason::Cancelled(CancelCause::Replaced),
                ..
            }
        )),
        "the attack is replaced"
    );
    assert!(completed(&all).is_some(), "and the door opens");
    // Nothing queues the next attack: the player is idle after the act.
    let swings = swings_by(&idle(&mut w, 300), player());
    assert_eq!(swings, 0, "the player does not swing on its own");
    assert!(w.in_combat(creature()));
}

/// An `Append` of an interaction behind a plain attack waits for the attack,
/// which lasts until its target is dead (ADR-0047): the player must `Replace`.
#[test]
fn an_appended_interaction_waits_behind_the_attack() {
    let mut w = fight(&base());
    let (events, _) = w.step(&[interact_cmd(
        91,
        player(),
        interact_common::door(),
        QueueMode::Append,
    )]);
    assert!(queued(&events, 91).is_some());
    let all = idle(&mut w, 600);
    assert!(completed(&all).is_none(), "the door is not reached");
}

/// An order (a feat, power or item) the player queued is dropped by a
/// `Replace` interaction and reported (ADR-0047 "Clearing").
#[test]
fn a_replacing_interaction_drops_queued_orders() {
    let mut w = fight(&base());
    let (events, _) = w.step(&[cmd(
        92,
        CoreCommand::CastPower {
            actor: player(),
            power: use_common::ZAP,
            target: creature(),
            queue: QueueMode::Order,
        },
    )]);
    assert!(queued(&events, 92).is_some(), "{:?}", outcome(&events, 92));
    let (events, _) = w.step(&[interact_cmd(
        93,
        player(),
        interact_common::door(),
        QueueMode::Replace,
    )]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::OrderDropped { .. }))
    );
}

/// A terminal across the room: the player walks to it while the hostile
/// follows and hits it. Damage does not end the approach (nothing in the
/// core cancels an interaction but a steer, a move, a clear, a replace, a
/// conversation or death); the use comes and the conversation starts.
#[test]
fn walking_to_a_terminal_under_fire_is_not_interrupted_by_damage() {
    let mut m = base();
    interact_common::move_object(&mut m, "Placeable List", 0, 4.5, 1.5);
    let mut w = fight(&m);
    let hp_before = use_common::hp(&w, player());
    let events = interact_to_end(&mut w, interact_common::plc());
    let (act, effect, approach) = completed(&events).expect("the use completes");
    assert_eq!((act, effect), (DefaultAction::Use, InteractEffect::Used));
    assert!(approach > 0, "it walked");
    let hits_on_player = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::Damaged { target, .. } if *target == player()))
        .count();
    eprintln!(
        "approach {approach} ticks, {hits_on_player} hits on the player on the way, hp {hp_before} -> {}",
        use_common::hp(&w, player())
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::InteractionFailed { .. })),
        "no failure on the way"
    );
    assert_conversation_in_the_fight(&mut w);
}

// ---- a companion leading ----------------------------------------------------------

/// A companion who leads, standing beside the terminal.
fn with_companion(m: &mut TestModule) {
    perception_common::add_creature(m, "syn_b", "SYN_B", (0.5, 0.5, 0.0), 0, None);
    // A companion has an `OnDialog` hook (`k_hbas_dialog` and its kind): a terminal that
    // addresses the leader must not fire it, or the companion's own talk (here a script that
    // starts nothing) takes the place of the terminal's conversation.
    m.script(
        "syn_nothing",
        vec![d(
            "SetGlobalNumber",
            vec![s("syn_num"), scripts_common::E::I(41)],
        )],
    );
    m.hook("syn_b.utc", "ScriptDialogue", "syn_nothing");
}

/// A terminal used by a companion leader: `GetLastUsedBy` names the
/// companion, who is index 0 of the party, so both forms of the terminal
/// script (`GetLastUsedBy()` and `GetPartyMemberByIndex(0)`, the form the
/// original's `k_ptar_comptalk` has on some Taris terminals) start the
/// conversation, also in combat.
#[test]
fn a_terminal_with_a_companion_leading_starts_its_conversation() {
    for variant in ["last_used_by", "index_zero"] {
        let mut m = base();
        with_companion(&mut m);
        if variant == "index_zero" {
            m.script(
                "syn_term",
                vec![d(
                    "ActionStartConversation",
                    vec![
                        call("GetPartyMemberByIndex", vec![scripts_common::E::I(0)]),
                        s(""),
                    ],
                )],
            );
            // The terminal's own conversation, as the original's terminals have.
            m.set("syn_p.utp", "Conversation", Value::ResRef(ResRef::new(DLG)));
        }
        let mut w = load(&m);
        let b = entity(&w, "SYN_B");
        w.party_add_member(2, b).expect("joins");
        assert_eq!(w.party_set_leader(b, LeaderCause::Command), Ok(true));
        assert_eq!(w.party_member_by_index(0), Some(b));
        let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
        assert!(
            matches!(outcome(&events, 1), Some(CommandOutcome::Rejected(_))),
            "the player no longer leads"
        );
        let (events, _) = w.step(&[cmd(
            2,
            CoreCommand::Attack {
                actor: b,
                target: creature(),
                queue: QueueMode::Replace,
            },
        )]);
        assert!(queued(&events, 2).is_some(), "{:?}", outcome(&events, 2));
        idle(&mut w, 150);
        assert!(w.in_combat(b) && w.in_combat(creature()), "{variant}");
        let terminal = entity(&w, "SYN_PLC");
        let events = interact_as(&mut w, b, terminal);
        assert!(completed(&events).is_some(), "{variant}");
        let (ctx, after) = context(&mut w, 4);
        for e in events.iter().chain(after.iter()) {
            if matches!(
                e,
                CoreEvent::DialogueStartRefused { .. }
                    | CoreEvent::DialogueStarted { .. }
                    | CoreEvent::InteractionCompleted { .. }
            ) {
                eprintln!("{variant}: {e:?}");
            }
        }
        assert!(
            matches!(ctx, PlayContext::Conversation { .. }),
            "{variant}: {ctx:?}"
        );
        // The leader ends it: the dialogue commands are the leader's.
        let (events, _) = w.step(&[cmd(60, CoreCommand::AbortConversation { actor: b })]);
        assert!(
            matches!(outcome(&events, 60), Some(CommandOutcome::Accepted { .. })),
            "{variant}: {:?}",
            outcome(&events, 60)
        );
    }
}

// ---- a bark in the fight ----------------------------------------------------------------------

/// A one-line bark (every starting entry is bark-shaped) runs without
/// taking the player's control, so it must not refuse the terminal's
/// conversation that the player starts while it plays.
#[test]
fn a_running_bark_does_not_refuse_a_terminal_conversation() {
    use dialogue_common::{conversation, entry, link, reply, strref};
    let mut m = base();
    let bark = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    m.file("syn_bark.dlg", bytes(&bark));
    perception_common::add_creature(&mut m, "syn_f", "SYN_F", (1.0, -0.5, 0.0), 2, None);
    perception_common::set_creature(
        &mut m,
        "syn_f",
        "Conversation",
        Value::ResRef(ResRef::new("syn_bark")),
    );
    let mut w = fight(&m);
    let friend = entity(&w, "SYN_F");
    let terminal = entity(&w, "SYN_PLC");
    let events = interact_to_end(&mut w, friend);
    assert!(completed(&events).is_some(), "the bark is requested");
    let (_, snap) = w.step(&[]);
    assert!(
        snap.dialogue
            .as_ref()
            .is_some_and(|d| d.kind == cotoroid_protocol::DialogueKind::Bark),
        "a bark is playing"
    );
    let events = interact_to_end(&mut w, terminal);
    let refused: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStartRefused { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    let (ctx, _) = context(&mut w, 4);
    assert!(
        refused.is_empty() && matches!(ctx, PlayContext::Conversation { .. }),
        "refused {refused:?}, context {ctx:?}"
    );
}

// ---- how long a click waits for the swing in progress --------------------------------------

/// A click on a door while the leader swings (every phase of the round): the
/// attack is replaced when its committed round releases (ADR-0022, ADR-0047
/// decision 3: at the clip's end, not the round's), so the wait is at most
/// the swing and never a whole round of the leader's own. Measured, printed.
#[test]
fn a_click_waits_for_the_swing_in_progress_and_no_longer() {
    let base_world = fight(&base());
    let door = interact_common::door();
    let mut longest = 0;
    for offset in (0..cotoroid_core::ROUND_TICKS).step_by(10) {
        let mut w = base_world.clone();
        idle(&mut w, offset);
        let sent = w.tick().0;
        let (events, _) = w.step(&[interact_cmd(95, player(), door, QueueMode::Replace)]);
        assert!(queued(&events, 95).is_some());
        let mut all = events;
        all.extend(idle(&mut w, 2 * cotoroid_core::ROUND_TICKS));
        let ended = all
            .iter()
            .find_map(|e| match e {
                CoreEvent::AttackEnded {
                    tick,
                    reason: AttackEndReason::Cancelled(CancelCause::Replaced),
                    ..
                } => Some(tick.0),
                _ => None,
            })
            .expect("the attack is replaced");
        longest = longest.max(ended - sent);
    }
    eprintln!("longest wait for the swing: {longest} ticks");
    assert!(longest <= combat_common::HIT_TICKS + 60, "{longest}");
}

// ---- a creature's generic `OnDialog` declining a speaker under attack --------------------------

/// A creature that talks through an `OnDialog` hook with the content's generic gate: no
/// conversation for a speaker whose last attacker is valid (`GetLastHostileActor(GetLastSpeaker())`).
fn with_guarded_talker(m: &mut TestModule) {
    use scripts_common::St;
    perception_common::add_creature(m, "syn_h", "SYN_H", (1.0, -0.5, 0.0), 2, None);
    perception_common::set_creature(m, "syn_h", "Conversation", Value::ResRef(ResRef::new(DLG)));
    m.script(
        "syn_guard",
        vec![St::If(
            call(
                "GetIsObjectValid",
                vec![call(
                    "GetLastHostileActor",
                    vec![call("GetLastSpeaker", vec![])],
                )],
            ),
            vec![],
            vec![d("BeginConversation", vec![])],
        )],
    );
    m.hook("syn_h.utc", "ScriptDialogue", "syn_guard");
}

/// (ADR-0047 amendment 2) The player's click talks to it in a fight.
#[test]
fn a_players_click_talks_to_a_creature_whose_hook_declines_a_speaker_under_attack() {
    let mut m = base();
    with_guarded_talker(&mut m);
    let mut w = fight(&m);
    let talker = entity(&w, "SYN_H");
    assert!(w.in_combat(player()));
    let events = interact_to_end(&mut w, talker);
    assert_eq!(
        completed(&events).map(|c| (c.0, c.1)),
        Some((DefaultAction::Talk, InteractEffect::ConversationRequested))
    );
    let (ctx, _) = context(&mut w, 4);
    assert!(matches!(ctx, PlayContext::Conversation { .. }), "{ctx:?}");
}

/// The same hook addressed by a script's action still declines: content behaves as before,
/// and this shows the gate does see the attacker.
#[test]
fn a_scripts_talk_with_that_creature_still_gets_the_hooks_answer() {
    let mut m = base();
    with_guarded_talker(&mut m);
    m.script(
        "syn_term",
        vec![d(
            "AssignCommand",
            vec![
                call("GetLastUsedBy", vec![]),
                scripts_common::act(vec![d(
                    "ActionStartConversation",
                    vec![scripts_common::tag("SYN_H"), s("")],
                )]),
            ],
        )],
    );
    let mut w = fight(&m);
    let terminal = entity(&w, "SYN_PLC");
    interact_to_end(&mut w, terminal);
    let (ctx, _) = context(&mut w, 4);
    assert_eq!(ctx, PlayContext::World);
}

/// A bark running in the fight gives way to the click on a creature with an `OnDialog` hook,
/// as it does to a terminal.
#[test]
fn a_running_bark_does_not_refuse_a_talk_with_a_hook() {
    use dialogue_common::{conversation, entry, link, reply, strref};
    let mut m = base();
    with_guarded_talker(&mut m);
    let bark = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    m.file("syn_bark.dlg", bytes(&bark));
    perception_common::add_creature(&mut m, "syn_f", "SYN_F", (1.0, 0.5, 0.0), 2, None);
    perception_common::set_creature(
        &mut m,
        "syn_f",
        "Conversation",
        Value::ResRef(ResRef::new("syn_bark")),
    );
    let mut w = fight(&m);
    let friend = entity(&w, "SYN_F");
    let talker = entity(&w, "SYN_H");
    interact_to_end(&mut w, friend);
    let (_, snap) = w.step(&[]);
    assert!(
        snap.dialogue
            .as_ref()
            .is_some_and(|d| d.kind == cotoroid_protocol::DialogueKind::Bark),
        "a bark is playing"
    );
    interact_to_end(&mut w, talker);
    let (ctx, _) = context(&mut w, 4);
    assert!(matches!(ctx, PlayContext::Conversation { .. }), "{ctx:?}");
}

/// A bark that is playing gives way to the player's click on another
/// speaker whose own conversation is a bark too: the first bark ends, the
/// second plays.
#[test]
fn a_players_click_on_another_speaker_cuts_a_running_bark_short() {
    use dialogue_common::{conversation, entry, link, reply, strref};
    let mut m = base();
    let bark = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    m.file("syn_bark.dlg", bytes(&bark));
    m.file("syn_bark2.dlg", bytes(&bark));
    perception_common::add_creature(&mut m, "syn_f", "SYN_F", (1.0, 0.5, 0.0), 2, None);
    perception_common::set_creature(
        &mut m,
        "syn_f",
        "Conversation",
        Value::ResRef(ResRef::new("syn_bark")),
    );
    perception_common::add_creature(&mut m, "syn_h", "SYN_H", (1.0, -0.5, 0.0), 2, None);
    perception_common::set_creature(
        &mut m,
        "syn_h",
        "Conversation",
        Value::ResRef(ResRef::new("syn_bark2")),
    );
    let mut w = fight(&m);
    let first = entity(&w, "SYN_F");
    let second = entity(&w, "SYN_H");
    interact_to_end(&mut w, first);
    let (_, snap) = w.step(&[]);
    assert!(
        snap.dialogue
            .as_ref()
            .is_some_and(|d| d.kind == cotoroid_protocol::DialogueKind::Bark),
        "the first bark is playing"
    );
    let first_id = snap.dialogue.as_ref().map(|d| d.conversation);
    let events = interact_to_end(&mut w, second);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueStartRefused { .. })),
        "the second bark is not refused: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueEnded { .. })),
        "the first bark ends"
    );
    let (_, later) = context(&mut w, 2);
    let started = events
        .iter()
        .chain(later.iter())
        .any(|e| matches!(e, CoreEvent::DialogueStarted { .. }));
    let (_, snap) = w.step(&[]);
    let now = snap.dialogue.as_ref().map(|d| d.conversation);
    assert!(
        started || (now.is_some() && now != first_id),
        "the second bark plays"
    );
}
